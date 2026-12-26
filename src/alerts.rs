//! System notifications for grades, feedback, announcements and deadlines.
//!
//! The open app, `rustzone --sync` and the Android job all come through here. They share one
//! ledger on disk, so whichever of them sees something first is the only one to announce it.
use crate::{
    api::{self, Course, Deadline, DeadlineKind, GradeValue, NewsItem},
    cache::{self, AppState},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

pub const DEFAULT_LEAD_HOURS: u32 = 48;
pub const LEAD_CHOICES: [(u32, &str); 6] = [
    (1, "1 hour"),
    (3, "3 hours"),
    (24, "1 day"),
    (48, "2 days"),
    (72, "3 days"),
    (168, "1 week"),
];
/// More than this at once becomes a single summary.
const MAX_SEPARATE: usize = 4;

pub struct CourseData<'a> {
    pub course: &'a Course,
    pub deadlines: Option<&'a [Deadline]>,
    pub news: Option<&'a [NewsItem]>,
    pub grades: Option<&'a [GradeValue]>,
    pub content: Option<&'a api::Toc>,
    /// In the course list. The university itself is not.
    pub enrolled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub body: String,
}

struct Candidate {
    key: String,
    /// Announced only once this list has been seen before, so a first sync stays quiet.
    scope: Option<String>,
    /// Already read in the notification panel.
    seen: bool,
    /// Longer reminders this one replaces.
    covers: Vec<String>,
    /// The key in `AppState::grade_updates`, for grades that carry no date of their own.
    undated_grade: Option<String>,
    alert: Alert,
}

/// Everything that could be announced now. Owned, so the ledger work can leave the UI thread.
#[derive(Default)]
pub struct Batch {
    candidates: Vec<Candidate>,
    scopes: Vec<String>,
    /// Every course that was checked, including those with nothing to announce.
    courses: HashSet<u64>,
    /// When the next deadline reminder becomes due.
    pub next: Option<i64>,
}

pub fn has_feedback(g: &GradeValue) -> bool {
    g.comments.as_ref().is_some_and(|c| {
        !c.text.trim().is_empty() || !api::strip_html_plain(&c.html).trim().is_empty()
    })
}

pub fn grade_time(state: &AppState, course: u64, g: &GradeValue) -> i64 {
    dated_grade(g)
        .or_else(|| {
            state
                .grade_updates
                .get(&format!("{course}/{}", g.grade_object_identifier))
                .copied()
        })
        .unwrap_or_default()
}

fn dated_grade(g: &GradeValue) -> Option<i64> {
    [g.last_modified.as_deref(), g.released_date.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(api::parse_iso_unix)
        .max()
}

fn digest(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let mut out = String::with_capacity(16);
    for b in &hasher.finalize()[..8] {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn time_left(seconds: i64) -> String {
    let (n, unit) = match seconds {
        s if s < 3600 => ((s / 60).max(1), "minute"),
        s if s < 48 * 3600 => (s / 3600, "hour"),
        s => (s / 86400, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

pub fn collect(now: i64, state: &AppState, courses: &[CourseData]) -> Batch {
    let mut batch = Batch::default();
    let since = state.notifications_seen;
    let mut leads: Vec<i64> = state
        .reminder_hours
        .iter()
        .map(|h| i64::from(*h) * 3600)
        .collect();
    leads.sort_unstable();
    leads.dedup();
    for data in courses {
        let cid = data.course.id;
        batch.courses.insert(cid);
        let course = data.course.title();
        if data.enrolled {
            batch.candidates.push(Candidate {
                key: format!("course/{cid}"),
                scope: Some("courses".into()),
                seen: false,
                covers: Vec::new(),
                undated_grade: None,
                alert: Alert {
                    title: course.to_owned(),
                    body: "This module is now open".into(),
                },
            });
            if !batch.scopes.iter().any(|s| s == "courses") {
                batch.scopes.push("courses".into());
            }
        }
        if let Some(content) = data.content {
            crate::notifications::visit_visible_topics(&content.modules, &mut |t| {
                if state.file_updated(t) {
                    batch.candidates.push(Candidate {
                        key: format!("file/{cid}/{}/{}", t.topic_id, cache::topic_revision(t)),
                        // Only files that were opened before get this far.
                        scope: None,
                        seen: false,
                        covers: Vec::new(),
                        undated_grade: None,
                        alert: Alert {
                            title: course.to_owned(),
                            body: format!("File updated: {}", t.title.trim()),
                        },
                    });
                }
                true
            });
        }
        if let Some(news) = data.news {
            let scope = format!("news/{cid}");
            for n in news.iter().filter(|n| !n.is_hidden) {
                let starts = n.start_date.as_deref().and_then(api::parse_iso_unix);
                if starts.is_some_and(|t| t > now) {
                    continue;
                }
                batch.candidates.push(Candidate {
                    key: format!("news/{cid}/{}", n.id),
                    scope: Some(scope.clone()),
                    seen: state.seen_announcements.contains(&n.id),
                    covers: Vec::new(),
                    undated_grade: None,
                    alert: Alert {
                        title: course.to_owned(),
                        body: format!("Announcement: {}", n.title.trim()),
                    },
                });
            }
            batch.scopes.push(scope);
        }
        if let Some(grades) = data.grades {
            let scope = format!("grades/{cid}");
            for g in grades {
                let score = g.display_score().replace(" %", "%");
                let scored = score != "—";
                let feedback = has_feedback(g);
                let id = &g.grade_object_identifier;
                if id.is_empty() || !(scored || feedback) {
                    continue;
                }
                let time = grade_time(state, cid, g);
                let (text, html) = g
                    .comments
                    .as_ref()
                    .map_or(("", ""), |c| (c.text.as_str(), c.html.as_str()));
                let name = g.grade_object_name.trim();
                batch.candidates.push(Candidate {
                    // The content, not the date: an untouched grade can be re-released.
                    key: format!("grade/{cid}/{id}/{}", digest(&[&score, text, html])),
                    scope: Some(scope.clone()),
                    seen: time > 0
                        && (time <= since
                            || state
                                .read_notifications
                                .contains(&format!("grade/{cid}/{id}/{time}"))),
                    covers: Vec::new(),
                    undated_grade: dated_grade(g).is_none().then(|| format!("{cid}/{id}")),
                    alert: Alert {
                        title: course.to_owned(),
                        body: match (scored, feedback) {
                            (true, true) => format!("Grade and feedback for {name}: {score}"),
                            (true, false) => format!("Grade for {name}: {score}"),
                            _ => format!("New feedback on {name}"),
                        },
                    },
                });
            }
            batch.scopes.push(scope);
        }
        for d in data.deadlines.into_iter().flatten() {
            if d.submitted == Some(true) {
                continue;
            }
            let Some(iso) = d.due_date.as_deref() else {
                continue;
            };
            let Some(due) = api::parse_iso_unix(iso).filter(|due| *due > now) else {
                continue;
            };
            let base = format!("deadline/{cid}/{}/{}/{due}", d.kind.label(), d.id);
            // `leads` is ascending, so the first one that has passed is the most urgent.
            let Some(ix) = leads.iter().position(|lead| due - lead <= now) else {
                if let Some(longest) = leads.last() {
                    batch.wake_at(due - longest);
                }
                continue;
            };
            if ix > 0 {
                batch.wake_at(due - leads[ix - 1]);
            }
            let verb = if d.kind == DeadlineKind::Event && !d.is_checklist() {
                "starts"
            } else {
                "is due"
            };
            batch.candidates.push(Candidate {
                key: format!("{base}/{}", leads[ix]),
                scope: None,
                // Reading the first reminder must not silence the later ones.
                seen: due - leads[ix] <= since
                    || (ix + 1 == leads.len() && state.read_notifications.contains(&base)),
                covers: leads[ix + 1..]
                    .iter()
                    .map(|lead| format!("{base}/{lead}"))
                    .collect(),
                undated_grade: None,
                alert: Alert {
                    title: course.to_owned(),
                    body: format!(
                        "{} {verb} in {} ({})",
                        d.title.trim(),
                        time_left(due - now),
                        crate::views::feeds::format_compact_due(iso)
                    ),
                },
            });
        }
    }
    batch
}

impl Batch {
    fn wake_at(&mut self, at: i64) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    user: Option<u64>,
    sent: HashSet<String>,
    primed: HashSet<String>,
    /// When a background sync noticed a grade that has no date. The app adopts these.
    pub grade_updates: HashMap<String, i64>,
    /// The session that could not be renewed, so an expired one is only tried once.
    pub failed_session: Option<String>,
}

impl Ledger {
    fn settle(
        &mut self,
        batch: Batch,
        user: Option<u64>,
        now: i64,
        enabled: bool,
        background: bool,
    ) -> Vec<Alert> {
        if let Some(user) = user {
            if self.user.is_some_and(|old| old != user) {
                *self = Self::default();
            }
            self.user = Some(user);
        }
        let mut alerts = Vec::new();
        for c in batch.candidates {
            let is_new = self.sent.insert(c.key);
            self.sent.extend(c.covers);
            if !is_new || c.scope.is_some_and(|s| !self.primed.contains(&s)) {
                continue;
            }
            if background && let Some(key) = c.undated_grade {
                self.grade_updates.insert(key, now);
            }
            if enabled && !c.seen {
                alerts.push(c.alert);
            }
        }
        self.primed.extend(batch.scopes);
        // Last year's courses are no longer checked. If one returns it counts as unseen, so
        // its first sync stays quiet.
        if !batch.courses.is_empty() {
            let current = |id: Option<&str>| {
                id.and_then(|id| id.parse().ok())
                    .is_none_or(|id| batch.courses.contains(&id))
            };
            self.primed.retain(|key| current(key.split('/').nth(1)));
            self.sent.retain(|key| current(key.split('/').nth(1)));
            self.grade_updates
                .retain(|key, _| current(key.split('/').next()));
        }
        // A deadline that has passed is never announced again.
        self.sent.retain(|key| {
            !key.starts_with("deadline/")
                || key
                    .rsplit('/')
                    .nth(1)
                    .and_then(|due| due.parse::<i64>().ok())
                    .is_some_and(|due| due > now)
        });
        alerts
    }
}

fn ledger_path() -> PathBuf {
    cache::state_dir().join("alerts.json")
}

static LEDGER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Changes the ledger under a lock shared with other RustZone processes. `None` means the
/// change was not saved, so nothing that depends on it may be announced.
pub fn with_ledger<T>(change: impl FnOnce(&mut Ledger) -> T) -> Option<T> {
    if cfg!(test) {
        return None;
    }
    with_ledger_at(&ledger_path(), change)
}

fn with_ledger_at<T>(path: &Path, change: impl FnOnce(&mut Ledger) -> T) -> Option<T> {
    let _thread = LEDGER.lock().unwrap_or_else(|e| e.into_inner());
    api::private_dir(path.parent()?).ok()?;
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .ok()?;
    // Some Android versions have no file locks; one process owns the files there anyway.
    let _ = lock.lock();
    let before: Ledger = cache::read_json(path).unwrap_or_default();
    let mut ledger = before.clone();
    let result = change(&mut ledger);
    if ledger != before
        && let Err(e) = cache::write_json_atomic(path, &ledger)
    {
        eprintln!("Could not save the notification history: {e}");
        return None;
    }
    Some(result)
}

/// Records everything in the batch and announces what is new. Returns the number announced,
/// and for the open app the times of undated grades that a background sync noticed.
pub fn announce(
    batch: Batch,
    user: Option<u64>,
    enabled: bool,
    background: bool,
) -> (usize, HashMap<String, i64>) {
    let now = api::now_unix_secs();
    let (alerts, found) = with_ledger(|ledger| {
        let alerts = ledger.settle(batch, user, now, enabled, background);
        let found = if background {
            HashMap::new()
        } else {
            std::mem::take(&mut ledger.grade_updates)
        };
        (alerts, found)
    })
    .unwrap_or_default();
    let count = alerts.len();
    for alert in summarize(alerts) {
        cache::send_desktop_notification(&alert.title, &alert.body);
    }
    (count, found)
}

fn summarize(alerts: Vec<Alert>) -> Vec<Alert> {
    if alerts.len() <= MAX_SEPARATE {
        return alerts;
    }
    let mut lines: Vec<_> = alerts
        .iter()
        .take(3)
        .map(|a| format!("{}: {}", a.title, a.body))
        .collect();
    lines.push(format!("and {} more", alerts.len() - 3));
    vec![Alert {
        title: format!("{} updates in RustZone", alerts.len()),
        body: lines.join("\n"),
    }]
}

/// Signing out must not leave another person's history or widget behind.
pub fn forget() {
    let _ = with_ledger(|ledger| *ledger = Ledger::default());
    crate::widget::publish(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn course() -> Course {
        serde_json::from_value(
            serde_json::json!({"Id": 7, "Name": "Databases - CTEC_2026", "Code": "", "ImageUrl": ""}),
        )
        .unwrap()
    }

    fn grade(id: &str, shown: Option<&str>, comment: &str) -> GradeValue {
        let mut g: GradeValue = serde_json::from_value(serde_json::json!({})).unwrap();
        g.grade_object_identifier = id.into();
        g.grade_object_name = format!("Item {id}");
        g.displayed_grade = shown.map(str::to_owned);
        g.comments = Some(api::RichTextField {
            text: comment.into(),
            html: String::new(),
        });
        g
    }

    fn deadline(id: u64, due: i64, submitted: Option<bool>) -> Deadline {
        Deadline {
            start_date: None,
            end_date: None,
            id,
            course_id: 7,
            kind: DeadlineKind::Assignment,
            title: format!("Essay {id}"),
            due_date: Some(api::utc_iso(due)),
            url: String::new(),
            submitted,
            score: None,
        }
    }

    fn grades_batch(state: &AppState, grades: &[GradeValue]) -> Batch {
        let course = course();
        collect(
            NOW,
            state,
            &[CourseData {
                course: &course,
                deadlines: None,
                news: None,
                grades: Some(grades),
                content: None,
                enrolled: false,
            }],
        )
    }

    fn deadline_batch(now: i64, state: &AppState, deadlines: &[Deadline]) -> Batch {
        let course = course();
        collect(
            now,
            state,
            &[CourseData {
                course: &course,
                deadlines: Some(deadlines),
                news: None,
                grades: None,
                content: None,
                enrolled: false,
            }],
        )
    }

    #[test]
    fn the_first_sync_is_quiet_and_each_change_is_announced_once() {
        let state = AppState::default();
        let mut ledger = Ledger::default();
        let mut run = |grades: &[GradeValue]| {
            ledger.settle(grades_batch(&state, grades), Some(1), NOW, true, true)
        };
        assert!(run(&[grade("1", Some("60 %"), "")]).is_empty());
        let next = [grade("1", Some("60 %"), ""), grade("2", Some("72 %"), "")];
        let alerts = run(&next);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].body, "Grade for Item 2: 72%");
        assert!(run(&next).is_empty());
        let alerts = run(&[grade("1", Some("60 %"), "Well argued")]);
        assert_eq!(alerts[0].body, "Grade and feedback for Item 1: 60%");
        assert_eq!(ledger.grade_updates.get("7/1"), Some(&NOW));
    }

    #[test]
    fn an_empty_list_counts_as_seen_but_a_failed_fetch_does_not() {
        let state = AppState::default();
        let mut ledger = Ledger::default();
        let one = [grade("1", Some("60 %"), "")];
        ledger.settle(deadline_batch(NOW, &state, &[]), Some(1), NOW, true, true);
        assert!(!ledger.primed.contains("grades/7"));
        ledger.settle(grades_batch(&state, &[]), Some(1), NOW, true, true);
        assert_eq!(
            ledger
                .settle(grades_batch(&state, &one), Some(1), NOW, true, true)
                .len(),
            1
        );
    }

    #[test]
    fn courses_that_are_no_longer_checked_leave_the_ledger() {
        let state = AppState::default();
        let mut ledger = Ledger::default();
        ledger.settle(grades_batch(&state, &[]), Some(1), NOW, true, true);
        let list = [grade("1", Some("60 %"), "")];
        ledger.settle(grades_batch(&state, &list), Some(1), NOW, true, true);
        ledger.primed.insert("grades/99".into());
        ledger.grade_updates.insert("99/1".into(), NOW);
        ledger.settle(grades_batch(&state, &list), Some(1), NOW, true, true);
        assert!(!ledger.primed.contains("grades/99"));
        assert!(!ledger.grade_updates.contains_key("99/1"));
        assert!(ledger.primed.contains("grades/7"));
        assert!(ledger.grade_updates.contains_key("7/1"));
    }

    #[test]
    fn read_or_muted_items_stay_silent_for_good() {
        let mut ledger = Ledger::default();
        let mut state = AppState::default();
        ledger.settle(grades_batch(&state, &[]), Some(1), NOW, true, false);
        let mut read = grade("1", Some("60 %"), "");
        read.last_modified = Some(api::utc_iso(NOW - 60));
        state
            .read_notifications
            .insert(format!("grade/7/1/{}", NOW - 60));
        let list = [read, grade("2", Some("70 %"), "")];
        assert_eq!(
            ledger.settle(grades_batch(&state, &list), Some(1), NOW, false, false),
            vec![]
        );
        assert_eq!(
            ledger.settle(grades_batch(&state, &list), Some(1), NOW, true, false),
            vec![]
        );
        let mut ledger = Ledger::default();
        ledger.settle(grades_batch(&state, &[]), Some(1), NOW, true, false);
        let alerts = ledger.settle(grades_batch(&state, &list), Some(1), NOW, true, false);
        assert_eq!(alerts.len(), 1);
        assert!(alerts[0].body.contains("Item 2"));
    }

    #[test]
    fn announcements_follow_the_same_read_markers() {
        let course = course();
        let mut state = AppState::default();
        state.seen_announcements.insert(1);
        let news: Vec<NewsItem> = serde_json::from_value(serde_json::json!([
            {"Id": 1, "Title": "Read"}, {"Id": 2, "Title": "Fresh"},
            {"Id": 3, "Title": "Hidden", "IsHidden": true},
            {"Id": 4, "Title": "Later", "StartDate": api::utc_iso(NOW + 60)}
        ]))
        .unwrap();
        let batch = |news| {
            collect(
                NOW,
                &state,
                &[CourseData {
                    course: &course,
                    deadlines: None,
                    news: Some(news),
                    grades: None,
                    content: None,
                    enrolled: false,
                }],
            )
        };
        let mut ledger = Ledger::default();
        ledger.settle(batch(&[]), None, NOW, true, false);
        let alerts = ledger.settle(batch(&news), None, NOW, true, false);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Databases");
        assert_eq!(alerts[0].body, "Announcement: Fresh");
    }

    #[test]
    fn reminders_fire_once_per_chosen_time() {
        let mut state = AppState {
            reminder_hours: vec![48, 1, 24],
            ..Default::default()
        };
        let due = NOW + 60 * 3600;
        let list = [deadline(1, due, None), deadline(2, due, Some(true))];
        let mut ledger = Ledger::default();
        let batch = deadline_batch(NOW, &state, &list);
        assert_eq!(batch.next, Some(due - 48 * 3600));
        assert!(ledger.settle(batch, None, NOW, true, false).is_empty());

        let mut at = |now: i64, state: &AppState| {
            let batch = deadline_batch(now, state, &list);
            let next = batch.next;
            (ledger.settle(batch, None, now, true, false), next)
        };
        let (alerts, next) = at(due - 47 * 3600, &state);
        assert_eq!(alerts.len(), 1, "the submitted one stays quiet");
        assert!(alerts[0].body.starts_with("Essay 1 is due in 47 hours"));
        assert_eq!(next, Some(due - 24 * 3600));
        assert!(at(due - 46 * 3600, &state).0.is_empty());
        // Reading the two-day reminder leaves the one-day reminder alone.
        state
            .read_notifications
            .insert(format!("deadline/7/Assignment/1/{due}"));
        assert_eq!(at(due - 23 * 3600, &state).0.len(), 1);
        // Marking everything read afterwards does not bring it back.
        state.notifications_seen = due - 22 * 3600;
        assert!(at(due - 22 * 3600, &state).0.is_empty());
        let (alerts, next) = at(due - 1800, &state);
        assert!(alerts[0].body.contains("in 30 minutes"));
        assert_eq!(next, None);
        assert!(at(due + 1, &state).0.is_empty());
        assert!(ledger.sent.is_empty());
    }

    #[test]
    fn a_late_start_sends_only_the_most_urgent_reminder() {
        let state = AppState {
            reminder_hours: vec![1, 24, 48],
            ..Default::default()
        };
        let list = [deadline(1, NOW + 1800, Some(false))];
        let mut ledger = Ledger::default();
        for expected in [1, 0] {
            let batch = deadline_batch(NOW, &state, &list);
            assert_eq!(ledger.settle(batch, None, NOW, true, false).len(), expected);
        }
        let none = AppState {
            reminder_hours: vec![],
            ..Default::default()
        };
        assert!(deadline_batch(NOW, &none, &list).candidates.is_empty());
    }

    #[test]
    fn another_account_starts_over_quietly() {
        let state = AppState::default();
        let mut ledger = Ledger::default();
        ledger.settle(grades_batch(&state, &[]), Some(1), NOW, true, false);
        let list = [grade("1", Some("60 %"), "")];
        assert!(
            ledger
                .settle(grades_batch(&state, &list), Some(2), NOW, true, false)
                .is_empty()
        );
    }

    #[test]
    fn many_updates_become_one_summary() {
        let alerts = |n| {
            (0..n)
                .map(|i| Alert {
                    title: "Databases".into(),
                    body: format!("Update {i}"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(summarize(alerts(4)).len(), 4);
        let summary = summarize(alerts(9));
        assert_eq!(summary.len(), 1);
        assert_eq!(summary[0].title, "9 updates in RustZone");
        assert!(summary[0].body.ends_with("and 6 more"));
    }

    #[test]
    fn the_ledger_survives_on_disk() {
        let dir = std::env::temp_dir().join(format!("rustzone-ledger-{}", std::process::id()));
        let path = dir.join("alerts.json");
        with_ledger_at(&path, |l| l.failed_session = Some("abc".into())).unwrap();
        let read = with_ledger_at(&path, |l| l.failed_session.clone()).unwrap();
        assert_eq!(read.as_deref(), Some("abc"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_module_that_opens_is_announced_once_but_not_the_first_list() {
        let state = AppState::default();
        let mut ledger = Ledger::default();
        let other: Course = serde_json::from_value(
            serde_json::json!({"Id": 8, "Name": "Team Project - CTEC_2026", "Code": "", "ImageUrl": ""}),
        )
        .unwrap();
        let first = course();
        let mut run = |courses: &[&Course]| {
            let data: Vec<_> = courses
                .iter()
                .map(|course| CourseData {
                    course,
                    deadlines: None,
                    news: None,
                    grades: None,
                    content: None,
                    enrolled: true,
                })
                .collect();
            ledger.settle(collect(NOW, &state, &data), Some(1), NOW, true, true)
        };
        assert!(run(&[&first]).is_empty());
        let alerts = run(&[&first, &other]);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Team Project");
        assert!(run(&[&first, &other]).is_empty());
    }

    #[test]
    fn a_replaced_file_is_announced_once_and_only_if_it_was_opened() {
        let toc = |date: &str| -> api::Toc {
            let topic = |id: u64| {
                serde_json::json!({"TopicId": id, "Title": format!("Slides {id}"), "TypeIdentifier": "File",
                    "Url": "/content/a.pdf", "LastModifiedDate": date})
            };
            serde_json::from_value(serde_json::json!({"Modules": [
                {"ModuleId": 1, "Title": "Week 1", "Topics": [topic(1), topic(2)], "Modules": []}
            ]}))
            .unwrap()
        };
        let (old, new) = (toc("2026-10-01T09:00:00Z"), toc("2026-10-08T09:00:00Z"));
        let mut state = AppState::default();
        assert!(state.record_opened(&old.modules[0].topics[0]));
        let mut ledger = Ledger::default();
        let course = course();
        let mut run = |state: &AppState, toc: &api::Toc| {
            let data = CourseData {
                course: &course,
                deadlines: None,
                news: None,
                grades: None,
                content: Some(toc),
                enrolled: false,
            };
            ledger.settle(collect(NOW, state, &[data]), Some(1), NOW, true, true)
        };
        assert!(run(&state, &old).is_empty());
        let alerts = run(&state, &new);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].body, "File updated: Slides 1");
        assert!(run(&state, &new).is_empty());
        // Opening the new version settles it.
        assert!(state.file_updated(&new.modules[0].topics[0]));
        state.record_opened(&new.modules[0].topics[0]);
        assert!(!state.file_updated(&new.modules[0].topics[0]));
    }
}
