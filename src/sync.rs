//! Background checks: a timer while the app is open, `rustzone --sync` from a systemd timer,
//! and Android's job scheduler.
use crate::{
    AppMsg, RustZone, account,
    alerts::{self, CourseData},
    api::{self, CalendarBatch, Client, Course, Deadline, GradeValue, NewsItem},
    auth, cache, widget,
};
use anyhow::{Context, Result};
use rune::Tx;
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How often the open app checks for updates.
const INTERVAL: i64 = 30 * 60;
/// Wake at least this often, so a reminder is not hours late after the computer slept.
const MAX_WAKE: i64 = 5 * 60;
const WORKERS: usize = 4;
const STOPPED: &str = "The check was stopped.";

pub enum SessionError {
    /// Nobody has signed in on this device, or they signed out.
    NeverSignedIn,
    /// The session expired and could not be renewed without the user.
    Expired,
    Unreachable(String),
}

/// Opens the saved session, renewing an expired one without showing a window. A failed
/// renewal is not repeated until the session changes, so a rejected password or an MFA prompt
/// cannot come back every half hour.
/// `previous` is used again if it belongs to the same session.
pub fn open_session(
    cookie: &Path,
    previous: Option<Client>,
    notify: bool,
    cancel: &Arc<AtomicBool>,
) -> Result<(Client, Vec<Course>), SessionError> {
    let connect = |previous| {
        let client = Client::connect_reusing(cookie, previous)?;
        let courses = client.courses()?;
        anyhow::Ok((client, courses))
    };
    let saved = match std::fs::read(cookie) {
        Ok(saved) => saved,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(SessionError::NeverSignedIn);
        }
        Err(e) => return Err(SessionError::Unreachable(e.to_string())),
    };
    let error = match connect(previous) {
        Ok(session) => {
            alerts::with_ledger(|l| l.failed_session = None);
            return Ok(session);
        }
        Err(e) => format!("{e:#}"),
    };
    if !crate::looks_like_auth_error(&error) {
        return Err(SessionError::Unreachable(error));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(SessionError::Unreachable(STOPPED.into()));
    }
    let fingerprint = fingerprint(&saved);
    // Claim the attempt before making it. If that cannot be saved, do not try at all.
    let first_try =
        alerts::with_ledger(|l| l.failed_session.replace(fingerprint.clone()) != Some(fingerprint))
            .unwrap_or(false);
    if !first_try {
        return Err(SessionError::Expired);
    }
    let outcome = (auth::has_saved_profile() || auth::has_saved_credentials())
        .then(|| {
            let options = auth::LoginOptions {
                cancel: Some(cancel.clone()),
                ..auth::LoginOptions::silent()
            };
            auth::browser_login_with_options(cookie, options).ok()
        })
        .flatten()
        .map(|report| report.outcome);
    if outcome == Some(auth::LoginOutcome::Offline) {
        // Nothing was tried, so the next sync may try again.
        alerts::with_ledger(|l| l.failed_session = None);
        return Err(SessionError::Unreachable(
            "Could not reach the sign-in page.".into(),
        ));
    }
    if outcome == Some(auth::LoginOutcome::Cancelled) {
        // Stopped part way, which says nothing about the saved login.
        alerts::with_ledger(|l| l.failed_session = None);
        return Err(SessionError::Unreachable(STOPPED.into()));
    }
    if outcome == Some(auth::LoginOutcome::SignedIn)
        && let Ok(session) = connect(None)
    {
        alerts::with_ledger(|l| l.failed_session = None);
        return Ok(session);
    }
    if notify {
        cache::send_desktop_notification(
            "Sign in to RustZone",
            "Your LearningZone session expired. Open RustZone to keep getting updates.",
        );
    }
    Err(SessionError::Expired)
}

fn fingerprint(cookie: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(cookie)
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Fetched {
    course: Course,
    deadlines: Option<Vec<Deadline>>,
    news: Option<Vec<NewsItem>>,
    grades: Option<Vec<GradeValue>>,
    content: Option<api::Toc>,
}

/// `None` if the check was stopped. A request that has started is allowed to finish.
fn fetch(
    client: &Client,
    state: &cache::AppState,
    courses: Vec<Course>,
    cancel: &AtomicBool,
) -> Option<Vec<Fetched>> {
    let stopped = || cancel.load(Ordering::Relaxed);
    let batch = CalendarBatch::new(courses.iter().map(|c| c.id).collect());
    let queue = Mutex::new(courses.into_iter());
    let done = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                while !stopped() {
                    let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                    let Some(course) = next else { break };
                    let id = course.id;
                    let known = cache::load_deadlines(id).unwrap_or_default();
                    // Work that was handed in stays so, and needs no lookup of its own.
                    let confirmed = api::confirmed_submissions(&known);
                    let update = client.progressive_deadlines(id, Some(&batch), &confirmed, |_| {});
                    let complete = update.complete();
                    let deadlines = update.merge(&known);
                    if complete {
                        cache::save_deadlines(id, &deadlines);
                    }
                    if stopped() {
                        break;
                    }
                    let news = client.news(id).ok();
                    if stopped() {
                        break;
                    }
                    let fetched = Fetched {
                        deadlines: Some(deadlines),
                        news,
                        grades: client.grades(id).ok(),
                        // Only a file that was opened can be reported as updated.
                        content: cache::load_toc(id)
                            .filter(|toc| state.has_opened_files(toc))
                            .and_then(|_| client.toc(id).ok()),
                        course,
                    };
                    done.lock().unwrap_or_else(|e| e.into_inner()).push(fetched);
                }
            });
        }
    });
    (!stopped()).then(|| done.into_inner().unwrap_or_else(|e| e.into_inner()))
}

/// This year's courses, as on the dashboard.
fn current(courses: &[Course]) -> impl Iterator<Item = &Course> {
    let year = courses.iter().filter_map(Course::year).max();
    courses.iter().filter(move |c| c.year() == year)
}

/// One complete check without a window. Returns a line describing what happened. Setting
/// `cancel` ends it early without announcing anything: some courses would be missing, and the
/// next check would then treat them as new.
pub fn run(cookie: &Path, cancel: &Arc<AtomicBool>) -> Result<String> {
    let dir = cache::state_dir();
    api::private_dir(&dir)?;
    let state: cache::AppState = cache::read_json(&dir.join("state.json")).unwrap_or_default();
    if !state.background_checks {
        return Ok("Background checks are turned off in Settings.".into());
    }
    let open = |name: &str| {
        std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(name))
            .with_context(|| format!("Cannot open {name}"))
    };
    let busy =
        |file: &std::fs::File| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock));
    let sync_lock = open("sync.lock")?;
    if busy(&sync_lock) {
        return Ok("Another check is already running.".into());
    }
    if !cfg!(target_os = "android") {
        // The open app makes its own checks. This lock is released again straight away.
        let gui_lock = open("gui.lock")?;
        if busy(&gui_lock) {
            return Ok("RustZone is open and checks for updates itself.".into());
        }
    }

    let session = open_session(cookie, None, state.notifications_enabled, cancel);
    if cancel.load(Ordering::Relaxed) {
        cache::flush_writes();
        return Ok(STOPPED.into());
    }
    let mut user = state.read_user;
    let mut organization = None;
    let (fetched, problem) = match session {
        Ok((client, courses)) => {
            user = client.whoami_user_id().or(user);
            cache::save_courses(&courses);
            let ours = current(&courses).cloned().collect();
            let (fetched, university) = std::thread::scope(|scope| {
                let university = scope.spawn(|| {
                    let organization = client.organization().ok()?;
                    let news = client.news(organization.id).ok();
                    Some((organization, news))
                });
                let fetched = fetch(&client, &state, ours, cancel);
                (fetched, university.join().ok().flatten())
            });
            let Some(fetched) = fetched else {
                cache::flush_writes();
                return Ok(STOPPED.into());
            };
            organization = university;
            (fetched, None)
        }
        Err(SessionError::NeverSignedIn) => {
            return Ok("Sign in to RustZone before checking for updates.".into());
        }
        Err(error) => {
            // Reminders for deadlines already on this device need no connection.
            let cached = current(&cache::load_courses().unwrap_or_default())
                .cloned()
                .map(|course| Fetched {
                    deadlines: cache::load_deadlines(course.id),
                    news: None,
                    grades: None,
                    content: None,
                    course,
                })
                .collect();
            (cached, Some(error))
        }
    };
    let now = api::now_unix_secs();
    let data: Vec<_> = fetched
        .iter()
        .map(|f| CourseData {
            course: &f.course,
            deadlines: f.deadlines.as_deref(),
            news: f.news.as_deref(),
            grades: f.grades.as_deref(),
            content: f.content.as_ref(),
            enrolled: true,
        })
        .chain(
            organization
                .as_ref()
                .map(|(o, news)| account::organization_alerts(o, news.as_deref())),
        )
        .collect();
    let (count, _) = alerts::announce(
        alerts::collect(now, &state, &data),
        user,
        state.notifications_enabled,
        true,
    );
    let calendars = if cfg!(target_os = "android") {
        crate::calendars::stored(problem.is_none(), cancel)
    } else {
        Vec::new()
    };
    widget::publish(Some(&widget::payload(
        data.iter()
            .map(|d| (d.course, d.deadlines.unwrap_or_default())),
        &calendars,
        now,
        !matches!(problem, Some(SessionError::Expired)),
        problem.is_none(),
    )));
    cache::flush_writes();
    if count > 0 || matches!(problem, Some(SessionError::Expired)) {
        crate::platform::flush_desktop_notifications();
    }
    let updates = format!("{count} new update{}", if count == 1 { "" } else { "s" });
    match problem {
        None => Ok(format!("Checked {} courses, {updates}.", fetched.len())),
        Some(SessionError::Unreachable(e)) => {
            anyhow::bail!("LearningZone could not be reached ({e}). Saved deadlines: {updates}.")
        }
        Some(_) => anyhow::bail!(
            "Your session expired. Open RustZone to sign in. Saved deadlines: {updates}."
        ),
    }
}

/// The open app's schedule, in Unix time so that it keeps up with a computer that slept.
#[derive(Default)]
pub struct Schedule {
    check_at: i64,
    remind_at: Option<i64>,
    checking: bool,
}

impl RustZone {
    fn background_allowed(&self) -> bool {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            return false;
        }
        !cfg!(test) && self.started_data_load && !self.is_demo_scene && self.benchmark.is_none()
    }

    pub(crate) fn poll_background(&mut self, tx: &mut Tx) {
        if !self.background_allowed() {
            return;
        }
        let now = api::now_unix_secs();
        if self.schedule.check_at == 0 {
            self.schedule.check_at = now + INTERVAL;
        }
        if self.schedule.remind_at.is_some_and(|at| at <= now) {
            self.check_alerts();
        }
        self.refresh_calendars(false);
        if self.schedule.check_at <= now {
            self.schedule.check_at = now + INTERVAL;
            self.start_background_check();
        }
        let next = self
            .schedule
            .remind_at
            .map_or(self.schedule.check_at, |at| at.min(self.schedule.check_at));
        tx.wake_after(Duration::from_secs(
            (next - now).clamp(1, MAX_WAKE).unsigned_abs(),
        ));
    }

    /// The courses to watch, whatever the dashboard is filtered to.
    pub(crate) fn current_course_ids(&self) -> Vec<u64> {
        current(&self.courses).map(|c| c.id).collect()
    }

    fn start_background_check(&mut self) {
        // A quiz attempt gets the connection to itself.
        if !self.state.background_checks
            || self.schedule.checking
            || self.session_pending()
            || self.fetches.refreshing
            || self.onboarding_open
            || self.quiz.is_some()
        {
            return;
        }
        self.schedule.checking = true;
        let cookie = self.cookie_file.clone();
        let notify = self.state.notifications_enabled;
        let previous = self.client.clone();
        self.spawn_dedicated(move |tx, waker| {
            let before = std::fs::read(&cookie).ok();
            let result = open_session(&cookie, previous, notify, &Default::default()).map(
                |(client, courses)| {
                    let user = client.whoami_user_id();
                    (client, courses, user)
                },
            );
            let renewed = std::fs::read(&cookie).ok() != before;
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                s.schedule.checking = false;
                // The user refreshed or signed in meanwhile, and that result counts.
                if s.session_pending() || s.fetches.refreshing {
                    return;
                }
                match result {
                    Ok((client, courses, user)) if renewed || s.offline => {
                        client.save_hint(user);
                        cache::save_courses(&courses);
                        let _ = s
                            .tx_msg
                            .try_send(AppMsg::CoursesLoaded(client, courses, user));
                    }
                    Ok(_) => s.refresh_updates(),
                    Err(SessionError::Expired) => {
                        s.offline = true;
                        s.error = Some("Your session expired. Sign in to continue.".into());
                    }
                    Err(_) => {}
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Call when a round of requests has finished, not after each one: an assignment's
    /// submission status can arrive after its due date.
    pub(crate) fn check_alerts(&mut self) {
        if !self.background_allowed() {
            return;
        }
        let now = api::now_unix_secs();
        let data: Vec<_> = current(&self.courses)
            .map(|course| CourseData {
                course,
                deadlines: self.deadlines_cache.get(&course.id).map(Vec::as_slice),
                news: self.news_cache.get(&course.id).map(Vec::as_slice),
                grades: self.grades_cache.get(&course.id).map(Vec::as_slice),
                content: self.content_cache.get(&course.id).map(|toc| &**toc),
                enrolled: true,
            })
            .chain(self.account.organization.as_ref().map(|o| {
                account::organization_alerts(o, self.news_cache.get(&o.id).map(Vec::as_slice))
            }))
            .collect();
        let batch = alerts::collect(now, &self.state, &data);
        drop(data);
        let payload = self.widget_payload(!self.offline);
        self.schedule.remind_at = batch.next;
        let user = self.state.read_user;
        let enabled = self.state.notifications_enabled;
        self.spawn_bulk(move |tx, waker| {
            let (_, found) = alerts::announce(batch, user, enabled, false);
            if payload.is_some() {
                widget::publish(payload.as_deref());
            }
            if !found.is_empty() {
                let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| s.adopt_grade_times(found))));
                if let Some(w) = waker {
                    w();
                }
            }
        });
    }

    /// None until both deadlines and calendars are in, so that the widgets keep what they have.
    fn widget_payload(&self, fresh: bool) -> Option<String> {
        if !cfg!(target_os = "android") || !self.background_allowed() {
            return None;
        }
        let calendars = self.loaded_calendars()?;
        let courses = || {
            current(&self.courses)
                .chain(&self.account.organization)
                .filter_map(|c| Some((c, self.deadlines_cache.get(&c.id)?.as_slice())))
        };
        courses().next()?;
        let now = api::now_unix_secs();
        Some(widget::payload(courses(), calendars, now, true, fresh))
    }

    /// Redraws the home screen widgets after a calendar changed.
    pub(crate) fn publish_widget(&self) {
        if let Some(payload) = self.widget_payload(false) {
            self.spawn_bulk(move |_, _| widget::publish(Some(&payload)));
        }
    }

    /// Grades without dates that a background sync noticed while the app was closed.
    fn adopt_grade_times(&mut self, found: std::collections::HashMap<String, i64>) {
        for (key, at) in found {
            if self.state.grade_updates.get(&key).is_none_or(|t| *t < at) {
                self.state.grade_updates.insert(key, at);
            }
        }
        self.state.save();
        self.bump_data_rev();
    }

    pub(crate) fn toggle_reminder(&mut self, hours: u32) {
        let chosen = &mut self.state.reminder_hours;
        if let Some(ix) = chosen.iter().position(|h| *h == hours) {
            chosen.remove(ix);
        } else {
            chosen.push(hours);
            chosen.sort_unstable();
        }
        self.state.save();
        self.bump_data_rev();
        self.check_alerts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_year_is_checked() {
        let course = |id: u64, name: &str| -> Course {
            serde_json::from_value(
                serde_json::json!({"Id": id, "Name": name, "Code": "", "ImageUrl": ""}),
            )
            .unwrap()
        };
        let ids = |list: Vec<Course>| current(&list).map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(
            ids(vec![
                course(1, "A - CTEC_2026"),
                course(2, "B - CTEC_2025"),
                course(3, "C - CTEC_2026"),
            ]),
            [1, 3]
        );
        // Institutions without a year in the name keep every course.
        assert_eq!(ids(vec![course(1, "A"), course(2, "B")]), [1, 2]);
    }

    #[test]
    fn a_stopped_check_reports_no_courses() {
        let client = Client::test_with_teaching_courses(&[]);
        let course: Course = serde_json::from_value(
            serde_json::json!({"Id": 1, "Name": "A - CTEC_2026", "Code": "", "ImageUrl": ""}),
        )
        .unwrap();
        let state = cache::AppState::default();
        assert!(fetch(&client, &state, vec![course], &AtomicBool::new(true)).is_none());
        assert!(fetch(&client, &state, vec![], &AtomicBool::new(false)).is_some());
    }

    #[test]
    fn a_missing_session_is_not_an_expired_one() {
        assert!(matches!(
            open_session(
                Path::new("/nonexistent/rustzone-cookie"),
                None,
                true,
                &Default::default()
            ),
            Err(SessionError::NeverSignedIn)
        ));
    }

    #[test]
    fn reminder_times_can_all_be_turned_off() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, _| {
            assert_eq!(s.state.reminder_hours, [48]);
            s.toggle_reminder(1);
            assert_eq!(s.state.reminder_hours, [1, 48]);
            assert_eq!(s.state.reminder_window(), 48 * 3600);
            s.toggle_reminder(48);
            assert_eq!(s.state.reminder_window(), 3600);
            s.toggle_reminder(1);
            assert!(s.state.reminder_hours.is_empty());
            // The panel still lists what is coming up.
            assert_eq!(s.state.reminder_window(), 48 * 3600);
        });
    }
}
