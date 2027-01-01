//! Global feeds: Deadlines, Announcements, and All Grades views.
use super::courses::{CARD_GAP, PAGE_TOP, page_title, panel_title, section_card};
use crate::{
    CalendarFor, DeadlineFilter, RustZone,
    api::{
        Deadline, DeadlineKind, Module, Topic, format_iso_short, now_unix_secs, parse_iso_unix,
        strip_html_plain, today_local_ymd,
    },
    motion,
    theme::palette,
    ui::{
        button, caption, divider_subtle, font_ui, icon, icon_button, r_lg, r_md, r_pill, r_sm, rgb,
        scroll_spec, tint,
    },
};
use rune::{Cursor, El, col, el, row, text};
use std::{collections::HashMap, sync::Arc};

pub(crate) fn format_compact_due(iso: &str) -> String {
    let short = format_iso_short(iso);
    let b = short.as_bytes();
    if short.is_ascii() && b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        let month = match &short[5..7] {
            "01" => "Jan",
            "02" => "Feb",
            "03" => "Mar",
            "04" => "Apr",
            "05" => "May",
            "06" => "Jun",
            "07" => "Jul",
            "08" => "Aug",
            "09" => "Sep",
            "10" => "Oct",
            "11" => "Nov",
            "12" => "Dec",
            _ => return short,
        };
        let day = short[8..10].trim_start_matches('0');
        if short.len() >= 16 {
            return format!("{month} {day}, {}", &short[11..16]);
        }
        return format!("{month} {day}");
    }
    short
}

pub(crate) fn format_relative_countdown(due_iso: &str, now: i64) -> Option<String> {
    let due = parse_iso_unix(due_iso)?;
    let diff = due - now;
    if diff <= 0 {
        return None;
    }
    let hours = diff / 3600;
    if hours < 1 {
        let mins = (diff / 60).max(1);
        Some(format!("{mins}m"))
    } else if hours < 48 {
        Some(format!("{hours}h"))
    } else {
        let days = (hours + 12) / 24;
        Some(format!("{days}d"))
    }
}

fn format_day_group_header(iso: &str, today: (i32, u32, u32)) -> (String, bool) {
    let short = format_iso_short(iso);
    let compact = format_compact_due(iso);
    let date_only = compact.split(',').next().unwrap_or(&compact).trim();
    let b = short.as_bytes();
    if short.is_ascii() && b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        let y = short[0..4].parse::<i32>().unwrap_or(0);
        let m = short[5..7].parse::<u32>().unwrap_or(0);
        let d = short[8..10].parse::<u32>().unwrap_or(0);
        if (y, m, d) == today {
            return (format!("TODAY, {}", date_only.to_uppercase()), true);
        }
        // Simple next-day check (handles normal days and month rollovers approximately via unix secs)
        if let (Some(due_ts), Some(now_ts)) = (parse_iso_unix(iso), Some(now_unix_secs())) {
            let diff_days = (due_ts - now_ts) / 86_400;
            if diff_days == 0 && (y, m, d) != today {
                return (format!("TOMORROW, {}", date_only.to_uppercase()), false);
            }
            if diff_days == 1 {
                return (format!("TOMORROW, {}", date_only.to_uppercase()), false);
            }
        }
        return (date_only.to_uppercase(), false);
    }
    (date_only.to_uppercase(), false)
}

fn format_month_group_header(iso: &str) -> String {
    let short = format_iso_short(iso);
    let b = short.as_bytes();
    if short.is_ascii() && b.len() >= 7 && b[4] == b'-' {
        let month = match &short[5..7] {
            "01" => "January",
            "02" => "February",
            "03" => "March",
            "04" => "April",
            "05" => "May",
            "06" => "June",
            "07" => "July",
            "08" => "August",
            "09" => "September",
            "10" => "October",
            "11" => "November",
            "12" => "December",
            _ => "Recent",
        };
        return month.to_owned();
    }
    "Recent".to_owned()
}

type DeadlineDayGroup = (String, bool, Vec<(u64, Arc<str>, usize)>);
/// The first words of an announcement, unless they only repeat its title.
fn news_excerpt(item: &crate::api::NewsItem) -> Option<String> {
    let body = if item.body.text.trim().is_empty() {
        crate::api::strip_html_plain(&item.body.html)
    } else {
        item.body.text.clone()
    };
    let mut start = String::new();
    for word in body.split_whitespace() {
        if start.len() > 200 {
            break;
        }
        if !start.is_empty() {
            start.push(' ');
        }
        start.push_str(word);
    }
    (!start.is_empty() && start != item.title.trim()).then_some(start)
}

/// An announcement's course, that course's title, and its place in the course's news.
type NewsRef = (u64, Arc<str>, usize);
type NewsMonthGroup = (String, Vec<NewsRef>);

/// A deadline's course, that course's title, and its place in the course's records.
type DeadlineRef = (u64, Arc<str>, usize);

/// Everything the feeds show, joined across courses.
#[derive(Default)]
pub(crate) struct FeedIndex {
    revision: u64,
    labels: HashMap<u64, CourseLabel>,
    courses: HashMap<u64, Arc<CourseFeed>>,
    news: Vec<(u64, usize)>,
    pub(super) deadlines: Vec<(u64, usize)>,
    pub calendar: HashMap<String, CalendarMonth>,
    pub course_stats: HashMap<u64, ((usize, usize), Option<f64>)>,
}

/// One course's part of the index. Matching deadlines, links and grades by name is most of
/// the work, so a course that has not changed keeps its part.
#[derive(Default)]
pub(crate) struct CourseFeed {
    revision: u64,
    news_titles: Vec<String>,
    /// Filled in as announcements come into view.
    news_excerpts: std::sync::Mutex<HashMap<u64, Option<Arc<str>>>>,
    pub(super) records: Vec<Deadline>,
    /// In the same order as `records`.
    deadline_info: Vec<DeadlineInfo>,
    /// Marks by the title of the work, for deadlines that carry none themselves.
    scores: HashMap<String, String>,
    pub(crate) assessment_ids: HashMap<(DeadlineKind, u64), u64>,
    assessment_dates: HashMap<(DeadlineKind, u64), i64>,
    pub(crate) standalone: Vec<Arc<Topic>>,
    /// In the same order as the course's grades.
    pub grades: Vec<GradeInfo>,
}

impl FeedIndex {
    pub(crate) fn course(&self, id: u64) -> Option<&CourseFeed> {
        self.courses.get(&id).map(AsRef::as_ref)
    }

    #[cfg(test)]
    pub(crate) fn same_order(&self, other: &Self) -> bool {
        self.news == other.news && self.deadlines == other.deadlines
    }

    pub(super) fn records(&self, course: u64) -> &[Deadline] {
        self.course(course).map_or(&[], |c| &c.records)
    }

    pub(super) fn course_records(&self) -> impl Iterator<Item = (&u64, &Vec<Deadline>)> {
        self.courses.iter().map(|(id, feed)| (id, &feed.records))
    }

    pub(super) fn grades(&self, course: u64) -> &[GradeInfo] {
        self.course(course).map_or(&[], |c| &c.grades)
    }

    pub(super) fn assessment_date(&self, course: u64, d: &Deadline) -> Option<i64> {
        let dates = &self.course(course)?.assessment_dates;
        dates.get(&(d.kind, d.id)).copied()
    }
}

#[derive(Default)]
pub(crate) struct CalendarMonth {
    pub days: HashMap<u32, Vec<(u64, usize, usize)>>,
    pub all: Vec<(u64, usize, usize)>,
}
struct CourseLabel {
    title: Arc<str>,
    search: String,
    academic: bool,
}
fn normalize_assessment_key(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn titles_match_pre(a: &str, na: &str, b: &str, nb: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.contains(b) || b.contains(a) {
        return true;
    }
    !na.is_empty() && !nb.is_empty() && (na.contains(nb) || nb.contains(na))
}

fn titles_match(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.contains(b) || b.contains(a) {
        return true;
    }
    let na = normalize_assessment_key(a);
    let nb = normalize_assessment_key(b);
    !na.is_empty() && !nb.is_empty() && (na.contains(&nb) || nb.contains(&na))
}

struct DeadlineInfo {
    title: String,
    norm: String,
    due: Option<i64>,
    /// The month as `YYYY-MM-`, and the day in it.
    calendar: Option<(String, u32)>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GradeTarget {
    Assignment(u64),
    Quiz(u64),
    Details,
}

/// A grade as its context menu needs it.
pub(crate) struct GradeMenu {
    pub course: u64,
    pub key: String,
    pub title: String,
    pub score: String,
    pub feedback: Option<String>,
    pub target: GradeTarget,
    pub expanded: bool,
}

pub(crate) struct GradeInfo {
    name: String,
    norm: String,
    pub comment: Option<String>,
    pub(super) target: GradeTarget,
}

impl GradeInfo {
    pub(super) fn expanded(
        &self,
        state: &RustZone,
        cid: u64,
        grade: &crate::api::GradeValue,
    ) -> bool {
        self.target == GradeTarget::Details
            && state
                .expanded_grade
                .as_ref()
                .is_some_and(|(id, key)| *id == cid && key == grade_key(grade))
    }

    pub(super) fn interactive_row(
        &self,
        state: &RustZone,
        course_id: u64,
        grade: &crate::api::GradeValue,
        item: El,
    ) -> El {
        let item = self.pressable(state, course_id, grade, item);
        if !self.expanded(state, course_id, grade) {
            return item;
        }
        col()
            .w_full()
            .gap(4.)
            .child(item)
            .child(grade_details(course_id, grade))
    }

    /// Opens the graded work, or shows the grade's details when there is none.
    fn pressable(
        &self,
        state: &RustZone,
        course_id: u64,
        grade: &crate::api::GradeValue,
        item: El,
    ) -> El {
        let target = self.target;
        let expanded = self.expanded(state, course_id, grade);
        let hint = match target {
            GradeTarget::Assignment(_) => "View assignment",
            GradeTarget::Quiz(_) => "View quiz and previous attempts",
            GradeTarget::Details if expanded => "Hide grade details",
            GradeTarget::Details => "View grade details",
        };
        let key = grade_key(grade).to_owned();
        motion::interactive(
            item.cursor(Cursor::Pointer)
                .help(hint)
                .on_secondary_press_local(crate::context_menu::grade_handler(
                    course_id,
                    key.clone(),
                ))
                .has_popup(rune::HasPopup::Menu)
                .on_press(move |s: &mut RustZone| match target {
                    GradeTarget::Assignment(id) => s.open_assignment(course_id, id, None),
                    GradeTarget::Quiz(id) => s.open_quiz(course_id, id),
                    GradeTarget::Details => {
                        s.expanded_grade = (!expanded).then(|| (course_id, key.clone()));
                    }
                }),
        )
    }
}

fn grade_details(course_id: u64, grade: &crate::api::GradeValue) -> El {
    let p = palette();
    let mut details = col()
        .w_full()
        .padding(16.)
        .gap(10.)
        .key(format!("grade/details/{course_id}/{}", grade_key(grade)))
        .radius(r_md())
        .fill(tint(p.foreground, 0x08));
    let mut values = vec![("Grade", grade.display_score())];
    for (label, earned, maximum) in [
        ("Points", grade.points_numerator, grade.points_denominator),
        (
            "Weighted score",
            grade.weighted_numerator,
            grade.weighted_denominator,
        ),
    ] {
        if let (Some(n), Some(d)) = (earned, maximum)
            && d > 0.
        {
            values.push((label, format!("{n} / {d}")));
        }
    }
    if let Some(date) = grade.last_modified.as_deref().filter(|v| !v.is_empty()) {
        values.push(("Last updated", super::assignment::assignment_date(date)));
    }
    for (label, value) in values {
        details = details.child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(6.)
                .child(
                    text(label)
                        .font(font_ui(12.5, 500.))
                        .color(tint(p.foreground, 0xb8)),
                )
                .child(
                    text(value)
                        .font(font_ui(13., 600.))
                        .color(rgb(p.foreground))
                        .wrap(),
                ),
        );
    }
    details
}

fn grade_key(grade: &crate::api::GradeValue) -> &str {
    if grade.grade_object_identifier.is_empty() {
        &grade.grade_object_name
    } else {
        &grade.grade_object_identifier
    }
}

fn unique_target(mut candidates: impl Iterator<Item = GradeTarget>) -> Option<GradeTarget> {
    let first = candidates.next()?;
    candidates.all(|other| other == first).then_some(first)
}

fn grade_target(
    identifier: &str,
    norm: &str,
    quizzes: &[crate::quiz::QuizListItem],
    assessments: &[(GradeTarget, String, bool)],
) -> GradeTarget {
    if let Ok(id) = identifier.trim().parse::<u64>()
        && id != 0
        && let Some(target) = unique_target(
            quizzes
                .iter()
                .filter(|q| q.grade_item_id == Some(id))
                .map(|q| GradeTarget::Quiz(q.quiz_id)),
        )
    {
        return target;
    }
    if norm.is_empty() {
        return GradeTarget::Details;
    }
    let mut exact = assessments
        .iter()
        .filter(|(_, key, _)| key == norm)
        .peekable();
    if exact.peek().is_some() {
        // Duplicate folders can have the same name but only one published mark.
        let scored = exact.clone().filter(|(_, _, scored)| *scored);
        return unique_target(scored.map(|(target, _, _)| *target))
            .or_else(|| unique_target(exact.map(|(target, _, _)| *target)))
            .unwrap_or(GradeTarget::Details);
    }
    unique_target(assessments.iter().filter_map(|(target, key, _)| {
        let (short, long) = if key.len() < norm.len() {
            (key.as_str(), norm)
        } else {
            (norm, key.as_str())
        };
        if short.is_empty() || (matches!(target, GradeTarget::Quiz(_)) && short.len() < 5) {
            return None;
        }
        // Avoid matching Phase Test 1 to Phase Test 10.
        let (_, rest) = long.split_once(short)?;
        if short.ends_with(|c: char| c.is_ascii_digit())
            && rest.starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        Some(*target)
    }))
    .unwrap_or(GradeTarget::Details)
}

// A Brightspace assessment can be linked in a module, listed by its tool, or both.
// Keep the server caches intact and join the two lists by course, tool and ID.
fn collect_links<'a>(modules: &'a [Module], out: &mut Vec<&'a Topic>) {
    for m in modules.iter().filter(|m| !m.is_hidden) {
        out.extend(
            m.topics
                .iter()
                .filter(|t| !t.is_hidden && t.assessment_key().is_some()),
        );
        collect_links(&m.modules, out);
    }
}

fn compute_effective_dates(
    deadlines: &[Deadline],
    grades: &[crate::api::GradeValue],
    now: i64,
) -> Vec<Option<i64>> {
    const DAY: i64 = 86_400;
    const WEEK: i64 = 7 * DAY;
    let grade_dates: Vec<(String, i64)> = grades
        .iter()
        .filter_map(|g| {
            let ts = g.last_modified.as_deref().and_then(parse_iso_unix)?;
            let title = g.grade_object_name.trim().to_lowercase();
            (!title.is_empty()).then_some((title, ts))
        })
        .collect();

    // 1. Real timestamps: explicit start_date (Availability.StartDate, quiz StartDate,
    //    or linked module Topic.last_modified_date) or a matching grade's LastModified.
    let mut dates: Vec<Option<i64>> = deadlines
        .iter()
        .map(|d| {
            d.start_date
                .as_deref()
                .and_then(parse_iso_unix)
                .or_else(|| {
                    let title = d.title.trim().to_lowercase();
                    (!title.is_empty()).then(|| {
                        grade_dates
                            .iter()
                            .find(|(gt, _)| titles_match(gt, &title))
                            .map(|(_, ts)| *ts)
                    })?
                })
        })
        .collect();

    // 2. Propagate a real timestamp across siblings created for the same due date
    //    (e.g. a batch of assignments where one has a start or grade timestamp).
    for (i, d) in deadlines.iter().enumerate() {
        if dates[i].is_some() || d.kind == DeadlineKind::Event {
            continue;
        }
        let Some(due) = d.due_date.as_deref() else {
            continue;
        };
        dates[i] = deadlines
            .iter()
            .zip(&dates)
            .filter(|(other, ts)| {
                other.kind == d.kind && other.due_date.as_deref() == Some(due) && ts.is_some()
            })
            .filter_map(|(_, ts)| *ts)
            .min();
    }

    // 3. Fallback for remaining dated assessments without a start or grade timestamp:
    //    past due dates land in their own week; upcoming ones land in the recent week
    //    without jumping above today's uploads.
    for (i, d) in deadlines.iter().enumerate() {
        if dates[i].is_some() || d.kind == DeadlineKind::Event {
            continue;
        }
        if let Some(due) = d.due_date.as_deref().and_then(parse_iso_unix) {
            dates[i] = Some(if due <= now {
                due
            } else {
                (due - WEEK).min(now - DAY)
            });
        }
    }

    // 4. Undated assessments inherit the latest date of a lower-ID sibling of the
    //    same kind (Brightspace IDs grow monotonically with creation).
    for (i, d) in deadlines.iter().enumerate() {
        if dates[i].is_some() || d.kind == DeadlineKind::Event {
            continue;
        }
        dates[i] = deadlines
            .iter()
            .zip(&dates)
            .filter(|(other, ts)| other.kind == d.kind && other.id < d.id && ts.is_some())
            .max_by_key(|(other, _)| other.id)
            .and_then(|(_, ts)| *ts);
    }
    dates
}

fn standalone_topic(d: &Deadline, effective_ts: Option<i64>) -> Arc<Topic> {
    // Keep local row, note and pin IDs separate from Brightspace topic IDs.
    let namespace = if d.kind == DeadlineKind::Assignment {
        1
    } else {
        2
    };
    Arc::new(Topic {
        media_course: 0,
        topic_id: (namespace << 62) | d.id,
        title: d.title.clone(),
        url: d.url.clone(),
        type_identifier: if d.kind == DeadlineKind::Quiz {
            "Quiz"
        } else {
            "Link"
        }
        .into(),
        is_locked: false,
        is_hidden: false,
        created_date: None,
        last_modified_date: d
            .start_date
            .clone()
            .or_else(|| effective_ts.map(crate::api::utc_iso)),
        tool_item_id: Some(d.id),
        activity_type: (d.kind == DeadlineKind::Assignment).then_some(3),
        unread: None,
    })
}

impl RustZone {
    pub(crate) fn grade_menu(&self, course: u64, key: &str) -> Option<GradeMenu> {
        let grades = self.grades_cache.get(&course)?;
        let pos = grades.iter().position(|g| grade_key(g) == key)?;
        let grade = &grades[pos];
        let index = self.feed_index();
        let info = index.grades(course).get(pos)?;
        Some(GradeMenu {
            course,
            key: key.to_owned(),
            title: grade.grade_object_name.clone(),
            score: grade.display_score(),
            feedback: info.comment.clone(),
            target: info.target,
            expanded: info.expanded(self, course, grade),
        })
    }

    pub(super) fn deadline_action(cid: u64, d: &Deadline) -> impl Fn(&mut RustZone) + use<> {
        let (kind, id) = (d.kind, d.id);
        let url = (kind == DeadlineKind::Event).then(|| d.url.clone());
        move |s| match kind {
            DeadlineKind::Assignment => s.open_assignment(cid, id, None),
            DeadlineKind::Quiz => s.open_quiz(cid, id),
            DeadlineKind::Event => {
                if let Some(url) = url.as_deref().filter(|url| !url.is_empty()) {
                    s.open_url(url);
                }
            }
        }
    }

    pub(crate) fn feed_index(&self) -> std::sync::Arc<FeedIndex> {
        if let Some(index) = self.feed_index.borrow().as_ref()
            && index.revision == self.feed_rev
        {
            return index.clone();
        }
        let mut index = FeedIndex {
            revision: self.feed_rev,
            ..Default::default()
        };
        let positions: HashMap<_, _> = self
            .courses
            .iter()
            .enumerate()
            .filter(|(_, c)| c.year().is_some())
            .map(|(i, c)| (c.id, i))
            .collect();
        for course in &self.courses {
            let completed = self
                .content_cache
                .get(&course.id)
                .map(|t| t.completion(&self.state.completed_topics))
                .or_else(|| self.account.progress.get(&course.id).copied())
                .unwrap_or_default();
            index
                .course_stats
                .insert(course.id, (completed, self.course_avg_grade(course.id)));
            index.labels.insert(
                course.id,
                CourseLabel {
                    title: course.title().into(),
                    search: course.title().to_lowercase(),
                    academic: course.year().is_some(),
                },
            );
        }

        if let Some(organization) = &self.account.organization {
            index.labels.insert(
                organization.id,
                CourseLabel {
                    title: organization.name.as_str().into(),
                    search: organization.name.to_lowercase(),
                    academic: false,
                },
            );
        }

        let ids: std::collections::BTreeSet<u64> = (self.news_cache.keys())
            .chain(self.deadlines_cache.keys())
            .chain(self.content_cache.keys())
            .chain(self.grades_cache.keys())
            .copied()
            .collect();
        let previous = self.feed_index.borrow_mut().take();
        for id in ids {
            let part = previous
                .as_ref()
                .and_then(|old| old.courses.get(&id))
                .filter(|part| part.revision >= self.course_feed_rev(id))
                .cloned()
                .unwrap_or_else(|| Arc::new(self.course_feed(id)));
            index.courses.insert(id, part);
        }

        let mut news: Vec<_> = self
            .news_cache
            .iter()
            .flat_map(|(&cid, news)| news.iter().enumerate().map(move |(ix, n)| (cid, ix, n)))
            .filter(|(_, _, n)| !n.is_hidden)
            .collect();
        news.sort_by(|(a, i, x), (b, j, y)| {
            (y.start_date.cmp(&x.start_date)).then_with(|| (a, i).cmp(&(b, j)))
        });
        index.news = news.into_iter().map(|(cid, ix, _)| (cid, ix)).collect();

        let mut deadlines: Vec<_> = index
            .courses
            .iter()
            .flat_map(|(&cid, part)| {
                let records = part.records.iter().zip(&part.deadline_info).enumerate();
                records.map(move |(ix, (d, info))| (cid, ix, d, info))
            })
            .collect();
        deadlines.sort_by(|(a, i, x, _), (b, j, y, _)| {
            (x.due_date.cmp(&y.due_date)).then_with(|| (a, i).cmp(&(b, j)))
        });
        for &(cid, ix, _, info) in &deadlines {
            if let Some((month, day)) = &info.calendar
                && let Some(&pos) = positions.get(&cid)
            {
                if !index.calendar.contains_key(month) {
                    index.calendar.insert(month.clone(), Default::default());
                }
                let grouped = index.calendar.get_mut(month).unwrap();
                grouped.days.entry(*day).or_default().push((cid, pos, ix));
                grouped.all.push((cid, pos, ix));
            }
        }
        index.deadlines = deadlines
            .into_iter()
            .map(|(cid, ix, _, _)| (cid, ix))
            .collect();

        let index = std::sync::Arc::new(index);
        *self.feed_index.borrow_mut() = Some(index.clone());
        index
    }

    fn course_feed(&self, cid: u64) -> CourseFeed {
        let mut feed = CourseFeed {
            revision: self.feed_rev,
            records: self.deadlines_cache.get(&cid).cloned().unwrap_or_default(),
            ..Default::default()
        };
        if let Some(news) = self.news_cache.get(&cid) {
            feed.news_titles = news.iter().map(|n| n.title.to_lowercase()).collect();
        }
        let records = &mut feed.records;
        if let Some(toc) = self.content_cache.get(&cid) {
            let mut links = Vec::new();
            collect_links(&toc.modules, &mut links);
            let mut known: HashMap<_, usize> = records
                .iter()
                .enumerate()
                .map(|(i, d)| ((d.kind, d.id), i))
                .collect();
            for t in links {
                let Some((kind, id)) = t.assessment_key() else {
                    continue;
                };
                feed.assessment_ids.insert((kind, id), t.topic_id);
                if let Some(&ix) = known.get(&(kind, id)) {
                    if records[ix].start_date.is_none() {
                        records[ix].start_date = t.last_modified_date.clone();
                    }
                } else if !t.is_locked {
                    known.insert((kind, id), records.len());
                    records.push(Deadline {
                        course_id: cid,
                        kind,
                        id,
                        title: t.title.clone(),
                        url: t.url.clone(),
                        start_date: t.last_modified_date.clone(),
                        due_date: None,
                        end_date: None,
                        submitted: None,
                        score: None,
                    });
                }
            }
        }

        let grades = self
            .grades_cache
            .get(&cid)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let effective = compute_effective_dates(records, grades, now_unix_secs());
        for (d, &ts) in records
            .iter()
            .zip(&effective)
            .filter(|(d, _)| d.kind != DeadlineKind::Event)
        {
            if let Some(ts) = ts {
                feed.assessment_dates.insert((d.kind, d.id), ts);
            }
            if let std::collections::hash_map::Entry::Vacant(entry) =
                feed.assessment_ids.entry((d.kind, d.id))
            {
                let t = standalone_topic(d, ts);
                entry.insert(t.topic_id);
                feed.standalone.push(t);
            }
        }
        feed.deadline_info = records
            .iter()
            .map(|d| {
                let title = d.title.trim().to_lowercase();
                let norm = normalize_assessment_key(&title);
                let calendar = d.calendar_date().and_then(|iso| {
                    let date = format_iso_short(iso);
                    let day = date.get(8..10)?.parse().ok()?;
                    Some((date.get(..8)?.to_owned(), day))
                });
                DeadlineInfo {
                    title,
                    norm,
                    due: d.due_date.as_deref().and_then(crate::api::parse_iso_unix),
                    calendar,
                }
            })
            .collect();
        if grades.is_empty() {
            return feed;
        }

        let mut assessments: Vec<_> = records
            .iter()
            .zip(&feed.deadline_info)
            .filter_map(|(d, info)| {
                let target = match d.kind {
                    DeadlineKind::Assignment => GradeTarget::Assignment(d.id),
                    DeadlineKind::Quiz => GradeTarget::Quiz(d.id),
                    DeadlineKind::Event => return None,
                };
                Some((target, info.norm.clone(), d.score.is_some()))
            })
            .collect();
        let quizzes = self
            .course_quizzes
            .get(&cid)
            .map(Vec::as_slice)
            .unwrap_or_default();
        assessments.extend(quizzes.iter().map(|q| {
            (
                GradeTarget::Quiz(q.quiz_id),
                normalize_assessment_key(&q.name),
                false,
            )
        }));
        feed.grades = grades
            .iter()
            .map(|g| {
                let comment = g
                    .comments
                    .as_ref()
                    .map(|c| {
                        if c.text.trim().is_empty() {
                            strip_html_plain(&c.html)
                        } else {
                            c.text.trim().to_owned()
                        }
                    })
                    .filter(|s| !s.is_empty());
                let name = g.grade_object_name.trim().to_lowercase();
                let norm = normalize_assessment_key(&name);
                let target = grade_target(&g.grade_object_identifier, &norm, quizzes, &assessments);
                GradeInfo {
                    name,
                    norm,
                    comment,
                    target,
                }
            })
            .collect();
        for (d, info) in records.iter().zip(&feed.deadline_info) {
            if d.score.is_some() || d.kind == DeadlineKind::Event || info.title.is_empty() {
                continue;
            }
            let marked = grades.iter().zip(&feed.grades).find(|(g, grade)| {
                titles_match_pre(&grade.name, &grade.norm, &info.title, &info.norm)
                    && (g.points_numerator.is_some()
                        || g.displayed_grade
                            .as_deref()
                            .is_some_and(|s| !s.trim().is_empty() && s.trim() != "-"))
            });
            if let Some((g, _)) = marked {
                feed.scores.insert(d.title.clone(), g.display_score());
            }
        }
        feed
    }

    /// Returns `(submitted, score_label)` using real Brightspace submission status and grades.
    pub(super) fn deadline_status(
        &self,
        course_id: u64,
        d: &Deadline,
    ) -> (Option<bool>, Option<String>) {
        if d.kind == DeadlineKind::Event {
            return (None, None);
        }
        if d.score.is_none()
            && let Some(score) = self
                .feed_index()
                .course(course_id)
                .and_then(|feed| feed.scores.get(&d.title))
        {
            return (d.submitted.or(Some(true)), Some(score.clone()));
        }
        (d.submitted, d.score.clone())
    }

    /// One deadline. In the `overdue` list the status goes without saying.
    #[allow(clippy::too_many_arguments)]
    fn deadline_row(
        &self,
        key_prefix: &str,
        ix: usize,
        cid: u64,
        cname: &str,
        d: &Deadline,
        now: i64,
        is_mobile: bool,
        overdue: bool,
    ) -> El {
        let p = palette();
        let key = format!("deadline/{key_prefix}/{cid}/{ix}");
        let (submitted, score) = self.deadline_status(cid, d);
        let left = d
            .due_date
            .as_deref()
            .and_then(parse_iso_unix)
            .map(|due| due - now);
        let is_done = submitted == Some(true) || score.is_some();
        let words =
            |label: String, color: u32| text(label).font(font_ui(12.5, 650.0)).color(rgb(color));
        let status = if let Some(score) = &score {
            super::courses::grade_mark(&key, score, p.green).help(score.clone())
        } else if is_done {
            el().label("Submitted")
                .help("Submitted")
                .child(icon("send", 17.0, rgb(p.green)))
        } else {
            match left {
                Some(left) if left > 0 => words(
                    super::assignment::duration_label(left),
                    if left < 86_400 {
                        p.red
                    } else if left < 3 * 86_400 {
                        p.yellow
                    } else {
                        p.foreground
                    },
                ),
                Some(_) if overdue => el(),
                Some(_) if submitted == Some(false) => {
                    words("Overdue".into(), p.foreground).opacity(0.6)
                }
                Some(_) => words("Past".into(), p.foreground).opacity(0.6),
                None => el(),
            }
        };
        let (kind_icon, kind_hint) = match d.kind {
            DeadlineKind::Assignment => ("file_text", "Assignment"),
            DeadlineKind::Quiz => ("clipboard-check", "Quiz"),
            DeadlineKind::Event => ("calendar", "Event"),
        };
        let mut title = text(if is_mobile {
            crate::ui::breakable_name(&d.title)
        } else {
            d.title.clone()
        })
        .font(font_ui(13.0, 550.0))
        .color(rgb(p.foreground))
        .w_full();
        title = if is_mobile {
            title.wrap_anywhere().max_lines(2)
        } else {
            title.truncate()
        };
        let mut lines = col().grow(1.0).min_w(0.0).gap(4.0).child(title);
        lines = lines.child(super::courses::work_line(kind_icon, kind_hint, cname));
        let lead = self.course_thumb(cid, if is_mobile { 44.0 } else { 68.0 }, 44.0);
        let mut date = row().key(format!("{key}/due")).shrink_by(0.0).justify_end();
        if let Some(due) = d.due_date.as_deref() {
            date = date.child(
                text(format_compact_due(due))
                    .font(font_ui(11.5, 400.0))
                    .color(tint(p.foreground, 0x88)),
            );
        }
        let status = row()
            .key(format!("{key}/status"))
            .shrink_by(0.0)
            .items_center()
            .justify_end()
            .child(status);
        let trailing = if is_mobile {
            col().items_end().gap(4.0).child(status).child(date)
        } else {
            row()
                .items_center()
                .gap(if overdue { 0.0 } else { 20.0 })
                .child(date)
                .child(if overdue { status } else { status.min_w(92.0) })
        };
        motion::interactive(
            row()
                .key(key)
                .w_full()
                .px(8.0)
                .py(9.0)
                .items_center()
                .gap(12.0)
                .radius(r_sm())
                .continuous_corners()
                .hover_fill(rgb(p.raised))
                .cursor(Cursor::Pointer)
                .on_secondary_press_local(crate::context_menu::deadline_handler(cid, d))
                .has_popup(rune::HasPopup::Menu)
                .on_press(Self::deadline_action(cid, d))
                .child(lead)
                .child(lines)
                .child(trailing.shrink_by(0.0)),
        )
    }

    fn deadline_rows(
        &self,
        prefix: String,
        items: Vec<DeadlineRef>,
        now: i64,
        mobile: bool,
        overdue: bool,
    ) -> El {
        let key_prefix = prefix.clone();
        self.windowed_rows(
            col().w_full().gap(2.0),
            format!("deadlines/{prefix}"),
            items,
            62.0,
            move |_, ix, (cid, _, _)| format!("deadline/{key_prefix}/{cid}/{ix}"),
            move |s, ix, (cid, cname, pos)| {
                let index = s.feed_index();
                let Some(d) = index.records(*cid).get(*pos) else {
                    return el();
                };
                s.deadline_row(&prefix, ix, *cid, cname, d, now, mobile, overdue)
                    .fill(super::course::file_stripe(ix))
            },
        )
    }

    pub(crate) fn show_deadlines(&mut self) {
        self.deadline_day = None;
        self.set_view(crate::View::Deadlines);
    }

    pub(crate) fn deadline_type_menu(&self) -> El {
        let kinds = ["ASSIGNMENT", "QUIZ", "EVENT"].map(str::to_owned);
        let current = match self.deadline_filter {
            DeadlineFilter::All => None,
            DeadlineFilter::Assignments => Some(&kinds[0]),
            DeadlineFilter::Quizzes => Some(&kinds[1]),
            DeadlineFilter::Events => Some(&kinds[2]),
        };
        self.type_menu(
            "dl/filter",
            "All types",
            &kinds,
            current,
            |s, selection| {
                s.deadline_filter_open = false;
                s.deadline_filter = match selection.as_deref() {
                    Some("ASSIGNMENT") => DeadlineFilter::Assignments,
                    Some("QUIZ") => DeadlineFilter::Quizzes,
                    Some("EVENT") => DeadlineFilter::Events,
                    _ => DeadlineFilter::All,
                };
            },
            |s| s.deadline_filter_open = false,
        )
    }

    /// The month beside the list; picking a day shows everything due on it.
    fn deadline_calendar(&self, now: i64) -> El {
        let p = palette();
        let (year, month, _) = today_local_ymd();
        let (year, month) = super::courses::add_months(year, month, self.deadline_month_offset);
        let mut controls = row().items_center().gap(2.0);
        if self.deadline_month_offset != 0 {
            controls = controls.child(
                icon_button("dl/cal-today", "calendar", "This month")
                    .on_press(|s: &mut RustZone| s.deadline_month_offset = 0),
            );
        }
        controls = controls
            .child(
                icon_button("dl/cal-prev", "chevron-left", "Previous month")
                    .on_press(|s: &mut RustZone| s.deadline_month_offset -= 1),
            )
            .child(
                icon_button("dl/cal-next", "chevron", "Next month")
                    .on_press(|s: &mut RustZone| s.deadline_month_offset += 1),
            );
        let title = if self.deadline_month_offset == 0 {
            super::courses::month_name(month).to_owned()
        } else {
            format!("{} {year}", &super::courses::month_name(month)[..3])
        };
        section_card(
            panel_title("calendar", p.accent, &title).child(controls.shrink_by(0.0).mr(-3.0)),
            vec![self.calendar_grid(now, year, month, CalendarFor::Deadlines)],
        )
        .w(340.0)
        .shrink_by(0.0)
    }

    /// Opens an announcement to read and marks it read.
    pub(crate) fn open_announcement(&mut self, cid: u64, id: u64) {
        self.state.seen_announcements.insert(id);
        #[cfg(not(test))]
        self.state.save();
        self.new_announcements.remove(&id);
        let Some(item) = self
            .news_cache
            .get(&cid)
            .and_then(|items| items.iter().find(|n| n.id == id))
        else {
            return;
        };
        let html = if item.body.html.is_empty() {
            (item.body.text)
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('\n', "<br>")
        } else {
            item.body.html.clone()
        };
        let files = self.news_files(cid, item);
        self.read_announcement(item.title.clone(), html, format!("/d2l/home/{cid}"));
        if let Some(reader) = &mut self.reader {
            reader.attachments = files;
        }
    }

    pub fn deadlines_view(&self, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();
        let now = now_unix_secs();
        let today = super::courses::local_day(now).unwrap_or_default();
        let q = self.query().trim().to_lowercase();
        let index = self.feed_index();

        let mut todo: Vec<DeadlineRef> = Vec::new();
        let mut overdue: Vec<DeadlineRef> = Vec::new();
        let mut done: Vec<DeadlineRef> = Vec::new();
        let mut quizzes: Vec<DeadlineRef> = Vec::new();
        let mut undated: Vec<DeadlineRef> = Vec::new();
        let mut other: Vec<DeadlineRef> = Vec::new();
        let mut ahead = 0;
        let years: HashMap<u64, u32> = self
            .courses
            .iter()
            .filter_map(|c| Some((c.id, c.year()?)))
            .collect();
        let newest = years.values().max();
        for (cid, ix) in &index.deadlines {
            let feed = &index.courses[cid];
            let (d, info) = (&feed.records[*ix], &feed.deadline_info[*ix]);
            let course = index.labels.get(cid);
            let kind_ok = match self.deadline_filter {
                DeadlineFilter::Events => d.kind == DeadlineKind::Event,
                DeadlineFilter::All => true,
                DeadlineFilter::Assignments => d.kind == DeadlineKind::Assignment,
                DeadlineFilter::Quizzes => d.kind == DeadlineKind::Quiz,
            };
            let found = q.is_empty()
                || info.title.contains(&q)
                || course.is_some_and(|c| c.search.contains(&q));
            if !kind_ok || !found {
                continue;
            }
            let cname = course
                .map(|c| c.title.clone())
                .unwrap_or_else(|| format!("Course {cid}").into());
            let (submitted, score) = self.deadline_status(*cid, d);
            let is_past = info.due.is_some_and(|due| due < now);
            let item = (*cid, cname, *ix);
            let current = years.get(cid).is_some_and(|year| Some(year) == newest);
            // One that is open can be taken, often again, so it's listed even once done.
            let open_quiz = current && d.is_open_quiz(now);
            if submitted == Some(true) || score.is_some() {
                ahead += usize::from(info.due.is_some() && !is_past);
                if open_quiz {
                    quizzes.push(item.clone());
                }
                done.push(item);
            } else if !course.is_some_and(|c| c.academic) || (info.due.is_none() && !current) {
                other.push(item);
            } else if info.due.is_some() && !is_past {
                todo.push(item);
            } else if submitted == Some(false) && is_past {
                overdue.push(item);
            } else if open_quiz {
                quizzes.push(item);
            } else if info.due.is_none() && !d.has_closed(now) {
                undated.push(item);
            } else {
                // Events, and work Brightspace has no answer for, are simply over.
                done.push(item);
            }
        }
        let due = |item: &DeadlineRef| index.courses[&item.0].deadline_info[item.2].due;
        let day = |item: &DeadlineRef| due(item).and_then(super::courses::local_day);
        // Soonest first for what's ahead, latest first for what's behind.
        todo.sort_by_key(&due);
        overdue.sort_by_key(|item| (std::cmp::Reverse(day(item)), item.0));
        done.sort_by_key(|item| std::cmp::Reverse(due(item)));
        for list in [&mut quizzes, &mut undated, &mut other] {
            list.sort_by(|a, b| {
                let title = |item: &DeadlineRef| &index.records(item.0)[item.2].title;
                a.1.cmp(&b.1).then_with(|| title(a).cmp(title(b)))
            });
        }

        let mut cards: Vec<El> = Vec::new();
        // Consecutive items with the same label share a heading.
        let grouped = |items: Vec<DeadlineRef>, label: &dyn Fn(&DeadlineRef) -> String| {
            let mut groups: Vec<(String, Vec<DeadlineRef>)> = Vec::new();
            for item in items {
                let label = label(&item);
                match groups.last_mut() {
                    Some(last) if last.0 == label => last.1.push(item),
                    _ => groups.push((label, vec![item])),
                }
            }
            groups
        };
        let note = |note: String| {
            text(note)
                .font(font_ui(12.5, 400.0))
                .color(tint(p.foreground, 0x98))
                .px(8.0)
                .pb(6.0)
        };
        let dated = |prefix: &'static str,
                     items: Vec<_>,
                     label: &dyn Fn(&DeadlineRef) -> String,
                     late: bool| {
            self.windowed_groups(
                col().w_full().gap(14.0),
                format!("deadline-groups/{prefix}"),
                grouped(items, label),
                (26.0, 64.0),
                move |s, n, label, items| {
                    let key = format!("{prefix}-{n}");
                    col()
                        .w_full()
                        .child(super::courses::group_heading(label).px(8.0).pb(4.0))
                        .child(s.deadline_rows(key, items.to_vec(), now, is_mobile, late))
                },
            )
        };
        let count = |n: usize, color| {
            text(n.to_string())
                .font(font_ui(13.5, 600.0))
                .color(color)
                .shrink_by(0.0)
        };
        // A heading that opens and closes its section.
        let folding = |key: &str, title: El, open: bool, toggle: fn(&mut RustZone)| {
            motion::interactive(
                title
                    .key(key)
                    .role("button")
                    .focusable(true)
                    .pr(8.0)
                    .radius(r_sm())
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .on_press(toggle)
                    .child(
                        icon("chevron", 16.0, rgb(p.foreground))
                            .icon_rotation(if open {
                                std::f32::consts::FRAC_PI_2
                            } else {
                                0.0
                            })
                            .motion(motion::snappy()),
                    ),
            )
        };
        // A search or a picked day looks through every section at once.
        if !q.is_empty() || self.deadline_day.is_some() {
            quizzes.retain(|quiz| !done.contains(quiz));
            let mut found = [todo, overdue, done, quizzes, undated, other].concat();
            let mut title = panel_title("search", p.accent, "Results");
            let mut none = "No matching deadlines";
            if let Some((year, month, date)) = self.deadline_day {
                let month_name = super::courses::month_name(month);
                title = panel_title("calendar", p.accent, &format!("{date} {month_name}")).child(
                    icon_button("dl/clear-day", "close", "Show all days")
                        .on_press(|s: &mut RustZone| s.deadline_day = None),
                );
                none = "Nothing due";
                let picked = parse_iso_unix(&format!("{year:04}-{month:02}-{date:02}T00:00:00Z"))
                    .map(|t| t.div_euclid(86_400));
                found.retain(|item| {
                    let date = index.records(item.0)[item.2].calendar_date();
                    let date = date.and_then(parse_iso_unix);
                    date.and_then(super::courses::local_day) == picked
                });
            }
            let rows = if found.is_empty() {
                note(none.into())
            } else {
                self.deadline_rows("found".into(), found, now, is_mobile, false)
            };
            cards.push(section_card(title, vec![rows]));
        } else {
            // A quiz that can be retaken stays with the open ones.
            done.retain(|item| !quizzes.contains(item));
            if todo.is_empty() {
                let submitted = match ahead {
                    0 => None,
                    1 => Some("1 upcoming deadline is already submitted".to_owned()),
                    n => Some(format!("{n} upcoming deadlines are already submitted")),
                };
                let title = if overdue.is_empty() {
                    "All caught up"
                } else {
                    "Nothing coming up"
                };
                cards.push(section_card(
                    panel_title("cap", p.green, title),
                    submitted.map(note).into_iter().collect(),
                ));
            } else {
                let label = |item: &DeadlineRef| {
                    let day = day(item).unwrap_or(today);
                    // Weeks start on Monday; day 0 was a Thursday.
                    let week = |d: i64| (d + 3).div_euclid(7);
                    match (day - today, week(day) - week(today)) {
                        (..=0, _) => "Today",
                        (1, _) => "Tomorrow",
                        (_, 0) => "This week",
                        (_, 1) => "Next week",
                        _ => "Later",
                    }
                    .to_owned()
                };
                cards.push(section_card(
                    panel_title("clock", p.accent, "To do"),
                    vec![dated("todo", todo, &label, false)],
                ));
            }
            let past = |item: &DeadlineRef| super::courses::day_group(day(item), today);
            if !overdue.is_empty() {
                // The latest few always show, so late work isn't missed.
                const LATEST: usize = 3;
                let total = overdue.len();
                let open = self.show_overdue_deadlines;
                if !open {
                    overdue.truncate(LATEST);
                }
                let mut rows = vec![dated("overdue", overdue, &past, true)];
                if total > LATEST {
                    let label = if open {
                        "Show less".to_owned()
                    } else {
                        format!("Show all {total}")
                    };
                    rows.push(row().w_full().pt(6.0).justify_center().child(
                        button("dl/overdue", &label).on_press(|s: &mut RustZone| {
                            s.show_overdue_deadlines = !s.show_overdue_deadlines
                        }),
                    ));
                }
                let title = panel_title("clock", p.red, "Overdue")
                    .pr(8.0)
                    .child(count(total, rgb(p.red)));
                cards.push(section_card(title, rows));
            }
            for (label, glyph, prefix, items) in [
                ("Quizzes", "clipboard-check", "quizzes", quizzes),
                ("No due date", "calendar", "undated", undated),
            ] {
                if !items.is_empty() {
                    let rows = self.deadline_rows(prefix.into(), items, now, is_mobile, false);
                    cards.push(section_card(
                        panel_title(glyph, p.accent, label),
                        vec![rows],
                    ));
                }
            }
            let muted = tint(p.foreground, 0x90);
            if !other.is_empty() {
                let open = self.show_other_deadlines;
                let title = panel_title("layers", p.accent, "Other courses")
                    .help("Work from earlier years or outside your modules")
                    .child(count(other.len(), muted));
                let title = folding("dl/toggle-other", title, open, |s| {
                    s.show_other_deadlines = !s.show_other_deadlines
                });
                let rows =
                    open.then(|| self.deadline_rows("other".into(), other, now, is_mobile, false));
                cards.push(section_card(title, rows.into_iter().collect()));
            }
            if !done.is_empty() {
                let open = self.show_done_deadlines;
                let title = panel_title("archive", p.green, "Done").child(count(done.len(), muted));
                let title = folding("dl/toggle-done", title, open, |s| {
                    s.show_done_deadlines = !s.show_done_deadlines
                });
                let rows = open.then(|| dated("done", done, &past, false));
                cards.push(section_card(title, rows.into_iter().collect()));
            }
        }

        let filter = super::lecturer::compact_dropdown_trigger(
            "dl/filter",
            "filter",
            match self.deadline_filter {
                DeadlineFilter::All => "All types",
                DeadlineFilter::Assignments => "Assignments",
                DeadlineFilter::Quizzes => "Quizzes",
                DeadlineFilter::Events => "Events",
            },
            self.deadline_filter_open,
        )
        .focusable(true)
        .on_press(|s: &mut RustZone| s.deadline_filter_open = !s.deadline_filter_open);
        let export = icon_button("dl/export", "download", "Export to a calendar file")
            .on_press(|s: &mut RustZone| s.export_deadlines_ics());
        let header = row().w_full().items_center().justify_between().gap(8.0);
        let header = if is_mobile {
            header.child(filter).child(export)
        } else {
            header
                .child(page_title("Deadlines"))
                .child(row().items_center().gap(8.0).child(filter).child(export))
        };

        let lists = col().gap(CARD_GAP).children(cards);
        let body = if !is_mobile && viewport_w >= 960.0 {
            row()
                .w_full()
                .items_start()
                .gap(CARD_GAP)
                .child(lists.grow(1.0).min_w(0.0))
                .child(self.deadline_calendar(now))
        } else {
            lists.w_full()
        };

        self.attach_pull_to_refresh(
            col()
                .key("scroll/deadlines")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(if is_mobile { 14.0 } else { 32.0 })
                        .pt(PAGE_TOP)
                        .pb(if is_mobile { 104.0 } else { 24.0 })
                        .gap(if is_mobile { 12.0 } else { 18.0 })
                        .child(header)
                        .child(body),
                ),
        )
    }

    /// An announcement beside its module's picture, with the start of what it says.
    fn news_row(&self, cid: u64, cname: &str, item: &crate::api::NewsItem, is_mobile: bool) -> El {
        let p = palette();
        let id = item.id;
        let unread = self.new_announcements.contains(&id);
        let mut title = text(if is_mobile {
            crate::ui::breakable_name(&item.title)
        } else {
            item.title.clone()
        })
        .font(font_ui(13.5, if unread { 650.0 } else { 500.0 }))
        .color(rgb(p.foreground))
        .w_full();
        title = if is_mobile {
            title.wrap_anywhere().max_lines(2)
        } else {
            title.truncate()
        };
        let mut lines = col().grow(1.0).min_w(0.0).gap(3.0).child(title);
        let excerpt = self.feed_index().course(cid).and_then(|feed| {
            feed.news_excerpts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(id)
                .or_insert_with(|| news_excerpt(item).map(Arc::from))
                .clone()
        });
        if let Some(start) = excerpt {
            lines = lines.child(
                text(start.as_ref())
                    .w_full()
                    .font(font_ui(12.0, 400.0))
                    .color(tint(p.foreground, 0xa8))
                    .truncate(),
            );
        }
        let date = item
            .start_date
            .as_deref()
            .map(format_compact_due)
            .unwrap_or_default();
        let (thumb_w, thumb_h) = if is_mobile {
            (56.0, 56.0)
        } else {
            (88.0, 56.0)
        };
        let mut side = col().shrink_by(0.0).items_end().gap(8.0).child(
            text(date.split(',').next().unwrap_or_default())
                .font(font_ui(11.5, 400.0))
                .color(tint(p.foreground, 0x88)),
        );
        if !item.attachments.is_empty() {
            let count = item.attachments.len();
            let label = format!("{count} attachment{}", if count == 1 { "" } else { "s" });
            side = side.child(el().label(label.clone()).help(label).child(icon(
                "paperclip",
                13.0,
                tint(p.foreground, 0x88),
            )));
        }
        if unread {
            side = side.child(
                el().size(8.0, 8.0)
                    .radius(4.0)
                    .fill(rgb(p.accent))
                    .label("Unread"),
            );
        }
        motion::interactive(
            row()
                .key(format!("news/{cid}/{id}"))
                .w_full()
                .px(8.0)
                .py(8.0)
                .items_center()
                .gap(14.0)
                .radius(r_sm())
                .continuous_corners()
                .hover_fill(rgb(p.raised))
                .cursor(Cursor::Pointer)
                .on_secondary_press_local(crate::context_menu::news_handler(cid, id))
                .has_popup(rune::HasPopup::Menu)
                .on_press(move |s: &mut RustZone| s.open_announcement(cid, id))
                .child(self.course_thumb(cid, thumb_w, thumb_h))
                .child(lines.child(super::courses::course_line(cname)))
                .child(side),
        )
    }

    pub fn announcements_view(&self, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();
        let q = self.query().trim().to_lowercase();

        let mut items = Vec::new();
        let mut unread_ids = Vec::new();
        let index = self.feed_index();
        for (cid, ix) in &index.news {
            let n = &self.news_cache[cid][*ix];
            let course = index.labels.get(cid);
            {
                if self.new_announcements.contains(&n.id) {
                    unread_ids.push(n.id);
                }
                if self.news_unread_only && !self.new_announcements.contains(&n.id) {
                    continue;
                }
                if !q.is_empty()
                    && !index.courses[cid].news_titles[*ix].contains(&q)
                    && !course.is_some_and(|c| c.search.contains(&q))
                {
                    continue;
                }
                let cname = course
                    .map(|c| c.title.clone())
                    .unwrap_or_else(|| format!("Course {cid}").into());
                items.push((*cid, cname, *ix));
            }
        }

        let unread_count = unread_ids.len();
        let total_count = items.len();

        let news_stats = row()
            .items_center()
            .gap(14.0)
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Unread")
                    .child(icon(
                        "bell",
                        12.5,
                        rgb(if unread_count > 0 { p.accent } else { p.muted }),
                    ))
                    .child(caption(format!("{unread_count}"))),
            )
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Total announcements")
                    .child(icon("layers", 12.5, rgb(p.muted)))
                    .child(caption(format!("{total_count}"))),
            );

        let header = if is_mobile {
            let bg_luma = (((p.background >> 16) & 0xff) as f32 * 0.299)
                + (((p.background >> 8) & 0xff) as f32 * 0.587)
                + ((p.background & 0xff) as f32 * 0.114);
            let is_light = bg_luma > 128.0;
            let glass_fill = if is_light {
                tint(p.panel, 0xCC)
            } else {
                tint(p.panel, 0xB8)
            };
            let glass_rim = if is_light {
                tint(0xffffff, 0x90)
            } else {
                tint(0xffffff, 0x24)
            };
            let glass_shadow = if is_light {
                tint(0x000000, 0x1A)
            } else {
                tint(0x000000, 0x3C)
            };

            let seg_pad = 3.5;
            let seg_h = 36.0;
            let seg_item_w = ((viewport_w
                - 28.0
                - if unread_count > 0 && viewport_w >= 280.0 {
                    48.0
                } else {
                    0.0
                }
                - seg_pad * 2.0)
                / 2.0)
                .clamp(1.0, 88.0);
            let seg_w = seg_item_w * 2.0 + seg_pad * 2.0;
            let seg_pill_h = seg_h - seg_pad * 2.0;
            let pill_x = seg_pad
                + if self.news_unread_only {
                    seg_item_w
                } else {
                    0.0
                };
            let unread_label = if unread_count > 0 {
                format!("Unread ({unread_count})")
            } else {
                "Unread".to_owned()
            };

            let segmented = el()
                .key("news/segmented-glass")
                .size(seg_w, seg_h)
                .radius(seg_h * 0.5)
                .continuous_corners()
                .fill(glass_fill)
                .border(1.0, glass_rim)
                .shadow(4.0, 14.0, glass_shadow)
                .clip_rounded(seg_h * 0.5)
                .child(
                    el().key("news/filter-pill")
                        .absolute(pill_x, seg_pad)
                        .size(seg_item_w, seg_pill_h)
                        .radius(seg_pill_h * 0.5)
                        .continuous_corners()
                        .fill(tint(p.accent, 0x24))
                        .border(1.0, tint(p.accent, 0x52))
                        .motion(rune::Spring::new(0.32, 0.16)),
                )
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .px(seg_pad)
                        .items_center()
                        .child(
                            el().key("news/filter-all")
                                .w(seg_item_w)
                                .h(seg_pill_h)
                                .center()
                                .radius(seg_pill_h * 0.5)
                                .continuous_corners()
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut RustZone| s.news_unread_only = false)
                                .child(
                                    text("All")
                                        .max_w((seg_item_w - 8.0).max(1.0))
                                        .truncate()
                                        .font(font_ui(
                                            12.0,
                                            if !self.news_unread_only { 600.0 } else { 500.0 },
                                        ))
                                        .color(if !self.news_unread_only {
                                            rgb(p.accent)
                                        } else {
                                            rgb(p.muted)
                                        }),
                                ),
                        )
                        .child(
                            el().key("news/filter-unread")
                                .w(seg_item_w)
                                .h(seg_pill_h)
                                .center()
                                .radius(seg_pill_h * 0.5)
                                .continuous_corners()
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut RustZone| s.news_unread_only = true)
                                .child(
                                    text(unread_label)
                                        .max_w((seg_item_w - 8.0).max(1.0))
                                        .truncate()
                                        .font(font_ui(
                                            12.0,
                                            if self.news_unread_only { 600.0 } else { 500.0 },
                                        ))
                                        .color(if self.news_unread_only {
                                            rgb(p.accent)
                                        } else {
                                            rgb(p.muted)
                                        }),
                                ),
                        ),
                );

            row()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(segmented)
                .child(if unread_count > 0 {
                    let ids = unread_ids.clone();
                    motion::interactive(
                        row()
                            .key("news/mark-all-read")
                            .label("Mark all as read")
                            .help("Mark all as read")
                            .h(36.0)
                            .px(12.0)
                            .items_center()
                            .gap(6.0)
                            .radius(18.0)
                            .continuous_corners()
                            .fill(glass_fill)
                            .border(1.0, glass_rim)
                            .shadow(4.0, 14.0, glass_shadow)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| {
                                for id in &ids {
                                    s.state.seen_announcements.insert(*id);
                                    s.new_announcements.remove(id);
                                }
                                s.state.save();
                                s.push_toast("Marked all announcements as read");
                            })
                            .child(icon("check", 12.5, rgb(p.foreground)))
                            .child(if viewport_w >= 420.0 {
                                text("Mark read")
                                    .font(font_ui(11.5, 600.0))
                                    .color(rgb(p.foreground))
                            } else {
                                el()
                            }),
                    )
                } else {
                    el()
                })
        } else {
            let unread_label = if unread_count > 0 {
                format!("Unread ({unread_count})")
            } else {
                "Unread".to_owned()
            };
            let filter_pill = |key: &str, label: String, active: bool, target: bool| {
                motion::interactive(
                    el().key(key)
                        .px(11.0)
                        .py(5.0)
                        .radius(r_pill())
                        .fill(if active {
                            tint(p.accent, 0x22)
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .hover_fill(if active {
                            tint(p.accent, 0x2c)
                        } else {
                            rgb(p.raised)
                        })
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| s.news_unread_only = target)
                        .child(
                            text(label)
                                .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                                .color(if active { rgb(p.accent) } else { rgb(p.muted) }),
                        ),
                )
            };

            let mut right_actions = row().items_center().gap(6.0).child(
                row()
                    .padding(3.0)
                    .gap(2.0)
                    .radius(r_pill())
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(filter_pill(
                        "news/filter-all",
                        "All".to_owned(),
                        !self.news_unread_only,
                        false,
                    ))
                    .child(filter_pill(
                        "news/filter-unread",
                        unread_label,
                        self.news_unread_only,
                        true,
                    )),
            );
            if unread_count > 0 {
                let ids = unread_ids.clone();
                right_actions = right_actions.child(
                    icon_button("news/mark-all-read", "check", "Mark all as read").on_press(
                        move |s: &mut RustZone| {
                            for id in &ids {
                                s.state.seen_announcements.insert(*id);
                                s.new_announcements.remove(id);
                            }
                            s.state.save();
                            s.push_toast("Marked all announcements as read");
                        },
                    ),
                );
            }

            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(col().child(page_title("News")).child(news_stats))
                .child(right_actions)
        };

        let mut list = col().w_full().gap(if is_mobile { 14.0 } else { 16.0 });
        if items.is_empty() {
            list = list.child(
                col()
                    .w_full()
                    .py(56.0)
                    .center()
                    .gap(8.0)
                    .child(icon("bell", 28.0, rgb(p.muted)))
                    .child(caption("No announcements yet.")),
            );
        } else {
            let mut month_groups: Vec<NewsMonthGroup> = Vec::new();
            for entry in items {
                let label = self.news_cache[&entry.0][entry.2]
                    .start_date
                    .as_deref()
                    .map(format_month_group_header)
                    .unwrap_or_else(|| "Recent".to_owned());
                if let Some(last) = month_groups.last_mut()
                    && last.0 == label
                {
                    last.1.push(entry);
                } else {
                    month_groups.push((label, vec![entry]));
                }
            }
            let build = move |s: &RustZone, group: usize, month: &str, entries: &[NewsRef]| {
                let rows = s.windowed_rows(
                    col().w_full().gap(4.0),
                    format!("news-group/{group}"),
                    entries.to_vec(),
                    if is_mobile { 88.0 } else { 76.0 },
                    |s, ix, (cid, _, pos)| {
                        s.news_cache
                            .get(cid)
                            .and_then(|v| v.get(*pos))
                            .map(|item| format!("news/{cid}/{}", item.id))
                            .unwrap_or_else(|| format!("missing/{ix}"))
                    },
                    move |s, ix, (cid, cname, pos)| {
                        s.news_cache
                            .get(cid)
                            .and_then(|v| v.get(*pos))
                            .map_or_else(el, |item| {
                                s.news_row(*cid, cname, item, is_mobile)
                                    .fill(super::course::file_stripe(ix))
                            })
                    },
                );
                let heading = super::courses::group_heading(month).px(8.0);
                section_card(heading, vec![rows])
            };
            list = self.windowed_groups(
                list,
                "news-groups".into(),
                month_groups,
                (68.0, if is_mobile { 92.0 } else { 80.0 }),
                build,
            );
        }

        self.attach_pull_to_refresh(
            col()
                .key("scroll/announcements")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(if is_mobile { 14.0 } else { 32.0 })
                        .pt(PAGE_TOP)
                        .pb(if is_mobile { 104.0 } else { 28.0 })
                        .gap(if is_mobile { 12.0 } else { 20.0 })
                        .child(header)
                        .child(list),
                ),
        )
    }

    pub fn all_grades_view(&self, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();
        let q = self.query().trim().to_lowercase();
        let index = self.feed_index();

        // Newest year first; anything without a year goes last.
        type Modules<'a> = Vec<(&'a crate::api::Course, Vec<usize>)>;
        let mut years: std::collections::BTreeMap<std::cmp::Reverse<Option<u32>>, Modules> =
            Default::default();
        for course in &self.courses {
            let Some(grades) = self.grades_cache.get(&course.id) else {
                continue;
            };
            let course_found = q.is_empty() || index.labels[&course.id].search.contains(&q);
            let shown: Vec<usize> = (0..grades.len())
                .filter(|pos| course_found || index.grades(course.id)[*pos].name.contains(&q))
                .collect();
            if !shown.is_empty() {
                years
                    .entry(std::cmp::Reverse(course.year()))
                    .or_default()
                    .push((course, shown));
            }
        }
        let loading = self.courses.iter().any(|c| {
            !self.grades_cache.contains_key(&c.id)
                && self
                    .fetches
                    .contains((c.id, crate::fetch::Resource::Grades))
        });

        let page_w = viewport_w - if is_mobile { 28.0 } else { 64.0 };

        let mut sections = col().w_full().gap(if is_mobile { 20.0 } else { 28.0 });
        if years.is_empty() {
            sections = sections.child(
                col()
                    .w_full()
                    .py(56.0)
                    .center()
                    .gap(8.0)
                    .child(icon("grade", 28.0, rgb(p.muted)))
                    .child(caption(if !q.is_empty() {
                        "No matching grades"
                    } else if loading {
                        "Loading grades…"
                    } else {
                        "No grades yet"
                    })),
            );
        }
        let any = !years.is_empty();
        for (n, (std::cmp::Reverse(year), modules)) in years.into_iter().enumerate() {
            let open = !q.is_empty() || self.grade_years_open.get(&year).copied().unwrap_or(n == 0);
            let results: Vec<Option<f64>> = modules
                .iter()
                .map(|(course, _)| self.course_result(course.id, &self.grades_cache[&course.id]))
                .collect();
            let marked = results.iter().flatten().count();
            let average =
                (marked > 0).then(|| results.iter().flatten().sum::<f64>() / marked as f64);
            let label = year.map_or_else(|| "Other".to_owned(), |y| y.to_string());
            let mut heading = row()
                .key(format!("grades/year-{label}"))
                .role("button")
                .focusable(true)
                .w_full()
                .px(8.0)
                .py(8.0)
                .items_center()
                .gap(10.0)
                .radius(r_sm())
                .continuous_corners()
                .hover_fill(tint(p.foreground, 0x0a))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut RustZone| {
                    s.grade_years_open.insert(year, !open);
                })
                .child(
                    icon("chevron", 14.0, tint(p.foreground, 0x90))
                        .icon_rotation(if open {
                            std::f32::consts::FRAC_PI_2
                        } else {
                            0.0
                        })
                        .motion(motion::snappy()),
                )
                .child(
                    text(label)
                        .font(font_ui(18.0, 700.0))
                        .color(rgb(p.foreground))
                        .grow(1.0),
                );
            if let Some(average) = average {
                heading = heading.child(
                    row()
                        .shrink_by(0.0)
                        .items_center()
                        .gap(8.0)
                        .child(
                            text("Average")
                                .font(font_ui(12.0, 400.0))
                                .color(tint(p.foreground, 0x88)),
                        )
                        .child(
                            text(format!("{average:.0}%"))
                                .font(font_ui(18.0, 700.0))
                                .color(rgb(p.foreground)),
                        ),
                );
            }
            let mut section = col().w_full().gap(10.0).child(motion::interactive(heading));
            if open {
                section = section.child(self.year_grades(modules, &results, &index, page_w));
            }
            sections = sections.child(section);
        }
        if any && loading {
            sections = sections.child(
                row()
                    .w_full()
                    .justify_center()
                    .child(caption("Loading more grades…")),
            );
        }

        let mut page = col()
            .w_full()
            .px(if is_mobile { 14.0 } else { 32.0 })
            .pt(PAGE_TOP)
            .pb(if is_mobile { 104.0 } else { 24.0 })
            .gap(16.0);
        if !is_mobile {
            page = page.child(page_title("Grades"));
        }
        self.attach_pull_to_refresh(
            col()
                .key("scroll/grades")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(page.child(sections)),
        )
    }

    /// A year's modules, one under the other, with their marks in shared columns.
    fn year_grades(
        &self,
        modules: Vec<(&crate::api::Course, Vec<usize>)>,
        results: &[Option<f64>],
        index: &Arc<FeedIndex>,
        width: f32,
    ) -> El {
        const RESULT_W: f32 = 84.0;
        const PAD: f32 = 10.0;
        let p = palette();
        let modules: Vec<_> = modules
            .into_iter()
            .map(|(course, mut shown)| {
                // The overall mark is the module's result, not another piece of work.
                let grades = &self.grades_cache[&course.id];
                shown.retain(|pos| !is_overall(&grades[*pos]));
                (course, shown)
            })
            .collect();
        let stacked = width < 760.0;
        let title_w = (width * 0.3).clamp(280.0, 500.0);
        let fit = ((width - title_w - RESULT_W - PAD * 2.0) / 170.0).max(1.0) as usize;
        let most = modules.iter().map(|(_, shown)| shown.len()).max();
        let columns = if stacked {
            1
        } else {
            most.unwrap_or(1).clamp(1, fit)
        };

        let mut table = col()
            .w_full()
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .clip_rounded(r_lg());
        for (n, ((course, shown), result_pct)) in modules.into_iter().zip(results).enumerate() {
            let cid = course.id;
            let open = course.clone();
            let title = motion::interactive(
                row()
                    .key(format!("grades-mod/{cid}"))
                    .role("button")
                    .focusable(true)
                    .px(12.0)
                    .py(8.0)
                    .min_h(54.0)
                    .items_center()
                    .gap(14.0)
                    .radius(r_sm())
                    .continuous_corners()
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .help(course.label().to_owned())
                    .on_secondary_press_local(crate::context_menu::course_handler(course.clone()))
                    .has_popup(rune::HasPopup::Menu)
                    .on_press(move |s: &mut RustZone| {
                        s.open_course_at(open.clone(), crate::CourseTab::Grades);
                    })
                    .child(if stacked {
                        self.course_thumb(cid, 52.0, 36.0)
                    } else {
                        self.course_thumb(cid, 68.0, 42.0)
                    })
                    .child(
                        text(course.title())
                            .font(font_ui(14.0, 600.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap()
                            .max_lines(2),
                    ),
            );
            let mut result = row()
                .key(format!("grades-result/{cid}"))
                .w(RESULT_W)
                .min_h(54.0)
                .shrink_by(0.0)
                .pr(12.0)
                .items_center()
                .justify_end();
            if let Some(percent) = *result_pct {
                result = result.help("Module result").child(
                    text(format!("{}%", (percent * 10.0).round() / 10.0))
                        .font(font_ui(17.0, 700.0))
                        .color(rgb(grade_color(percent / 100.0))),
                );
            }
            let lines: Vec<(usize, Vec<usize>)> = shown
                .chunks(columns)
                .enumerate()
                .map(|(line, cells)| (line * columns, cells.to_vec()))
                .collect();
            let index = index.clone();
            let marks = self.windowed_rows(
                col().gap(2.0),
                format!("grade-group/{cid}"),
                lines,
                if stacked { 40.0 } else { 54.0 },
                move |_, line, _| format!("grade-line/{cid}/{line}"),
                move |s, line, (first, cells)| {
                    let mut marks = row().w_full();
                    let mut details = None;
                    for column in 0..columns {
                        let mut cell = el().w(0.0).min_w(0.0).grow(1.0);
                        if let Some(&pos) = cells.get(column)
                            && let Some(g) = s.grades_cache.get(&cid).and_then(|v| v.get(pos))
                            && let Some(info) = index.grades(cid).get(pos)
                        {
                            let key = format!("grade/{cid}/{}", first + column);
                            cell = cell.child(info.pressable(
                                s,
                                cid,
                                g,
                                grade_cell(key, g, info.comment.clone(), stacked),
                            ));
                            if info.expanded(s, cid, g) {
                                details = Some(grade_details(cid, g));
                            }
                        }
                        marks = marks.child(cell);
                    }
                    let mut lines = col()
                        .key(format!("grade-line/{cid}/{line}"))
                        .w_full()
                        .gap(4.0)
                        .child(marks);
                    if let Some(details) = details {
                        lines = lines.child(details);
                    }
                    lines
                },
            );
            let mut module = if stacked {
                col()
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .child(title.grow(1.0).min_w(0.0))
                            .child(result),
                    )
                    .child(marks.w_full())
            } else {
                row()
                    .items_start()
                    .child(title.w(title_w).shrink_by(0.0))
                    .child(marks.grow(1.0).min_w(0.0))
                    .child(result)
            }
            .key(format!("grades-row/{cid}"))
            .w_full()
            .px(PAD)
            .py(8.0);
            // Plain rows stay unfilled: a solid fill would cover the card's outline.
            if crate::ui::striped(n) {
                module = module.fill(super::course::file_stripe(n));
            }
            if n > 0 {
                module = module.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
            }
            table = table.child(module);
        }
        table
    }
}

/// One piece of graded work: its name over its mark, or beside it when stacked.
fn grade_cell(
    key: String,
    grade: &crate::api::GradeValue,
    comment: Option<String>,
    stacked: bool,
) -> El {
    let p = palette();
    let mark = super::courses::grade_mark(&key, &earned_mark(grade), p.foreground);
    let mut marks = row().shrink_by(0.0).items_center().gap(8.0);
    let feedback = comment.map(|comment| {
        el().shrink_by(0.0)
            .help(comment)
            .label("Feedback")
            .child(icon("file_text", 13.0, tint(p.foreground, 0x80)))
    });
    let name = text(grade.grade_object_name.as_str())
        .font(font_ui(12.0, 450.0))
        .color(tint(p.foreground, 0xa0))
        .min_w(0.0);
    let cell = if stacked {
        if let Some(feedback) = feedback {
            marks = marks.child(feedback);
        }
        row()
            .min_h(40.0)
            .items_center()
            .gap(12.0)
            .child(name.grow(1.0).wrap_anywhere().max_lines(2))
            .child(marks.child(mark))
    } else {
        marks = marks.child(mark);
        if let Some(feedback) = feedback {
            marks = marks.child(feedback);
        }
        col()
            .min_h(54.0)
            .justify_center()
            .gap(3.0)
            .child(name.w_full().truncate())
            .child(marks)
    };
    cell.key(key)
        .w_full()
        .px(12.0)
        .py(6.0)
        .radius(r_sm())
        .continuous_corners()
        .hover_fill(rgb(p.raised))
}

fn grade_color(ratio: f64) -> u32 {
    let p = palette();
    match ratio {
        r if r >= 0.7 => p.green,
        r if r >= 0.6 => p.blue,
        r if r >= 0.5 => p.yellow,
        _ => p.red,
    }
}

/// LearningZone lists a module's overall mark among its work, under the name SAP.
fn is_overall(grade: &crate::api::GradeValue) -> bool {
    crate::grade_calc::is_overall_name(&grade.grade_object_name) && grade.ratio().is_some()
}

/// A module's overall mark as a percentage, or the mean of its marks without one.
pub(super) fn module_result(grades: &[crate::api::GradeValue]) -> Option<f64> {
    if let Some(overall) = grades.iter().find(|g| is_overall(g)) {
        return overall.ratio().map(|r| r * 100.0);
    }
    let work = grades.iter().filter(|g| !g.is_total());
    let marks: Vec<f64> = work.filter_map(|g| g.ratio()).collect();
    (!marks.is_empty()).then(|| marks.iter().sum::<f64>() / marks.len() as f64 * 100.0)
}

impl RustZone {
    /// A module's mark by its gradebook's weights, or from the marks alone without one.
    pub(super) fn course_result(
        &self,
        course: u64,
        grades: &[crate::api::GradeValue],
    ) -> Option<f64> {
        crate::grade_calc::course_mark(grades, self.grade_schemes.get(&course))
            .or_else(|| module_result(grades))
    }
}

/// The marks earned, such as 45/50, unless the grade is a word or a letter.
fn earned_mark(grade: &crate::api::GradeValue) -> String {
    let shown = grade.display_score();
    let numeric = shown.ends_with('%') || shown.contains('/');
    if numeric
        && let (Some(earned), Some(total)) = (grade.points_numerator, grade.points_denominator)
        && total > 0.0
    {
        let short = |n: f64| (n * 100.0).round() / 100.0;
        return format!("{}/{}", short(earned), short(total));
    }
    shown.replace(" %", "%")
}

#[cfg(test)]
mod grades_page_tests {
    use super::*;

    #[test]
    fn every_year_is_listed_and_older_years_unfold() {
        for width in [412.0, 1280.0, 1800.0] {
            let mut rt = crate::assignment_submission_tests::runtime();
            rt.set_viewport((width, 1400.0), 1.0);
            rt.update(|s, tx| {
                crate::demo_scene_grades(s);
                tx.instant();
            });
            rt.frame(0.1);
            // The dashboard shows 2026 only, which must not limit this page.
            assert!(rt.state.visible_courses_cache.iter().all(|c| c.id < 200));
            assert!(rt.find("grade/102/0").is_some(), "{width}");
            assert!(rt.find("grade/201/0").is_none(), "{width}");
            rt.click("grades/year-2025");
            rt.frame(1.0);
            assert!(rt.find("grade/201/0").is_some(), "{width}");
            // Every module spans the page, and their marks share columns.
            rt.click("grades/year-2024");
            rt.frame(1.5);
            let rect = |key: &str| rt.presented(key).unwrap().0;
            let year = rect("grades/year-2024");
            for id in 301..=306 {
                let module = rect(&format!("grades-row/{id}"));
                assert!((module[2] - year[2]).abs() < 3.0, "{width} {id}");
                assert!(
                    (rect(&format!("grade/{id}/0"))[0] - rect("grade/301/0")[0]).abs() < 0.5,
                    "{width} {id}"
                );
            }
            // The overall mark is the result, not a piece of work.
            assert!(rt.find("grade/301/1").is_some());
            assert!(rt.find("grade/301/2").is_none());
            rt.click("grades/year-2026");
            rt.frame(2.0);
            assert!(rt.find("grade/102/0").is_none(), "{width}");
            assert!(rt.find("grades/year-2024").is_some(), "{width}");
        }
    }

    #[test]
    fn an_overall_mark_is_the_result_and_is_not_averaged_in() {
        let grades = |json| serde_json::from_value::<Vec<crate::api::GradeValue>>(json).unwrap();
        let mark = |name: &str, earned: f64| serde_json::json!({"GradeObjectName": name, "PointsNumerator": earned, "PointsDenominator": 100.0});
        let with = grades(serde_json::json!([
            mark("SAP", 85.8),
            mark("Test", 78.0),
            mark("Exam", 90.0)
        ]));
        assert!((module_result(&with).unwrap() - 85.8).abs() < 1e-9);
        let without = grades(serde_json::json!([mark("Test", 78.0), mark("Exam", 90.0)]));
        assert!((module_result(&without).unwrap() - 84.0).abs() < 1e-9);
        assert_eq!(module_result(&[]), None);
    }

    #[test]
    fn marks_show_points_but_keep_words() {
        let mark = |json| earned_mark(&serde_json::from_value(json).unwrap());
        assert_eq!(
            mark(
                serde_json::json!({"DisplayedGrade": "46 %", "PointsNumerator": 11.5, "PointsDenominator": 25.0})
            ),
            "11.5/25"
        );
        assert_eq!(mark(serde_json::json!({"DisplayedGrade": "99 %"})), "99%");
        assert_eq!(
            mark(
                serde_json::json!({"DisplayedGrade": "Merit", "PointsNumerator": 6.0, "PointsDenominator": 10.0})
            ),
            "Merit"
        );
        assert_eq!(mark(serde_json::json!({})), "—");
    }
}

#[cfg(test)]
mod deadline_layout_tests {
    use super::*;

    fn view(state: &(RustZone, Deadline), _: &mut rune::Cx<(RustZone, Deadline)>) -> El {
        col().w_full().padding(24.0).child(state.0.deadline_row(
            "test",
            0,
            101,
            "Data Structures and Algorithms",
            &state.1,
            0,
            false,
            false,
        ))
    }

    #[test]
    fn score_badge_and_due_date_fit_without_overlapping() {
        for width in [640.0, 800.0, 1240.0] {
            for font_size in [14.0, 22.0] {
                for score in ["99 / 100", "1000 / 1000 (100%)"] {
                    let mut app = RustZone::from_state(
                        crate::cli::CliOptions {
                            cookie: "/tmp/rustzone-layout-test-no-cookie".into(),
                            initial_course: None,
                            initial_page: None,
                            benchmark: false,
                            scroll_check: false,
                            onboarding: false,
                        },
                        crate::cache::AppState {
                            onboarded: true,
                            ..Default::default()
                        },
                    );
                    crate::demo_scene_populate(&mut app);
                    let mut theme = (*palette()).clone();
                    theme.font_size = font_size;
                    crate::theme::apply(theme);
                    let deadline = Deadline {
                        id: 42,
                        course_id: 101,
                        kind: DeadlineKind::Assignment,
                        start_date: None,
                        end_date: None,
                        title: "The Back Button".into(),
                        due_date: Some("2026-12-15T23:59:00Z".into()),
                        url: String::new(),
                        submitted: Some(true),
                        score: Some(score.into()),
                    };
                    let mut rt = rune::Runtime::new(
                        (app, deadline),
                        view,
                        (width, 400.0),
                        rune::Env::new(true, 1.0),
                    );
                    rt.frame(0.0);
                    let bounds = |key: &str| {
                        rt.elements()
                            .iter()
                            .find(|e| e.key.as_deref() == Some(key))
                            .unwrap()
                            .rect
                    };
                    let row = bounds("deadline/test/101/0");
                    let due = bounds("deadline/test/101/0/due");
                    let badge = bounds("deadline/test/101/0/status");
                    let text = bounds("deadline/test/101/0/score");
                    assert!(
                        due[0] + due[2] + 11.9 <= badge[0],
                        "date overlaps badge: {due:?}, {badge:?}"
                    );
                    assert!(
                        text[0] >= badge[0] && text[0] + text[2] <= badge[0] + badge[2] + 0.1,
                        "score overflows badge: {text:?}, {badge:?}"
                    );
                    assert!(
                        badge[0] + badge[2] <= row[0] + row[2] - 7.9,
                        "badge overflows row: {badge:?}, {row:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn grade_and_assignment_titles_match_across_punctuation() {
        assert!(titles_match(
            "assessment 2 - guioo specification module selector",
            "assessment 2 - gui/oo specification, module selector"
        ));
        assert!(titles_match("portfolio", "assessment 1 - portfolio"));
        assert!(!titles_match("sap", "assessment 1 - portfolio"));
    }

    #[test]
    fn deadlines_view_separates_todo_overdue_and_done_and_merges_module_links() {
        let mut app = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: "/tmp/rustzone-deadlines-view-no-cookie".into(),
                initial_course: None,
                initial_page: None,
                benchmark: false,
                scroll_check: false,
                onboarding: false,
            },
            crate::cache::AppState {
                onboarded: true,
                ..Default::default()
            },
        );
        crate::demo_scene_populate(&mut app);
        app.deadlines_cache.clear();
        app.deadlines_cache.insert(
            101,
            vec![
                Deadline {
                    id: 601,
                    course_id: 101,
                    kind: DeadlineKind::Assignment,
                    title: "Submitted Future Work".into(),
                    start_date: None,
                    due_date: Some("2099-01-15T23:59:00Z".into()),
                    end_date: None,
                    url: String::new(),
                    submitted: Some(true),
                    score: Some("99 / 100".into()),
                },
                Deadline {
                    id: 602,
                    course_id: 101,
                    kind: DeadlineKind::Assignment,
                    title: "Past Work".into(),
                    start_date: None,
                    due_date: Some("2020-01-15T23:59:00Z".into()),
                    end_date: None,
                    url: String::new(),
                    submitted: Some(false),
                    score: None,
                },
                Deadline {
                    id: 603,
                    course_id: 101,
                    kind: DeadlineKind::Assignment,
                    title: "Undated Work".into(),
                    start_date: None,
                    due_date: None,
                    end_date: None,
                    url: String::new(),
                    submitted: None,
                    score: None,
                },
            ],
        );
        app.view = crate::View::Deadlines;
        app.show_other_deadlines = true;
        app.bump_data_rev();

        let mut rt =
            rune::Runtime::new(app, crate::view, (1240.0, 900.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);

        // Nothing is left to hand in: submitted work isn't listed, however far off it is due.
        assert!(rt.find("deadline/todo-0/101/0").is_none());
        // Undated standalone item + module-linked assignment from demo_scene (501).
        assert!(rt.find("deadline/undated/101/0").is_some());
        assert!(rt.find("deadline/undated/101/1").is_some());
        // Late work shows straight away; finished work is a press away.
        assert!(rt.find("deadline/overdue-0/101/0").is_some());
        assert!(rt.find("deadline/overdue-0/101/1").is_none());
        assert!(rt.find("deadline/done-0/101/0").is_none());
        rt.click("dl/toggle-done");
        rt.frame(1.0);
        assert!(rt.find("deadline/done-0/101/0").is_some());
        assert!(rt.find("deadline/done-0/101/1").is_none());
        // A picked day shows what was due on it.
        rt.update(|s, tx| {
            // The local date: late evening UTC is already the 16th further east.
            let local = format_iso_short("2020-01-15T23:59:00Z");
            s.deadline_day = Some((2020, 1, local[8..10].parse().unwrap()));
            tx.instant();
        });
        rt.frame(4.0);
        assert!(rt.find("deadline/found/101/0").is_some());
        assert!(rt.find("deadline/found/101/1").is_none());
    }

    #[test]
    fn late_work_unfolds_and_the_dashboard_opens_finished_work() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, _| {
            let work = |id: u64, submitted| {
                let mut d = s.deadlines_cache[&101][0].clone();
                d.id = id;
                d.kind = DeadlineKind::Assignment;
                d.title = format!("Work {id}");
                d.due_date = Some("2020-01-15T12:00:00Z".into());
                d.submitted = Some(submitted);
                d.score = None;
                d
            };
            let items = (1..=9).map(|id| work(id, id > 5)).collect();
            s.content_cache.clear();
            s.grades_cache.clear();
            s.deadlines_cache.clear();
            s.deadlines_cache.insert(101, items);
            s.assignment = None;
            s.view = crate::View::Deadlines;
            s.bump_data_rev();
        });
        rt.set_viewport((1240.0, 500.0), 1.0);
        rt.frame(0.5);
        assert!(rt.find("deadline/overdue-0/101/2").is_some());
        assert!(rt.find("deadline/overdue-0/101/3").is_none());
        rt.click("dl/overdue");
        rt.frame(0.5);
        assert!(rt.state.show_overdue_deadlines);
        rt.update(|s, _| s.set_view(crate::View::Courses));
        rt.frame(0.5);
        rt.update(|_, tx| tx.scroll_center("dash/cal-done"));
        for _ in 0..60 {
            rt.frame(0.05);
        }
        rt.click("dash/cal-done");
        for _ in 0..60 {
            rt.frame(0.05);
        }
        assert!(rt.state.show_done_deadlines);
        let done = rt.find("dl/toggle-done").expect("done section");
        assert!(done.1 > 60.0 && done.1 < 460.0, "{done:?}");
    }

    #[test]
    fn open_quizzes_are_listed_even_once_taken() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, _| {
            let quiz = |id, start: Option<&str>, end: Option<&str>, due: Option<&str>, taken| {
                let mut d = s.deadlines_cache[&101][0].clone();
                d.id = id;
                d.kind = DeadlineKind::Quiz;
                d.title = format!("Quiz {id}");
                d.start_date = start.map(str::to_owned);
                d.end_date = end.map(str::to_owned);
                d.due_date = due.map(str::to_owned);
                d.submitted = taken;
                d.score = None;
                d
            };
            let (past, future) = (Some("2020-01-15T12:00:00Z"), Some("2099-01-15T12:00:00Z"));
            let quizzes = vec![
                quiz(1, None, None, None, None),       // open
                quiz(2, past, None, None, Some(true)), // open, taken before
                quiz(3, past, future, past, None),     // late, but not closed yet
                quiz(4, past, past, None, Some(true)), // closed
                quiz(5, past, None, past, None),       // over
                quiz(6, future, None, None, None),     // not open yet
                quiz(7, past, None, future, None),     // due, so it's under a date
            ];
            s.content_cache.clear();
            s.grades_cache.clear();
            s.deadlines_cache.clear();
            s.deadlines_cache.insert(101, quizzes);
            s.assignment = None;
            s.view = crate::View::Deadlines;
            s.bump_data_rev();
        });
        rt.set_viewport((1240.0, 1400.0), 1.0);
        rt.frame(0.0);
        let count = |rt: &rune::Runtime<RustZone>, list: &str| {
            (0..9)
                .filter(|ix| rt.find(&format!("deadline/{list}/101/{ix}")).is_some())
                .count()
        };
        assert_eq!(count(&rt, "quizzes"), 3);
        assert_eq!(count(&rt, "undated"), 1);
        assert_eq!(count(&rt, "todo-0"), 1);
        // Without a due date, each is on the day it closes or opened.
        let june = Some("2020-06-10T12:00:00Z");
        let mut quiz = rt.state.deadlines_cache[&101][0].clone();
        assert_eq!(quiz.calendar_date(), None);
        quiz.start_date = june.map(str::to_owned);
        assert_eq!(quiz.calendar_date(), june);
        rt.update(|s, _| {
            s.deadlines_cache.insert(102, vec![quiz]);
            s.bump_data_rev();
            s.deadline_day = Some((2020, 6, 10));
        });
        rt.frame(0.5);
        assert!(rt.find("deadline/found/102/0").is_some());
        // The dashboard lists the open ones too, and opens them.
        rt.update(|s, _| s.set_view(crate::View::Courses));
        rt.frame(0.7);
        rt.frame(1.5);
        assert!(rt.find("dash/quiz/2").is_some() && rt.find("dash/quizzes-more").is_some());
        rt.click("dash/quiz/0");
        assert!(rt.state.quiz.is_some());
        rt.update(|s, _| {
            s.quiz = None;
            s.deadlines_cache.remove(&102);
            s.view = crate::View::Deadlines;
            s.bump_data_rev();
        });
        // One is due that day and another opens on it.
        rt.update(|s, _| s.deadline_day = Some((2099, 1, 15)));
        rt.frame(2.0);
        assert_eq!(count(&rt, "found"), 2);
    }

    #[test]
    fn effective_dates_fall_back_from_start_to_clamped_due_and_sibling_id() {
        let now = parse_iso_unix("2026-12-14T12:00:00Z").unwrap();
        let make = |id, title: &str, start: Option<&str>, due: Option<&str>| Deadline {
            id,
            course_id: 101,
            kind: DeadlineKind::Assignment,
            title: title.into(),
            start_date: start.map(str::to_owned),
            due_date: due.map(str::to_owned),
            end_date: None,
            url: String::new(),
            submitted: None,
            score: None,
        };
        let grades = vec![crate::api::GradeValue {
            last_modified: Some("2026-12-10T04:23:33Z".into()),
            released_date: None,
            grade_object_identifier: "1".into(),
            grade_object_name: "The Back Button".into(),
            displayed_grade: Some("99 %".into()),
            points_numerator: Some(99.0),
            points_denominator: Some(100.0),
            weighted_numerator: None,
            weighted_denominator: None,
            comments: None,
            grade_object_type: 0,
        }];
        let items = vec![
            make(10, "Early Undated", None, None),
            make(
                20,
                "Mock Test 1",
                Some("2026-12-05T17:00:00Z"),
                Some("2026-12-07T16:59:59Z"),
            ),
            make(30, "Group Project", None, Some("2026-12-11T16:59:59Z")),
            make(40, "The Emergency Room", None, Some("2026-12-15T16:59:59Z")),
            make(41, "The Back Button", None, Some("2026-12-15T16:59:59Z")),
            make(42, "Who Gets the Next Ride", None, None),
            make(50, "Future Ungraded", None, Some("2026-12-20T16:59:59Z")),
        ];
        let dates = compute_effective_dates(&items, &grades, now);
        assert_eq!(dates[0], None);
        assert_eq!(dates[1], parse_iso_unix("2026-12-05T17:00:00Z"));
        assert_eq!(dates[2], parse_iso_unix("2026-12-11T16:59:59Z"));
        // Batch shares The Back Button's Dec 10 grade timestamp rather than jumping to `now`.
        let dec10 = parse_iso_unix("2026-12-10T04:23:33Z");
        assert_eq!(dates[3], dec10);
        assert_eq!(dates[4], dec10);
        // Undated sibling inherits Dec 10 from its lower-ID sibling.
        assert_eq!(dates[5], dec10);
        // Ungraded future item lands in the recent week without jumping above today's uploads.
        assert_eq!(dates[6], Some(now - 86_400));
    }
}

#[test]
fn malformed_dates_keep_utf8_boundaries() {
    for value in [
        "2026-01-日",
        "2026-01-01T12:日",
        "2026-日-01",
        "2026-01-01T12:3日",
    ] {
        assert!(!format_compact_due(value).is_empty());
        let _ = format_day_group_header(value, (2026, 1, 1));
        let _ = format_month_group_header(value);
    }
}
