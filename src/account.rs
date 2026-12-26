//! What LearningZone keeps for the whole account and not for one course: the university's
//! own announcements, progress in every course, completed work and pinned courses.
use crate::{
    AppMsg, RustZone, alerts,
    api::{self, Client, Course, Deadline, DeadlineKind, FeedbackAttachment, NewsItem},
    cache,
    grade_calc::GradeScheme,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Courses per request, which keeps the address at a safe length.
const BATCH: usize = 50;
const COMPLETED_DAYS: i64 = 60;
const SCHEME_SECONDS: u64 = 86_400;
const CHECKLIST_SECONDS: u64 = 6 * 3600;
const ENROLMENT_SECONDS: u64 = 86_400;
/// Checklists of one course that are read at the same time.
const CHECKLIST_WORKERS: usize = 4;
/// After this long a round of requests no longer holds back the next one.
const ROUND_LIMIT: Duration = Duration::from_secs(120);

/// A topic LearningZone counts as completed.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Completed {
    pub course: u64,
    pub topic: u64,
    pub at: i64,
}

#[derive(Default)]
pub struct Account {
    /// The university itself, which has announcements like a course does.
    pub organization: Option<Course>,
    /// Completed and total topics by course, for courses whose content is not loaded.
    pub progress: HashMap<u64, (usize, usize)>,
    /// Latest first.
    pub completed: Vec<Completed>,
    pub enrolments: Enrolments,
    /// Topics LearningZone has completed since their course was loaded.
    pub viewed: HashSet<u64>,
    /// When a pin was last sent. A course list requested before that is out of date.
    pins_sent: Option<Instant>,
    pins_sending: bool,
    /// The requests of `fetch_account` that are on their way.
    round: Option<Round>,
    /// Upcoming modules whose picture is being fetched.
    pub(crate) pictures: HashSet<u64>,
    /// The upcoming modules for a revision of the data and a year.
    upcoming: RefCell<Option<UpcomingModules>>,
}

/// The revision of the data and the year they were worked out for, and the modules.
type UpcomingModules = (u64, Option<u32>, Arc<Vec<Course>>);

struct Round {
    started: Instant,
    courses: Vec<u64>,
    /// Parts without an answer.
    left: usize,
}

/// The completed work kept for the next start.
#[derive(Default, Deserialize, Serialize)]
struct SavedCompleted {
    user: Option<u64>,
    items: Vec<Completed>,
}

fn completed_file() -> PathBuf {
    cache::cache_dir().join("completed.json")
}

/// Removes what belongs to the account that signs out.
pub fn forget() {
    let dir = cache::cache_dir();
    cache::flush_writes();
    for name in ["organization.json", "enrolments.json", "completed.json"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// What the learner's group enrolments say. Kept on disk, as it seldom changes.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Enrolments {
    user: Option<u64>,
    /// Names of the learner's own groups by course. Only groups made in the course count,
    /// as every other enrolment is a cohort such as "ALL Users".
    pub groups: HashMap<u64, String>,
    /// Module names from the cohorts. They exist before the module's course opens.
    modules: Vec<String>,
}

/// A checklist item with a due date.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct ChecklistItem {
    checklist: u64,
    id: u64,
    name: String,
    due: String,
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn meta(cache: &Path, name: &str, id: u64) -> PathBuf {
    cache.join("meta").join(format!("{name}-{id}.json"))
}

/// A gradebook that learners may not see is saved as `null`.
pub fn load_grade_scheme(course: u64) -> Option<GradeScheme> {
    cache::read_json::<Option<GradeScheme>>(&meta(&cache::cache_dir(), "scheme", course)).flatten()
}

/// Whether the gradebook was asked for before, even if it was refused.
pub fn knows_grade_scheme(course: u64) -> bool {
    meta(&cache::cache_dir(), "scheme", course).is_file()
}

pub fn load_organization() -> Option<Course> {
    cache::read_json(&cache::cache_dir().join("organization.json"))
}

/// Course groups by course. Their code is "grp_course_category_number".
fn course_groups(enrolments: &[Value]) -> HashMap<u64, String> {
    let mut out: HashMap<u64, String> = HashMap::new();
    for unit in enrolments.iter().map(|e| &e["OrgUnit"]) {
        let course = (unit["Code"].as_str())
            .and_then(|code| code.strip_prefix("grp_")?.split('_').next()?.parse().ok());
        let name = unit["Name"].as_str().map(str::trim);
        if let (Some(course), Some(name)) = (course, name.filter(|n| !n.is_empty())) {
            let names = out.entry(course).or_default();
            if !names.is_empty() {
                names.push_str(", ");
            }
            names.push_str(name);
        }
    }
    out
}

/// Modules by cohort: "Team Project - CTEC2713C_2026_604 ALL Users".
fn cohort_modules(enrolments: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = enrolments
        .iter()
        .filter_map(|e| {
            e["OrgUnit"]["Name"]
                .as_str()?
                .trim()
                .strip_suffix(" ALL Users")
        })
        .filter(|name| name.contains(" - "))
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The modules without a course yet, for this year or a later one.
fn upcoming(modules: &[String], courses: &[Course]) -> Vec<Course> {
    let Some(year) = courses.iter().filter_map(Course::year).max() else {
        return Vec::new();
    };
    modules
        .iter()
        .map(|name| {
            let mut module = Course {
                id: 0,
                name: name.clone(),
                code: String::new(),
                image_url: String::new(),
            };
            module.id = crate::stock_images::placeholder_id(module.label());
            module
        })
        .filter(|m| m.year().is_some_and(|y| y >= year))
        .filter(|m| !courses.iter().any(|c| c.label() == m.label()))
        .collect()
}

fn completed_items(rows: &[Value]) -> Vec<Completed> {
    let mut items: Vec<_> = rows
        .iter()
        // Type 1 is a topic. Type 0 is a folder.
        .filter(|row| row["ItemType"] == 1)
        .filter_map(|row| {
            Some(Completed {
                course: number(&row["OrgUnitId"])?,
                topic: number(&row["ItemId"])?,
                at: api::parse_iso_unix(row["DateCompleted"].as_str()?)?,
            })
        })
        .collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.at));
    let mut seen = HashSet::new();
    items.retain(|item| seen.insert((item.course, item.topic)));
    items
}

/// Brings the pins on this device, on LearningZone and at the last sync together. A change on
/// LearningZone applies here, unless the same pin also waits to be sent.
fn merge_pins(
    local: &mut Vec<u64>,
    synced: &mut Vec<u64>,
    remote: &HashSet<u64>,
    courses: impl Iterator<Item = u64>,
) {
    for id in courses {
        let there = remote.contains(&id);
        if there == synced.contains(&id) {
            continue;
        }
        if local.contains(&id) != there && local.contains(&id) == synced.contains(&id) {
            set_pin(local, id, there);
        }
        set_pin(synced, id, there);
    }
}

/// LearningZone's list, with what was completed here and hasn't reached it.
fn merge_completed(
    mut remote: Vec<Completed>,
    known: &[Completed],
    since: i64,
    here: impl Fn(u64) -> bool,
) -> Vec<Completed> {
    let listed: HashSet<_> = remote.iter().map(|c| (c.course, c.topic)).collect();
    remote.extend(
        known
            .iter()
            .filter(|c| c.at >= since && here(c.topic) && !listed.contains(&(c.course, c.topic)))
            .cloned(),
    );
    remote.sort_by_key(|c| std::cmp::Reverse(c.at));
    remote
}

fn set_pin(pins: &mut Vec<u64>, id: u64, pinned: bool) {
    pins.retain(|pin| *pin != id);
    if pinned {
        pins.push(id);
    }
}

impl Client {
    /// The university's own page, whose announcements no course carries.
    pub(crate) fn organization(&self) -> Result<Course> {
        let file = self.cache.join("organization.json");
        if let Some(known) = cache::read_json(&file) {
            return Ok(known);
        }
        let info: Value = self.json(&format!("/d2l/api/lp/{}/organization/info", self.lp))?;
        let id = number(&info["Identifier"]).context("Missing organization ID")?;
        // The information above only has a short system name.
        let name = self
            .json::<Value>(&format!(
                "/d2l/api/lp/{}/enrollments/myenrollments/{id}",
                self.lp
            ))
            .ok()
            .and_then(|e| e["OrgUnit"]["Name"].as_str().map(str::to_owned))
            .or_else(|| info["Name"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "University".into());
        let organization = Course {
            id,
            name,
            code: String::new(),
            image_url: String::new(),
        };
        let _ = cache::write_json_atomic(&file, &organization);
        Ok(organization)
    }

    fn my_items(&self, route: &str, courses: &[u64], query: &str) -> Result<Vec<Value>> {
        let root = format!("/d2l/api/le/{}/content/myItems/", self.le);
        let mut out = Vec::new();
        for ids in courses.chunks(BATCH) {
            let ids: Vec<_> = ids.iter().map(u64::to_string).collect();
            out.extend(crate::lecturer_manage::collect_pages(
                &format!("{root}{route}?orgUnitIdsCSV={}&{query}", ids.join(",")),
                &root,
                |path| self.json(path),
            )?);
        }
        Ok(out)
    }

    fn enrolments(&self) -> Result<Enrolments> {
        let file = self.cache.join("enrolments.json");
        let user = self.whoami_user_id();
        if api::cache_fresh(&file, ENROLMENT_SECONDS)
            && let Some(known) = cache::read_json::<Enrolments>(&file)
            && known.user.is_some()
            && known.user == user
        {
            return Ok(known);
        }
        // Type 4 is a group.
        let root = format!(
            "/d2l/api/lp/{}/enrollments/myenrollments/?orgUnitTypeId=4",
            self.lp
        );
        let (mut rows, mut bookmark) = (Vec::new(), String::new());
        for _ in 0..50 {
            let page: Value = self.json(&bookmarked(&root, &bookmark))?;
            rows.extend(
                page["Items"]
                    .as_array()
                    .context("No groups")?
                    .iter()
                    .cloned(),
            );
            let paging = &page["PagingInfo"];
            let Some(next) = paging["Bookmark"]
                .as_str()
                .filter(|next| paging["HasMoreItems"] == true && bookmark != *next)
            else {
                break;
            };
            bookmark = next.to_owned();
        }
        let enrolments = Enrolments {
            user,
            groups: course_groups(&rows),
            modules: cohort_modules(&rows),
        };
        let _ = cache::write_json_atomic(&file, &enrolments);
        Ok(enrolments)
    }

    /// Completed and total topics in each course, without loading any course's content.
    fn progress(&self, courses: &[u64]) -> Result<HashMap<u64, (usize, usize)>> {
        let count = |completion: u8| {
            self.my_items("itemCounts/", courses, &format!("completion={completion}"))
        };
        let (done, left) = std::thread::scope(|scope| {
            let done = scope.spawn(|| count(2));
            let left = count(3);
            (done.join(), left)
        });
        let done = done.map_err(|_| anyhow::anyhow!("Progress worker failed"))??;
        Ok(join_counts(&done, &left?))
    }

    fn completed(&self, courses: &[u64], since: i64) -> Result<Vec<Completed>> {
        let from = api::utc_iso(since).replace('Z', ".000Z");
        let rows = self.my_items(
            "completions/",
            courses,
            &format!("completedFromDateTime={from}"),
        )?;
        Ok(completed_items(&rows))
    }

    /// The gradebook behind `grades`. It rarely changes, so it is read once a day or when a
    /// grade appears that it does not list. `None` if learners may not see it.
    pub(crate) fn grade_scheme(
        &self,
        course: u64,
        grades: &[api::GradeValue],
    ) -> Result<Option<GradeScheme>> {
        let file = meta(&self.cache, "scheme", course);
        if api::cache_fresh(&file, SCHEME_SECONDS)
            && let Some(known) = cache::read_json::<Option<GradeScheme>>(&file)
            && known.as_ref().is_none_or(|known| known.covers(grades))
        {
            return Ok(known);
        }
        let root = format!("/d2l/api/le/{}/{course}/grades/", self.le);
        let (items, categories) = std::thread::scope(|scope| {
            let categories = scope.spawn(|| self.json(&format!("{root}categories/")));
            (self.json(&root), categories.join())
        });
        let categories = categories.map_err(|_| anyhow::anyhow!("Gradebook worker failed"))?;
        let scheme = match (items, categories) {
            (Ok(items), Ok(categories)) => Some(GradeScheme { items, categories }),
            (Err(e), _) | (_, Err(e)) if e.is::<api::Refused>() => None,
            (Err(e), _) | (_, Err(e)) => return Err(e),
        };
        let _ = cache::write_json_atomic(&file, &scheme);
        Ok(scheme)
    }

    /// Checklist items due around now. LearningZone leaves them out of its calendar.
    pub(crate) fn checklist_deadlines(&self, course: u64) -> Vec<Deadline> {
        let file = meta(&self.cache, "checklists", course);
        let known = || cache::read_json::<Vec<ChecklistItem>>(&file);
        let items = if api::cache_fresh(&file, CHECKLIST_SECONDS)
            && let Some(items) = known()
        {
            items
        } else {
            let known = known().unwrap_or_default();
            match self.checklist_items(course, &known) {
                Ok((items, complete)) => {
                    if complete {
                        let _ = cache::write_json_atomic(&file, &items);
                    }
                    items
                }
                // Turned off in this course, so there is no need to ask again soon.
                Err(e) if e.is::<api::Refused>() => {
                    let _ = cache::write_json_atomic(&file, &known);
                    known
                }
                Err(_) => known,
            }
        };
        checklist_events(course, items, api::now_unix_secs())
    }

    /// Every item, and whether each checklist answered. One that failed keeps its known items.
    fn checklist_items(
        &self,
        course: u64,
        known: &[ChecklistItem],
    ) -> Result<(Vec<ChecklistItem>, bool)> {
        let root = format!("/d2l/api/le/{}/{course}/checklists/", self.le);
        let pages =
            |path: &str| crate::lecturer_manage::collect_pages(path, &root, |path| self.json(path));
        let lists: Vec<u64> = pages(&root)?
            .iter()
            .filter_map(|list| number(&list["ChecklistId"]))
            .collect();
        let read = |checklist: u64| -> Result<Vec<ChecklistItem>> {
            let rows = match pages(&format!("{root}{checklist}/items/")) {
                Err(e) if e.is::<api::Refused>() => Vec::new(),
                rows => rows?,
            };
            Ok(rows
                .iter()
                .filter_map(|item| {
                    Some(ChecklistItem {
                        checklist,
                        id: number(&item["ChecklistItemId"])?,
                        name: item["Name"].as_str()?.trim().to_owned(),
                        due: item["DueDate"].as_str()?.to_owned(),
                    })
                })
                .collect())
        };
        let (mut out, mut complete) = (Vec::new(), true);
        for lists in lists.chunks(CHECKLIST_WORKERS) {
            let answers: Vec<_> = std::thread::scope(|scope| {
                let workers: Vec<_> = lists
                    .iter()
                    .map(|&list| scope.spawn(move || read(list)))
                    .collect();
                workers.into_iter().map(|w| w.join()).collect()
            });
            for (&list, answer) in lists.iter().zip(answers) {
                if let Ok(Ok(items)) = answer {
                    out.extend(items);
                } else {
                    complete = false;
                    out.extend(known.iter().filter(|i| i.checklist == list).cloned());
                }
            }
        }
        Ok((out, complete))
    }

    fn set_course_pin(&self, course: u64, pinned: bool) -> Result<()> {
        self.author_request(
            course,
            if pinned { "POST" } else { "DELETE" },
            &format!(
                "/d2l/api/lp/{}/enrollments/myenrollments/{course}/pin",
                self.lp
            ),
            "application/json",
            Vec::new(),
        )
        .map(drop)
    }
}

fn bookmarked(root: &str, bookmark: &str) -> String {
    if bookmark.is_empty() {
        return root.to_owned();
    }
    let value: String = url::form_urlencoded::byte_serialize(bookmark.as_bytes()).collect();
    format!("{root}&bookmark={value}")
}

fn join_counts(done: &[Value], left: &[Value]) -> HashMap<u64, (usize, usize)> {
    let mut out: HashMap<u64, (usize, usize)> = HashMap::new();
    for (rows, completed) in [(done, true), (left, false)] {
        for row in rows {
            let (Some(course), Some(count)) =
                (number(&row["OrgUnitId"]), number(&row["ItemCount"]))
            else {
                continue;
            };
            let entry = out.entry(course).or_default();
            entry.1 += count as usize;
            if completed {
                entry.0 += count as usize;
            }
        }
    }
    out
}

fn checklist_events(course: u64, items: Vec<ChecklistItem>, now: i64) -> Vec<Deadline> {
    items
        .into_iter()
        .filter(|item| {
            // The same window as the calendar's events.
            api::parse_iso_unix(&item.due)
                .is_some_and(|due| (now - 30 * 86_400..now + 365 * 86_400).contains(&due))
        })
        .map(|item| Deadline {
            start_date: None,
            end_date: None,
            id: item.id,
            course_id: course,
            kind: DeadlineKind::Event,
            title: item.name,
            due_date: Some(item.due),
            url: format!(
                "/d2l/lms/checklist/viewchecklist.d2l?ou={course}&checklistId={}",
                item.checklist
            ),
            submitted: None,
            score: None,
        })
        .collect()
}

impl RustZone {
    /// The university and the courses, for anything that lists announcements.
    pub(crate) fn news_sources(&self) -> impl Iterator<Item = &Course> {
        self.courses.iter().chain(&self.account.organization)
    }

    pub(crate) fn is_organization(&self, id: u64) -> bool {
        (self.account.organization.as_ref()).is_some_and(|o| o.id == id)
    }

    /// The files on an announcement, as downloads.
    pub(crate) fn news_files(&self, course: u64, item: &NewsItem) -> Vec<FeedbackAttachment> {
        let version = self.client.as_ref().map_or("1.82", |c| c.le.as_str());
        item.attachments
            .iter()
            .map(|file| FeedbackAttachment {
                name: file.file_name.clone(),
                url: format!(
                    "/d2l/api/le/{version}/{course}/news/{}/attachments/{}",
                    item.id, file.file_id
                ),
            })
            .collect()
    }

    /// Shows what was saved for the account until new answers arrive.
    pub(crate) fn hydrate_account(&mut self) {
        if self.is_demo_scene || self.account.organization.is_some() {
            return;
        }
        let user = self.state.read_user;
        self.spawn_bg(move |tx, waker| {
            let send = |apply: Box<dyn FnOnce(&mut RustZone) + Send>| {
                let _ = tx.send_blocking(AppMsg::Ui(apply));
                if let Some(w) = &waker {
                    w();
                }
            };
            let known: Option<Enrolments> =
                cache::read_json(&cache::cache_dir().join("enrolments.json"));
            if let Some(known) = known.filter(|e| e.user.is_some() && e.user == user) {
                send(Box::new(move |s| {
                    if s.account.enrolments == Enrolments::default() {
                        s.account.enrolments = known;
                        s.bump_data_rev();
                        s.load_upcoming_images();
                    }
                }));
            }
            let done: Option<SavedCompleted> = cache::read_json(&completed_file());
            if let Some(done) = done.filter(|d| d.user.is_some() && d.user == user) {
                send(Box::new(move |s| {
                    if s.account.completed.is_empty() {
                        s.account.completed = done.items;
                        s.bump_data_rev();
                    }
                }));
            }
            if let Some(organization) = load_organization() {
                let news = cache::load_news(organization.id);
                send(Box::new(move |s| s.adopt_organization(organization, news)));
            }
        });
    }

    /// Whatever year the dashboard shows.
    pub(crate) fn all_upcoming_modules(&self) -> Vec<Course> {
        upcoming(&self.account.enrolments.modules, &self.courses)
    }

    /// Modules the learner is enrolled on whose course has not opened. Kept between frames.
    pub(crate) fn upcoming_modules(&self) -> Arc<Vec<Course>> {
        let mut kept = self.account.upcoming.borrow_mut();
        if let Some((rev, year, modules)) = &*kept
            && (*rev, *year) == (self.data_rev, self.year)
        {
            return modules.clone();
        }
        let mut modules = self.all_upcoming_modules();
        modules.retain(|m| self.year.is_none() || m.year() == self.year);
        let modules = Arc::new(modules);
        *kept = Some((self.data_rev, self.year, modules.clone()));
        modules
    }

    /// Lists a topic as completed, or takes it off, before LearningZone does.
    pub(crate) fn note_completed(&mut self, course: u64, topic: u64, done: bool) {
        if course == 0 {
            return;
        }
        let list = &mut self.account.completed;
        let known = |c: &Completed| (c.course, c.topic) == (course, topic);
        if !done {
            list.retain(|c| !known(c));
        } else if !list.iter().any(known) {
            let at = api::now_unix_secs();
            list.insert(0, Completed { course, topic, at });
        }
        self.save_completed();
    }

    fn save_completed(&self) {
        if self.is_demo_scene || self.state.transient || cfg!(test) {
            return;
        }
        let saved = SavedCompleted {
            user: self.state.read_user,
            items: self.account.completed.clone(),
        };
        let file = completed_file();
        cache::queue_write(file.clone(), move || {
            let _ = cache::write_json_atomic(&file, &saved);
        });
    }

    /// Starts a round of requests, unless one for the same courses is on its way.
    fn start_round(&mut self, courses: &[u64]) -> Option<Instant> {
        if let Some(round) = &self.account.round
            && round.started.elapsed() < ROUND_LIMIT
            && round.courses == courses
        {
            return None;
        }
        let started = Instant::now();
        self.account.round = Some(Round {
            started,
            courses: courses.to_vec(),
            left: if courses.is_empty() { 1 } else { 2 },
        });
        Some(started)
    }

    /// Notes an answer. `false` if it belongs to an older round, whose courses have changed.
    fn finish_part(&mut self, started: Instant) -> bool {
        let Some(round) = (self.account.round.as_mut()).filter(|r| r.started == started) else {
            return false;
        };
        round.left -= 1;
        if round.left == 0 {
            self.account.round = None;
        }
        true
    }

    fn adopt_organization(&mut self, organization: Course, news: Option<Vec<NewsItem>>) {
        let id = organization.id;
        self.account.organization = Some(organization);
        if let Some(news) = news {
            let _ = self.tx_msg.try_send(AppMsg::NewsLoaded(id, news));
        }
        self.bump_data_rev();
    }

    /// Requests everything here. Each part is optional, so a refusal leaves the rest alone.
    pub(crate) fn fetch_account(&mut self) {
        if self.is_demo_scene {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let courses: Vec<u64> = self.courses.iter().map(|c| c.id).collect();
        let Some(round) = self.start_round(&courses) else {
            return;
        };
        let news_client = client.clone();
        self.spawn_bg(move |tx, waker| {
            let found = news_client.organization().ok().map(|organization| {
                let news = news_client.news(organization.id).ok();
                (organization, news)
            });
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                let current = s.finish_part(round);
                let Some((organization, news)) = found.filter(|_| current) else {
                    return;
                };
                if let Some(news) = news {
                    s.new_announcements.extend(
                        news.iter()
                            .map(|n| n.id)
                            .filter(|id| !s.state.seen_announcements.contains(id)),
                    );
                    s.news_cache.insert(organization.id, news);
                }
                s.adopt_organization(organization, None);
                if s.fetches.is_idle() {
                    s.check_alerts();
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
        if courses.is_empty() {
            return;
        }
        self.spawn_bg(move |tx, waker| {
            let since = api::now_unix_secs() - COMPLETED_DAYS * 86_400;
            let (enrolments, progress, completed) = std::thread::scope(|scope| {
                let enrolments = scope.spawn(|| client.enrolments().ok());
                let progress = scope.spawn(|| client.progress(&courses).ok());
                let completed = client.completed(&courses, since).ok();
                (
                    enrolments.join().ok().flatten(),
                    progress.join().ok().flatten(),
                    completed,
                )
            });
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                if !s.finish_part(round) {
                    return;
                }
                let enrolled = enrolments.is_some();
                if let Some(enrolments) = enrolments {
                    s.account.enrolments = enrolments;
                }
                if let Some(progress) = progress {
                    s.account.progress = progress;
                }
                if let Some(completed) = completed {
                    let here = |topic| s.state.is_topic_completed(topic);
                    s.account.completed =
                        merge_completed(completed, &s.account.completed, since, here);
                    s.save_completed();
                }
                s.bump_data_rev();
                if enrolled {
                    s.load_upcoming_images();
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Applies pins made on LearningZone or another device, then sends the ones made here.
    pub(crate) fn sync_pins(&mut self) {
        let read = self.client.as_ref().and_then(Client::pinned_courses);
        if let Some((asked, remote)) = read
            && !self.account.pins_sending
            && self.account.pins_sent.is_none_or(|sent| sent < asked)
        {
            let before = self.state.pinned_courses.clone();
            let synced = self.state.synced_pins.clone();
            merge_pins(
                &mut self.state.pinned_courses,
                &mut self.state.synced_pins,
                &remote,
                self.courses.iter().map(|c| c.id),
            );
            if before != self.state.pinned_courses || synced != self.state.synced_pins {
                self.state.save();
            }
            if before != self.state.pinned_courses {
                self.rebuild_visible_courses();
                self.bump_data_rev();
            }
        }
        self.send_pins();
    }

    /// Sends pins that LearningZone does not have yet. One that fails waits for the next sync.
    pub(crate) fn send_pins(&mut self) {
        if self.is_demo_scene || self.offline || self.account.pins_sending {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let changes: Vec<(u64, bool)> = self
            .courses
            .iter()
            .map(|c| (c.id, self.state.pinned_courses.contains(&c.id)))
            .filter(|(id, pinned)| self.state.synced_pins.contains(id) != *pinned)
            .collect();
        if changes.is_empty() {
            return;
        }
        self.account.pins_sending = true;
        self.spawn_bg(move |tx, waker| {
            let mut sent = Vec::new();
            for (id, pinned) in &changes {
                if client.set_course_pin(*id, *pinned).is_err() {
                    break;
                }
                sent.push((*id, *pinned));
            }
            let all = sent.len() == changes.len();
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                s.account.pins_sending = false;
                s.account.pins_sent = Some(Instant::now());
                if !sent.is_empty() {
                    for (id, pinned) in sent {
                        set_pin(&mut s.state.synced_pins, id, pinned);
                    }
                    s.state.save();
                }
                // A pin may have changed again while this was on its way.
                if all {
                    s.send_pins();
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }
}

/// The university's announcements as something to announce, beside the courses.
pub fn organization_alerts<'a>(
    organization: &'a Course,
    news: Option<&'a [NewsItem]>,
) -> alerts::CourseData<'a> {
    alerts::CourseData {
        course: organization,
        deadlines: None,
        news,
        grades: None,
        content: None,
        enrolled: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pins_move_both_ways_and_an_unsent_change_wins() {
        let courses = [1, 2, 3, 4, 5];
        // 1 was pinned here and 2 there. 3 was unpinned there and 4 here. 5 stays.
        let mut local = vec![1, 3, 5];
        let mut synced = vec![3, 4, 5];
        let remote = HashSet::from([2, 4, 5]);
        merge_pins(&mut local, &mut synced, &remote, courses.into_iter());
        local.sort_unstable();
        synced.sort_unstable();
        assert_eq!(local, [1, 2, 5]);
        // What still differs is what has to be sent: pin 1 and unpin 4.
        assert_eq!(synced, [2, 4, 5]);
        // Pins of courses that are not listed are left alone.
        let mut old = vec![9];
        merge_pins(
            &mut old,
            &mut Vec::new(),
            &HashSet::new(),
            courses.into_iter(),
        );
        assert_eq!(old, [9]);
    }

    #[test]
    fn bookmarks_are_sent_whole() {
        assert_eq!(bookmarked("/x?a=4", ""), "/x?a=4");
        assert_eq!(
            bookmarked("/x?a=4", "12&b=1 +#"),
            "/x?a=4&bookmark=12%26b%3D1+%2B%23"
        );
    }

    #[test]
    fn a_refused_gradebook_is_remembered_and_a_missing_one_is_not() {
        let dir = std::env::temp_dir().join(format!("rustzone-scheme-{}", std::process::id()));
        let file = dir.join("scheme.json");
        let read = || cache::read_json::<Option<GradeScheme>>(&file);
        assert!(read().is_none());
        cache::write_json_atomic(&file, &None::<GradeScheme>).unwrap();
        assert!(read().is_some_and(|scheme| scheme.is_none()));
        cache::write_json_atomic(&file, &Some(GradeScheme::default())).unwrap();
        assert!(read().is_some_and(|scheme| scheme.is_some()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn work_completed_here_stays_listed_until_learningzone_has_it() {
        let item = |topic, at| Completed {
            course: 1,
            topic,
            at,
        };
        // 2 waits to be sent, 3 is listed by now, 4 was undone and 5 is old.
        let known = [item(2, 90), item(3, 80), item(4, 70), item(5, 5)];
        let remote = vec![item(3, 85), item(1, 60)];
        let all = merge_completed(remote, &known, 10, |topic| topic != 4);
        assert_eq!(all, [item(2, 90), item(3, 85), item(1, 60)]);

        let mut rt = app();
        rt.update(|s, _| {
            s.note_completed(101, 9, true);
            s.note_completed(101, 9, true);
            assert_eq!(s.account.completed.len(), 1);
            s.note_completed(101, 9, false);
            assert!(s.account.completed.is_empty());
        });
    }

    #[test]
    fn a_round_of_requests_is_not_started_twice() {
        let mut rt = app();
        let s = &mut rt.state;
        let first = s.start_round(&[1, 2]).unwrap();
        assert!(s.start_round(&[1, 2]).is_none());
        // Other courses need their own answers, and the old ones no longer count.
        std::thread::sleep(Duration::from_millis(2));
        let second = s.start_round(&[1, 2, 3]).unwrap();
        assert!(!s.finish_part(first));
        assert!(s.finish_part(second) && s.start_round(&[1, 2, 3]).is_none());
        assert!(s.finish_part(second) && s.start_round(&[1, 2, 3]).is_some());
    }

    #[test]
    fn upcoming_modules_follow_the_data_and_the_year() {
        let mut rt = app();
        rt.update(|s, _| {
            s.year = None;
            assert!(s.upcoming_modules().is_empty());
            s.courses[0].name = "Data Structures - CTEC2711C_2026_602".into();
            s.account.enrolments.modules = vec!["Team Project - CTEC2713C_2090_604".into()];
            s.bump_data_rev();
            assert_eq!(s.upcoming_modules().len(), 1);
            assert!(Arc::ptr_eq(&s.upcoming_modules(), &s.upcoming_modules()));
            s.year = Some(2000);
            assert!(s.upcoming_modules().is_empty());
        });
    }

    #[test]
    fn progress_adds_up_and_completed_topics_are_newest_first() {
        let counts = join_counts(
            &[json!({"OrgUnitId":"7","ItemCount":55})],
            &[
                json!({"OrgUnitId":"7","ItemCount":35}),
                json!({"OrgUnitId":"8","ItemCount":4}),
            ],
        );
        assert_eq!(counts[&7], (55, 90));
        assert_eq!(counts[&8], (0, 4));

        let row = |id: u64, kind: u8, at: &str| json!({"OrgUnitId":"7","ItemId":id,"ItemType":kind,"DateCompleted":at});
        let items = completed_items(&[
            row(1, 1, "2026-12-01T10:00:00.000Z"),
            row(2, 1, "2026-12-03T10:00:00.000Z"),
            row(3, 0, "2026-12-04T10:00:00.000Z"),
            json!({"OrgUnitId":"7","ItemId":4,"ItemType":1,"DateCompleted":null}),
        ]);
        assert_eq!(items.iter().map(|i| i.topic).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn only_checklist_items_due_around_now_are_deadlines() {
        let now = api::parse_iso_unix("2026-12-20T00:00:00Z").unwrap();
        let item = |id, due: &str| ChecklistItem {
            checklist: 5,
            id,
            name: "Read chapter 2".into(),
            due: due.into(),
        };
        let found = checklist_events(
            7,
            vec![
                item(1, "2022-11-21T08:53:00.000Z"),
                item(2, "2026-12-22T08:00:00.000Z"),
            ],
            now,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, 2);
        assert!(found[0].is_checklist());
    }

    /// Reads the signed-in account and changes nothing. Prints counts, not content.
    #[test]
    #[ignore]
    fn live_account_data() {
        let cookie = cache::default_cookie_path();
        if !cookie.is_file() {
            eprintln!("Skipping live check: no cookie file found");
            return;
        }
        let tmp =
            std::env::temp_dir().join(format!("rustzone-live-account-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("meta")).unwrap();
        let mut client = Client::connect(&cookie).expect("connect");
        client.cache = tmp.clone();
        let courses = client.courses().expect("courses");
        let ids: Vec<u64> = courses.iter().map(|c| c.id).collect();
        assert!(client.pinned_courses().is_some());
        let enrolments = client.enrolments().expect("enrolments");
        eprintln!(
            "course groups {}, coming up {:?}",
            enrolments.groups.len(),
            upcoming(&enrolments.modules, &courses)
                .iter()
                .map(|c| c.title().to_owned())
                .collect::<Vec<_>>()
        );

        let organization = client.organization().expect("organization");
        let news = client.news(organization.id).expect("organization news");
        eprintln!("{}: {} announcements", organization.name, news.len());
        let progress = client.progress(&ids).expect("progress");
        let completed = client
            .completed(&ids, api::now_unix_secs() - COMPLETED_DAYS * 86_400)
            .expect("completed");
        eprintln!("progress {}, completed {}", progress.len(), completed.len());
        for course in courses.iter().filter(|c| c.year().is_some()) {
            let grades = client.grades(course.id).unwrap_or_default();
            let scheme = client
                .grade_scheme(course.id, &grades)
                .expect("gradebook")
                .unwrap_or_default();
            let items = crate::grade_calc::course_items(&grades, Some(&scheme), &HashMap::new());
            let toc = client.toc(course.id).map(|t| t.completion(&HashSet::new()));
            let files: usize = client
                .news(course.id)
                .unwrap_or_default()
                .iter()
                .map(|n| n.attachments.len())
                .sum();
            eprintln!(
                "{}: mark {:?}, {} items, content {:?} counts {:?}, checklist items {}, news files {files}",
                course.title(),
                crate::grade_calc::course_mark(&grades, Some(&scheme)),
                items.len(),
                toc.ok(),
                progress.get(&course.id),
                client
                    .checklist_items(course.id, &[])
                    .map_or(0, |(i, _)| i.len()),
            );
        }
        let _ = std::fs::remove_dir_all(tmp);
    }

    #[test]
    fn modules_without_a_course_are_coming_up() {
        let row = |name: &str| json!({"OrgUnit": {"Name": name, "Code": "x"}});
        let modules = cohort_modules(&[
            row("Data Structures - CTEC2711C_2026_602 ALL Users"),
            row("Team Project - CTEC2713C_2026_604 ALL Users"),
            row("Old Module - TCOM0303C_2024_501 ALL Users"),
            row("Faculty of Technology 2023 / 2027 All Users"),
            row("UG"),
        ]);
        let course = |name: &str| Course {
            id: 1,
            name: name.into(),
            code: String::new(),
            image_url: String::new(),
        };
        let open = [course("Data Structures - CTEC2711C_2026_602")];
        let coming = upcoming(&modules, &open);
        assert_eq!(coming.len(), 1);
        assert_eq!(coming[0].title(), "Team Project");
        let open = [open[0].clone(), course("Team Project - CTEC2713C_2026_604")];
        assert!(upcoming(&modules, &open).is_empty());
        // Nothing is known about years before the courses are loaded.
        assert!(upcoming(&modules, &[]).is_empty());
    }

    #[test]
    fn upcoming_modules_are_cards_like_the_courses() {
        for (width, odd) in [320., 390., 800., 1280.]
            .map(|w| [(w, false), (w, true)])
            .concat()
        {
            let mut rt = app();
            rt.set_viewport((width, 3000.), 1.);
            rt.update(|s, tx| {
                s.courses[0].name = "Data Structures - CTEC2711C_2026_602".into();
                let count = s.courses.len();
                s.courses
                    .truncate(count - usize::from((count % 2 == 1) != odd));
                s.year = None;
                s.rebuild_visible_courses();
                s.account.enrolments.modules = vec![
                    "Agile Development Team Project - CTEC2713C_2026_604".into(),
                    "Web Application Development - CTEC2712C_2026_603".into(),
                ];
                s.set_view(crate::View::Courses);
                s.bump_data_rev();
                tx.instant();
            });
            rt.frame(0.1);
            let (course, _) = rt.presented("course-card/101").expect("course");
            for ix in 0..2 {
                let (r, _) = rt
                    .presented(&format!("dash/upcoming/{ix}"))
                    .expect("upcoming");
                assert!(r[0] >= 0. && r[0] + r[2] <= width, "{width} {r:?}");
                assert!((r[2] - course[2]).abs() < 1.5, "{width} {r:?} {course:?}");
            }
        }
    }

    #[test]
    fn a_replaced_file_is_marked_until_it_is_opened_again() {
        let mut rt = app();
        rt.set_viewport((1280., 3000.), 1.);
        let mut id = 0;
        rt.update(|s, tx| {
            let mut toc = (*s.content_cache[&101]).clone();
            let topic = &mut toc.modules[0].topics[0];
            id = topic.topic_id;
            topic.type_identifier = "File".into();
            topic.url = "/content/a.pdf".into();
            topic.is_locked = false;
            topic.is_hidden = false;
            topic.unread = Some(false);
            topic.last_modified_date = Some(api::utc_iso(api::now_unix_secs() - 9000));
            s.note_opened_files(&toc);
            assert!(!s.state.file_updated(&toc.modules[0].topics[0]));
            toc.modules[0].topics[0].last_modified_date =
                Some(api::utc_iso(api::now_unix_secs() - 60));
            // Loading it again must not count as opening it.
            s.note_opened_files(&toc);
            assert!(s.state.file_updated(&toc.modules[0].topics[0]));
            s.content_cache.insert(101, std::sync::Arc::new(toc));
            s.dashboard_files_tab = 0;
            s.set_view(crate::View::Courses);
            s.bump_data_rev();
            tx.instant();
        });
        rt.frame(0.1);
        let marked = |rt: &rune::Runtime<RustZone>| {
            (rt.elements().iter()).any(|e| e.key.as_deref() == Some(&format!("updated/{id}")))
        };
        assert!(marked(&rt));
        rt.update(|s, tx| {
            s.record_file_read(id);
            tx.instant();
        });
        rt.frame(0.1);
        assert!(!marked(&rt));
    }

    #[test]
    fn only_groups_made_in_a_course_count() {
        let row = |name: &str, code: &str| json!({"OrgUnit": {"Name": name, "Code": code}});
        let groups = course_groups(&[
            row("Data Structures ALL Users", "SM_62725810_2026_602_ALL_CS"),
            row("Lab B", "grp_101_7_2"),
            row("Team 4", "grp_101_8_4"),
            row("Broken", "grp_x"),
        ]);
        assert_eq!(groups, HashMap::from([(101, "Lab B, Team 4".to_owned())]));
    }

    #[test]
    fn a_course_header_shows_the_learners_group() {
        for width in [320., 390., 780., 1280.] {
            let mut rt = app();
            rt.set_viewport((width, 900.), 1.);
            rt.update(|s, tx| {
                s.open_course(s.courses[0].clone());
                tx.instant();
            });
            rt.frame(0.1);
            assert!(rt.presented("header/group").is_none(), "{width}");
            rt.update(|s, tx| {
                s.account
                    .enrolments
                    .groups
                    .insert(101, "Lab group with a rather long name B".into());
                tx.instant();
            });
            rt.frame(0.1);
            let (group, _) = rt.presented("header/group").expect("group");
            assert!(
                group[0] >= 0. && group[0] + group[2] <= width,
                "{width} {group:?}"
            );
        }
    }

    fn shows(rt: &rune::Runtime<RustZone>, words: &str) -> bool {
        (rt.elements().iter()).any(|e| e.text.as_deref().is_some_and(|t| t.contains(words)))
    }

    fn app() -> rune::Runtime<RustZone> {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, tx| {
            s.assignment = None;
            tx.instant();
        });
        rt
    }

    #[test]
    fn university_announcements_are_listed_and_open_with_their_files() {
        for width in [390., 1280.] {
            let mut rt = app();
            rt.set_viewport((width, 1600.), 1.);
            rt.update(|s, _| {
                let organization =
                    serde_json::from_value(json!({"Id":6606,"Name":"Example University"}));
                s.adopt_organization(organization.unwrap(), None);
                s.news_cache.insert(
                    6606,
                    serde_json::from_value(json!([{
                        "Id": 77, "Title": "Library hours", "StartDate": "2026-12-20T10:00:00Z",
                        "Body": {"Text": "Open late", "Html": ""},
                        "Attachments": [{"FileId": 3, "FileName": "Hours.pdf", "Size": 10}]
                    }]))
                    .unwrap(),
                );
                s.bump_data_rev();
                s.set_view(crate::View::Announcements);
            });
            rt.frame(0.1);
            assert!(shows(&rt, "Example University"), "{width}");
            rt.click("news/6606/77");
            // The page itself is parsed in the background.
            rt.update(|s, _| {
                let reader = s.reader.as_mut().unwrap();
                let url = &reader.attachments[0].url;
                assert!(
                    url.ends_with("/6606/news/77/attachments/3")
                        && api::is_assignment_file_url(url)
                );
                reader.loading = false;
                reader.document = Some(std::sync::Arc::new(crate::reader::Document::parse(
                    "Open late",
                    url::Url::parse("https://example.edu").unwrap(),
                )));
            });
            rt.frame(0.5);
            let (row, _) = rt.presented("assign/news-att/0").expect("attachment");
            assert!(row[0] >= 0. && row[0] + row[2] <= width, "{width} {row:?}");
        }
    }

    #[test]
    fn completed_items_have_their_own_dashboard_tab() {
        let mut rt = app();
        rt.set_viewport((1280., 3000.), 1.);
        rt.update(|s, _| {
            let topic = s.content_cache[&101].modules[0].topics[0].topic_id;
            s.account.completed = vec![Completed {
                course: 101,
                topic,
                at: api::now_unix_secs() - 60,
            }];
            s.bump_data_rev();
            s.set_view(crate::View::Courses);
        });
        rt.frame(0.1);
        rt.click("dash/files-tab/3");
        rt.frame(0.5);
        assert!(rt.find("dash/done-file/0").is_some());
        assert!(rt.find("dash/done-file/1").is_none());
    }

    #[test]
    fn unloaded_courses_show_the_progress_learningzone_reports() {
        let mut rt = app();
        rt.update(|s, _| {
            s.content_cache.remove(&101);
            s.account.progress.insert(101, (55, 90));
            s.bump_data_rev();
        });
        assert_eq!(rt.state.feed_index().course_stats[&101].0, (55, 90));
    }

    #[test]
    fn what_if_lists_unmarked_work_from_the_gradebook() {
        let mut rt = app();
        rt.set_viewport((1280., 1800.), 1.);
        rt.update(|s, _| {
            s.course = Some(s.courses[0].clone());
            s.view = crate::View::Course;
            s.course_tab = crate::CourseTab::Grades;
            s.what_if_open = true;
            s.grades_cache.insert(
                101,
                serde_json::from_value(json!([
                    {"GradeObjectIdentifier":"9","GradeObjectName":"SAP","GradeObjectType":9,"PointsNumerator":80,"PointsDenominator":100},
                    {"GradeObjectIdentifier":"1","GradeObjectName":"Test 1","GradeObjectType":1,"PointsNumerator":80,"PointsDenominator":100}
                ]))
                .unwrap(),
            );
            s.grade_schemes.insert(
                101,
                GradeScheme {
                    items: serde_json::from_value(json!([
                        {"Id":1,"Name":"Test 1","CategoryId":9,"Weight":50},
                        {"Id":2,"Name":"Test 2","CategoryId":9,"Weight":50}
                    ]))
                    .unwrap(),
                    categories: serde_json::from_value(json!([{"Id":9,"Name":"SAP","Weight":10}])).unwrap(),
                },
            );
            s.bump_data_rev();
        });
        rt.frame(0.1);
        rt.frame(0.8);
        assert!(rt.presented("whatif/slider/101/1").is_some());
        assert!(rt.presented("whatif/slider/101/2").is_none());
        assert!(shows(&rt, "You need 60% in Test 2 for a First"));
        // Its slider rests on that mark, and the scale changes the target.
        assert!(shows(&rt, "50% of the module"));
        rt.click("whatif/target/80");
        rt.frame(0.9);
        assert_eq!(rt.state.what_if_target, 80.);
        assert!(shows(&rt, "You need 80% in Test 2 for 80% overall"));
        for width in [320., 390., 700., 900., 1280.] {
            rt.set_viewport((width, 1800.), 1.);
            rt.frame(1.);
            for key in [
                "whatif/target/80",
                "whatif/answer",
                "whatif/item/101/1",
                "whatif/slider/101/0",
            ] {
                let (r, _) = rt.presented(key).unwrap_or_else(|| panic!("{width} {key}"));
                assert!(r[0] >= 0. && r[0] + r[2] <= width, "{width} {key} {r:?}");
            }
        }
        // Only changes can be undone.
        assert!(rt.presented("whatif/reset").is_none());
        rt.update(|s, _| {
            s.what_if_overrides.insert((101, "2".into()), 90.);
        });
        rt.frame(1.1);
        assert!(shows(&rt, "85.0%") && shows(&rt, "+5.0") && shows(&rt, "That's a First"));
        rt.click("whatif/reset");
        rt.frame(1.2);
        assert!(rt.state.what_if_overrides.is_empty());
    }

    #[test]
    fn an_assignment_shows_its_brief_files_without_any_instructions() {
        for width in [390., 1280.] {
            let mut rt = crate::assignment_submission_tests::runtime();
            rt.set_viewport((width, 1800.), 1.);
            rt.update(|s, tx| {
                let view = s.assignment.as_mut().unwrap();
                view.instructions_doc = None;
                let detail = view.detail.as_mut().unwrap();
                detail.instructions_text.clear();
                detail.brief_attachments = vec![
                    FeedbackAttachment {
                        name: "Class Project Brief.docx".into(),
                        url: "/d2l/api/le/1.101/7/dropbox/folders/8/attachments/5".into(),
                    },
                    FeedbackAttachment {
                        name: "Marking guide".into(),
                        url: "https://example.edu/guide".into(),
                    },
                ];
                tx.instant();
            });
            rt.frame(0.1);
            for key in [
                "assign/instructions",
                "assign/brief-dl/0",
                "assign/brief-att/1",
            ] {
                let (r, _) = rt.presented(key).unwrap_or_else(|| panic!("{width} {key}"));
                assert!(
                    r[0] >= 0. && r[0] + r[2] <= width + 1.,
                    "{width} {key} {r:?}"
                );
            }
            assert!(rt.presented("assign/brief-dl/1").is_none());
        }
    }
}
