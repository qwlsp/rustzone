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

type Job = (u64, Resource);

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
        for &id in self.news.keys() {
            mark(id, News, "news", 600);
        }
        for &id in self.deadlines.keys() {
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
pub(super) struct Pool(async_channel::Sender<Task>);
impl Pool {
    pub(super) fn new(size: usize) -> Self {
        let (tx, rx) = async_channel::unbounded::<Task>();
        for _ in 0..size {
            let rx = rx.clone();
            std::thread::spawn(move || {
                while let Ok(task) = rx.recv_blocking() {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)).is_err() {
                        eprintln!("Background task panicked");
                    }
                }
            });
        }
        Self(tx)
    }
    pub(super) fn submit(&self, task: impl FnOnce() + Send + 'static) {
        let _ = self.0.try_send(Box::new(task));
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
    ) -> Option<AppMsg> {
        let id = course.id;
        Some(match self {
            Activity => {
                let posts = client.activity_feed(id).ok()?;
                cache::save_activity_feed(id, &posts);
                AppMsg::ActivityLoaded(id, posts)
            }
            Image => AppMsg::CourseImage(id, client.image(course).ok()?),
            News => {
                let news = client.news(id).ok()?;
                AppMsg::NewsLoaded(id, news)
            }
            Deadlines => {
                let (items, complete) = client.deadlines_batch(id, batch);
                // A successful empty result clears removed deadlines and gets
                // the normal TTL. A partial response must not overwrite a
                // complete snapshot or mark a failed endpoint fresh on disk.
                if complete {
                    cache::save_deadlines(id, &items);
                } else if items.is_empty() {
                    return None;
                }
                AppMsg::DeadlinesLoaded(id, items)
            }
            Grades => {
                let grades = client.grades(id).ok()?;
                AppMsg::GradesLoaded(id, grades)
            }
            Content => {
                let toc = client.toc(id).ok()?;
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
    calendar: Option<Arc<api::CalendarBatch>>,
    pub fresh: HashSet<Job>,
    pub refreshing: bool,
    pending: VecDeque<Job>,
    active: Vec<Job>,
    recent: HashMap<Job, Instant>,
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

    pub fn prioritize(&mut self, visible: &[Course]) {
        let ids: HashSet<_> = visible.iter().map(|c| c.id).collect();
        self.pending
            .make_contiguous()
            .sort_by_key(|(id, kind)| (*kind != Activity, !ids.contains(id)));
    }

    fn start(&mut self) -> Option<Job> {
        // Reserve a separate lane for the feed when background transfers are busy.
        let index = self.pending.iter().position(|(_, kind)| {
            if *kind == Deadlines
                && self.calendar.as_ref().is_some_and(|b| !b.ready())
                && self.active.iter().any(|j| j.1 == Deadlines)
            {
                return false;
            }
            if *kind == Activity {
                self.active.iter().filter(|j| j.1 == Activity).count() < 2
            } else {
                self.active.iter().filter(|j| j.1 != Activity).count() < 3
            }
        })?;
        let job = self.pending.remove(index)?;
        self.active.push(job);
        Some(job)
    }

    pub fn finish(&mut self, job: Job, success: bool) {
        self.active.retain(|j| *j != job);
        if success {
            self.recent.insert(job, Instant::now());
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
    pub(super) fn queue_refresh(&mut self) {
        let startup = std::mem::take(&mut self.fetches.startup);
        // Populate visible cards across courses before fetching deeper content.
        for kind in [Image, News, Deadlines, Grades, Content] {
            for c in &self.visible_courses_cache {
                if startup && self.fetches.fresh.contains(&(c.id, kind)) {
                    continue;
                }
                match kind {
                    Image if c.image_url.is_empty() => continue,
                    Grades if c.year().is_none() => continue,
                    _ => self.fetches.enqueue((c.id, kind), false),
                }
            }
        }
        self.fetches.fresh.clear();
        self.fetches.prioritize(&self.visible_courses_cache);
        if self.view == View::Course
            && let Some(c) = &self.course
        {
            self.fetches.enqueue((c.id, Activity), false);
            self.fetches
                .pending
                .make_contiguous()
                .sort_by_key(|j| (j.0 != c.id, j.1 != Activity));
        }
        let ids = self
            .fetches
            .pending
            .iter()
            .filter(|job| job.1 == Deadlines)
            .map(|job| job.0)
            .collect();
        self.fetches.calendar = Some(Arc::new(api::CalendarBatch::new(ids)));
        self.fetches.refreshing =
            !self.fetches.pending.is_empty() || !self.fetches.active.is_empty();
        self.run_fetches();
    }

    pub(super) fn request_resources(&mut self, id: u64, kinds: &[Resource]) {
        if self.client.is_none() {
            return;
        }
        for &kind in kinds.iter().rev() {
            self.fetches.enqueue((id, kind), true);
        }
        self.run_fetches();
    }

    pub(crate) fn open_notifications(&mut self) {
        self.notification_limit = 8;
        self.notification_grades = false;
        if self.client.is_some() && !self.offline {
            for c in &self.courses {
                if c.year().is_some() || self.course.as_ref().is_some_and(|v| v.id == c.id) {
                    self.fetches.enqueue((c.id, Activity), true);
                    self.fetches.enqueue((c.id, Grades), true);
                }
            }
            self.run_fetches();
        }
    }

    pub fn fetch_all_grades(&mut self) {
        if self.client.is_none() {
            return;
        }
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
            if !self.fetches.pending.iter().any(|job| job.1 == Deadlines) {
                self.fetches.calendar = None;
            }
            static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
            POOL.get_or_init(|| Pool::new(5)).submit(move || {
                if tx.is_closed() {
                    return;
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    kind.fetch(&client, &course, batch.as_deref())
                }))
                .ok()
                .flatten();
                let success = result.is_some();
                if let Some(msg) = result {
                    let _ = tx.send_blocking(msg);
                }
                let _ = tx.send_blocking(AppMsg::FetchFinished(id, kind, success));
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
            fraction: (total > 1).then(|| q.done as f32 / total as f32),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_refresh_reserves_capacity_for_activity() {
        let mut queue = Queue::default();
        for id in 1..=4 {
            queue.enqueue((id, News), false);
        }
        for id in 1..=3 {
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
        assert_eq!(queue.start(), Some((4, News)));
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
