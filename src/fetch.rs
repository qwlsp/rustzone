use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resource {
    Activity,
    Image,
    News,
    Deadlines,
    Grades,
    Content,
}

use self::Resource::{Activity, Content, Deadlines, Grades, Image, News};

pub(super) fn resources_for_tab(tab: CourseTab) -> &'static [Resource] {
    match tab {
        CourseTab::Activity => &[Activity, News, Deadlines],
        CourseTab::Grades => &[Grades, Deadlines],
        CourseTab::Files => &[Content, Deadlines],
        CourseTab::Content | CourseTab::Teaching(_) => &[Content],
        CourseTab::Quizzes | CourseTab::Tools => &[],
    }
}

const WORKERS: usize = if cfg!(target_os = "android") { 6 } else { 10 };
const BACKGROUND_WORKERS: usize = if cfg!(target_os = "android") { 4 } else { 8 };
const DEADLINE_WORKERS: usize = if cfg!(target_os = "android") { 2 } else { 4 };

type Job = (u64, Resource);

/// Why a load failed.
#[derive(Debug, Clone)]
pub struct LoadError {
    pub why: String,
    /// The connection failed, so the same request can work a moment later.
    pub lost: bool,
}

/// How long to wait before a load that lost its connection is tried again.
fn lost_load_delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 3,
        2 => 10,
        3 => 30,
        _ => 60,
    })
}

// Atomic replacement makes the file modification time the last successful fetch.
// Only grant freshness to entries which also deserialized successfully.
impl CachedCourseHydration {
    pub(super) fn collect_fresh(&mut self) {
        let dir = cache::cache_dir().join("meta");
        for (&id, path) in &self.images {
            if api::cache_fresh(path, 86400) {
                self.fresh.insert((id, Image));
            }
        }
        let mut mark = |id, kind, name: &str, seconds| {
            if api::cache_fresh(&dir.join(format!("{name}-{id}.json")), seconds) {
                self.fresh.insert((id, kind));
            }
        };
        for &id in self.activity.keys() {
            mark(id, Activity, "activity", 600);
        }
        for &id in self.news.keys() {
            mark(id, News, "news", 600);
        }
        for &id in self.deadlines.keys() {
            // Only complete results reach the disk, so an unknown status is a final one.
            mark(id, Deadlines, "deadlines", 600);
        }
        for &id in self.grades.keys() {
            mark(id, Grades, "grades", 1800);
        }
        for &id in self.content.keys() {
            mark(id, Content, "toc", 3600);
        }
    }
}

type Task = Box<dyn FnOnce() + Send>;

struct PoolState {
    queue: VecDeque<Task>,
    workers: usize,
    idle: usize,
}

pub(super) struct Pool {
    state: Arc<(Mutex<PoolState>, std::sync::Condvar)>,
    max_workers: usize,
    stack_size: Option<usize>,
}

impl Pool {
    pub(super) fn new(size: usize) -> Self {
        Self::with_stack(size, None)
    }

    pub(super) fn io(size: usize) -> Self {
        Self::with_stack(size, Some(512 * 1024))
    }

    fn with_stack(size: usize, stack_size: Option<usize>) -> Self {
        Self {
            state: Arc::new((
                Mutex::new(PoolState {
                    queue: VecDeque::new(),
                    workers: 0,
                    idle: 0,
                }),
                std::sync::Condvar::new(),
            )),
            max_workers: size.max(1),
            stack_size,
        }
    }

    pub(super) fn submit(&self, task: impl FnOnce() + Send + 'static) {
        let mut g = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        g.queue.push_back(Box::new(task));
        if g.idle > 0 {
            self.state.1.notify_one();
        } else if g.workers < self.max_workers {
            g.workers += 1;
            let state = self.state.clone();
            let stack_size = self.stack_size;
            drop(g);
            let mut builder = std::thread::Builder::new().name("rz-worker".into());
            if let Some(sz) = stack_size {
                builder = builder.stack_size(sz);
            }
            if builder
                .spawn(move || {
                    const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
                    loop {
                        let task = {
                            let mut g = state.0.lock().unwrap_or_else(|e| e.into_inner());
                            loop {
                                if let Some(task) = g.queue.pop_front() {
                                    break Some(task);
                                }
                                g.idle += 1;
                                let (guard, timeout) = state
                                    .1
                                    .wait_timeout(g, IDLE_TIMEOUT)
                                    .unwrap_or_else(|e| e.into_inner());
                                g = guard;
                                g.idle = g.idle.saturating_sub(1);
                                if let Some(task) = g.queue.pop_front() {
                                    break Some(task);
                                }
                                if timeout.timed_out() {
                                    g.workers = g.workers.saturating_sub(1);
                                    break None;
                                }
                            }
                        };
                        let Some(task) = task else {
                            return;
                        };
                        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)).is_err() {
                            eprintln!("Background task panicked");
                        }
                    }
                })
                .is_err()
            {
                let mut g = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
                g.workers = g.workers.saturating_sub(1);
            }
        }
    }
}

impl Resource {
    fn name(self) -> &'static str {
        match self {
            Activity => "activity",
            Image => "course image",
            News => "announcements",
            Deadlines => "deadlines",
            Grades => "grades",
            Content => "content",
        }
    }

    fn fetch(
        self,
        client: &Client,
        course: &Course,
        batch: Option<&api::CalendarBatch>,
        confirmed: &HashSet<u64>,
        mut early: impl FnMut(AppMsg),
    ) -> anyhow::Result<AppMsg> {
        let _span = crate::prof_span!("fetch::resource");
        let id = course.id;
        Ok(match self {
            Activity => {
                let posts = client.activity_feed(id, |posts| {
                    // Never replace known names and photos with placeholders.
                    if cache::load_activity_feed(id).is_none() {
                        early(AppMsg::ActivityLoaded(id, posts));
                    }
                })?;
                cache::save_activity_feed(id, &posts);
                AppMsg::ActivityLoaded(id, posts)
            }
            Image => AppMsg::CourseImage(id, client.image(course)?),
            News => {
                let news = client.news(id)?;
                AppMsg::NewsLoaded(id, news)
            }
            Deadlines => {
                let update = client.progressive_deadlines(id, batch, confirmed, |update| {
                    early(AppMsg::DeadlinesLoaded(id, update))
                });
                AppMsg::DeadlinesLoaded(id, update)
            }
            Grades => {
                let grades = client.grades(id)?;
                early(AppMsg::GradesLoaded(id, grades.clone()));
                // Not every university shows learners the gradebook. The marks still count.
                let scheme = client.grade_scheme(id, &grades).ok().flatten();
                AppMsg::Ui(Box::new(move |s| {
                    if let Some(scheme) = scheme {
                        s.grade_schemes.insert(id, scheme);
                        s.bump_course_rev(Grades, id);
                    }
                }))
            }
            Content => {
                let toc = client.toc(id)?;
                AppMsg::ContentLoaded(id, Arc::new(toc))
            }
        })
    }
}

#[derive(Default)]
pub(super) struct Queue {
    pub listing: bool,
    pub startup: bool,
    pub awaiting_cache: bool,
    pub(super) startup_client: Option<Client>,
    calendar: Option<Arc<api::CalendarBatch>>,
    pub fresh: HashSet<Job>,
    pub refreshing: bool,
    pending: VecDeque<Job>,
    selected: Option<Job>,
    hover: Option<(u64, Instant, bool)>,
    active: Vec<Job>,
    recent: HashMap<Job, Instant>,
    /// Why the latest attempt at a job failed, until one succeeds.
    pub failed: HashMap<Job, String>,
    /// Jobs that lost their connection: how often in a row, and when to try again.
    lost: HashMap<Job, (u32, Instant)>,
    done: usize,
}

impl Queue {
    pub fn contains(&self, job: Job) -> bool {
        self.active.contains(&job) || self.pending.contains(&job)
    }

    fn enqueue(&mut self, job: Job, foreground: bool) {
        if self.active.contains(&job) {
            return;
        }
        if foreground {
            if self
                .recent
                .get(&job)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
            {
                return;
            }
            self.pending.retain(|j| *j != job);
            self.pending.push_front(job);
        } else if !self.pending.contains(&job) {
            self.pending.push_back(job);
        }
    }

    pub fn is_idle(&self) -> bool {
        self.active.is_empty() && self.pending.is_empty() && !self.listing
    }

    pub(crate) fn forget_recent(&mut self) {
        self.recent.clear();
    }

    pub(crate) fn clear_pending(&mut self) {
        self.pending.clear();
        self.selected = None;
    }

    pub(crate) fn select(&mut self, id: u64, kinds: &[Resource]) {
        for &kind in kinds.iter().rev() {
            self.enqueue((id, kind), true);
        }
        self.selected = kinds
            .iter()
            .map(|&kind| (id, kind))
            .find(|job| !matches!(job.1, Activity | Deadlines) && self.pending.contains(job));
    }

    pub fn prioritize(&mut self, visible: &[Course]) {
        let ids: HashSet<_> = visible.iter().map(|c| c.id).collect();
        self.pending
            .make_contiguous()
            .sort_by_key(|(id, kind)| (*kind != Activity, !ids.contains(id)));
    }

    fn start(&mut self) -> Option<Job> {
        // Keep one worker available for Activity. The selected tab can borrow
        // the other feed worker when all three background workers are busy.
        let deadlines = self.active.iter().filter(|j| j.1 == Deadlines).count();
        let regular = self.active.len() - deadlines;
        let feeds = self.active.iter().filter(|j| j.1 == Activity).count();
        let index = self.pending.iter().position(|&(id, kind)| {
            // Deadline jobs fan out to several endpoints. Bound them separately
            // so a slow calendar cannot occupy the workers for tab navigation.
            if kind == Deadlines {
                return deadlines < DEADLINE_WORKERS;
            }
            if regular >= WORKERS {
                return false;
            }
            if kind == Activity {
                feeds < 2
            } else {
                regular - feeds < BACKGROUND_WORKERS
                    || (self.selected == Some((id, kind)) && regular < WORKERS - 1)
            }
        })?;
        let job = self.pending.remove(index)?;
        if self.selected == Some(job) {
            self.selected = None;
        }
        self.active.push(job);
        Some(job)
    }

    pub fn note_result(&mut self, job: Job, error: Option<LoadError>) {
        let Some(LoadError { why, lost }) = error else {
            self.failed.remove(&job);
            self.lost.remove(&job);
            return;
        };
        self.failed.insert(job, why);
        if lost {
            let failures = self.lost.get(&job).map_or(0, |l| l.0) + 1;
            self.lost
                .insert(job, (failures, Instant::now() + lost_load_delay(failures)));
        } else {
            self.lost.remove(&job);
        }
    }

    /// Makes a lost job due now, with every worker busy so that no request is really sent.
    #[cfg(test)]
    pub(crate) fn lost_job_due_for_test(&mut self, job: Job) {
        self.active = (0..WORKERS as u64).map(|n| (n, Image)).collect();
        self.lost.get_mut(&job).unwrap().1 = Instant::now();
    }

    #[cfg(test)]
    pub(crate) fn fail_for_test(&mut self, job: Job, why: &str) {
        self.pending.retain(|j| *j != job);
        self.finish(job, false);
        self.failed.insert(job, why.into());
    }

    pub fn finish(&mut self, job: Job, success: bool) {
        self.active.retain(|j| *j != job);
        if success {
            self.recent.insert(job, Instant::now());
        } else {
            self.recent.remove(&job);
        }
        self.done = if self.active.is_empty() && self.pending.is_empty() {
            self.refreshing = false;
            0
        } else {
            self.done + 1
        };
    }
}

impl RustZone {
    /// Loads the open tab again by itself after its connection was lost.
    pub(super) fn poll_lost_loads(&mut self, tx: &mut Tx) {
        if self.view != View::Course || self.offline || self.client.is_none() {
            return;
        }
        let Some(id) = self.course.as_ref().map(|c| c.id) else {
            return;
        };
        let now = Instant::now();
        let mut due = Vec::new();
        for &kind in resources_for_tab(self.course_tab) {
            let job = (id, kind);
            let Some(&(_, at)) = self.fetches.lost.get(&job) else {
                continue;
            };
            if self.fetches.contains(job) {
                continue;
            }
            if at <= now {
                due.push(kind);
            } else {
                tx.wake_after(at - now);
            }
        }
        if !due.is_empty() {
            self.request_resources(id, &due);
        }
    }

    /// Whether the open tab is being loaded again after its connection was lost.
    pub(crate) fn reconnecting(&self) -> bool {
        self.course.as_ref().is_some_and(|c| {
            resources_for_tab(self.course_tab).iter().any(|&kind| {
                let job = (c.id, kind);
                self.fetches.lost.contains_key(&job) && self.fetches.contains(job)
            })
        })
    }

    /// What could not be loaded for the open course tab, and why. A lost connection stays
    /// listed while it is tried again, so the message does not blink.
    pub(crate) fn fetch_failure(&self) -> Option<(&'static str, &str)> {
        let id = self.course.as_ref()?.id;
        resources_for_tab(self.course_tab)
            .iter()
            .filter(|&&kind| {
                let job = (id, kind);
                !self.fetches.contains(job) || self.fetches.lost.contains_key(&job)
            })
            .find_map(|&kind| Some((kind.name(), self.fetches.failed.get(&(id, kind))?.as_str())))
    }

    pub(crate) fn retry_failed(&mut self) {
        if let Some(id) = self.course.as_ref().map(|c| c.id) {
            self.request_resources(id, resources_for_tab(self.course_tab));
        }
    }

    pub(crate) fn course_interest(&mut self, id: u64, inside: bool, tx: &mut Tx) {
        if !inside {
            if self.fetches.hover.is_some_and(|(h, _, _)| h == id) {
                self.fetches.hover = None;
            }
            return;
        }
        if self.client.is_none()
            || self.offline
            || self.is_demo_scene
            || self.fetches.hover.is_some_and(|(h, _, _)| h == id)
        {
            return;
        }
        self.fetches.hover = Some((id, Instant::now(), false));
        tx.wake_after(Duration::from_millis(220));
    }

    pub(super) fn poll_hover_interest(&mut self, tx: &mut Tx) {
        let Some((id, at, fired)) = self.fetches.hover else {
            return;
        };
        if fired {
            return;
        }
        if self.view != View::Courses || self.offline || self.client.is_none() {
            self.fetches.hover = None;
            return;
        }
        let delay = Duration::from_millis(220);
        let elapsed = at.elapsed();
        if elapsed >= delay {
            self.fetches.hover = Some((id, at, true));
            self.request_resources(id, &[Content, Activity]);
        } else {
            tx.wake_after(delay - elapsed);
        }
    }

    pub(super) fn start_cached_fetches(&mut self) {
        if self.fetches.awaiting_cache {
            return;
        }
        let Some(client) = self.fetches.startup_client.clone() else {
            return;
        };
        // If the user already navigated into a course during startup, fetch its active tab first.
        if self.view == View::Course
            && let Some(cid) = self.course.as_ref().map(|c| c.id)
        {
            self.fetches.select(cid, resources_for_tab(self.course_tab));
        }
        // Saturate warmed connections immediately while `courses()` is in flight.
        let mut available = BACKGROUND_WORKERS;
        'resources: for kind in [News, Content, Grades] {
            for c in &self.visible_courses_cache {
                if !self.fetches.fresh.contains(&(c.id, kind))
                    && (kind != Grades || c.year().is_some())
                {
                    self.fetches.enqueue((c.id, kind), false);
                    available -= 1;
                    if available == 0 {
                        break 'resources;
                    }
                }
            }
        }
        self.run_with_client(client);
    }

    pub(super) fn queue_refresh(&mut self) {
        let startup = std::mem::take(&mut self.fetches.startup);
        // Populate visible cards across courses before fetching deeper content.
        for kind in [Image, News, Deadlines, Grades, Content] {
            for c in &self.visible_courses_cache {
                if startup
                    && (self.fetches.fresh.contains(&(c.id, kind))
                        || self.fetches.recent.contains_key(&(c.id, kind)))
                {
                    continue;
                }
                match kind {
                    Image if c.image_url.is_empty() => continue,
                    Grades if c.year().is_none() => continue,
                    _ => self.fetches.enqueue((c.id, kind), false),
                }
            }
        }
        if self.view == View::Grades {
            for c in self.courses.iter().filter(|c| c.year().is_some()) {
                self.fetches.enqueue((c.id, Grades), false);
            }
        }
        self.fetches.prioritize(&self.visible_courses_cache);
        if self.view == View::Course
            && let Some(c) = &self.course
        {
            let requested = resources_for_tab(self.course_tab);
            for &kind in requested {
                if !startup
                    || !(self.fetches.fresh.contains(&(c.id, kind))
                        || self.fetches.recent.contains_key(&(c.id, kind)))
                {
                    self.fetches.enqueue((c.id, kind), false);
                }
            }
            self.fetches.pending.make_contiguous().sort_by_key(|j| {
                (
                    j.0 != c.id,
                    requested
                        .iter()
                        .position(|k| *k == j.1)
                        .unwrap_or(usize::MAX),
                )
            });
        }
        for job in self.fetches.fresh.drain() {
            self.fetches.recent.entry(job).or_insert_with(Instant::now);
        }
        let ids = self
            .fetches
            .pending
            .iter()
            .filter(|job| job.1 == Deadlines)
            .map(|job| job.0)
            .collect();
        let batch = Arc::new(api::CalendarBatch::new(ids));
        if let Some(client) = &self.client
            && !batch.ids.is_empty()
        {
            client.remember_calendar(batch.clone());
        }
        self.fetches.calendar = Some(batch);
        self.fetches.refreshing =
            !self.fetches.pending.is_empty() || !self.fetches.active.is_empty();
        self.run_fetches();
    }

    /// The quiet half of a refresh: only what can lead to a notification.
    pub(crate) fn refresh_updates(&mut self) {
        let Some(client) = &self.client else {
            return;
        };
        let ids = self.current_course_ids();
        let batch = Arc::new(api::CalendarBatch::new(ids.clone()));
        client.remember_calendar(batch.clone());
        self.fetches.calendar = Some(batch);
        for kind in [News, Grades, Deadlines, Content] {
            for &id in &ids {
                // Content is only read here to notice changes to files that were opened.
                let toc = self.content_cache.get(&id);
                if kind != Content || toc.is_some_and(|toc| self.state.has_opened_files(toc)) {
                    self.fetches.enqueue((id, kind), false);
                }
            }
        }
        self.fetch_account();
        self.run_fetches();
    }

    pub(super) fn request_resources(&mut self, id: u64, kinds: &[Resource]) {
        if self.offline {
            return;
        }
        self.fetches.select(id, kinds);
        if self.client.is_some() {
            self.run_fetches();
        } else if let Some(client) = self.fetches.startup_client.clone() {
            // Start fetching the opened course immediately while `courses()` is still in flight.
            self.run_with_client(client);
        }
    }

    pub(crate) fn open_notifications(&mut self) {
        self.notification_limit = 30;
        self.notification_grades = false;
        self.notification_done = false;
        if self.client.is_some() && !self.offline {
            for c in &self.visible_courses_cache {
                self.fetches.enqueue((c.id, Activity), true);
                self.fetches.enqueue((c.id, Grades), true);
                self.fetches.enqueue((c.id, Content), true);
            }
            if let Some(active) = &self.course {
                self.fetches.enqueue((active.id, Activity), true);
                self.fetches.enqueue((active.id, Grades), true);
                self.fetches.enqueue((active.id, Content), true);
            }
            self.run_fetches();
        }
    }

    /// The picture beside a graded course; the dashboard only loads its own year's.
    pub(super) fn load_grade_picture(&mut self, id: u64) {
        if self.view != View::Grades || self.grades_cache.get(&id).is_none_or(Vec::is_empty) {
            return;
        }
        let path = self.images.get(&id).cloned().or_else(|| {
            (!self.is_demo_scene)
                .then(|| cache::cached_course_image(id))
                .flatten()
        });
        if let Some(path) = path {
            self.images.insert(id, path.clone());
            self.ensure_course_image_loaded(path);
        } else if self
            .courses
            .iter()
            .any(|c| c.id == id && !c.image_url.is_empty())
        {
            self.fetches.enqueue((id, Image), false);
        }
    }

    /// Every year's grades, not only the year the dashboard is showing.
    pub fn fetch_all_grades(&mut self) {
        if !self.is_demo_scene {
            for c in self.courses.iter().filter(|c| c.year().is_some()) {
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    self.grades_cache.entry(c.id)
                    && let Some(grades) = cache::load_grades(c.id)
                {
                    entry.insert(grades);
                    if let Some(scheme) = crate::account::load_grade_scheme(c.id) {
                        self.grade_schemes.entry(c.id).or_insert(scheme);
                    }
                }
            }
            self.bump_resource_rev(Some(Grades));
            let ids: Vec<u64> = self.courses.iter().map(|c| c.id).collect();
            for id in ids {
                self.load_grade_picture(id);
            }
        }
        if self.client.is_none() || self.offline {
            return;
        }
        // Each goes to the front of the queue, so the newest year goes last.
        for c in self.courses.iter().rev().filter(|c| c.year().is_some()) {
            self.fetches.enqueue((c.id, Grades), true);
        }
        self.fetches.prioritize(&self.visible_courses_cache);
        self.run_fetches();
    }

    pub(super) fn run_fetches(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.run_with_client(client);
    }
    fn run_with_client(&mut self, client: Client) {
        while let Some(job @ (id, kind)) = self.fetches.start() {
            let Some(course) = self.courses.iter().find(|c| c.id == id).cloned() else {
                self.fetches.finish(job, false);
                continue;
            };
            let client = client.clone();
            let tx = self.tx_msg.clone();
            let waker = self.waker.clone();
            let batch = if kind == Deadlines {
                self.fetches.calendar.clone()
            } else {
                None
            };
            let confirmed = self
                .deadlines_cache
                .get(&id)
                .filter(|_| kind == Deadlines)
                .map(|known| api::confirmed_submissions(known))
                .unwrap_or_default();
            if !self.fetches.pending.iter().any(|job| job.1 == Deadlines) {
                self.fetches.calendar = None;
            }
            static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
            POOL.get_or_init(|| Pool::new(WORKERS + DEADLINE_WORKERS)).submit(move || {
                if tx.is_closed() {
                    return;
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    kind.fetch(
                        &client,
                        &course,
                        batch.as_deref(),
                        &confirmed,
                        |msg| {
                            let _ = tx.try_send(msg);
                            if let Some(w) = &waker {
                                w();
                            }
                        },
                    )
                }))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Something went wrong inside RustZone.")));
                let error = match result {
                    Ok(msg) => {
                        let partial = matches!(&msg, AppMsg::DeadlinesLoaded(_, update) if !update.complete());
                        let _ = tx.send_blocking(msg);
                        partial.then(|| LoadError {
                            why: "LearningZone did not return everything.".into(),
                            lost: false,
                        })
                    }
                    Err(e) => Some(match e.downcast_ref::<api::network::Unreachable>() {
                        Some(api::network::Unreachable(cause)) => LoadError {
                            why: format!(
                                "LearningZone could not be reached ({cause}). \
                                 RustZone will keep trying."
                            ),
                            lost: true,
                        },
                        None => LoadError {
                            why: e.to_string(),
                            lost: false,
                        },
                    }),
                };
                let _ = tx.send_blocking(AppMsg::FetchFinished(id, kind, error));
                if let Some(w) = waker {
                    w();
                }
            });
        }
    }

    pub(super) fn visible_fetch(&self) -> Option<LoadProgress> {
        let q = &self.fetches;
        if q.listing {
            return Some(LoadProgress {
                label: "Loading courses…".into(),
                detail: None,
                fraction: None,
            });
        }
        let current = self
            .course
            .as_ref()
            .filter(|_| self.view == View::Course)
            .map(|c| c.id);
        let &(id, kind) = q
            .active
            .iter()
            .min_by_key(|&&(id, kind)| (Some(id) != current, kind != Activity))?;
        let total = q.done + q.active.len() + q.pending.len();
        Some(LoadProgress {
            label: format!("Loading {}…", kind.name()),
            detail: self
                .courses
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.title().to_owned()),
            fraction: (total > 1).then_some(q.done as f32 / total as f32),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_only_request_resources_used_by_the_tab() {
        let mut queue = Queue::default();
        queue.select(1, resources_for_tab(CourseTab::Files));
        assert_eq!(queue.start(), Some((1, Content)));
        assert_eq!(queue.start(), Some((1, Deadlines)));
        assert!(queue.pending.is_empty());
        queue.finish((1, Content), true);
        queue.select(1, resources_for_tab(CourseTab::Content));
        assert!(queue.pending.is_empty());
        queue.select(1, resources_for_tab(CourseTab::Grades));
        assert_eq!(queue.start(), Some((1, Grades)));
        assert!(queue.pending.is_empty());
    }

    #[test]
    fn courses_can_fetch_while_the_shared_calendar_is_pending() {
        let mut queue = Queue {
            calendar: Some(Arc::new(api::CalendarBatch::new(vec![1, 2]))),
            ..Default::default()
        };
        for id in [1, 2] {
            queue.enqueue((id, Deadlines), false);
        }
        assert_eq!(queue.start(), Some((1, Deadlines)));
        assert_eq!(queue.start(), Some((2, Deadlines)));
    }

    #[test]
    fn slow_deadlines_do_not_consume_navigation_workers() {
        let mut queue = Queue::default();
        for id in 1..=(DEADLINE_WORKERS as u64 + 1) {
            queue.enqueue((id, Deadlines), false);
        }
        for id in 1..=(DEADLINE_WORKERS as u64) {
            assert_eq!(queue.start(), Some((id, Deadlines)));
        }
        assert_eq!(queue.start(), None);
        for id in 1..=(BACKGROUND_WORKERS as u64) {
            queue.enqueue((id, News), false);
            assert_eq!(queue.start(), Some((id, News)));
        }
        let next_id = BACKGROUND_WORKERS as u64 + 1;
        queue.select(next_id, resources_for_tab(CourseTab::Grades));
        assert_eq!(queue.start(), Some((next_id, Grades)));
        queue.finish((1, Deadlines), false);
        assert_eq!(queue.start(), Some((next_id, Deadlines)));
    }

    #[test]
    fn direct_navigation_can_use_idle_worker_during_refresh() {
        let mut queue = Queue::default();
        for id in 1..=(BACKGROUND_WORKERS as u64 + 1) {
            queue.enqueue((id, News), false);
        }
        for _ in 0..BACKGROUND_WORKERS {
            queue.start().unwrap();
        }
        assert_eq!(queue.start(), None);
        let sel = BACKGROUND_WORKERS as u64 + 1;
        queue.select(sel, resources_for_tab(CourseTab::Files));
        assert_eq!(queue.start(), Some((sel, Content)));
        assert_eq!(queue.start(), Some((sel, Deadlines)));
        queue.enqueue((sel, Activity), true);
        assert_eq!(queue.start(), Some((sel, Activity)));
        queue.enqueue((sel - 1, Activity), true);
        assert_eq!(queue.start(), None);
        assert_eq!(queue.active.len(), WORKERS + 1); // Deadlines use a separate worker.
    }

    #[test]
    fn busy_refresh_reserves_capacity_for_activity() {
        let mut queue = Queue::default();
        for id in 1..=(BACKGROUND_WORKERS as u64 + 1) {
            queue.enqueue((id, News), false);
        }
        for id in 1..=(BACKGROUND_WORKERS as u64) {
            assert_eq!(queue.start(), Some((id, News)));
        }
        assert_eq!(queue.start(), None);
        queue.enqueue((4, Activity), true);
        assert_eq!(queue.start(), Some((4, Activity)));
        queue.enqueue((3, Activity), true);
        assert_eq!(queue.start(), Some((3, Activity)));
        queue.enqueue((2, Activity), true);
        assert_eq!(queue.start(), None);
        queue.finish((2, News), false);
        assert_eq!(queue.start(), Some((BACKGROUND_WORKERS as u64 + 1, News)));
        queue.finish((4, Activity), true);
        assert_eq!(queue.start(), Some((2, Activity)));
    }

    #[test]
    fn navigation_reuses_successes_but_failures_and_manual_refresh_can_retry() {
        let mut queue = Queue::default();
        let job = (1, Content);
        queue.enqueue(job, false);
        queue.enqueue(job, true);
        assert_eq!(queue.start(), Some(job));
        queue.enqueue(job, true);
        assert_eq!(queue.start(), None);
        queue.finish(job, false);
        queue.enqueue(job, true);
        assert_eq!(queue.start(), Some(job));
        queue.finish(job, true);
        queue.enqueue(job, true);
        assert_eq!(queue.start(), None);
        queue.enqueue(job, false);
        assert_eq!(queue.start(), Some(job));
    }

    #[test]
    fn visible_courses_and_direct_requests_jump_ahead() {
        let mut queue = Queue::default();
        for id in 1..=3 {
            queue.enqueue((id, News), false);
        }
        queue.prioritize(&[Course {
            id: 3,
            name: "Visible".into(),
            code: String::new(),
            image_url: String::new(),
        }]);
        assert_eq!(queue.start(), Some((3, News)));
        queue.enqueue((2, News), true);
        assert_eq!(queue.start(), Some((2, News)));
        assert_eq!(queue.start(), Some((1, News)));
        assert!(queue.pending.is_empty());
    }

    #[test]
    fn a_lost_connection_is_tried_again_with_longer_waits() {
        let job = (1, Content);
        let error = |lost| {
            Some(LoadError {
                why: "why".into(),
                lost,
            })
        };
        let mut queue = Queue::default();
        for (failures, seconds) in [(1, 3), (2, 10), (3, 30), (4, 60), (5, 60)] {
            queue.note_result(job, error(true));
            let (count, at) = queue.lost[&job];
            let wait = at.saturating_duration_since(Instant::now());
            assert_eq!(count, failures);
            assert!(wait <= Duration::from_secs(seconds));
            assert!(wait > Duration::from_secs(seconds - 1));
        }
        // A refusal would only be repeated.
        queue.note_result(job, error(false));
        assert!(queue.lost.is_empty() && queue.failed.contains_key(&job));
        queue.note_result(job, error(true));
        queue.note_result(job, None);
        assert!(queue.lost.is_empty() && queue.failed.is_empty());
    }

    #[test]
    fn pool_recovers_after_task_panic() {
        let pool = Pool::new(1);
        let (tx, rx) = std::sync::mpsc::channel();
        pool.submit(|| panic!("simulated worker panic"));
        pool.submit(move || {
            let _ = tx.send(42);
        });
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            42
        );
    }
}
