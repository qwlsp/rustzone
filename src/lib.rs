#![allow(dead_code)]

mod account;
mod alerts;
#[cfg(target_os = "android")]
pub mod android_bridge;
mod annotations;
mod api;
mod app_icons;
mod assets;
mod attachment_input;
mod auth;
mod author_quiz;
mod author_resources;
mod cache;
mod calendars;
mod cli;
mod context_menu;
mod course_search;
mod course_tools;
mod dispatch;
mod feedback_files;
mod fetch;
mod flashcards;
mod full_text;
mod grade_calc;
mod gradebook;
mod highlights;
mod hosted;
mod html;
mod ics;
mod instance;
mod keyboard;
mod layout;
mod lecturer;
mod lecturer_api;
#[cfg(debug_assertions)]
mod lecturer_debug;
mod lecturer_files;
mod lecturer_manage;
mod lecturer_snippets;
mod motion;
mod note_editor;
mod notifications;
mod office;
mod offline;
mod platform;
mod preview;
mod preview_controller;
pub mod prof;
mod quiz;
mod quiz_export;
mod read_queue;
mod reader;
mod reader_ui;
mod receipts;
mod risk;
mod rubric;
mod scroll;
mod search_rank;
mod startup;
mod stock_images;
mod study;
mod submit_check;
mod sync;
mod syntax;
mod tar;
mod theme;
mod transfer;
mod ui;
mod updater;
mod views;
mod widget;
mod zoom;

use api::{
    ActivityAttachment, ActivityPost, AssignmentDetail, BASE, Client, Course, Deadline, GradeValue,
    Module, NewsItem, Toc, Topic,
};
use rune::{
    AppSpec, Color, Cursor, Cx, El, Image, ImageCache, Key, KeyEvent, LiveText, LoopSpec, Pixels,
    TextEdit, Tx, Waker, col, el, row, text, text_input,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use theme::palette;
use ui::{
    divider_color, font_mono, font_ui, icon, icon_button, icon_control, kbd, r_md, r_sm, rgb, tint,
};

pub use note_editor::NoteEditor;

static CLI_OPTIONS: OnceLock<Mutex<Option<cli::CliOptions>>> = OnceLock::new();

const ANDROID_SESSION_MISSING: &str = "Sign in to DMU LearningZone to load your courses.";

fn looks_like_auth_error(error: &str) -> bool {
    error == ANDROID_SESSION_MISSING
        || error.contains("expired")
        || error.contains("sign-in")
        || error.contains("Cannot read session file")
        || error.contains("denied access")
        || error.contains("Cookie")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Courses,
    Deadlines,
    Announcements,
    Grades,
    Calendar,
    Course,
}

/// Where an item of the phone's bottom bar goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NavTarget {
    Page(View),
    Tab(CourseTab),
    /// Between a course's own tabs and the ones for teaching it.
    SwitchTeaching,
}

/// Its key, label and icon, and where it goes.
type NavItem = (&'static str, &'static str, &'static str, NavTarget);

/// How many items the phone's bar shows; the rest are under More.
const NAV_PINNED: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Destination {
    Page(View),
    Course(u64, CourseTab),
}

impl Destination {
    fn scroll_key(self) -> Option<&'static str> {
        match self {
            Destination::Page(View::Courses) => Some("scroll/courses"),
            Destination::Page(View::Deadlines) => Some("scroll/deadlines"),
            Destination::Page(View::Announcements) => Some("scroll/announcements"),
            Destination::Page(View::Grades) => Some("scroll/grades"),
            Destination::Page(View::Calendar) => Some("scroll/calendar"),
            Destination::Page(View::Course) => None,
            Destination::Course(_, CourseTab::Files) => Some("scroll/resources"),
            Destination::Course(_, CourseTab::Content) => Some("scroll/content-list"),
            Destination::Course(_, CourseTab::Activity) => Some("scroll/activity"),
            Destination::Course(_, CourseTab::Grades) => Some("scroll/course-grades"),
            Destination::Course(_, CourseTab::Quizzes) => Some("scroll/course-quizzes"),
            Destination::Course(_, CourseTab::Tools | CourseTab::Teaching(_)) => None,
        }
    }
}

#[derive(Default)]
struct ScrollMemory {
    offsets: HashMap<Destination, [f32; 2]>,
    active: Option<Destination>,
    pending_restore: Option<(Destination, [f32; 2], u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeadlineFilter {
    Events,
    All,
    Assignments,
    Quizzes,
}

/// Which page a month calendar belongs to; each keeps its own month and day.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CalendarFor {
    Dashboard,
    Deadlines,
    Course(u64),
}

fn attachment_on_learningzone(att: &ActivityAttachment) -> bool {
    att.url.starts_with(&format!("{BASE}/content/"))
        || att.url.starts_with("/content/")
        || att.url.starts_with("/d2l/")
}

/// A post's attachment as a topic, so it can be opened, saved and copied like one.
fn attachment_topic(att: &ActivityAttachment) -> Topic {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    att.url.hash(&mut h);
    Topic {
        media_course: 0,
        topic_id: h.finish(),
        title: att.name.clone(),
        url: att.url.clone(),
        type_identifier: if attachment_on_learningzone(att) {
            "File"
        } else {
            "Link"
        }
        .into(),
        is_locked: false,
        is_hidden: false,
        created_date: None,
        last_modified_date: None,
        tool_item_id: None,
        activity_type: None,
        unread: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CourseTab {
    Tools,
    Teaching(lecturer_manage::ManageTab),
    Content,
    Activity,
    Files,
    Quizzes,
    Grades,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteScope {
    Course { id: u64, title: String },
    Themes,
}

#[derive(Clone, Debug)]
pub enum PaletteAction {
    View(View),
    Course(u64),
    Topic(u64, u64),
    TopicAtPage(u64, u64, usize),
    OpenNote(u64, u64),
    RebuildFullTextIndex,
    ExportRevisionSheet,
    StartNoteFlashcards,
    Assignment(u64, u64),
    Quiz(u64, u64),
    Refresh,
    BrowserLogin,
    CookieModal,
    Settings,
    Onboarding,
    ToggleProseFont,
    ToggleReducedMotion,
    ToggleSidebar,
    ResetLayouts,
    PushScope(PaletteScope),
    ApplyTheme(Option<String>),
}

#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub action: PaletteAction,
    pub title_matches: Vec<(usize, usize)>,
    pub shortcut: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContentPane {
    Modules,
    #[default]
    Topics,
    Inspector,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoverPeekTarget {
    Topic {
        course_id: u64,
        topic_id: u64,
        title: String,
        subtitle: String,
        kind: String,
        cached: bool,
        has_note: bool,
    },
    Deadline {
        title: String,
        course: String,
        kind: String,
        due: Option<String>,
        submitted: bool,
    },
}

#[derive(Default)]
pub struct HoverPeekState {
    pub candidate: Option<(HoverPeekTarget, Instant)>,
    pub visible: Option<HoverPeekTarget>,
    pub suppressed_until: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MruTarget {
    View(View),
    Course(u64),
    Topic(u64, u64),
    Assignment(u64, u64),
    Quiz(u64, u64),
}

#[derive(Clone, Debug)]
pub struct MruEntry {
    pub target: MruTarget,
    pub title: String,
    pub subtitle: String,
    pub badge: &'static str,
}

pub struct ResourceRow {
    pub topic: Arc<Topic>,
    pub title: String,
    pub folder: String,
    pub kind: String,
    pub is_cached: bool,
}

#[derive(Clone, Debug)]
pub struct CourseSyncState {
    pub course_id: u64,
    pub completed: usize,
    pub total: usize,
    /// Includes the finished part of files still downloading.
    pub fraction: f32,
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
}

pub struct AssignmentView {
    pub course_id: u64,
    pub folder_id: u64,
    pub topic: Option<Arc<Topic>>,
    pub detail: Option<AssignmentDetail>,
    pub instructions_doc: Option<Arc<reader::Document>>,
    pub loading: bool,
    pub submitting: bool,
    pub error: Option<String>,
    pub success: Option<String>,
    pub selected_files: Vec<PathBuf>,
    pub pending_nav: Option<u64>,
    pub drop_hover: bool,
    pub show_submission_form: bool,
    pub expanded_rubrics: std::collections::HashSet<(usize, usize)>,
    pub flow: views::submission::SubmitFlow,
}

#[derive(Clone, Debug)]
pub struct LoadProgress {
    pub label: String,
    pub detail: Option<String>,
    pub fraction: Option<f32>,
}

#[derive(Default)]
struct DownloadMeter {
    started: Option<Instant>,
    sample: Option<(Instant, u64)>,
    speed: f64,
}

impl DownloadMeter {
    fn detail(&mut self, done: u64, total: Option<u64>) -> Option<String> {
        let now = Instant::now();
        if self.sample.is_some_and(|(_, bytes)| done < bytes) {
            *self = Self::default();
        }
        let age = now.duration_since(*self.started.get_or_insert(now));
        let (last, bytes) = *self.sample.get_or_insert((now, done));
        let elapsed = now.duration_since(last).as_secs_f64();
        let large = total.is_some_and(|n| n >= 1024 * 1024);
        if large && done <= 48 * 1024 {
            self.sample = Some((now, done));
            self.speed = 0.0;
        } else if elapsed >= 0.5 {
            let rate = done.saturating_sub(bytes) as f64 / elapsed;
            self.speed = if self.speed == 0.0 {
                rate
            } else {
                0.7 * self.speed + 0.3 * rate
            };
            self.sample = Some((now, done));
        }
        let mut text = cache::format_bytes(done);
        if let Some(size) = total {
            text.push_str(&format!(" / {}", cache::format_bytes(size)));
        }
        // The initial 48 KiB probe can finish before any other socket
        // has started. Avoid projecting that rate across a large file.
        let warming = large && (age < Duration::from_secs(2) || done <= 48 * 1024);
        if !warming && self.speed >= 1.0 && total != Some(done) {
            text.push_str(&format!("   {}/s", cache::format_bytes(self.speed as u64)));
            if let Some(size) = total {
                let seconds = (size.saturating_sub(done) as f64 / self.speed).ceil() as u64;
                text.push_str(&format!("   {}", transfer::time_left(seconds)));
            }
        }
        Some(text)
    }
}

#[test]
fn large_download_estimate_waits_for_parallel_data() {
    let mut meter = DownloadMeter::default();
    let size = Some(84_083_229);
    meter.detail(0, size);
    meter.sample = Some((Instant::now() - Duration::from_secs(1), 0));
    assert_eq!(meter.detail(49152, size).unwrap(), "48 KB / 80.2 MB");
    assert_eq!(meter.speed, 0.0);
    meter.started = Some(Instant::now() - Duration::from_secs(3));
    meter.sample = Some((Instant::now() - Duration::from_secs(1), 49152));
    assert!(meter.detail(900000, size).unwrap().contains("left"));
}

#[test]
fn download_meter_estimates_only_remaining_transfer_time() {
    let mut meter = DownloadMeter {
        started: None,
        sample: None,
        speed: 1024.0,
    };
    assert_eq!(
        meter.detail(1024, Some(64 * 1024)).as_deref(),
        Some("1 KB / 64 KB   1 KB/s   1m 3s left")
    );
    assert_eq!(meter.detail(1024, None).as_deref(), Some("1 KB   1 KB/s"));
    assert_eq!(
        meter.detail(1024, Some(1024)).as_deref(),
        Some("1 KB / 1 KB")
    );
}

fn assessment_progress_reporter(
    nav: u64,
    tx: async_channel::Sender<AppMsg>,
    waker: Option<rune::Waker>,
) -> impl FnMut(&str, usize, usize) {
    move |label, completed, total| {
        let _ = tx.try_send(AppMsg::AssessmentLoadProgress {
            nav,
            progress: LoadProgress {
                label: label.into(),
                detail: Some(format!("{completed} of {total} loading steps complete")),
                fraction: Some(completed as f32 / total.max(1) as f32),
            },
        });
        if let Some(w) = &waker {
            w();
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AssignmentSubmitState {
    pub selected_files: Vec<PathBuf>,
    pub submitting: bool,
    pub error: Option<String>,
    pub success: Option<String>,
    pub drop_hover: bool,
    pub show_submission_form: bool,
}

pub enum ContentPreview {
    Html(Arc<reader::Document>),
    Archive(preview::archive::Listing),
    Source(preview::listing::Source),
    Pages {
        revision: String,
        source: preview::PageDocument,
        aspects: Vec<f32>,
        pages: HashMap<usize, Option<Pixels>>,
        window: std::ops::Range<usize>,
        label: LiveText,
        loading_more: bool,
    },
    Workbook(office::NativeOfficeDoc),
    Assignment {
        detail: Box<api::AssignmentDetail>,
        instructions: Option<Arc<reader::Document>>,
        submit: AssignmentSubmitState,
    },
    Quiz(Box<quiz::QuizSummary>),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PdfSelection {
    pub anchor: (usize, usize),
    pub focus: (usize, usize),
    pub dragging: bool,
}

impl PdfSelection {
    pub fn ordered(self) -> ((usize, usize), (usize, usize)) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    pub fn page_range(self, page_ix: usize, word_count: usize) -> Option<(usize, usize)> {
        if word_count == 0 {
            return None;
        }
        let ((sp, sw), (ep, ew)) = self.ordered();
        if page_ix < sp || page_ix > ep {
            return None;
        }
        let start = if page_ix == sp {
            sw.min(word_count - 1)
        } else {
            0
        };
        let end = if page_ix == ep {
            ew.min(word_count - 1)
        } else {
            word_count - 1
        };
        (start <= end).then_some((start, end))
    }
}

struct PageRenderJob {
    nav: u64,
    document: preview::PageDocument,
    pages: Vec<usize>,
    target_w: f32,
    zoom_gen: u64,
    render_gen: u64,
    active_gen: Arc<AtomicU64>,
}

/// A batch of pages, drawn by whichever workers are free.
struct PageRenderBatch {
    job: PageRenderJob,
    /// Pages no worker has finished yet. Whoever finishes the last one reports the batch done.
    unfinished: std::sync::atomic::AtomicUsize,
}

impl PageRenderBatch {
    fn current(&self) -> bool {
        self.job.active_gen.load(Ordering::Relaxed) == self.job.render_gen
    }

    /// Draws one page, and returns whether that was the last of the batch.
    fn draw(&self, page: usize, send: &impl Fn(AppMsg)) -> bool {
        if self.current() {
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = self.job.document.stream(
                    &[page],
                    self.job.target_w,
                    || self.current(),
                    |ix, px, aspect| {
                        // Cutting up a large page takes a while, so skip it if it's now stale.
                        if !self.current() {
                            return false;
                        }
                        send(AppMsg::DocPreviewPage {
                            nav: self.job.nav,
                            zoom_gen: self.job.zoom_gen,
                            page_ix: ix,
                            image: px.tiles(),
                            aspect,
                        });
                        true
                    },
                );
            }));
            if drawn.is_err() {
                eprintln!("Could not draw page {}", page + 1);
            }
        }
        self.unfinished.fetch_sub(1, Ordering::AcqRel) == 1
    }
}

#[derive(Default)]
struct RenderSlot {
    batch: Option<Arc<PageRenderBatch>>,
    /// How many of the batch's pages have been handed out.
    taken: usize,
    closed: bool,
}

impl RenderSlot {
    fn next(&mut self) -> Option<(Arc<PageRenderBatch>, usize)> {
        let batch = self.batch.as_ref()?;
        let Some(&page) = batch.job.pages.get(self.taken) else {
            self.batch = None;
            return None;
        };
        self.taken += 1;
        Some((Arc::clone(batch), page))
    }
}

/// Draws the reader's pages on a few threads, started as batches need them.
struct PageRenderWorker {
    slot: Arc<(Mutex<RenderSlot>, std::sync::Condvar)>,
    tx: async_channel::Sender<AppMsg>,
    waker: Option<Waker>,
    threads: usize,
}

impl PageRenderWorker {
    fn new(tx: async_channel::Sender<AppMsg>, waker: Option<Waker>) -> Self {
        Self {
            slot: Default::default(),
            tx,
            waker,
            threads: 0,
        }
    }

    /// Each thread keeps its own open copy of a PDF, with up to 32 MiB of cached fonts and
    /// images. Android draws one page at a time whatever the thread count.
    fn max_threads() -> usize {
        if cfg!(target_os = "android") {
            1
        } else {
            std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 3))
        }
    }

    fn start_thread(&self) {
        let slot = Arc::clone(&self.slot);
        let (tx, waker) = (self.tx.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let send = |m: AppMsg| {
                let _ = tx.send_blocking(m);
                if let Some(w) = &waker {
                    w();
                }
            };
            let mut idle: Option<Arc<PageRenderBatch>> = None;
            loop {
                let (batch, page) = {
                    let (lock, cvar) = &*slot;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if guard.closed {
                            return;
                        }
                        if let Some(next) = guard.next() {
                            break next;
                        }
                        let Some(last) = &idle else {
                            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
                            continue;
                        };
                        let (next, waited) = cvar
                            .wait_timeout(guard, Duration::from_secs(30))
                            .unwrap_or_else(|e| e.into_inner());
                        guard = next;
                        // Someone reading one page doesn't need the parsed file and its
                        // cached fonts and images. Opening it again is quick.
                        if waited.timed_out() && guard.batch.is_none() {
                            preview::release_thread_pdf(&last.job.document);
                            idle = None;
                        }
                    }
                };
                if batch.draw(page, &send) && batch.current() {
                    send(AppMsg::DocPreviewBatchDone {
                        nav: batch.job.nav,
                        render_gen: batch.job.render_gen,
                        requested_pages: batch.job.pages.clone(),
                    });
                }
                idle = Some(batch);
            }
        });
    }

    fn submit(&mut self, job: PageRenderJob) {
        let pages = job.pages.len();
        while self.threads < pages.min(Self::max_threads()) {
            self.start_thread();
            self.threads += 1;
        }
        let (lock, cvar) = &*self.slot;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.batch = Some(Arc::new(PageRenderBatch {
            unfinished: pages.into(),
            job,
        }));
        guard.taken = 0;
        drop(guard);
        cvar.notify_all();
    }
}
impl Drop for PageRenderWorker {
    fn drop(&mut self) {
        let (lock, wake) = &*self.slot;
        lock.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        wake.notify_all();
    }
}

pub struct DocPreview {
    pending_nav: Option<u64>,
    pub course_id: Option<u64>,
    source: Option<preview::listing::Source>,
    image: Option<Image>,
    archive_parent: Option<(Box<DocPreview>, usize, u32)>,
    pub zip: Option<preview::archive::Listing>,
    /// Paths of the archive's folded folders.
    pub closed_folders: HashSet<String>,
    pub player: Option<preview::media::Player>,
    pub scrub: Option<f32>,
    pub topic: Arc<Topic>,
    pub kind: String,
    pub local_path: Option<PathBuf>,
    pub document: Option<preview::PageDocument>,
    pub office: Option<office::NativeOfficeDoc>,
    pub active_sheet: usize,
    pub text_mode: bool,
    pub page_images: HashMap<usize, preview::PageImage>,
    pub fresh_pages: HashSet<usize>,
    pub in_flight_pages: HashSet<usize>,
    pub failed_attempts: HashMap<usize, u8>,
    pub failed_pages: HashSet<usize>,
    pub loaded_pages: usize,
    pub total_pages: usize,
    pub visible_range: (usize, usize),
    pub desired_range: (usize, usize),
    pub last_scroll_window: Arc<Mutex<(usize, usize)>>,
    pub media_playing: bool,
    pub last_media_tick: Option<Instant>,
    pub page_label: LiveText,
    pub scroll_pos: Arc<Mutex<([f32; 2], [f32; 2])>>,
    pub page_layouts: Vec<preview::PdfPageLayout>,
    page_texts: Vec<std::cell::OnceCell<String>>,
    deferred_pages: HashSet<usize>,
    bottoms: std::cell::RefCell<Option<PageGeometry>>,
    last_page: Arc<std::sync::atomic::AtomicUsize>,
    pub selection: Option<PdfSelection>,
    pub drag_anchor: Option<(usize, usize)>,
    /// Whether a finger made the selection, so it has handles to change it with.
    touch_selection: bool,
    /// Saved highlights matched to words in `page_layouts`.
    placed_highlights: Vec<highlights::PlacedHighlight>,
    /// The highlight being edited.
    active_highlight: Option<u64>,
    pub zoom: f32,
    pub zoom_target: f32,
    pub zoom_anchor: Option<(f32, f32)>,
    pub zoom_last_tick: Option<f64>,
    pub zoom_reraster_at: Option<Instant>,
    pub raster_width: f32,
    pub display_scale: f32,
    pub zoom_gen: u64,
    pub render_gen: u64,
    pub active_render_gen: Arc<AtomicU64>,
    /// Stops this preview's download. What arrived is kept, and continued next time.
    download_cancel: Arc<std::sync::atomic::AtomicBool>,
    pub match_index: usize,
    pub pending_page_jump: Option<usize>,
    pub pending_media_seek: Option<f64>,
    pub loading: bool,
    pub loading_more: bool,
    pub progress: Option<LoadProgress>,
    pub error: Option<String>,
}

impl DocPreview {
    fn trim_pages(&mut self) {
        let image_bytes = |pixels: &preview::PageImage| {
            let (w, h) = pixels.size();
            // Include the filtered mip chain (about 1/3 extra).
            w as usize * h as usize * 4 * 4 / 3
        };
        let mut cached_bytes: usize = self.page_images.values().map(image_bytes).sum();
        while self.page_images.len() > preview::MAX_CACHED_PREVIEW_PAGES
            || cached_bytes > preview::MAX_CACHED_PREVIEW_BYTES
        {
            let center = (self.desired_range.0 + self.desired_range.1) / 2;
            let Some(evict_ix) = self
                .page_images
                .keys()
                .copied()
                .filter(|&k| !(self.visible_range.0..self.visible_range.1).contains(&k))
                .max_by_key(|&k| k.abs_diff(center))
            else {
                break;
            };
            if let Some(pixels) = self.page_images.remove(&evict_ix) {
                cached_bytes = cached_bytes.saturating_sub(image_bytes(&pixels));
            }
            self.fresh_pages.remove(&evict_ix);
            // Don't rerender evicted lookahead on every poll.
            self.deferred_pages.insert(evict_ix);
        }
        self.loaded_pages = self.page_images.len();
    }

    /// Computes cumulative page bottoms for the current `zoom` and viewport width.
    fn page_bottoms(&self, page_w: f32, scale: f32) -> Arc<Vec<f32>> {
        if let Some(geometry) = self.bottoms.borrow().as_ref()
            && (geometry.width, geometry.scale) == (page_w, scale)
            && geometry.bottoms.len() == self.total_pages
        {
            return Arc::clone(&geometry.bottoms);
        }
        let mut bottoms = Vec::with_capacity(self.total_pages);
        let mut y = 0.0f32;
        for ix in 0..self.total_pages {
            let aspect = self.page_layouts.get(ix).map_or(1.414, |l| l.aspect);
            let h = preview::preview_page_height(page_w, aspect, scale);
            y += h;
            bottoms.push(y);
        }
        let bottoms = Arc::new(bottoms);
        *self.bottoms.borrow_mut() = Some(PageGeometry {
            width: page_w,
            scale,
            bottoms: Arc::clone(&bottoms),
        });
        bottoms
    }

    /// Recomputes `visible_range`, `desired_range`, `last_scroll_window`, and `page_label`
    /// from the current `scroll_pos` and `zoom`.
    pub fn sync_ranges_from_scroll(&mut self) {
        if self.total_pages == 0 {
            return;
        }
        let Ok(guard) = self.scroll_pos.lock() else {
            return;
        };
        let (offset, viewport) = *guard;
        drop(guard);
        let bottoms = self.page_bottoms(
            preview::preview_page_width(viewport[0], self.zoom, self.display_scale),
            self.display_scale,
        );
        let ((vis_s, vis_e), (des_s, des_e)) =
            preview::compute_visible_and_desired_range(offset[1], viewport[1], &bottoms);
        self.visible_range = (vis_s, vis_e);
        self.desired_range = (des_s, des_e);
        self.trim_pages();
        if let Ok(mut g) = self.last_scroll_window.lock() {
            *g = (des_s, des_e);
        }
        let bottom_pad = if cfg!(target_os = "android") {
            64.0
        } else {
            0.0
        };
        let cur_ix = preview::compute_page_indicator(offset[1], viewport[1], bottom_pad, &bottoms);
        if self.last_page.swap(cur_ix, Ordering::Relaxed) != cur_ix {
            self.page_label
                .set(format!("{} / {}", cur_ix + 1, self.total_pages));
        }
    }
}

pub struct CachedCourseHydration {
    pub images: HashMap<u64, PathBuf>,
    pub content: HashMap<u64, Arc<Toc>>,
    pub news: HashMap<u64, Vec<NewsItem>>,
    pub activity: HashMap<u64, Vec<ActivityPost>>,
    pub grades: HashMap<u64, Vec<GradeValue>>,
    pub schemes: HashMap<u64, grade_calc::GradeScheme>,
    pub deadlines: HashMap<u64, Vec<Deadline>>,
    pub fresh: HashSet<(u64, fetch::Resource)>,
}

pub enum AppMsg {
    Ui(Box<dyn FnOnce(&mut RustZone) + Send>),
    Tool(course_tools::Update),
    StartupHydrated(CachedCourseHydration),
    StartupDownloads(cache::DownloadManifest),
    StartupCredentials(bool),
    TrimMemory(i32),
    AssignmentFiles(u64, Vec<PathBuf>, usize),
    InspectorAssignmentFiles(u64, Vec<PathBuf>, usize),
    StartupThemes(Vec<theme::ThemeEntry>),
    SystemFontsReady,
    SystemThemeChanged,
    FetchFinished(u64, fetch::Resource, Option<fetch::LoadError>),
    CoursesLoaded(Client, Vec<Course>, Option<u64>),
    LecturerManaged {
        course_id: u64,
        generation: u64,
        result: Result<lecturer_manage::ManageData, String>,
    },
    LecturerPublished {
        course_id: u64,
        result: Result<lecturer_api::Published, String>,
    },
    AppIcons(Vec<(String, Vec<u8>)>),
    CourseImage(u64, PathBuf),
    ContentLoaded(u64, Arc<Toc>),
    NewsLoaded(u64, Vec<NewsItem>),
    ActivityLoaded(u64, Vec<ActivityPost>),
    GradesLoaded(u64, Vec<GradeValue>),
    DeadlinesLoaded(u64, api::DeadlineUpdate),
    SilentReauthCheckResult {
        saved_credentials: bool,
        can_reauth: bool,
        original_error: String,
    },
    AuthFinished {
        silent: bool,
        from_credentials_form: bool,
        saved_username: Option<String>,
        result: Result<auth::LoginReport, String>,
    },
    ReaderPageLoaded {
        nav: u64,
        key: String,
        result: Result<Arc<reader::Document>, String>,
    },
    ReaderImageLoaded {
        url: String,
        path: PathBuf,
    },
    DocPreviewProgress {
        nav: u64,
        progress: LoadProgress,
    },
    SourceReady {
        nav: u64,
        source: preview::listing::Source,
    },
    VideoStream {
        nav: u64,
        stream: Box<api::video::Stream>,
    },
    ZipReady {
        nav: u64,
        listing: preview::archive::Listing,
    },
    DocPreviewReady {
        nav: u64,
        local_path: PathBuf,
        document: Option<preview::PageDocument>,
        office: Option<office::NativeOfficeDoc>,
        total_pages: usize,
        layouts: Vec<preview::PdfPageLayout>,
        error: Option<String>,
    },
    DocPreviewLayoutsReady {
        nav: u64,
        layouts: Vec<preview::PdfPageLayout>,
    },
    DocPreviewPage {
        nav: u64,
        zoom_gen: u64,
        page_ix: usize,
        image: preview::PageImage,
        aspect: f32,
    },
    DocPreviewBatchDone {
        nav: u64,
        render_gen: u64,
        requested_pages: Vec<usize>,
    },
    DocPreviewEnsurePages {
        nav: u64,
        vis_start: usize,
        vis_end: usize,
        start: usize,
        end: usize,
    },
    ContentPreviewProgress {
        topic_id: u64,
        progress: LoadProgress,
    },
    ContentPreviewCached {
        topic_id: u64,
        rev: String,
        path: PathBuf,
    },
    ContentPreviewReady {
        topic_id: u64,
        preview: ContentPreview,
    },
    InspectorVisibilityChanged,
    ContentPreviewWindow {
        topic_id: u64,
        generation: u64,
        window: std::ops::Range<usize>,
    },
    ContentPreviewMorePages {
        topic_id: u64,
        generation: u64,
        pages: Vec<(usize, Pixels, f32)>,
    },
    AssessmentLoadProgress {
        nav: u64,
        progress: LoadProgress,
    },
    AssignmentLoaded {
        instructions: Option<Arc<reader::Document>>,
        nav: u64,
        result: Result<AssignmentDetail, String>,
    },
    AssignmentSubmitted {
        nav: u64,
        course_id: u64,
        folder_id: u64,
        result: Result<(), String>,
    },
    UploadChecked {
        folder_id: u64,
        path: PathBuf,
        facts: submit_check::FileFacts,
    },
    Receipt {
        receipt: Box<receipts::Receipt>,
        checking: bool,
    },
    AssignmentSubmissionRefreshed {
        course_id: u64,
        folder_id: u64,
        result: Result<AssignmentDetail, String>,
    },
    QuizSummaryLoaded {
        nav: u64,
        result: Result<quiz::QuizSummary, String>,
    },
    QuizPageLoaded {
        nav: u64,
        result: Result<quiz::QuizPageData, String>,
    },
    CredentialsCleared(Result<(), String>),
    QuizSaved {
        question_ix: Option<usize>,
        nav: u64,
        revision: u64,
        result: Result<(), String>,
    },
    /// The answers are saved and the attempt is now being submitted.
    QuizSubmitSending {
        nav: u64,
    },
    QuizSubmitted {
        nav: u64,
        result: Result<u64, String>,
    },
    QuizHistoryLoaded(u64, u64, quiz::QuizHistory),
    CourseQuizzesLoaded {
        course_id: u64,
        items: Vec<quiz::QuizListItem>,
    },
    QuizAttemptResultLoaded {
        nav: u64,
        result: Result<quiz::QuizAttemptResult, String>,
    },
    /// What was sent and whether LearningZone accepted it, then whether any is left.
    ReadsSynced(Vec<((u64, u64, u64), bool)>, bool),
    TopicDownloaded {
        transfer_id: u64,
        topic_id: u64,
        title: String,
        revision: String,
        open: bool,
        reveal: bool,
        result: Result<PathBuf, String>,
    },
    NoteLoaded((u64, u64), String),
    NoteSaved(Result<(), String>),
    FileCacheCleared(Result<u64, String>, cache::CacheStats, Vec<(u64, PathBuf)>),
    BatchDownloadDone {
        ids: Vec<u64>,
        saved: Vec<(u64, PathBuf, String)>,
        failed: usize,
        error: Option<String>,
        cancelled: bool,
    },
    SyncPlanned {
        course_id: u64,
        files: std::collections::BTreeSet<String>,
        missing: std::collections::BTreeSet<String>,
        total: usize,
    },
    SyncProgress {
        course_id: u64,
        completed: usize,
        fraction: f32,
        saved: Option<(u64, PathBuf, String)>,
    },
    SyncDone {
        course_id: u64,
        files: std::collections::BTreeSet<String>,
        completed: usize,
        cancelled: bool,
        failed: usize,
        error: Option<String>,
    },
    UpdateChecked {
        manual: bool,
        result: Result<updater::UpdateCheckResult, String>,
    },
    UpdateProgress(updater::UpdateProgress),
    UpdateInstallFinished(Result<updater::InstallOutcome, String>),
    SettingsInfoLoaded {
        themes: Vec<theme::ThemeEntry>,
        fonts: Option<Vec<String>>,
        cache_stats: cache::CacheStats,
        has_saved_credentials: bool,
        saved_username: Option<String>,
    },
    PullRefresh,
    AssignmentFileCached {
        url: String,
        path: PathBuf,
    },
    TransferProgress {
        id: u64,
        downloaded: u64,
        total: Option<u64>,
    },
    TransferFinished {
        id: u64,
        message: String,
    },
    Toast(String),
    Error(String),
}

enum DashboardItem {
    Topic(Arc<Topic>),
    Assessment(Deadline),
}

pub struct DashboardDerived {
    years: Vec<u32>,
    pub rev: u64,
    pub minute: i64,
    pub files_tab: usize,
    pub content_filter: Option<String>,
    pub content_types: Vec<String>,
    /// Work still to hand in, soonest first.
    pub upcoming_deadlines: Vec<(u64, String, Deadline)>,
    /// How many more there are, and how many ahead are already submitted.
    upcoming_counts: [usize; 2],
    pub recent_graded: Vec<(u64, String, Deadline)>,
    /// Quizzes that can be taken now, those not taken yet first.
    open_quizzes: Vec<(u64, String, Deadline)>,
    content_page: usize,
    content_total: usize,
    content_items: Vec<(u64, String, DashboardItem)>,
    /// When each of `content_items` was published.
    content_dates: Vec<Option<i64>>,
    /// Unopened files published lately.
    content_new: usize,
    pub recent_news: Vec<(u64, String, NewsItem)>,
}

pub struct RustZone {
    course_grade_sort: views::GradeSort,
    expanded_grade: Option<(u64, String)>,
    course_tools: course_tools::Panel,
    context_menu: Option<context_menu::ContextMenu>,
    context_opens: u64,
    pub tx_msg: async_channel::Sender<AppMsg>,
    pub rx_msg: async_channel::Receiver<AppMsg>,
    pub waker: Option<Waker>,
    pub pull_refresh_armed: Arc<std::sync::atomic::AtomicBool>,
    scroll_memory: Arc<Mutex<ScrollMemory>>,
    pub image_cache: Option<Arc<ImageCache>>,
    app_icons: app_icons::AppIcons,
    decoded_images: HashMap<PathBuf, CachedImage>,
    image_clock: std::cell::Cell<u64>,
    notification_cache: std::cell::Cell<Option<NotificationSummary>>,
    pub pending_image_decodes: HashSet<PathBuf>,

    pub cookie_file: PathBuf,
    pub client: Option<Client>,
    pub lecturer: lecturer::Studio,
    pub courses: Vec<Course>,
    pub visible_courses_cache: Vec<Course>,
    pub images: HashMap<u64, PathBuf>,
    pub year: Option<u32>,
    pub view: View,
    ui_zoom: zoom::UiZoom,
    zoom_slider_draft: Option<f32>,
    preview_display: Arc<Mutex<(f32, f32)>>,
    pub course: Option<Course>,
    pub course_tab: CourseTab,
    last_student_tab: CourseTab,
    last_teaching_tab: lecturer_manage::ManageTab,
    back_history: Vec<Destination>,
    forward_history: Vec<Destination>,
    pub toc: Option<Arc<Toc>>,
    pub content_cache: HashMap<u64, Arc<Toc>>,
    pub news_cache: HashMap<u64, Vec<NewsItem>>,
    pub activity_cache: HashMap<u64, Vec<ActivityPost>>,
    pub grades_cache: HashMap<u64, Vec<GradeValue>>,
    pub grade_schemes: HashMap<u64, grade_calc::GradeScheme>,
    pub account: account::Account,
    pub(crate) calendars: calendars::Calendars,
    /// Proof of handed-in work, for the assignments opened so far.
    pub receipts: Vec<receipts::Receipt>,
    pub receipts_checking: HashSet<PathBuf>,
    /// By assignment and file.
    pub upload_facts: HashMap<(u64, PathBuf), submit_check::FileFacts>,
    pub deadlines_cache: HashMap<u64, Vec<Deadline>>,
    course_month_offset: i32,
    course_calendar_day: Option<(i32, u32, u32)>,
    pub cal_month_offset: i32,
    pub cal_selected_day: Option<(i32, u32, u32)>,

    pub reader: Option<reader_ui::Reader>,
    pub doc_preview: Option<DocPreview>,
    page_worker: Option<PageRenderWorker>,
    pub assessment_load_progress: Option<LoadProgress>,
    pub assignment: Option<AssignmentView>,
    pub quiz: Option<views::quiz::QuizSession>,
    quiz_writes: quiz::Writes,
    quiz_pending: HashMap<usize, u64>,
    quiz_failed: HashSet<usize>,
    quiz_save_revision: u64,
    pub quiz_text_edit: Vec<Vec<TextEdit>>,
    pub quiz_picker: Option<(usize, usize)>,
    pub course_quizzes: HashMap<u64, Vec<quiz::QuizListItem>>,
    fetches: fetch::Queue,
    pub course_quizzes_loading: HashSet<u64>,
    pub reader_history: Vec<Arc<Topic>>,
    pub reader_forward: Vec<Arc<Topic>>,
    pub lightbox_image: Option<(PathBuf, String)>,
    reader_order: Recency<String>,
    image_order: Recency<String>,
    preview_order: Recency<u64>,
    pub page_cache: HashMap<String, Arc<reader::Document>>,
    pub page_images: HashMap<String, PathBuf>,
    module_banners: HashMap<u64, String>,

    pub rows: Vec<ResourceRow>,
    pub expanded: HashSet<u64>,
    pub downloading: HashSet<u64>,
    read_sending: bool,
    inspector_read: Option<u64>,
    pub selected_index: usize,
    pub state: cache::AppState,
    pub downloads: cache::DownloadManifest,
    reader_gen: Arc<AtomicU64>,
    pub navigation: u64,
    initial_course: Option<u64>,
    initial_page: Option<u64>,

    pub module: Option<u64>,
    pub content_pane: ContentPane,
    pub pane_drag: layout::PaneDragState,
    pub content_selected: usize,
    pub content_preview_zoom: f32,
    pub content_previews: HashMap<u64, ContentPreview>,
    pub content_preview_pending: HashSet<u64>,
    pub content_preview_progress: HashMap<u64, LoadProgress>,
    pub content_preview_gen: Arc<AtomicU64>,
    pub(crate) content_preview_cancel: Option<(u64, Arc<std::sync::atomic::AtomicBool>)>,
    pub hover_peek: Arc<Mutex<HoverPeekState>>,
    pub prefetch_candidate: Option<(u64, u64, Instant)>,
    selected_downloads: HashSet<u64>,
    pub resource_filter: Option<String>,
    pub resource_filters_open: bool,
    pub available_kinds: Vec<String>,
    pub hidden_html_count: usize,

    course_search: course_search::CourseSearch,
    pub search_edit: TextEdit,
    pub searching: bool,
    pub palette_open: bool,
    pub palette_edit: TextEdit,
    pub palette_selected: usize,
    /// Where the mouse last was over the results, to tell moving from resting.
    pub(crate) palette_pointer: Option<(f32, f32)>,
    pub palette_stack: Vec<PaletteScope>,
    pub palette_theme_restore: Option<theme::Theme>,
    pub alt_pressed_at: Option<Instant>,
    pub alt_hints_visible: bool,
    pub ctrl_held: bool,
    pub mru_entries: Vec<MruEntry>,
    pub mru_switcher_open: bool,
    pub mru_switcher_selected: usize,
    pub cookie_modal: bool,
    pub cookie_modal_error: Option<String>,
    pub settings_modal: bool,
    pub settings_tab: usize,
    pub onboarding_open: bool,
    pub onboarding_step: usize,
    pub onboarding_signed_in: bool,
    pub onboarding_remember_creds: bool,
    pub onboarding_error: Option<String>,
    pub settings_account_error: Option<String>,
    pub help_open: bool,
    pub help_edit: TextEdit,
    pub cache_stats: cache::CacheStats,
    clearing_file_cache: bool,
    pub deadline_filter: DeadlineFilter,
    notification_limit: usize,
    notification_grades: bool,
    notification_done: bool,
    pub news_unread_only: bool,
    /// Years opened or folded by hand on the Grades page; the newest starts open.
    grade_years_open: HashMap<Option<u32>, bool>,
    pub dashboard_files_tab: usize,
    dashboard_filter: Option<String>,
    dashboard_filter_open: bool,
    /// How many times "Show more" was pressed.
    dashboard_page: usize,
    deadline_filter_open: bool,
    nav_more_open: bool,
    deadline_month_offset: i32,
    deadline_day: Option<(i32, u32, u32)>,
    /// The deadlines page's sections that start folded, once opened.
    pub show_overdue_deadlines: bool,
    pub show_done_deadlines: bool,
    pub show_other_deadlines: bool,
    /// Course work tab beside the activity feed: 0 open, 1 done, 2 past.
    pub course_work_tab: usize,
    pub course_work_all: bool,
    /// Long activity posts shown in full, by row key.
    pub expanded_posts: HashSet<String>,

    pub note_editor: Option<NoteEditor>,
    pub note_edit: TextEdit,
    pub assignment_comment_edit: TextEdit,
    pub inspector_comment_topic: Option<u64>,
    pub cred_username_edit: TextEdit,
    pub cred_password_edit: TextEdit,
    pub font_override_edit: TextEdit,

    pub course_sync: Option<CourseSyncState>,
    offline_files: offline::OfflineFiles,
    /// Set while "Download all" is running.
    batch_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub new_topics: HashSet<u64>,
    pub new_announcements: HashSet<u64>,
    pub new_grades: HashSet<(u64, String)>,
    pub available_themes: Vec<theme::ThemeEntry>,
    pub available_fonts: Vec<String>,
    font_search_names: Vec<String>,
    pub font_dropdown_open: bool,
    pub font_cursor: Option<usize>,
    pub has_saved_credentials: bool,
    pub saved_username: Option<String>,
    pub keyring_available: bool,
    pub auth_in_progress: bool,
    auth_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pending_login_creds: Option<(auth::SavedCredentials, bool)>,
    checking_reauth: bool,
    silent_reauth_tried: bool,

    pub loading: bool,
    pub offline: bool,
    pub error: Option<String>,
    pub toast: Option<(String, Instant)>,
    transfers: transfer::Transfers,
    pub status_message: Option<String>,
    pub update_available: Option<updater::UpdateInfo>,
    pub update_dismissed: bool,
    pub update_checking: bool,
    pub update_installing: bool,
    pub update_progress: Option<updater::UpdateProgress>,
    pub update_status: Option<String>,
    last_theme_poll: f64,
    theme_stamp: theme::ThemeStamp,
    pub started_data_load: bool,
    pub(crate) schedule: sync::Schedule,
    benchmark: Option<std::cell::RefCell<startup::Benchmark>>,
    pub is_demo_scene: bool,
    #[cfg(debug_assertions)]
    pub lecturer_ui: bool,
    note_previews: HashMap<(u64, u64), Option<String>>,
    notice_cache: std::cell::RefCell<notifications::NoticeCache>,
    rich_cache: std::cell::RefCell<HashMap<String, Arc<reader::Document>>>,
    palette_cache: std::cell::RefCell<PaletteCache>,
    content_index: std::cell::RefCell<Option<views::content::ContentIndex>>,
    pub data_rev: u64,
    feed_rev: u64,
    /// The `feed_rev` when something last changed that any course may show, and since then
    /// when each course's own data did.
    feed_base_rev: u64,
    feed_course_revs: HashMap<u64, u64>,
    content_rev: u64,
    palette_rev: u64,
    feed_index: std::cell::RefCell<Option<Arc<views::feeds::FeedIndex>>>,
    pub dashboard_cache: std::cell::RefCell<Option<Arc<DashboardDerived>>>,

    // Cross-document full-text search index
    note_request: u64,
    index_query: std::cell::RefCell<IndexQuery>,
    /// The same for the course page's search, which stays in its course.
    course_index_query: std::cell::RefCell<IndexQuery>,
    index_revision: u64,
    index_loading: bool,
    pending_note_edits: HashSet<(u64, u64)>,
    index_epoch: u64,
    pub full_text: full_text::FullTextIndex,
    pub full_text_indexing: bool,

    // "What-If" grade calculator state
    pub what_if_open: bool,
    pub what_if_target: f64,
    pub what_if_overrides: HashMap<(u64, String), f64>,
    pub what_if_edits: HashMap<(u64, String), TextEdit>,

    // Local PDF/slide bookmarks & highlights
    pub annotations: annotations::AnnotationStore,
    pub annotations_drawer_open: bool,

    // Lecturer reusable feedback snippets & active keyboard rubric criterion
    pub lecturer_snippets: lecturer_snippets::SnippetStore,
    pub snippet_form_open: bool,
    pub snippet_label_edit: TextEdit,
    pub snippet_filter: TextEdit,
    pub snippet_body_edit: TextEdit,
    pub lecturer_active_criterion: usize,

    // Built-in flashcard drill modal
    pub flashcard_drill: Option<flashcards::FlashcardDrill>,
}

struct PageGeometry {
    width: f32,
    scale: f32,
    bottoms: Arc<Vec<f32>>,
}

#[derive(Clone, Copy)]
struct NotificationSummary {
    expires: i64,
    revision: u64,
    since: i64,
    announcements: usize,
    read: usize,
    unread: bool,
}

struct CachedImage {
    image: Image,
    bytes: usize,
    used: std::cell::Cell<u64>,
}

impl RustZone {
    fn new(options: cli::CliOptions) -> Self {
        let _span = crate::prof_span!("RustZone::new");
        let state = {
            let _s = crate::prof_span!("cache::AppState::load");
            cache::AppState::load()
        };
        Self::from_state(options, state)
    }

    fn from_state(options: cli::CliOptions, state: cache::AppState) -> Self {
        let _span = crate::prof_span!("RustZone::from_state");
        {
            let _s = crate::prof_span!("theme::load_with_overrides");
            theme::apply(theme::Theme::load_with_overrides(
                state.theme_override.as_deref(),
                state.ui_font_override.as_deref(),
                state.ui_font_size,
            ));
        }
        let downloads = cache::DownloadManifest {
            loading: true,
            ..Default::default()
        };
        let (tx_msg, rx_msg) = async_channel::unbounded();
        let available_themes = Vec::new();
        let has_cookie = options.cookie.is_file();
        let has_saved_credentials = false;
        let keyring_available = cfg!(not(target_os = "linux"));
        let first_run_onboarding = !state.onboarded && !has_cookie;

        let mut app = Self {
            context_menu: None,
            context_opens: 0,
            tx_msg,
            rx_msg,
            waker: None,
            pull_refresh_armed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            scroll_memory: Arc::new(Mutex::new(ScrollMemory::default())),
            image_cache: None,
            app_icons: Default::default(),
            decoded_images: HashMap::new(),
            image_clock: Default::default(),
            notification_cache: Default::default(),
            pending_image_decodes: HashSet::new(),
            cookie_file: options.cookie,
            client: None,
            lecturer: lecturer::Studio::default(),
            courses: Vec::new(),
            visible_courses_cache: Vec::new(),
            images: HashMap::new(),
            year: None,
            view: View::Courses,
            ui_zoom: zoom::UiZoom::new(state.ui_zoom),
            zoom_slider_draft: None,
            preview_display: Arc::new(Mutex::new((1080.0, 1.0))),
            course: None,
            course_tab: CourseTab::Activity,
            last_student_tab: CourseTab::Activity,
            last_teaching_tab: lecturer_manage::ManageTab::Create,
            back_history: Vec::new(),
            forward_history: Vec::new(),
            toc: None,
            content_cache: HashMap::new(),
            news_cache: HashMap::new(),
            activity_cache: HashMap::new(),
            grades_cache: HashMap::new(),
            grade_schemes: HashMap::new(),
            calendars: Default::default(),
            account: Default::default(),
            receipts: Vec::new(),
            receipts_checking: HashSet::new(),
            upload_facts: HashMap::new(),
            deadlines_cache: HashMap::new(),
            course_month_offset: 0,
            course_calendar_day: None,
            cal_month_offset: 0,
            cal_selected_day: None,
            reader: None,
            doc_preview: None,
            page_worker: None,
            assessment_load_progress: None,
            assignment: None,
            quiz: None,
            quiz_writes: Default::default(),
            quiz_pending: Default::default(),
            quiz_failed: Default::default(),
            quiz_save_revision: 0,
            quiz_text_edit: Vec::new(),
            quiz_picker: None,
            course_tools: Default::default(),
            course_quizzes: HashMap::new(),
            fetches: fetch::Queue::default(),
            course_quizzes_loading: HashSet::new(),
            reader_history: Vec::new(),
            reader_forward: Vec::new(),
            lightbox_image: None,
            reader_order: Default::default(),
            image_order: Default::default(),
            preview_order: Default::default(),
            page_cache: HashMap::new(),
            module_banners: HashMap::new(),
            page_images: HashMap::new(),
            rows: Vec::new(),
            expanded: HashSet::new(),
            downloading: HashSet::new(),
            read_sending: false,
            inspector_read: None,
            selected_index: 0,
            state,
            downloads,
            reader_gen: Default::default(),
            navigation: 1,
            initial_course: options.initial_course,
            initial_page: options.initial_page,
            module: None,
            content_pane: ContentPane::Topics,
            pane_drag: layout::PaneDragState::default(),
            content_selected: 0,
            content_preview_zoom: 1.0,
            content_previews: HashMap::new(),
            content_preview_pending: HashSet::new(),
            content_preview_progress: HashMap::new(),
            content_preview_gen: Arc::new(AtomicU64::new(1)),
            content_preview_cancel: None,
            hover_peek: Arc::new(Mutex::new(HoverPeekState::default())),
            prefetch_candidate: None,
            selected_downloads: HashSet::new(),
            resource_filter: None,
            resource_filters_open: false,
            available_kinds: Vec::new(),
            hidden_html_count: 0,
            course_search: Default::default(),
            search_edit: TextEdit::default(),
            searching: false,
            palette_open: false,
            palette_edit: TextEdit::default(),
            palette_selected: 0,
            palette_pointer: None,
            palette_stack: Vec::new(),
            palette_theme_restore: None,
            alt_pressed_at: None,
            alt_hints_visible: false,
            ctrl_held: false,
            mru_entries: Vec::new(),
            mru_switcher_open: false,
            mru_switcher_selected: 0,
            cookie_modal: false,
            cookie_modal_error: None,
            settings_modal: false,
            settings_tab: 0,
            onboarding_open: options.onboarding || first_run_onboarding,
            onboarding_step: 0,
            onboarding_signed_in: has_cookie,
            onboarding_remember_creds: keyring_available,
            onboarding_error: None,
            settings_account_error: None,
            help_open: false,
            help_edit: TextEdit::default(),
            cache_stats: cache::CacheStats::default(),
            clearing_file_cache: false,
            deadline_filter: DeadlineFilter::All,
            notification_limit: 0,
            notification_grades: false,
            notification_done: false,
            news_unread_only: false,
            grade_years_open: HashMap::new(),
            dashboard_files_tab: 0,
            dashboard_filter: None,
            dashboard_filter_open: false,
            dashboard_page: 0,
            deadline_filter_open: false,
            nav_more_open: false,
            deadline_month_offset: 0,
            deadline_day: None,
            show_overdue_deadlines: false,
            show_done_deadlines: false,
            show_other_deadlines: false,
            course_grade_sort: Default::default(),
            expanded_grade: None,
            course_work_tab: 0,
            course_work_all: false,
            expanded_posts: HashSet::new(),
            note_editor: None,
            note_edit: TextEdit::default(),
            assignment_comment_edit: TextEdit::default(),
            inspector_comment_topic: None,
            cred_username_edit: TextEdit::default(),
            cred_password_edit: TextEdit::default(),
            font_override_edit: TextEdit::default(),
            course_sync: None,
            offline_files: Default::default(),
            batch_cancel: None,
            new_topics: HashSet::new(),
            new_announcements: HashSet::new(),
            new_grades: HashSet::new(),
            available_themes,
            available_fonts: Vec::new(),
            font_search_names: Vec::new(),
            font_dropdown_open: false,
            font_cursor: None,
            has_saved_credentials,
            saved_username: None,
            keyring_available,
            auth_in_progress: false,
            auth_cancel: None,
            pending_login_creds: None,
            checking_reauth: false,
            silent_reauth_tried: false,
            loading: true,
            offline: false,
            error: None,
            toast: None,
            transfers: transfer::Transfers::default(),
            status_message: None,
            update_available: None,
            update_dismissed: false,
            update_checking: false,
            update_installing: false,
            update_progress: None,
            update_status: None,
            last_theme_poll: 0.0,
            theme_stamp: theme::ThemeStamp::current(&theme::theme_source_path()),
            started_data_load: false,
            schedule: Default::default(),
            benchmark: options
                .benchmark
                .then(|| std::cell::RefCell::new(startup::Benchmark::new(options.scroll_check))),
            is_demo_scene: false,
            #[cfg(debug_assertions)]
            lecturer_ui: false,
            note_previews: Default::default(),
            notice_cache: Default::default(),
            rich_cache: Default::default(),
            palette_cache: Default::default(),
            content_index: Default::default(),
            data_rev: 1,
            feed_rev: 1,
            feed_base_rev: 1,
            feed_course_revs: Default::default(),
            content_rev: 1,
            palette_rev: 1,
            feed_index: Default::default(),
            dashboard_cache: std::cell::RefCell::new(None),
            note_request: 0,
            index_query: Default::default(),
            course_index_query: Default::default(),
            index_revision: 0,
            index_loading: false,
            pending_note_edits: HashSet::new(),
            index_epoch: 0,
            full_text: full_text::FullTextIndex::default(),
            full_text_indexing: false,
            what_if_open: false,
            what_if_target: 70.0,
            what_if_overrides: HashMap::new(),
            what_if_edits: HashMap::new(),
            annotations: annotations::AnnotationStore::load(),
            annotations_drawer_open: false,
            lecturer_snippets: lecturer_snippets::SnippetStore::load(),
            snippet_form_open: false,
            snippet_label_edit: TextEdit::default(),
            snippet_filter: TextEdit::default(),
            snippet_body_edit: TextEdit::default(),
            lecturer_active_criterion: 0,
            flashcard_drill: None,
        };

        // Load only the lightweight course list immediately for instant frame 1;
        // per-course metadata (TOC, news, activity, grades, deadlines) and credential status
        // are hydrated asynchronously in `setup()` so the Android UI thread never stalls on startup.
        if !options.onboarding
            && let Some(cached) = {
                let _s = crate::prof_span!("cache::load_courses");
                cache::load_courses()
            }
        {
            app.courses = cached;
            if app.year.is_none() {
                app.year = app.courses.iter().filter_map(Course::year).max();
            }
            let _s = crate::prof_span!("rebuild_visible_courses");
            app.rebuild_visible_courses();
        }
        startup::record("initial state");
        app
    }

    pub fn bump_data_rev(&mut self) {
        self.bump_resource_rev(None);
    }
    fn bump_resource_rev(&mut self, resource: Option<fetch::Resource>) {
        if self.bump_revs(resource) {
            self.feed_base_rev = self.feed_rev;
            self.feed_course_revs.clear();
        }
    }

    /// For a change to one course's data and nothing else. `None` is for what has no
    /// `Resource`, such as the quiz list.
    fn bump_course_rev(&mut self, resource: impl Into<Option<fetch::Resource>>, course: u64) {
        if self.bump_revs(resource.into()) {
            self.feed_course_revs.insert(course, self.feed_rev);
        }
    }

    fn course_feed_rev(&self, course: u64) -> u64 {
        let own = self.feed_course_revs.get(&course).copied().unwrap_or(0);
        own.max(self.feed_base_rev)
    }

    /// Returns whether the feeds show this kind of data.
    fn bump_revs(&mut self, resource: Option<fetch::Resource>) -> bool {
        use fetch::Resource::*;
        self.data_rev = self.data_rev.wrapping_add(1);
        let in_feeds = !matches!(resource, Some(Activity | Image));
        if in_feeds {
            self.feed_rev = self.feed_rev.wrapping_add(1);
        }
        if matches!(resource, None | Some(Content | Deadlines | Grades)) {
            self.content_rev = self.content_rev.wrapping_add(1);
        }
        if matches!(resource, None | Some(Content | Deadlines)) {
            self.palette_rev = self.palette_rev.wrapping_add(1);
        }
        in_feeds
    }

    pub fn query(&self) -> &str {
        self.search_edit.text.as_str()
    }

    pub fn palette_query(&self) -> &str {
        self.palette_edit.text.as_str()
    }

    pub fn send_bg(&self, msg: AppMsg) {
        let _ = self.tx_msg.send_blocking(msg);
        if let Some(w) = &self.waker {
            w();
        }
    }

    fn bulk_result<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        apply: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        self.spawn_bulk(move |tx, w| {
            if tx.is_closed() {
                return;
            }
            let value = work();
            let _ = tx.try_send(AppMsg::Ui(Box::new(move |s| apply(s, value))));
            if let Some(w) = w {
                w();
            }
        });
    }
    fn clipboard_paths(&self, apply: impl FnOnce(&mut Self, Vec<PathBuf>) + Send + 'static) {
        #[cfg(target_os = "macos")]
        {
            let paths = platform::paste_files_from_clipboard();
            let _ = self
                .tx_msg
                .try_send(AppMsg::Ui(Box::new(move |s| apply(s, paths))));
            if let Some(w) = &self.waker {
                w();
            }
        }
        #[cfg(not(target_os = "macos"))]
        self.bulk_result(platform::paste_files_from_clipboard, apply);
    }
    pub fn spawn_bg(
        &self,
        f: impl FnOnce(async_channel::Sender<AppMsg>, Option<Waker>) + Send + 'static,
    ) {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            return;
        }
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        static POOL: std::sync::OnceLock<fetch::Pool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| fetch::Pool::new(4))
            .submit(move || f(tx, waker));
    }

    fn spawn_bulk(
        &self,
        f: impl FnOnce(async_channel::Sender<AppMsg>, Option<Waker>) + Send + 'static,
    ) {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            return;
        }
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        static POOL: std::sync::OnceLock<fetch::Pool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| fetch::Pool::new(3))
            .submit(move || f(tx, waker));
    }

    // Dedicated pool for user-initiated single-file downloads so they never wait behind
    // startup hydration, full-text indexing, or batch downloads on `spawn_bulk`.
    fn spawn_download(
        &self,
        f: impl FnOnce(async_channel::Sender<AppMsg>, Option<Waker>) + Send + 'static,
    ) {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            return;
        }
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        static POOL: std::sync::OnceLock<fetch::Pool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| fetch::Pool::io(4))
            .submit(move || f(tx, waker));
    }

    // Keep thread-affine native resources and long interactive waits out of the pool.
    fn spawn_dedicated(
        &self,
        f: impl FnOnce(async_channel::Sender<AppMsg>, Option<Waker>) + Send + 'static,
    ) {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            return;
        }
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || f(tx, waker));
    }

    pub fn push_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn cached_image(&self, path: &PathBuf) -> Option<&Image> {
        let entry = self.decoded_images.get(path)?;
        self.image_clock.set(self.image_clock.get().wrapping_add(1));
        entry.used.set(self.image_clock.get());
        Some(&entry.image)
    }

    pub fn ensure_image_loaded(&mut self, path: PathBuf) {
        let max_logical = if cfg!(target_os = "android") {
            384.0
        } else {
            512.0
        };
        self.ensure_image_loaded_sized(path, max_logical);
    }

    pub fn ensure_course_image_loaded(&mut self, path: PathBuf) {
        let max_logical = if cfg!(target_os = "android") {
            128.0
        } else {
            320.0
        };
        self.ensure_image_loaded_sized(path, max_logical);
    }

    pub fn ensure_avatar_loaded(&mut self, path: PathBuf) {
        self.ensure_image_loaded_sized(path, 96.0);
    }

    fn ensure_image_loaded_sized(&mut self, path: PathBuf, max_logical: f32) {
        if let Some(img) = self.cached_image(&path) {
            if !img.is_ready() || img.size().is_some() || !path.is_file() {
                return;
            }
            // Previous decode failed before the file was ready on disk — retry.
            self.decoded_images.remove(&path);
        }
        if let Some(cache) = &self.image_cache {
            let scale = self
                .preview_display
                .lock()
                .map(|d| d.1.clamp(1.0, 2.0))
                .unwrap_or(2.0);
            // Reserve the worst-case square RGBA raster including its mip chain
            // even while Rune is still decoding the file.
            let bytes = ((max_logical * scale).ceil() as usize).pow(2) * 16 / 3;
            let budget = if cfg!(target_os = "android") { 16 } else { 64 } * 1024 * 1024;
            let max_entries = if cfg!(target_os = "android") { 96 } else { 128 };
            let mut total = self.decoded_images.values().map(|e| e.bytes).sum::<usize>() + bytes;
            while total > budget || self.decoded_images.len() >= max_entries {
                let Some(evict) = self
                    .decoded_images
                    .iter()
                    .min_by_key(|(_, e)| e.used.get())
                    .map(|(p, _)| p.clone())
                else {
                    break;
                };
                self.pending_image_decodes.remove(&evict);
                total -= self.decoded_images.remove(&evict).unwrap().bytes;
            }
            let img = cache.file_scaled(&path, max_logical, scale);
            let bytes = img
                .size()
                .map_or(bytes, |[w, h]| w as usize * h as usize * 16 / 3);
            if !img.is_ready() {
                self.pending_image_decodes.insert(path.clone());
            }
            self.image_clock.set(self.image_clock.get().wrapping_add(1));
            self.decoded_images.insert(
                path,
                CachedImage {
                    image: img,
                    bytes,
                    used: self.image_clock.clone(),
                },
            );
        }
    }

    fn hydrate_courses_from_disk(&self, course_ids: Vec<u64>, mark_fresh: bool) {
        if course_ids.is_empty() {
            return;
        }
        self.spawn_bulk(move |tx, waker| {
            prof::set_thread_name("hydrate-coordinator");
            let _span = crate::prof_span!("hydrate_courses_from_disk");
            let now = std::time::SystemTime::now();
            let is_fresh = |mtime: Option<std::time::SystemTime>, secs: u64| {
                mtime
                    .and_then(|t| now.duration_since(t).ok())
                    .is_some_and(|d| d.as_secs() < secs)
            };
            let max_workers = if cfg!(target_os = "android") { 2 } else { 4 };
            let workers = course_ids.len().clamp(1, max_workers);
            let chunk_size = course_ids.len().div_ceil(workers);
            let partials: Vec<CachedCourseHydration> = std::thread::scope(|s| {
                let handles: Vec<_> = course_ids
                    .chunks(chunk_size)
                    .map(|chunk| {
                        s.spawn(move || {
                            prof::set_thread_name("hydrate-worker");
                            let _span = crate::prof_span!("hydrate_chunk");
                            let mut h = CachedCourseHydration {
                                images: HashMap::new(),
                                content: HashMap::new(),
                                news: HashMap::new(),
                                activity: HashMap::new(),
                                grades: HashMap::new(),
                                schemes: HashMap::new(),
                                deadlines: HashMap::new(),
                                fresh: HashSet::new(),
                            };
                            for &cid in chunk {
                                if let Some((img, mtime)) =
                                    cache::cached_course_image_with_mtime(cid)
                                {
                                    if mark_fresh && is_fresh(mtime, 86400) {
                                        h.fresh.insert((cid, fetch::Resource::Image));
                                    }
                                    h.images.insert(cid, img);
                                }
                                if let Some((toc, mtime)) = cache::load_toc_with_mtime(cid) {
                                    if mark_fresh && is_fresh(mtime, 3600) {
                                        h.fresh.insert((cid, fetch::Resource::Content));
                                    }
                                    h.content.insert(cid, Arc::new(toc));
                                }
                                if let Some((news, mtime)) = cache::load_news_with_mtime(cid) {
                                    if mark_fresh && is_fresh(mtime, 600) {
                                        h.fresh.insert((cid, fetch::Resource::News));
                                    }
                                    h.news.insert(cid, news);
                                }
                                if let Some(act) = cache::load_activity_feed(cid) {
                                    if mark_fresh
                                        && api::cache_fresh(
                                            &cache::cache_dir()
                                                .join("meta")
                                                .join(format!("activity-{cid}.json")),
                                            600,
                                        )
                                        && act
                                            .iter()
                                            .filter_map(|p| p.author_image.as_ref())
                                            .all(|p| p.is_file())
                                    {
                                        h.fresh.insert((cid, fetch::Resource::Activity));
                                    }
                                    h.activity.insert(cid, act);
                                }
                                if let Some((grades, mtime)) = cache::load_grades_with_mtime(cid) {
                                    if let Some(scheme) = account::load_grade_scheme(cid) {
                                        h.schemes.insert(cid, scheme);
                                    }
                                    if mark_fresh
                                        && is_fresh(mtime, 1800)
                                        && account::knows_grade_scheme(cid)
                                    {
                                        h.fresh.insert((cid, fetch::Resource::Grades));
                                    }
                                    h.grades.insert(cid, grades);
                                }
                                if let Some((deadlines, mtime)) =
                                    cache::load_deadlines_with_mtime(cid)
                                {
                                    if mark_fresh && is_fresh(mtime, 600) {
                                        h.fresh.insert((cid, fetch::Resource::Deadlines));
                                    }
                                    h.deadlines.insert(cid, deadlines);
                                }
                            }
                            h
                        })
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            let mut hydration = CachedCourseHydration {
                images: HashMap::new(),
                content: HashMap::new(),
                news: HashMap::new(),
                activity: HashMap::new(),
                grades: HashMap::new(),
                schemes: HashMap::new(),
                deadlines: HashMap::new(),
                fresh: HashSet::new(),
            };
            for part in partials {
                hydration.images.extend(part.images);
                hydration.content.extend(part.content);
                hydration.news.extend(part.news);
                hydration.activity.extend(part.activity);
                hydration.grades.extend(part.grades);
                hydration.schemes.extend(part.schemes);
                hydration.deadlines.extend(part.deadlines);
                hydration.fresh.extend(part.fresh);
            }
            let _ = tx.send_blocking(AppMsg::StartupHydrated(hydration));
            if let Some(w) = &waker {
                w();
            }
        });
    }

    fn setup(&mut self, waker: Waker) {
        let _span = crate::prof_span!("RustZone::setup");
        self.waker = Some(waker.clone());
        #[cfg(target_os = "android")]
        android_bridge::register_trim(self.tx_msg.clone(), waker.clone());
        let images = Arc::new(ImageCache::new(waker));
        preview::register_image_cache(&images);
        self.image_cache = Some(images);
        if !self.is_demo_scene && !self.started_data_load {
            self.started_data_load = true;
            startup::record("setup");
            // Prioritize visible course hydration before background font warming.
            let active: Vec<u64> = self.visible_courses_cache.iter().map(|c| c.id).collect();
            if active.is_empty() {
                self.fetches.awaiting_cache = false;
            } else {
                self.fetches.awaiting_cache = true;
                self.hydrate_courses_from_disk(active, true);
                self.hydrate_account();
            }
            self.fetches.startup = true;
            self.load_calendars();
            self.index_loading = true;
            self.spawn_bulk(|tx, w| {
                let _s = crate::prof_span!("DownloadManifest::load");
                let downloads = cache::DownloadManifest::load();
                let offline = offline::OfflineFiles::load();
                let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| s.offline_files = offline)));
                let _ = tx.send_blocking(AppMsg::StartupDownloads(downloads));
                if let Some(w) = w {
                    w();
                }
            });
            self.spawn_bulk(|tx, w| {
                let _s = crate::prof_span!("study_stores::load");

                let full_text = full_text::FullTextIndex::load();
                let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                    s.index_loading = false;
                    let edits = std::mem::take(&mut s.pending_note_edits);
                    if s.index_epoch == 0 && (!full_text.is_empty() || !edits.is_empty()) {
                        let mut full_text = full_text;
                        for &(cid, tid) in &edits {
                            full_text.upsert_note(cid, tid, "", "");
                        }
                        s.index_revision += 1;
                        s.full_text.merge_loaded(full_text);
                        if !edits.is_empty() {
                            s.full_text.save();
                        }
                        s.bump_data_rev();
                    }
                })));
                if let Some(w) = w {
                    w();
                }
            });
            #[cfg(target_os = "linux")]
            self.spawn_bulk(|tx, w| {
                let available = {
                    let _s = crate::prof_span!("auth::keyring_available");
                    auth::keyring_available()
                };
                let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                    s.keyring_available = available;
                    if available && s.onboarding_open {
                        s.onboarding_remember_creds = true;
                    }
                })));
                {
                    let _s = crate::prof_span!("theme::resolve_system_fonts");
                    theme::resolve_system_fonts();
                }
                let _ = tx.send_blocking(AppMsg::SystemFontsReady);
                if let Some(w) = w {
                    w();
                }
            });
            if self.onboarding_open {
                self.spawn_bulk(move |tx, w| {
                    let _s = crate::prof_span!("startup_onboarding_probe");
                    let _ = tx.send_blocking(AppMsg::StartupThemes(theme::available_themes()));
                    if let Some(w) = &w {
                        w();
                    }

                    let _ =
                        tx.send_blocking(AppMsg::StartupCredentials(auth::has_saved_credentials()));
                    if let Some(w) = w {
                        w();
                    }
                });
            }
            self.spawn_bulk(|_, _| {
                cache::sweep_stale_temp_files();
            });
            self.refresh();
            if self.state.auto_update_check {
                self.check_for_updates(false);
            }
        } else {
            let paths: Vec<PathBuf> = self.images.values().cloned().collect();
            for p in paths {
                self.ensure_course_image_loaded(p);
            }
        }
    }

    pub fn check_for_updates(&mut self, manual: bool) {
        if updater::updates_managed_by_package() || self.update_checking || self.update_installing {
            return;
        }
        self.update_checking = true;
        if manual {
            self.update_status = Some("Checking for updates…".into());
        }
        self.spawn_bulk(move |tx, waker| {
            let result = updater::check_for_update(manual).map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(AppMsg::UpdateChecked { manual, result });
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub fn install_available_update(&mut self) {
        let Some(info) = self.update_available.clone() else {
            return;
        };
        if self.update_installing {
            return;
        }
        self.update_installing = true;
        self.update_progress = Some(updater::UpdateProgress {
            stage: format!("Preparing v{}…", info.version),
            downloaded: 0,
            total: (info.asset_size > 0).then_some(info.asset_size),
            fraction: Some(0.02),
        });
        self.update_status = Some(format!("Downloading RustZone v{}…", info.version));
        self.spawn_dedicated(move |tx, waker| {
            let result = updater::download_and_install_with_progress(&info, |progress| {
                let _ = tx.send_blocking(AppMsg::UpdateProgress(progress));
                if let Some(w) = &waker {
                    w();
                }
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(AppMsg::UpdateInstallFinished(result));
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub fn toggle_auto_update_check(&mut self) {
        self.state.auto_update_check = !self.state.auto_update_check;
        self.state.save();
    }

    fn session_pending(&self) -> bool {
        self.checking_reauth || self.auth_in_progress || self.fetches.listing || self.loading
    }

    fn session_progress_label(&self) -> &str {
        if self.checking_reauth {
            "Checking sign-in…"
        } else if self.auth_in_progress {
            self.status_message.as_deref().unwrap_or("Signing in…")
        } else {
            "Loading courses…"
        }
    }

    pub fn refresh(&mut self) {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            self.push_toast("Lecturer UI preview — live requests are disabled");
            return;
        }
        self.refresh_calendars(true);
        if self.checking_reauth
            || self.auth_in_progress
            || self.fetches.listing
            || self.fetches.refreshing
        {
            return;
        }
        self.fetches.listing = true;
        self.loading = true;
        self.error = None;
        let cookie_file = self.cookie_file.clone();
        let previous = self.client.clone();
        let startup = self.fetches.startup;
        self.spawn_bg(move |tx, waker| {
            let send = |m: AppMsg| {
                let _ = tx.send_blocking(m);
                if let Some(w) = &waker {
                    w();
                }
            };
            match Client::connect_reusing(&cookie_file, previous) {
                Ok(client) => std::thread::scope(|scope| {
                    if startup {
                        client.warm_connections();
                        if let Some(uid) = client.startup_uid() {
                            let early = client.clone();
                            send(AppMsg::Ui(Box::new(move |s| {
                                // Use a cookie-bound hint only to start read-only course fetches.
                                // Identity and access still come from the live responses below.
                                if s.fetches.listing && s.state.read_user == Some(uid) {
                                    s.fetches.startup_client = Some(early);
                                    s.start_cached_fetches();
                                }
                            })));
                        }
                    }
                    let user = scope.spawn(|| client.whoami_user_id());
                    let courses = client.courses();
                    let user = user.join().unwrap_or(None);
                    match courses {
                        Ok(courses) => {
                            if tx.is_closed() {
                                return;
                            }
                            client.save_hint(user);
                            cache::save_courses(&courses);
                            send(AppMsg::CoursesLoaded(client.clone(), courses, user));
                        }
                        Err(e) => send(AppMsg::Error(e.to_string())),
                    }
                }),
                Err(e) => send(AppMsg::Error(e.to_string())),
            }
        });
    }

    pub fn start_browser_login(&mut self, silent: bool) {
        let options = if silent {
            auth::LoginOptions::silent()
        } else {
            auth::LoginOptions::interactive()
        };
        self.start_browser_login_with_options(options, false);
    }

    pub fn start_browser_login_fresh(&mut self) {
        let mut options = auth::LoginOptions::interactive();
        options.use_saved_credentials = false;
        self.pending_login_creds = None;
        self.start_browser_login_with_options(options, false);
    }

    pub fn start_browser_login_with_options(
        &mut self,
        mut options: auth::LoginOptions,
        from_credentials_form: bool,
    ) {
        if self.auth_in_progress {
            return;
        }
        let silent = options.silent;
        let saved_username = options
            .credentials_override
            .as_ref()
            .map(|c| c.username.clone());
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        options.cancel = Some(cancel.clone());
        self.auth_cancel = Some(cancel);
        self.auth_in_progress = true;
        self.cookie_modal_error = None;
        self.onboarding_error = None;
        self.settings_account_error = None;
        self.status_message = Some(if silent {
            "Signing in automatically…".into()
        } else if from_credentials_form {
            "Signing in with your credentials…".into()
        } else {
            "Opening sign-in browser…".into()
        });
        if cfg!(test) {
            return; // Tests must never open a browser.
        }
        let cookie_file = self.cookie_file.clone();
        self.spawn_dedicated(move |tx, waker| {
            let (mfa_tx, mfa_waker) = (tx.clone(), waker.clone());
            options.on_mfa = Some(Arc::new(move |code: &str| {
                let message = if code.is_empty() {
                    "Approve the sign-in in Microsoft Authenticator".to_owned()
                } else {
                    format!("Enter {code} in Microsoft Authenticator to sign in")
                };
                let _ = mfa_tx.try_send(AppMsg::Ui(Box::new(move |s| {
                    let cancelled = s
                        .auth_cancel
                        .as_ref()
                        .is_none_or(|c| c.load(std::sync::atomic::Ordering::Relaxed));
                    if s.auth_in_progress && !cancelled {
                        s.status_message = Some(message);
                    }
                })));
                if let Some(w) = &mfa_waker {
                    w();
                }
            }));
            let res =
                auth::browser_login_with_options(&cookie_file, options).map_err(|e| e.to_string());
            let _ = tx.send_blocking(AppMsg::AuthFinished {
                silent,
                from_credentials_form,
                saved_username,
                result: res,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn cancel_browser_login(&mut self) {
        if let Some(cancel) = &self.auth_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            self.status_message = Some("Cancelling sign-in…".into());
        }
    }

    pub fn reload_theme(&mut self) {
        self.theme_stamp = theme::ThemeStamp::current(&theme::theme_source_path());
        theme::apply_animated(theme::Theme::load_with_overrides(
            self.state.theme_override.as_deref(),
            self.state.ui_font_override.as_deref(),
            self.state.ui_font_size,
        ));
    }

    pub fn open_onboarding(&mut self) {
        self.spawn_bg(|tx, w| {
            let _ = tx.send_blocking(AppMsg::StartupThemes(theme::available_themes()));
            let _ = tx.send_blocking(AppMsg::StartupCredentials(auth::has_saved_credentials()));
            if let Some(w) = w {
                w();
            }
        });
        self.onboarding_signed_in = self.client.is_some() || self.cookie_file.is_file();
        self.onboarding_step = 0;
        self.onboarding_error = None;
        self.onboarding_open = true;
        self.settings_modal = false;
        self.palette_open = false;
        self.cookie_modal = false;
        self.help_open = false;
    }

    pub fn finish_onboarding(&mut self) {
        self.onboarding_open = false;
        self.state.onboarded = true;
        self.state.save();
        self.push_toast("Welcome to RustZone");
        self.refresh();
    }

    pub fn submit_onboarding_login(&mut self) {
        let user = self.cred_username_edit.text.trim().to_owned();
        let pass = self.cred_password_edit.text.clone();
        if user.is_empty() || pass.is_empty() {
            self.onboarding_error = Some("Enter both username and password.".into());
            return;
        }
        let creds = auth::SavedCredentials {
            username: user,
            password: pass,
        };
        let persist = self.onboarding_remember_creds && self.keyring_available && instance::dmu();
        self.pending_login_creds = Some((creds.clone(), persist));
        let options = auth::LoginOptions {
            silent: false,
            credentials_override: Some(creds),
            use_saved_credentials: false,
            persist_override: persist,
            cancel: None,
            on_mfa: None,
        };
        self.start_browser_login_with_options(options, true);
    }

    pub fn open_settings(&mut self) {
        self.zoom_slider_draft = None;
        self.font_dropdown_open = false;
        self.font_override_edit.clear();
        self.settings_modal = true;
        self.palette_open = false;
        self.cookie_modal = false;
        self.help_open = false;
        let need_fonts = self.available_fonts.is_empty();
        self.spawn_bg(move |tx, waker| {
            let themes = theme::available_themes();
            let fonts = if need_fonts {
                Some(theme::available_fonts())
            } else {
                None
            };
            let cache_stats = cache::cache_stats();
            let saved_username = auth::saved_username();
            #[cfg(target_os = "macos")]
            let has_saved_credentials = auth::has_saved_credentials();
            #[cfg(not(target_os = "macos"))]
            let has_saved_credentials = saved_username.is_some();
            let _ = tx.send_blocking(AppMsg::SettingsInfoLoaded {
                themes,
                fonts,
                cache_stats,
                has_saved_credentials,
                saved_username,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn set_theme_override(&mut self, name: Option<String>) {
        self.state.theme_override = name;
        self.state.save();
        self.reload_theme();
    }

    pub fn set_ui_font_override(&mut self, font: Option<String>) {
        let cleaned = font.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        self.font_dropdown_open = false;
        self.font_override_edit.clear();
        self.state.ui_font_override = cleaned;
        self.state.save();
        self.reload_theme();
    }

    pub fn apply_custom_font_override(&mut self) {
        let text = self.font_override_edit.text.trim().to_owned();
        if text.is_empty() {
            self.set_ui_font_override(None);
            self.push_toast("Reset interface font to system default");
        } else {
            self.set_ui_font_override(Some(text.clone()));
            self.push_toast(format!("Interface font set to {text}"));
        }
    }

    pub fn adjust_ui_font_size(&mut self, delta: f32) {
        let cur = self.state.ui_font_size.unwrap_or(palette().font_size);
        let next = (cur + delta).clamp(11.0, 22.0);
        self.state.ui_font_size = Some(next);
        self.state.save();
        self.reload_theme();
    }

    pub fn reset_ui_font_size(&mut self) {
        self.state.ui_font_size = None;
        self.state.save();
        self.reload_theme();
    }

    pub fn save_dmu_credentials(&mut self) {
        let user = self.cred_username_edit.text.trim().to_owned();
        let pass = self.cred_password_edit.text.clone();
        if user.is_empty() || pass.is_empty() {
            self.settings_account_error = Some("Enter both username and password.".into());
            return;
        }
        let creds = auth::SavedCredentials {
            username: user,
            password: pass,
        };
        let persist = self.keyring_available && instance::dmu();
        let silent = auth::has_saved_profile();
        self.pending_login_creds = Some((creds.clone(), persist));
        let options = auth::LoginOptions {
            silent,
            credentials_override: Some(creds),
            use_saved_credentials: false,
            persist_override: persist,
            cancel: None,
            on_mfa: None,
        };
        self.start_browser_login_with_options(options, true);
    }

    pub fn clear_dmu_credentials(&mut self) {
        self.spawn_bg(|tx, w| {
            let _ = tx.send_blocking(AppMsg::CredentialsCleared(
                auth::clear_credentials().map_err(|e| e.to_string()),
            ));
            if let Some(w) = w {
                w()
            }
        });
    }
    fn credentials_cleared(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.has_saved_credentials = false;
                self.saved_username = None;
                self.cred_username_edit.clear();
                self.cred_password_edit.clear();
                self.settings_account_error = None;
                self.push_toast("Cleared saved DMU credentials");
            }
            Err(e) => self.push_toast(format!("Could not clear credentials: {e}")),
        }
    }

    fn reset_session(&mut self) {
        if let Some(c) = &self.client {
            c.cancel_prefetch();
        }
        self.cancel_browser_login();
        self.cancel_course_offline_sync();
        // Its last message goes to the channel dropped below.
        self.course_sync = None;
        self.cancel_batch_download();
        if let Some(p) = &self.doc_preview {
            p.active_render_gen.store(0, Ordering::Relaxed);
            p.download_cancel.store(true, Ordering::Release);
        }
        // Each session owns a fresh channel. Dropping the receiver rejects all late results.
        let cookie = self.cookie_file.clone();
        let waker = self.waker.clone();
        let image_cache = self.image_cache.take();
        let available_themes = std::mem::take(&mut self.available_themes);
        let available_fonts = std::mem::take(&mut self.available_fonts);
        let keyring_available = self.keyring_available;
        // These belong to the device, not to the account.
        let calendars = std::mem::take(&mut self.calendars);
        self.reader_gen.fetch_add(1, Ordering::Relaxed);
        self.clear_inline_previews();
        let preferences = cache::AppState {
            theme_override: self.state.theme_override.clone(),
            ui_font_override: self.state.ui_font_override.clone(),
            ui_font_size: self.state.ui_font_size,
            ui_zoom: self.state.ui_zoom,
            preview_cache_limit_mb: self.state.preview_cache_limit_mb,
            notifications_enabled: self.state.notifications_enabled,
            background_checks: self.state.background_checks,
            reminder_hours: self.state.reminder_hours.clone(),
            auto_update_check: self.state.auto_update_check,
            ..Default::default()
        };
        *self = Self::from_state(
            cli::CliOptions {
                cookie,
                initial_course: None,
                initial_page: None,
                benchmark: false,
                scroll_check: false,
                onboarding: true,
            },
            preferences,
        );
        self.image_cache = image_cache;
        self.restore_calendars(calendars);
        self.available_themes = available_themes;
        self.available_fonts = available_fonts;
        self.keyring_available = keyring_available;
        self.onboarding_remember_creds = keyring_available;
        self.started_data_load = true;
        self.waker = waker;
        if self.available_themes.is_empty() {
            self.spawn_bulk(|tx, w| {
                let _ = tx.send_blocking(AppMsg::StartupThemes(theme::available_themes()));
                if let Some(w) = w {
                    w();
                }
            });
        }
        #[cfg(target_os = "android")]
        if let Some(w) = self.waker.clone() {
            android_bridge::register_trim(self.tx_msg.clone(), w);
        }
        self.client = None;
        self.offline = true;
        self.has_saved_credentials = false;
        self.saved_username = None;
        self.onboarding_signed_in = false;
        self.pending_login_creds = None;
        self.cred_username_edit.clear();
        self.cred_password_edit.clear();
        self.settings_account_error = None;
        self.cookie_modal_error = None;
        self.onboarding_error = None;
        self.error = None;
        self.silent_reauth_tried = true;
        self.settings_modal = false;
        self.downloads.loading = false;
    }
    pub fn sign_out(&mut self) {
        self.reset_session();
        self.auth_in_progress = true;
        let cookie_file = self.cookie_file.clone();
        self.spawn_dedicated(move |tx, waker| {
            let _login = auth::LOGIN_IO.lock().unwrap_or_else(|e| e.into_inner());
            let cookie = std::fs::remove_file(&cookie_file).or_else(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            });
            alerts::forget();
            account::forget();
            let result = cookie
                .map_err(anyhow::Error::from)
                .and(auth::clear_saved_profile())
                .and(auth::clear_credentials());
            let _ = tx.try_send(AppMsg::Ui(Box::new(move |s| {
                s.auth_in_progress = false;
                if let Err(e) = result {
                    s.push_toast(format!("Sign-out cleanup failed: {e}"));
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
        self.push_toast("Signed out of LearningZone");
    }

    pub fn paste_cookie_from_clipboard(&mut self) {
        if self.auth_in_progress {
            return;
        }
        let bytes = rune::clipboard::clipboard_read_format("text/plain;charset=utf-8")
            .or_else(|| rune::clipboard::clipboard_read_format("text/plain"));
        let Some(raw) = bytes.and_then(|b| String::from_utf8(b).ok()) else {
            self.cookie_modal_error = Some("Clipboard does not contain text.".into());
            return;
        };
        if raw.trim().is_empty() {
            self.cookie_modal_error = Some("Clipboard is empty.".into());
            return;
        }
        let cookie = match cache::clean_cookie(&raw) {
            Ok(cookie) => cookie.to_owned(),
            Err(e) => {
                self.cookie_modal_error = Some(e.to_string());
                return;
            }
        };
        self.cookie_modal_error = None;
        self.push_toast("Checking cookie…");
        let cookie_file = self.cookie_file.clone();
        self.spawn_bg(move |tx, waker| {
            let live = auth::verify_cookie_live(&cookie);
            // Saved here, not on the worker: signing out drops this message, so a check that
            // finishes late cannot bring the session back.
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                if s.auth_in_progress {
                    return;
                }
                if !live {
                    s.cookie_modal_error = Some(
                        "LearningZone did not accept that cookie. Check your connection, or copy a fresh one."
                            .into(),
                    );
                    return;
                }
                match cache::save_cookie_atomic(&cookie_file, &cookie) {
                    Ok(()) => {
                        s.cookie_modal = false;
                        s.cookie_modal_error = None;
                        s.push_toast("Session cookie saved. Refreshing…");
                        s.refresh();
                    }
                    Err(e) => {
                        s.cookie_modal_error = Some(format!("Could not save cookie: {e}"));
                    }
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }

    fn destination(&self) -> Destination {
        if self.view == View::Course {
            if let Some(course) = &self.course {
                return Destination::Course(course.id, self.course_tab);
            }
            return Destination::Page(View::Courses);
        }
        Destination::Page(self.view)
    }

    fn record_departure(&mut self, previous: Destination) {
        if previous != self.destination() {
            self.forward_history.clear();
            self.back_history.push(previous);
            if self.back_history.len() > 50 {
                self.back_history.remove(0);
            }
        }
    }

    pub fn record_mru(&mut self, entry: MruEntry) {
        self.mru_entries.retain(|e| e.target != entry.target);
        self.mru_entries.insert(0, entry);
        self.mru_entries.truncate(16);
    }

    pub fn activate_mru(&mut self, target: MruTarget) {
        self.mru_switcher_open = false;
        self.mru_switcher_selected = 0;
        match target {
            MruTarget::View(v) => self.set_view(v),
            MruTarget::Course(id) => {
                if let Some(c) = self.courses.iter().find(|c| c.id == id).cloned() {
                    self.open_course(c);
                }
            }
            MruTarget::Topic(cid, tid) => self.jump_to_topic(cid, tid),
            MruTarget::Assignment(cid, fid) => self.open_assignment(cid, fid, None),
            MruTarget::Quiz(cid, qid) => self.open_quiz(cid, qid),
        }
    }

    pub fn set_view(&mut self, view: View) {
        let previous = self.destination();
        self.show_view(view);
        self.record_departure(previous);
    }

    fn show_view(&mut self, view: View) {
        if let Some(c) = &self.client {
            c.cancel_prefetch();
        }
        if view != View::Course {
            self.course_tools.reset();
            self.course = None;
            let (title, subtitle) = match view {
                View::Courses => ("Courses", "All enrolled modules"),
                View::Deadlines => ("Deadlines", "Upcoming assignments & quizzes"),
                View::Announcements => ("Announcements", "Course news feed"),
                View::Grades => ("Grades", "All grades overview"),
                View::Calendar => ("Calendar", "Deadlines, events and your own calendars"),
                View::Course => ("Course", ""),
            };
            self.record_mru(MruEntry {
                target: MruTarget::View(view),
                title: title.into(),
                subtitle: subtitle.into(),
                badge: "View",
            });
        }
        self.view = view;
        self.reader = None;
        self.close_doc_preview();
        self.clear_inline_previews();
        self.assignment = None;
        self.quiz = None;
        self.lightbox_image = None;
        self.searching = false;
        self.search_edit.clear();
        self.selected_index = 0;
        if view == View::Grades {
            self.fetch_all_grades();
        }
        if view == View::Courses {
            self.rebuild_visible_courses();
        }
    }

    pub fn home(&mut self) {
        self.back_history.clear();
        self.forward_history.clear();
        self.show_view(View::Courses);
    }

    fn can_restore_destination(&self, target: Destination) -> bool {
        if self.destination() == target {
            return false;
        }
        match target {
            Destination::Page(_) => true,
            Destination::Course(id, tab) => {
                (!matches!(tab, CourseTab::Teaching(_)) || self.has_teaching_access(id))
                    && self.courses.iter().any(|c| c.id == id)
            }
        }
    }

    pub(crate) fn can_navigate_back(&self) -> bool {
        self.doc_preview.is_some()
            || self.reader.is_some()
            || self.quiz.is_some()
            || self.assignment.is_some()
            || self.view != View::Courses
            || self
                .back_history
                .iter()
                .any(|&target| self.can_restore_destination(target))
    }

    pub(crate) fn can_navigate_forward(&self) -> bool {
        self.forward_history
            .iter()
            .any(|&target| self.can_restore_destination(target))
    }

    /// Dismiss nested views before stepping through page and course history.
    pub fn navigate_back(&mut self) {
        if self.doc_preview.is_some() {
            let parent = self
                .doc_preview
                .as_mut()
                .and_then(|p| p.archive_parent.take());
            self.close_doc_preview();
            if let Some((archive, _, _)) = parent {
                self.navigation += 1;
                self.doc_preview = Some(*archive);
            } else if self.reader.is_none() && self.view == View::Course {
                self.ensure_content_preview_for_selected();
            }
        } else if self.reader.is_some() {
            self.close_reader();
            if self.view == View::Course {
                self.ensure_content_preview_for_selected();
            }
        } else if let Some(quiz) = self.quiz.as_mut().filter(|q| q.submit_card_open()) {
            quiz.dismiss_submit_card();
        } else if self
            .quiz
            .as_ref()
            .is_some_and(|q| q.attempt_result.is_some())
        {
            self.close_quiz_attempt_result();
        } else if self.quiz.is_some() {
            self.close_quiz();
        } else if self.assignment.is_some() {
            self.close_assignment();
        } else if self.view == View::Course
            && self.course_tab == CourseTab::Content
            && self.lecturer.content_mode != lecturer::ContentMode::Browse
        {
            if self.lecturer.content_mode == lecturer::ContentMode::Create
                && self.lecturer.kind == lecturer::Kind::Quiz
                && self.quiz_navigate_back()
            {
                return;
            }
            self.return_to_content();
        } else if self.course_search.files_return.is_some() && self.course_search_visible() {
            // A Files link entered the entire module path in one step.
            self.step_back_in_history();
        } else if self.course_search_visible() && !self.course_search.edit.text.is_empty() {
            self.course_search.edit.clear();
            self.content_selected = 0;
        } else if self.view == View::Course
            && self.course_tab == CourseTab::Content
            && let Some(id) = self.module
        {
            self.parent_module(id);
        } else if self.view == View::Course && self.lecturer_navigate_back() {
            // Handled nested lecturer subpage navigation.
        } else if self.view == View::Course
            && self.course_tab == CourseTab::Tools
            && self.tool_back()
        {
            // Handled nested course tool navigation.
        } else {
            self.step_back_in_history();
        }
    }

    fn step_back_in_history(&mut self) {
        let previous = self.destination();
        while let Some(target) = self.back_history.pop() {
            if self.restore_destination(target) {
                self.forward_history.push(previous);
                return;
            }
        }
        if self.view != View::Courses {
            self.show_view(View::Courses);
            self.forward_history.push(previous);
        }
    }

    pub(crate) fn navigate_forward(&mut self) {
        let previous = self.destination();
        while let Some(target) = self.forward_history.pop() {
            if self.restore_destination(target) {
                self.back_history.push(previous);
                return;
            }
        }
    }

    fn restore_destination(&mut self, target: Destination) -> bool {
        if self.destination() == target {
            return false;
        }
        match target {
            Destination::Page(view) => self.show_view(view),
            Destination::Course(id, tab) => {
                if matches!(tab, CourseTab::Teaching(_)) && !self.has_teaching_access(id) {
                    return false;
                }
                if self.view != View::Course || self.course.as_ref().map(|c| c.id) != Some(id) {
                    let Some(course) = self.courses.iter().find(|c| c.id == id).cloned() else {
                        return false;
                    };
                    self.show_course(course, tab);
                } else if self.course_tab != tab {
                    self.set_course_tab_inner(tab, false);
                }
            }
        }
        self.destination() == target
    }

    fn quiz_navigate_back(&mut self) -> bool {
        if self.lecturer.quiz.preview {
            self.lecturer.quiz.preview = false;
            return true;
        }
        if self.lecturer.quiz.show_options {
            self.lecturer.quiz.show_options = false;
            return true;
        }
        if self.lecturer.quiz.editor.is_some() {
            self.lecturer.quiz.editor = None;
            return true;
        }
        if self.lecturer.quiz.picking && !self.lecturer.questions.is_empty() {
            self.lecturer.quiz.picking = false;
            return true;
        }
        if self.lecturer.quiz.pane != author_quiz::QuizPane::Details {
            self.lecturer.quiz.pane = author_quiz::QuizPane::Details;
            self.lecturer.quiz.picking = false;
            return true;
        }
        false
    }

    fn lecturer_navigate_back(&mut self) -> bool {
        let CourseTab::Teaching(tab) = self.course_tab else {
            return false;
        };
        match tab {
            lecturer_manage::ManageTab::Marking => {
                if self.lecturer.manage.selected_entry.is_some() {
                    if !self.lecturer.manage.loading {
                        if self.lecturer.manage.marking_dirty() {
                            self.lecturer.manage.error =
                                Some("Save or discard your feedback first.".into());
                        } else {
                            self.lecturer.manage.selected_entry = None;
                            self.lecturer.active_dropdown = None;
                        }
                    }
                    return true;
                }
                if self.lecturer.manage.folder.is_some() {
                    if !self.lecturer.manage.loading {
                        if self.lecturer.manage.marking_dirty() {
                            self.lecturer.manage.error =
                                Some("Save or discard your feedback first.".into());
                        } else {
                            self.lecturer.manage.folder = None;
                            self.lecturer.active_dropdown = None;
                        }
                    }
                    return true;
                }
                false
            }
            lecturer_manage::ManageTab::Items => {
                if self.lecturer.manage.selected.is_some() {
                    if !self.lecturer.manage.loading {
                        let list_kind = self.lecturer.manage.list_kind;
                        self.load_lecturer_items(list_kind);
                    }
                    return true;
                }
                false
            }
            lecturer_manage::ManageTab::Create => {
                if self.lecturer.receipt.is_some() {
                    self.lecturer.new_draft();
                    return true;
                }
                self.lecturer.kind == lecturer::Kind::Quiz && self.quiz_navigate_back()
            }
            lecturer_manage::ManageTab::Classlist | lecturer_manage::ManageTab::AtRisk => false,
        }
    }

    pub fn set_course_tab(&mut self, tab: CourseTab) {
        self.set_course_tab_inner(tab, true);
    }

    fn set_course_tab_inner(&mut self, tab: CourseTab, record_history: bool) {
        let previous = self.destination();
        let previous_tab = self.course_tab;
        self.lecturer.teach_menu_open = false;
        self.lecturer.active_dropdown = None;
        self.lecturer.show_drafts = false;
        self.lecturer.show_modules = false;
        if let CourseTab::Teaching(teaching_tab) = tab {
            let Some(id) = self.course.as_ref().map(|c| c.id) else {
                return;
            };
            if !self.has_teaching_access(id) {
                return;
            }
            if self.lecturer.course_id != id || !self.lecturer.loaded {
                self.open_lecturer_studio(id);
            }
            if self.lecturer.course_id != id {
                return;
            }
            self.lecturer_manage_tab(teaching_tab);
            if self.lecturer.manage.tab != teaching_tab {
                return;
            }
        }
        if tab == CourseTab::Activity
            && let Some(cid) = self.course.as_ref().map(|c| c.id)
            && let Some(posts) = self.activity_cache.get(&cid)
        {
            let avatar_paths: Vec<PathBuf> = posts
                .iter()
                .filter_map(|p| p.author_image.clone())
                .collect();
            for p in avatar_paths {
                self.ensure_avatar_loaded(p);
            }
        }
        if tab == CourseTab::Content {
            match self.lecturer.content_mode {
                lecturer::ContentMode::Create => {
                    self.lecturer.manage.tab = lecturer_manage::ManageTab::Create
                }
                lecturer::ContentMode::Manage | lecturer::ContentMode::Upload => {
                    self.lecturer.manage.tab = lecturer_manage::ManageTab::Items
                }
                lecturer::ContentMode::Browse => {}
            }
        }
        if previous_tab != tab {
            if matches!(tab, CourseTab::Content | CourseTab::Files)
                && !self.offline
                && let Some(client) = &self.client
            {
                client.warm_download_pool();
            }
            if previous_tab == CourseTab::Content
                && let Some(edit) = self.course_search.files_return.take()
                && tab == CourseTab::Files
            {
                self.course_search.previous.clone_from(&edit.text);
                self.course_search.edit = edit;
            }
            self.clear_inline_previews();
        }
        self.course_tab = tab;
        if record_history {
            self.record_departure(previous);
        }
        match tab {
            CourseTab::Teaching(t) => self.last_teaching_tab = t,
            other => self.last_student_tab = other,
        }
        self.reader = None;
        self.close_doc_preview();
        self.assignment = None;
        self.quiz = None;
        self.selected_index = 0;
        if let Some(course) = &self.course {
            let id = course.id;
            self.request_resources(id, fetch::resources_for_tab(tab));
            match tab {
                CourseTab::Quizzes | CourseTab::Grades => self.fetch_course_quizzes(id),
                CourseTab::Files => self.rebuild_rows(),
                CourseTab::Content => {
                    self.load_module_banners();
                    self.ensure_content_preview_for_selected();
                }
                _ => {}
            }
            self.prefetch_course_files();
        }
    }

    fn prefetch_course_files(&self) {
        let Some(c) = &self.client else { return };
        if self.clearing_file_cache
            || self.offline
            || self.is_demo_scene
            || self.view != View::Course
            || self.doc_preview.is_some()
            || !self.content_preview_pending.is_empty()
            || self.course_sync.is_some()
            || self.reader.is_some()
            || self.assignment.is_some()
            || self.quiz.is_some()
        {
            c.cancel_prefetch();
            return;
        }
        if !matches!(
            self.course_tab,
            CourseTab::Activity | CourseTab::Content | CourseTab::Files
        ) {
            c.cancel_prefetch();
            return;
        }
        let selected = if self.course_tab == CourseTab::Content {
            self.selected_content_topic().map(|t| t.topic_id)
        } else {
            None
        };
        let eligible = |r: &&ResourceRow| {
            !r.is_cached
                && !r.topic.is_locked
                && !r.topic.is_hidden
                && r.topic.file()
                && matches!(r.kind.as_str(), "PPTX" | "PPT" | "PDF" | "DOCX" | "XLSX")
        };
        let topics: Vec<Arc<Topic>> = if let Some(tid) = selected {
            let start = self
                .rows
                .iter()
                .position(|r| r.topic.topic_id == tid)
                .map_or(0, |ix| ix + 1);
            self.rows
                .iter()
                .skip(start)
                .filter(eligible)
                .take(8)
                .map(|r| r.topic.clone())
                .collect()
        } else {
            let mut candidates: Vec<_> = self.rows.iter().filter(eligible).enumerate().collect();
            candidates.sort_by(|(ia, a), (ib, b)| {
                b.topic
                    .last_modified_date
                    .cmp(&a.topic.last_modified_date)
                    .then_with(|| ia.cmp(ib))
            });
            candidates
                .into_iter()
                .take(8)
                .map(|(_, r)| r.topic.clone())
                .collect()
        };
        c.prefetch_topics(topics);
    }

    pub fn fetch_course_quizzes(&mut self, course_id: u64) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.course_quizzes_loading.contains(&course_id) {
            return;
        }
        self.course_quizzes_loading.insert(course_id);
        self.spawn_bg(move |tx, waker| {
            let items = client.course_quizzes(course_id).unwrap_or_default();
            let _ = tx.send_blocking(AppMsg::CourseQuizzesLoaded { course_id, items });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn export_deadlines_ics(&mut self) {
        let all: Vec<Deadline> = self
            .deadlines_cache
            .values()
            .flat_map(|v| v.iter().cloned())
            .collect();
        if all.is_empty() {
            self.push_toast("No deadlines to export");
            return;
        }
        let ics = api::export_deadlines_ics(&all, &self.courses);
        self.spawn_bg(move |tx, waker| {
            let dir = cache::downloads_dir();
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("rustzone-deadlines.ics");
            let res = std::fs::write(&path, ics).map_err(|e| e.to_string());
            if res.is_ok() {
                let _ = platform::show_in_folder(&path);
            }
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| match res {
                Ok(()) => s.push_toast(format!("Exported deadlines to {}", path.display())),
                Err(e) => s.push_toast(format!("Export failed: {e}")),
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub fn clear_file_cache(&mut self) {
        if self.clearing_file_cache {
            return;
        }
        if let Some(client) = &self.client {
            client.cancel_prefetch();
        }
        self.cancel_course_offline_sync();
        self.course_sync = None;
        self.offline_files.clear();
        self.clearing_file_cache = true;
        self.index_epoch += 1;
        self.index_revision += 1;
        self.full_text.clear();
        self.bump_data_rev();
        self.clear_inline_previews();
        let entries = self
            .downloads
            .entries
            .iter()
            .map(|(&id, e)| (id, e.path.clone()))
            .collect::<Vec<_>>();
        self.spawn_bulk(move |tx, waker| {
            cache::flush_writes();
            let result = cache::clear_file_cache(&cache::cache_dir()).map_err(|e| e.to_string());
            let _ = tx.send_blocking(AppMsg::FileCacheCleared(
                result,
                cache::cache_stats(),
                entries.into_iter().filter(|(_, p)| !p.is_file()).collect(),
            ));
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub(crate) fn cancel_inline_preview_download(&mut self, keep_topic_id: Option<u64>) {
        if let Some((tid, token)) = self.content_preview_cancel.take()
            && keep_topic_id != Some(tid)
        {
            token.store(true, Ordering::Release);
        }
    }

    fn clear_inline_previews(&mut self) {
        self.clear_inline_previews_keeping(None);
    }

    pub(crate) fn clear_inline_previews_keeping(&mut self, keep_download_topic: Option<u64>) {
        self.cancel_inline_preview_download(keep_download_topic);
        self.content_preview_gen.fetch_add(1, Ordering::Relaxed);
        self.content_previews.clear();
        self.preview_order.0.clear();
        self.content_preview_pending.clear();
        self.content_preview_progress.clear();
        self.inspector_read = None;
    }

    pub fn open_course(&mut self, course: Course) {
        self.open_course_at(course, CourseTab::Activity);
    }

    fn open_course_at(&mut self, course: Course, tab: CourseTab) {
        let previous = self.destination();
        self.show_course(course, tab);
        self.record_departure(previous);
    }

    fn show_course(&mut self, course: Course, tab: CourseTab) {
        self.course_tools.reset();
        self.course_month_offset = 0;
        self.course_calendar_day = None;
        self.course_work_tab = 0;
        self.course_work_all = false;
        self.expanded_posts.clear();
        let id = course.id;
        self.record_mru(MruEntry {
            target: MruTarget::Course(id),
            title: course.title().to_owned(),
            subtitle: course.label().to_owned(),
            badge: "Course",
        });
        self.course = Some(course);
        self.view = View::Course;
        self.course_tab = CourseTab::Activity;
        self.last_student_tab = CourseTab::Activity;
        self.last_teaching_tab = lecturer_manage::ManageTab::Create;
        self.close_reader();
        self.close_doc_preview();
        self.clear_inline_previews();
        if let Some(client) = &self.client
            && !self.offline
        {
            client.warm_download_pool();
        }
        self.assignment = None;
        self.quiz = None;
        self.module = None;
        self.content_selected = 0;
        self.selected_index = 0;
        self.selected_downloads.clear();
        self.resource_filter = None;
        self.resource_filters_open = false;
        self.searching = false;
        self.search_edit.clear();
        self.course_search.files_return = None;
        self.course_search.edit.clear();
        self.toc = self.content_cache.get(&id).cloned();
        if let Some(posts) = self.activity_cache.get(&id) {
            let avatar_paths: Vec<PathBuf> = posts
                .iter()
                .filter_map(|p| p.author_image.clone())
                .collect();
            for p in avatar_paths {
                self.ensure_avatar_loaded(p);
            }
        }
        if tab != CourseTab::Files {
            self.rebuild_rows();
        }
        self.set_course_tab_inner(tab, false);
        if self.initial_page.is_some() {
            self.request_resources(id, &[fetch::Resource::Content]);
        }
    }

    pub fn jump_to_topic(&mut self, course_id: u64, topic_id: u64) {
        if let Some(course) = self.courses.iter().find(|c| c.id == course_id).cloned() {
            if self.course.as_ref().map(|c| c.id) != Some(course_id) {
                self.open_course(course);
            } else {
                self.view = View::Course;
                self.reader = None;
                self.close_doc_preview();
                self.assignment = None;
            }
            if let Some(topic) = self.course_topic(course_id, topic_id) {
                self.open_topic(topic);
            }
        }
    }

    fn course_topic(&self, cid: u64, tid: u64) -> Option<Arc<Topic>> {
        self.content_cache
            .get(&cid)
            .and_then(|toc| toc.modules.iter().find_map(|m| m.find_topic(tid)))
            .cloned()
            .map(Arc::new)
            .or_else(|| {
                self.feed_index()
                    .course(cid)?
                    .standalone
                    .iter()
                    .find(|t| t.topic_id == tid)
                    .cloned()
            })
    }

    fn remember_course_item(&mut self, cid: u64, tid: u64) {
        if let Some(course) = self.courses.iter().find(|c| c.id == cid)
            && let Some(topic) = self.course_topic(cid, tid)
        {
            self.state.record_recent(cache::RecentTopic {
                course_id: cid,
                course_title: course.title().to_owned(),
                topic_id: tid,
                title: topic.title.clone(),
                kind: topic.kind(),
            });
            self.dashboard_cache.get_mut().take();
        }
    }

    fn remember_assessment(&mut self, cid: u64, kind: api::DeadlineKind, id: u64) {
        let index = self.feed_index();
        let topic = index
            .course(cid)
            .and_then(|c| c.assessment_ids.get(&(kind, id)));
        if let Some(&tid) = topic {
            self.remember_course_item(cid, tid);
        }
    }

    pub fn open_course_topic(&mut self, course_id: u64, topic_id: u64) {
        if let Some(topic) = self.course_topic(course_id, topic_id) {
            self.open_topic_in_course(Some(course_id), topic);
        }
    }

    pub fn open_topic(&mut self, topic: Arc<Topic>) {
        let course_id = self.course.as_ref().map(|c| c.id);
        self.open_topic_in_course(course_id, topic);
    }

    pub(crate) fn open_topic_in_course(&mut self, course_id: Option<u64>, topic: Arc<Topic>) {
        if topic.is_locked {
            self.push_toast("This item is locked");
            return;
        }
        if let Some(folder_id) = topic.dropbox_folder_id()
            && let Some(cid) = course_id
        {
            self.open_assignment(cid, folder_id, Some(topic));
            return;
        }
        if let Some(cid) = course_id {
            let cname = self
                .courses
                .iter()
                .find(|c| c.id == cid)
                .map(|c| c.title().to_owned())
                .unwrap_or_default();
            self.record_mru(MruEntry {
                target: MruTarget::Topic(cid, topic.topic_id),
                title: topic.title.clone(),
                subtitle: cname,
                badge: "Topic",
            });
        }
        if let Some(qid) = topic.quiz_id()
            && let Some(cid) = course_id
        {
            self.open_quiz(cid, qid);
            return;
        }
        let kind = topic.kind();
        // The reader and preview also record direct opens outside this route.
        if (!topic.file()
            || (!preview::is_previewable(&kind) && !matches!(kind.as_str(), "HTML" | "HTM")))
            && let Some(cid) = course_id
        {
            self.remember_course_item(cid, topic.topic_id);
        }
        if kind == "HTML" || kind == "HTM" {
            self.read_page_in_course(course_id, topic, true);
        } else if let Some(url) = topic.learning_tool_url() {
            self.open_embed(&url, &topic.title);
        } else if !topic.file() && !topic.url.is_empty() {
            self.open_url(&topic.url);
        } else if preview::is_previewable(&kind) {
            self.open_doc_preview_in_course(course_id, topic);
        } else {
            self.resource(topic, true, false);
        }
    }

    pub fn open_url(&mut self, url: &str) {
        let full = if url.starts_with("http://") || url.starts_with("https://") {
            url.to_owned()
        } else {
            format!("{BASE}{url}")
        };
        if self.open_recording(&full) {
            return;
        }
        if let Err(e) = platform::open_target(&full) {
            self.push_toast(format!("Could not open URL: {e}"));
        }
    }

    pub fn open_activity_attachment(&mut self, att: ActivityAttachment) {
        if attachment_on_learningzone(&att) {
            let topic = Arc::new(attachment_topic(&att));
            let kind = if !att.kind.is_empty() {
                att.kind.to_ascii_uppercase()
            } else {
                topic.kind()
            };
            if preview::is_previewable(&kind) || office::is_native_office(&kind) {
                self.open_doc_preview(topic);
            } else if kind == "HTML" || kind == "HTM" {
                self.read_page(topic);
            } else {
                self.resource(topic, true, false);
            }
        } else {
            self.open_url(&att.url);
        }
    }

    pub fn rebuild_visible_courses(&mut self) {
        let q = self.query().trim().to_lowercase();
        let mut list: Vec<Course> = self
            .courses
            .iter()
            .filter(|c| {
                if let Some(y) = self.year
                    && c.year() != Some(y)
                    && !self.state.is_course_pinned(c.id)
                {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    c.title().to_lowercase().contains(&q)
                        || c.label().to_lowercase().contains(&q)
                        || c.code.to_lowercase().contains(&q)
                }
            })
            .cloned()
            .collect();

        let resource_counts: HashMap<u64, usize> =
            if matches!(self.state.course_sort, cache::CourseSort::Resources) {
                list.iter()
                    .map(|c| {
                        let count = self
                            .content_cache
                            .get(&c.id)
                            .map_or(0, |t| t.modules.iter().map(Module::count).sum());
                        (c.id, count)
                    })
                    .collect()
            } else {
                HashMap::new()
            };

        list.sort_by(|a, b| {
            let pa = self.state.is_course_pinned(a.id);
            let pb = self.state.is_course_pinned(b.id);
            pb.cmp(&pa).then_with(|| match self.state.course_sort {
                cache::CourseSort::Year => b
                    .year()
                    .cmp(&a.year())
                    .then_with(|| a.title().cmp(b.title())),
                cache::CourseSort::Name => a.title().cmp(b.title()),
                cache::CourseSort::Resources => {
                    let ca = resource_counts.get(&a.id).copied().unwrap_or(0);
                    let cb = resource_counts.get(&b.id).copied().unwrap_or(0);
                    cb.cmp(&ca).then_with(|| a.title().cmp(b.title()))
                }
            })
        });
        self.fetches.prioritize(&list);
        self.visible_courses_cache = list;
        self.dashboard_page = 0;
        self.bump_data_rev();
        let visible_img_paths: Vec<PathBuf> = self
            .visible_courses_cache
            .iter()
            .filter_map(|c| self.images.get(&c.id).cloned())
            .collect();
        for p in visible_img_paths {
            self.ensure_course_image_loaded(p);
        }
        if self.started_data_load && !self.is_demo_scene {
            let unhydrated: Vec<u64> = self
                .visible_courses_cache
                .iter()
                .map(|c| c.id)
                .filter(|id| {
                    !self.content_cache.contains_key(id)
                        && !self.news_cache.contains_key(id)
                        && !self.deadlines_cache.contains_key(id)
                })
                .collect();
            if !unhydrated.is_empty() {
                self.hydrate_courses_from_disk(unhydrated, false);
            }
        }
    }

    fn has_creation_dates(&self) -> bool {
        self.rows.iter().any(|r| r.date(true).is_some())
    }

    pub fn rebuild_rows(&mut self) {
        self.course_search.reset_index();
        self.content_index.get_mut().take();
        self.rows.clear();
        self.available_kinds.clear();
        self.hidden_html_count = 0;

        let q = self.query().trim().to_lowercase();
        let mut kinds_set = HashSet::new();
        let mut collected = Vec::new();

        fn walk(modules: &[Module], prefix: &str, out: &mut Vec<(Arc<Topic>, Arc<str>)>) {
            for m in modules {
                let folder = if prefix.is_empty() {
                    m.title.clone()
                } else {
                    format!("{prefix} / {}", m.title)
                };
                let folder: Arc<str> = folder.into();
                for t in &m.topics {
                    out.push((Arc::new(t.clone()), folder.clone()));
                }
                walk(&m.modules, &folder, out);
            }
        }
        if let Some(toc) = &self.toc {
            walk(&toc.modules, "", &mut collected);
        }
        if let Some(course) = &self.course
            && let Some(extra) = self.feed_index().course(course.id)
        {
            let folder: Arc<str> = "Assessments".into();
            collected.extend(extra.standalone.iter().map(|t| (t.clone(), folder.clone())));
        }

        for (topic, folder) in collected {
            let kind = topic.kind();
            if kind == "HTML" || kind == "HTM" {
                self.hidden_html_count += 1;
            }
            self.course_search.add(topic.clone(), folder.clone(), &kind);
            kinds_set.insert(kind.clone());
            if let Some(ref filter) = self.resource_filter
                && &kind != filter
            {
                continue;
            }
            if !q.is_empty()
                && !topic.title.to_lowercase().contains(&q)
                && !folder.to_lowercase().contains(&q)
                && !kind.to_lowercase().contains(&q)
            {
                continue;
            }
            let rev = cache::topic_revision(&topic);
            let is_cached = self.downloads.get_recorded(topic.topic_id, &rev).is_some();
            self.rows.push(ResourceRow {
                title: topic.title.clone(),
                folder: folder.to_string(),
                kind,
                is_cached,
                topic,
            });
        }

        let mut kinds: Vec<String> = kinds_set.into_iter().collect();
        kinds.sort();
        self.request_app_icons(&kinds);
        self.available_kinds = kinds;

        self.sort_rows();
    }
    fn sort_rows(&mut self) {
        use cache::ResourceSort::*;
        let sort = self.state.resource_sort;
        if sort == CourseOrder && !self.rows.is_empty() {
            self.rows
                .sort_by_key(|row| self.course_search.order(row.topic.topic_id));
        }
        match sort {
            CourseOrder => {}
            Name | NameDesc => self.rows.sort_by_cached_key(|r| r.title.to_lowercase()),
            Type | TypeDesc => self
                .rows
                .sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.title.cmp(&b.title))),
            Folder | FolderDesc => self
                .rows
                .sort_by_cached_key(|r| (r.folder_label().to_lowercase(), r.title.to_lowercase())),
            Modified | DateNewest | DateOldest => {
                let created = sort != Modified && self.has_creation_dates();
                self.rows.sort_by_cached_key(|r| {
                    let timestamp = r.date(created).and_then(api::parse_iso_unix);
                    let key = timestamp.map(|t| if sort == DateOldest { t } else { -t });
                    (key.is_none(), key, r.title.clone())
                });
            }
        }
        if matches!(sort, NameDesc | TypeDesc | FolderDesc) {
            self.rows.reverse();
        }
        self.course_search.set_file_order(&self.rows);
    }

    fn parent_module(&mut self, id: u64) {
        fn parent(modules: &[Module], id: u64) -> Option<u64> {
            modules.iter().find_map(|m| {
                if m.modules.iter().any(|child| child.module_id == id) {
                    Some(m.module_id)
                } else {
                    parent(&m.modules, id)
                }
            })
        }
        self.select_module(self.toc.as_ref().and_then(|toc| parent(&toc.modules, id)));
    }

    pub fn select_module(&mut self, id: Option<u64>) {
        self.course_search.edit.clear();
        self.module = id;
        self.content_selected = 0;
        self.ensure_content_preview_for_selected();
    }

    fn benchmark_scroll(&self) -> Option<Arc<std::sync::atomic::AtomicU32>> {
        self.benchmark
            .as_ref()
            .and_then(|b| b.borrow().scroll.clone())
    }

    /// Attaches pull-to-refresh on top-edge overscroll for touch / trackpad scroll containers.
    pub(crate) fn clear_active_scroll(&self) {
        if let Ok(mut mem) = self.scroll_memory.lock() {
            mem.active = None;
            mem.pending_restore = None;
        }
    }

    pub fn attach_pull_to_refresh(&self, target: El) -> El {
        let armed = Arc::clone(&self.pull_refresh_armed);
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        let observer = self.benchmark_scroll();
        let dest = self.destination();
        let scroll_memory = Arc::clone(&self.scroll_memory);
        target.on_scroll_offset(move |pos: rune::ScrollPos| {
            if let Some(peak) = &observer {
                peak.fetch_max(pos.offset[1].max(0.).to_bits(), Ordering::Relaxed);
            }
            if let Ok(mut mem) = scroll_memory.lock()
                && mem.active == Some(dest)
            {
                let clamped = [pos.offset[0].max(0.0), pos.offset[1].max(0.0)];
                let accept = match mem.pending_restore {
                    Some((d, target, _)) if d == dest => {
                        if pos.source == rune::ScrollSource::Direct
                            || ((clamped[0] - target[0]).abs() < 1.0
                                && (clamped[1] - target[1]).abs() < 1.0)
                        {
                            mem.pending_restore = None;
                            true
                        } else {
                            false
                        }
                    }
                    _ => true,
                };
                if accept {
                    mem.offsets.insert(dest, clamped);
                }
            }
            if pos.source == rune::ScrollSource::Direct && pos.offset[1] < -52.0 {
                if !armed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let _ = tx.try_send(AppMsg::PullRefresh);
                    if let Some(w) = &waker {
                        w();
                    }
                }
            } else if pos.offset[1] >= -8.0 {
                armed.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        })
    }

    fn yank_topic_path(&mut self, path: &std::path::Path, topic: &Arc<Topic>) {
        self.yank_file_to_clipboard(path, &topic.title, Some(topic.clone()));
    }

    fn yank_file_to_clipboard(
        &mut self,
        path: &std::path::Path,
        label: &str,
        topic: Option<Arc<Topic>>,
    ) {
        let path = path.to_owned();
        let label = label.to_owned();
        let apply = move |s: &mut Self, result: anyhow::Result<()>| match result {
            Ok(()) => s.push_toast(format!("Yanked {label} to clipboard")),
            Err(e) => s.push_toast(format!("Copy failed: {e}")),
        };
        let prepare = move || match topic {
            Some(topic) => cache::clipboard_path(&cache::cache_dir(), &path, &topic),
            None => Ok(path),
        };
        let copy = |path: PathBuf| platform::copy_file_to_clipboard(&path);
        #[cfg(target_os = "macos")]
        self.bulk_result(prepare, move |s, result| apply(s, result.and_then(copy)));
        #[cfg(not(target_os = "macos"))]
        self.bulk_result(move || prepare().and_then(copy), apply);
    }

    pub fn yank_topic_file(&mut self, topic: Arc<Topic>) {
        if !topic.file() {
            return;
        }
        let label = topic.title.clone();
        let rev = cache::topic_revision(&topic);
        if let Some(path) = self.downloads.get_existing(topic.topic_id, &rev) {
            self.yank_topic_path(&path, &topic);
            return;
        }
        let Some(client) = self.client.clone() else {
            self.push_toast("Offline — file not cached locally");
            return;
        };
        let transfer_id = self.transfers.begin(label.clone());
        let topic_bg = Arc::clone(&topic);
        self.spawn_download(move |tx, waker| {
            let msg = match client.download_with_progress(
                &topic_bg,
                transfer::reporter(transfer_id, tx.clone(), waker.clone()),
            ) {
                Ok(path) => {
                    let _ = tx.try_send(AppMsg::Ui(Box::new(move |s| {
                        s.transfers.finish(transfer_id);
                        s.yank_topic_path(&path, &topic_bg);
                    })));
                    if let Some(w) = waker {
                        w();
                    }
                    return;
                }
                Err(e) => format!("Download failed: {e}"),
            };
            let _ = tx.send_blocking(AppMsg::TransferFinished {
                id: transfer_id,
                message: msg,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn toggle_pin_topic_ui(&mut self, course_id: u64, topic_id: u64) {
        self.state.toggle_pin_topic(course_id, topic_id);
        self.bump_data_rev();
        let pinned = self.state.is_topic_pinned(course_id, topic_id);
        self.push_toast(if pinned {
            "Pinned item to dashboard"
        } else {
            "Unpinned item"
        });
    }

    pub fn yank_selected_file(&mut self) -> bool {
        if let Some(prev) = &self.doc_preview {
            let topic = prev.topic.clone();
            if let Some(path) = prev.local_path.clone()
                && path.is_file()
            {
                self.yank_topic_path(&path, &topic);
            } else if prev.loading {
                self.push_toast("Still loading file…");
            } else {
                self.push_toast("File is not available locally");
            }
            return true;
        }

        let topic = if self.view == View::Course
            && self.reader.is_none()
            && self.assignment.is_none()
            && self.quiz.is_none()
        {
            match self.course_tab {
                CourseTab::Content => self.selected_content_topic(),
                CourseTab::Files => self
                    .rows
                    .get(self.selected_index)
                    .map(|r| Arc::clone(&r.topic)),
                _ => None,
            }
        } else {
            None
        };

        let Some(topic) = topic else {
            return false;
        };
        if !topic.file() {
            return false;
        }
        self.yank_topic_file(topic);
        true
    }

    pub fn open_assignment(&mut self, course_id: u64, folder_id: u64, topic: Option<Arc<Topic>>) {
        let mru_title = topic
            .as_ref()
            .map(|t| t.title.clone())
            .or_else(|| {
                self.deadlines_cache
                    .get(&course_id)
                    .and_then(|dls| dls.iter().find(|d| d.id == folder_id))
                    .map(|d| d.title.clone())
            })
            .unwrap_or_else(|| format!("Assignment #{folder_id}"));
        let mru_sub = self
            .courses
            .iter()
            .find(|c| c.id == course_id)
            .map(|c| c.title().to_owned())
            .unwrap_or_default();
        self.record_mru(MruEntry {
            target: MruTarget::Assignment(course_id, folder_id),
            title: mru_title,
            subtitle: mru_sub,
            badge: "Assignment",
        });
        self.clear_active_scroll();
        self.remember_assessment(course_id, api::DeadlineKind::Assignment, folder_id);
        self.navigation += 1;
        let nav = self.navigation;
        self.assessment_load_progress = None;
        let cached = topic
            .as_ref()
            .and_then(|t| self.content_previews.get(&t.topic_id))
            .and_then(|prev| match prev {
                ContentPreview::Assignment {
                    detail,
                    instructions,
                    submit,
                } if detail.course_id == course_id && detail.id == folder_id => Some((
                    detail.as_ref().clone(),
                    instructions.clone(),
                    submit.clone(),
                )),
                _ => None,
            });
        let keep_comment = cached.is_some()
            && topic
                .as_ref()
                .is_some_and(|t| self.inspector_comment_topic == Some(t.topic_id));
        if !keep_comment {
            self.assignment_comment_edit.clear();
        }
        let submit_state = cached
            .as_ref()
            .map(|(_, _, s)| s.clone())
            .unwrap_or_default();
        self.assignment = Some(AssignmentView {
            course_id,
            folder_id,
            topic,
            detail: cached.as_ref().map(|(d, _, _)| d.clone()),
            instructions_doc: cached.as_ref().and_then(|(_, i, _)| i.clone()),
            loading: cached.is_none(),
            submitting: submit_state.submitting,
            error: submit_state.error,
            success: None,
            selected_files: submit_state.selected_files,
            expanded_rubrics: Default::default(),
            flow: Default::default(),
            pending_nav: cached.is_none().then_some(nav),
            drop_hover: false,
            show_submission_form: submit_state.show_submission_form,
        });
        if let Some(a) = &mut self.assignment {
            a.measure_files();
        }
        self.check_uploads(course_id, folder_id);
        if cached.is_none() {
            self.resume_pending_assignment();
        }
    }

    fn resume_pending_assignment(&mut self) {
        let Some(a) = &mut self.assignment else {
            return;
        };
        let Some(nav) = a.pending_nav else { return };
        if nav != self.navigation {
            return;
        }
        let Some(client) = self.client.clone() else {
            if self.fetches.listing || self.auth_in_progress || self.checking_reauth {
                return;
            }
            a.pending_nav = None;
            a.loading = false;
            a.error = Some("Offline. Sign in to view assignment details.".into());
            return;
        };
        a.pending_nav = None;
        let (course_id, folder_id) = (a.course_id, a.folder_id);
        self.spawn_bg(move |tx, waker| {
            let res = client
                .assignment_detail_with_progress(
                    course_id,
                    folder_id,
                    assessment_progress_reporter(nav, tx.clone(), waker.clone()),
                )
                .map_err(|e| e.to_string());
            let instructions = res
                .as_ref()
                .ok()
                .filter(|d| !d.instructions_html.is_empty())
                .map(|d| {
                    Arc::new(reader::Document::parse(
                        &d.instructions_html,
                        url::Url::parse(crate::instance::origin()).unwrap(),
                    ))
                });
            let _ = tx.send_blocking(AppMsg::AssignmentLoaded {
                nav,
                instructions,
                result: res,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn close_assignment(&mut self) {
        self.navigation += 1;
        self.assignment = None;
    }

    pub fn open_assignment_file(&mut self, name: String, url: String, save_to_downloads: bool) {
        let kind = name
            .rsplit('.')
            .next()
            .filter(|s| !s.is_empty() && s.len() <= 6 && *s != name)
            .unwrap_or("FILE")
            .to_ascii_uppercase();

        if !save_to_downloads
            && (preview::is_previewable(&kind)
                || preview::archive::image_kind(&kind)
                || office::is_native_office(&kind))
        {
            let topic_id = cache::assignment_file_id(&url);
            let topic = Arc::new(Topic {
                media_course: 0,
                topic_id,
                title: name,
                url,
                type_identifier: "File".into(),
                is_locked: false,
                is_hidden: false,
                created_date: None,
                last_modified_date: None,
                tool_item_id: None,
                activity_type: None,
                unread: None,
            });
            self.open_doc_preview(topic);
            return;
        }

        let Some(client) = self.client.clone() else {
            self.push_toast("Offline — cannot download file");
            return;
        };
        let transfer_id = self.transfers.begin(name.clone());
        self.spawn_download(move |tx, waker| {
            let msg = match client.download_assignment_file_with_progress(
                &name,
                &url,
                save_to_downloads,
                transfer::reporter(transfer_id, tx.clone(), waker.clone()),
            ) {
                Ok(path) => {
                    let _ = tx.send_blocking(AppMsg::AssignmentFileCached {
                        url: url.clone(),
                        path: path.clone(),
                    });
                    if save_to_downloads {
                        let _ = platform::show_in_folder(&path);
                        format!("Saved {name} to Downloads")
                    } else if let Err(e) = platform::open_target(&path) {
                        format!("Could not open {name}: {e}")
                    } else {
                        format!("Opened {name}")
                    }
                }
                Err(e) => format!("Download failed: {e}"),
            };
            let _ = tx.send_blocking(AppMsg::TransferFinished {
                id: transfer_id,
                message: msg,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn open_submission_file(
        &mut self,
        course_id: u64,
        folder_id: u64,
        submission_id: u64,
        file_id: u64,
        name: String,
        save_to_downloads: bool,
    ) {
        let Some(client) = &self.client else {
            self.push_toast("Offline — cannot download file");
            return;
        };
        let url = client.submission_file_url(course_id, folder_id, submission_id, file_id);
        self.open_assignment_file(name, url, save_to_downloads);
    }

    fn assignment_file_context_action(&mut self, name: String, url: String, reveal: bool) {
        let cached_path = cache::assignment_file_cache_path(&cache::cache_dir(), &name, &url);
        let cached = self
            .downloads
            .get_existing(cache::assignment_file_id(&url), "")
            .or_else(|| cached_path.is_file().then_some(cached_path));
        let client = self.client.clone();
        if cached.is_none() && client.is_none() {
            self.push_toast("Offline — this file is not cached locally");
            return;
        }
        let transfer_id = cached.is_none().then(|| self.transfers.begin(name.clone()));
        self.spawn_download(move |tx, waker| {
            let result = match cached {
                Some(path) => Ok(path),
                None => client
                    .expect("uncached attachments require a client")
                    .download_assignment_file_with_progress(
                        &name,
                        &url,
                        false,
                        transfer::reporter(
                            transfer_id.expect("uncached transfer"),
                            tx.clone(),
                            waker.clone(),
                        ),
                    ),
            };
            let message = match result {
                Ok(path) => {
                    let _ = tx.send_blocking(AppMsg::AssignmentFileCached {
                        url,
                        path: path.clone(),
                    });
                    let action = if reveal {
                        platform::show_in_folder(&path).map_err(anyhow::Error::from)
                    } else {
                        let _ = tx.try_send(AppMsg::Ui(Box::new(move |s| {
                            if let Some(id) = transfer_id {
                                s.transfers.finish(id);
                            }
                            s.yank_file_to_clipboard(&path, &name, None);
                        })));
                        if let Some(w) = waker {
                            w();
                        }
                        return;
                    };
                    match action {
                        Ok(()) => format!("{} {name}", if reveal { "Showing" } else { "Copied" }),
                        Err(error) => format!(
                            "Could not {} file: {error}",
                            if reveal { "show" } else { "copy" }
                        ),
                    }
                }
                Err(error) => format!("Download failed: {error}"),
            };
            let message = match transfer_id {
                Some(id) => AppMsg::TransferFinished { id, message },
                None => AppMsg::Toast(message),
            };
            let _ = tx.send_blocking(message);
            if let Some(waker) = waker {
                waker();
            }
        });
    }

    pub fn paste_assignment_files(&mut self) {
        let nav = self.navigation;
        self.clipboard_paths(move |s, pasted| {
            if nav == s.navigation && s.assignment.is_some() && s.attach_pasted_files(pasted) == 0 {
                s.push_toast("No new file on clipboard to attach");
            }
        });
    }

    pub fn paste_inspector_assignment_files(&mut self, topic_id: u64) {
        self.clipboard_paths(move |s, pasted| {
            let mut added = 0;
            let mut ids = None;
            if let Some(ContentPreview::Assignment { detail, submit, .. }) =
                s.content_previews.get_mut(&topic_id)
                && !submit.submitting
            {
                for p in pasted {
                    if !submit.selected_files.contains(&p) {
                        submit.selected_files.push(p);
                        added += 1;
                    }
                }
                if added > 0 {
                    submit.show_submission_form = true;
                    ids = Some((detail.course_id, detail.id));
                }
            }
            if let Some((course, folder)) = ids {
                s.check_uploads(course, folder);
            }
            if added > 0 {
                s.push_toast(format!(
                    "Attached {added} file{} from clipboard",
                    if added == 1 { "" } else { "s" }
                ));
            } else {
                s.push_toast("No new file on clipboard to attach");
            }
        });
    }
    fn attach_pasted_files(&mut self, pasted: Vec<PathBuf>) -> usize {
        let mut added = 0;
        if let Some(av) = &mut self.assignment {
            added = av.attach(pasted);
            let ids = (av.course_id, av.folder_id);
            self.check_uploads(ids.0, ids.1);
        }
        added
    }

    pub fn open_quiz(&mut self, course_id: u64, quiz_id: u64) {
        self.open_quiz_view(course_id, quiz_id, None);
    }

    pub(crate) fn open_quiz_view(&mut self, course_id: u64, quiz_id: u64, review: Option<u64>) {
        let mru_title = self
            .course_quizzes
            .get(&course_id)
            .and_then(|qs| qs.iter().find(|q| q.quiz_id == quiz_id))
            .map(|q| q.name.clone())
            .or_else(|| {
                self.deadlines_cache
                    .get(&course_id)
                    .and_then(|dls| dls.iter().find(|d| d.id == quiz_id))
                    .map(|d| d.title.clone())
            })
            .unwrap_or_else(|| format!("Quiz #{quiz_id}"));
        let mru_sub = self
            .courses
            .iter()
            .find(|c| c.id == course_id)
            .map(|c| c.title().to_owned())
            .unwrap_or_default();
        self.record_mru(MruEntry {
            target: MruTarget::Quiz(course_id, quiz_id),
            title: mru_title,
            subtitle: mru_sub,
            badge: "Quiz",
        });
        self.clear_active_scroll();
        self.remember_assessment(course_id, api::DeadlineKind::Quiz, quiz_id);
        self.navigation += 1;
        self.assessment_load_progress = None;
        self.reader = None;
        self.close_doc_preview();
        self.assignment = None;
        self.quiz_pending.clear();
        self.quiz_failed.clear();
        self.quiz_text_edit.clear();
        self.quiz_picker = None;
        let cached_summary = review
            .is_none()
            .then(|| {
                self.content_previews.values().find_map(|prev| match prev {
                    ContentPreview::Quiz(summary)
                        if summary.course_id == course_id && summary.quiz_id == quiz_id =>
                    {
                        Some(summary.as_ref().clone())
                    }
                    _ => None,
                })
            })
            .flatten();
        let has_cached = cached_summary.is_some();
        self.quiz = Some(views::quiz::QuizSession {
            pending: None,
            nav: None,
            course_id,
            quiz_id,
            summary: cached_summary,
            page_data: None,
            attempt_result: None,
            loading: !has_cached,
            saving: false,
            submitting: false,
            submitted: false,
            confirm_submit: false,
            submit_step: None,
            order_target: None,
            export_open: false,
            all_attempts: false,
            focused_question: 0,
            started_at: None,
            timer: None,
            last_timer_display_secs: None,
            timer_label: rune::LiveText::new(String::new()),
            pending_text_save: None,
            error: None,
        });
        if has_cached {
            return;
        }
        match review {
            Some(id) => self.open_quiz_attempt_result(id),
            None => self.load_quiz_summary(),
        }
    }

    /// The client for quiz work. Without one, the work waits if the app is still connecting.
    fn quiz_client(&mut self, work: views::quiz::PendingQuiz, offline: &str) -> Option<Client> {
        if self.client.is_some() {
            return self.client.clone();
        }
        let connecting = self.fetches.listing || self.auth_in_progress || self.checking_reauth;
        let q = self.quiz.as_mut()?;
        q.loading = connecting;
        q.pending = connecting.then_some((self.navigation, work));
        q.error = (!connecting).then(|| offline.to_owned());
        None
    }

    fn resume_pending_quiz(&mut self) {
        use views::quiz::PendingQuiz;
        let Some(q) = &mut self.quiz else { return };
        let Some((nav, work)) = q.pending.take() else {
            return;
        };
        if nav != self.navigation {
            return;
        }
        // Each of these waits again if there's still no connection.
        q.loading = false;
        match work {
            PendingQuiz::Summary => self.load_quiz_summary(),
            PendingQuiz::Result(id) => self.open_quiz_attempt_result(id),
            PendingQuiz::Page(page) => self.start_or_continue_quiz(page),
        }
    }

    fn load_quiz_summary(&mut self) {
        let Some(client) = self.quiz_client(
            views::quiz::PendingQuiz::Summary,
            "Offline. Sign in to take quizzes.",
        ) else {
            return;
        };
        let nav = self.navigation;
        let Some(q) = &mut self.quiz else { return };
        q.loading = true;
        let (course_id, quiz_id) = (q.course_id, q.quiz_id);
        self.spawn_dedicated(move |tx, waker| {
            let res = client
                .quiz_summary(
                    course_id,
                    quiz_id,
                    assessment_progress_reporter(nav, tx.clone(), waker.clone()),
                )
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(AppMsg::QuizSummaryLoaded { nav, result: res });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn close_quiz(&mut self) {
        if self
            .quiz
            .as_ref()
            .is_some_and(|q| q.attempt_result.is_some())
        {
            self.close_quiz_attempt_result();
        } else {
            self.quiz = None;
        }
    }

    pub fn open_quiz_attempt_result(&mut self, attempt_id: u64) {
        let Some(client) = self.quiz_client(
            views::quiz::PendingQuiz::Result(attempt_id),
            "Offline. Cannot load attempt results.",
        ) else {
            return;
        };
        let Some(qs) = &mut self.quiz else { return };
        let course_id = qs.course_id;
        let quiz_id = qs.quiz_id;
        qs.loading = true;
        qs.error = None;
        // A fast answer would cut the "Submitted" tick off before it has played.
        let hold = (qs.submit_card_open() && !motion::reduced_motion())
            .then(|| Instant::now() + Duration::from_millis(1100));
        self.navigation += 1;
        let nav = self.navigation;
        self.assessment_load_progress = None;
        self.spawn_bg(move |tx, waker| {
            let res = client
                .quiz_attempt_result(
                    course_id,
                    quiz_id,
                    attempt_id,
                    assessment_progress_reporter(nav, tx.clone(), waker.clone()),
                )
                .map_err(|e| e.to_string());
            if let Some(until) = hold {
                std::thread::sleep(until.saturating_duration_since(Instant::now()));
            }
            let _ = tx.send_blocking(AppMsg::QuizAttemptResultLoaded { nav, result: res });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn close_quiz_attempt_result(&mut self) {
        if let Some(qs) = &mut self.quiz {
            if qs.summary.is_none() {
                self.quiz = None;
                return;
            }
            if qs.submitted {
                // The cached summary predates this submission.
                let ids = (qs.course_id, qs.quiz_id);
                self.open_quiz(ids.0, ids.1);
                return;
            }
            qs.export_open = false;
            qs.attempt_result = None;
            qs.error = None;
        }
    }

    pub fn start_or_continue_quiz(&mut self, page: usize) {
        if self.quiz.as_ref().is_some_and(|q| q.loading) {
            return;
        }
        self.sync_quiz_inputs();
        self.quiz_pending.clear();
        let Some(client) = self.quiz_client(
            views::quiz::PendingQuiz::Page(page),
            "Offline. Cannot load quiz attempt.",
        ) else {
            return;
        };
        let Some(qs) = &mut self.quiz else { return };
        let course_id = qs.course_id;
        let quiz_id = qs.quiz_id;
        let attempt_id = qs
            .page_data
            .as_ref()
            .map(|d| d.attempt_id)
            .or_else(|| qs.summary.as_ref().and_then(|s| s.in_progress_attempt_id));
        let start_form = qs.summary.as_mut().and_then(|s| s.start_form.take());
        let unsaved = qs
            .page_data
            .as_ref()
            .filter(|d| {
                d.questions
                    .iter()
                    .any(|q| !q.saved && (!q.inputs.is_empty() || q.is_answered()))
            })
            .cloned();
        qs.loading = true;
        qs.error = None;
        self.navigation += 1;
        let nav = self.navigation;
        self.assessment_load_progress = None;
        self.queue_quiz_write(None, move |tx, waker| {
            if let Some(data) = unsaved
                && let Err(err) = client.quiz_save_page(&data, None, false)
            {
                let _ = tx.send_blocking(AppMsg::QuizPageLoaded {
                    nav,
                    result: Err(format!("Could not save answers: {err}")),
                });
                if let Some(w) = waker {
                    w()
                }
                return;
            }
            let res = client
                .quiz_load_page(
                    course_id,
                    quiz_id,
                    attempt_id,
                    start_form,
                    page,
                    assessment_progress_reporter(nav, tx.clone(), waker.clone()),
                )
                .map_err(|e| e.to_string());
            let _ = tx.send_blocking(AppMsg::QuizPageLoaded { nav, result: res });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn select_quiz_option(&mut self, q_ix: usize, value: String) {
        let Some(qs) = &mut self.quiz else { return };
        qs.focused_question = q_ix;
        if let Some(data) = &mut qs.page_data
            && let Some(q) = data.questions.get_mut(q_ix)
        {
            match q.kind {
                quiz::QuestionKind::SingleChoice => {
                    q.selected_values.clear();
                    q.selected_values.push(value);
                }
                quiz::QuestionKind::MultiChoice => {
                    if let Some(pos) = q.selected_values.iter().position(|v| v == &value) {
                        q.selected_values.remove(pos);
                    } else {
                        q.selected_values.push(value);
                    }
                }
                quiz::QuestionKind::TextInput | quiz::QuestionKind::Ordering => {}
            }
            q.saved = false;
        }
        self.save_active_quiz_page(Some(q_ix));
    }

    pub fn assign_quiz_rank(&mut self, q_ix: usize, item: usize, rank: usize) {
        self.quiz_picker = None;
        let Some(qs) = &mut self.quiz else { return };
        qs.focused_question = q_ix;
        qs.order_target = None;
        if let Some(q) = qs
            .page_data
            .as_mut()
            .and_then(|d| d.questions.get_mut(q_ix))
            && q.assign_rank(item, rank)
        {
            self.save_active_quiz_page(Some(q_ix));
        }
    }

    pub fn schedule_quiz_text_save(&mut self, q_ix: usize) {
        if let Some(qs) = &mut self.quiz {
            // Sync just this question's text inputs in-place (no full QuizPageData clone)
            // while debouncing the network save by 400ms.
            if let Some(q) = qs
                .page_data
                .as_mut()
                .and_then(|d| d.questions.get_mut(q_ix))
                && let Some(edits) = self.quiz_text_edit.get(q_ix)
            {
                for (input, edit) in q.inputs.iter_mut().zip(edits) {
                    if input.value != edit.text {
                        input.value.clone_from(&edit.text);
                        q.saved = false;
                    }
                }
                if self.client.is_none() {
                    self.quiz_failed.insert(q_ix);
                    return;
                }
            }
            qs.pending_text_save = Some((Instant::now(), Some(q_ix)));
        }
    }

    pub fn toggle_quiz_flag(&mut self, q_ix: usize) {
        if let Some(qs) = &mut self.quiz
            && let Some(data) = &mut qs.page_data
            && let Some(q) = data.questions.get_mut(q_ix)
        {
            q.flagged = !q.flagged;
        }
    }

    pub fn toggle_quiz_eliminate(&mut self, q_ix: usize, value: String) {
        if let Some(qs) = &mut self.quiz
            && let Some(data) = &mut qs.page_data
            && let Some(q) = data.questions.get_mut(q_ix)
            && !q.eliminated.remove(&value)
        {
            q.eliminated.insert(value);
        }
    }

    fn sync_quiz_inputs(&mut self) {
        if let Some(page) = self.quiz.as_mut().and_then(|qs| qs.page_data.as_mut()) {
            for (ix, (q, edits)) in page
                .questions
                .iter_mut()
                .zip(&self.quiz_text_edit)
                .enumerate()
            {
                if q.kind == quiz::QuestionKind::Ordering {
                    continue;
                }
                for (input, edit) in q.inputs.iter_mut().zip(edits) {
                    if input.value != edit.text {
                        input.value.clone_from(&edit.text);
                        self.quiz_pending.remove(&ix);
                        q.saved = false;
                    }
                }
            }
        }
    }

    fn queue_quiz_write(
        &mut self,
        key: Option<(u64, usize)>,
        task: impl FnOnce(async_channel::Sender<AppMsg>, Option<Waker>) + Send + 'static,
    ) {
        let (tx, waker) = (self.tx_msg.clone(), self.waker.clone());
        self.quiz_writes.push(key, move || task(tx, waker));
    }

    pub fn save_active_quiz_page(&mut self, question_ix: Option<usize>) {
        self.sync_quiz_inputs();
        let Some(qs) = &mut self.quiz else { return };
        qs.pending_text_save = None;
        if qs.loading || qs.submitting || qs.submitted {
            return;
        }
        let Some(data) = qs.page_data.clone() else {
            return;
        };
        let Some(client) = self.client.clone() else {
            if let Some(ix) = question_ix {
                self.quiz_failed.insert(ix);
            }
            return;
        };
        qs.saving = true;
        self.quiz_save_revision = self.quiz_save_revision.wrapping_add(1);
        let revision = self.quiz_save_revision;
        for (ix, q) in qs
            .page_data
            .as_mut()
            .unwrap()
            .questions
            .iter_mut()
            .enumerate()
        {
            if question_ix.is_none_or(|i| i == ix) {
                self.quiz_failed.remove(&ix);
                self.quiz_pending.insert(ix, revision);
                q.saved = false;
            }
        }
        let nav = self.navigation;
        self.queue_quiz_write(question_ix.map(|ix| (nav, ix)), move |tx, waker| {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                client.quiz_save_page(&data, question_ix, false)
            }))
            .map_err(|_| "Quiz writer failed".to_owned())
            .and_then(|result| result.map_err(|e| e.to_string()));
            let _ = tx.send_blocking(AppMsg::QuizSaved {
                question_ix,
                nav,
                revision,
                result: res,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn submit_active_quiz(&mut self) {
        self.sync_quiz_inputs();
        let Some(qs) = &mut self.quiz else { return };
        if qs.submitting {
            return;
        }
        let Some(data) = qs.page_data.clone() else {
            return;
        };
        let Some(client) = self.client.clone() else {
            qs.error = Some("Offline. Cannot submit quiz.".into());
            return;
        };
        qs.submitting = true;
        qs.submit_step = Some(views::quiz::SubmitStep::Saving);
        qs.error = None;
        let nav = self.navigation;
        self.queue_quiz_write(None, move |tx, waker| {
            // The card can't be closed while this runs, so it must always answer.
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                client.quiz_submit(&data, || {
                    let _ = tx.send_blocking(AppMsg::QuizSubmitSending { nav });
                    if let Some(w) = &waker {
                        w();
                    }
                })
            }))
            .map_err(|_| "Quiz writer failed".to_owned())
            .and_then(|result| result.map_err(|e| e.to_string()))
            .map(|()| data.attempt_id);
            let _ = tx.send_blocking(AppMsg::QuizSubmitted { nav, result: res });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn pick_inspector_assignment_files(&mut self, topic_id: u64, tx: &mut Tx) {
        tx.pick_files(
            rune::FileDialogOptions::default(),
            move |s: &mut RustZone, res, _| {
                if let Ok(Some(handles)) = res {
                    s.add_inspector_assignment_files(topic_id, handles);
                }
            },
        );
    }

    pub(crate) fn add_inspector_assignment_files(
        &mut self,
        topic_id: u64,
        handles: Vec<rune::FileHandle>,
    ) {
        let Some(ContentPreview::Assignment { submit, .. }) =
            self.content_previews.get_mut(&topic_id)
        else {
            return;
        };
        submit.drop_hover = false;
        if submit.submitting {
            return;
        }
        self.spawn_bulk(move |tx, waker| {
            let paths: Vec<_> = handles
                .iter()
                .filter_map(|handle| lecturer_files::materialize_file(handle).ok())
                .filter(|path| path.is_file())
                .collect();
            let failed = handles.len() - paths.len();
            let _ = tx.send_blocking(AppMsg::InspectorAssignmentFiles(topic_id, paths, failed));
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub fn submit_inspector_assignment_work(&mut self, topic_id: u64) {
        let Some(ContentPreview::Assignment { detail, submit, .. }) =
            self.content_previews.get_mut(&topic_id)
        else {
            return;
        };
        if submit.submitting || submit.selected_files.is_empty() {
            return;
        }
        let (known, files) = (detail.as_ref().clone(), submit.selected_files.clone());
        if self.recheck_uploads(&known, &files) {
            return;
        }
        let Some(ContentPreview::Assignment { detail, submit, .. }) =
            self.content_previews.get_mut(&topic_id)
        else {
            return;
        };
        let Some(client) = self.client.clone() else {
            submit.error = Some("Not connected".into());
            return;
        };
        submit.submitting = true;
        submit.error = None;
        submit.success = None;
        let nav = self.navigation;
        let course_id = detail.course_id;
        let folder_id = detail.id;
        let files = submit.selected_files.clone();
        let comment = if self.inspector_comment_topic == Some(topic_id) {
            self.assignment_comment_edit.text.clone()
        } else {
            String::new()
        };
        let before = detail.clone();
        let receipt = self.new_receipt(&before);
        let label = if files.len() == 1 {
            files[0]
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            format!("{} files", files.len())
        };
        let transfer_id = self.transfers.begin_upload(label);
        self.spawn_dedicated(move |tx, waker| {
            let res = client
                .submit_assignment(
                    course_id,
                    folder_id,
                    &comment,
                    &files,
                    transfer::reporter(transfer_id, tx.clone(), waker.clone()),
                )
                .map_err(|e| e.to_string());
            let (res, sent) = match res {
                Ok(sent) => (Ok(()), Some(sent)),
                Err(e) => (Err(e), None),
            };
            let message = match &res {
                Ok(()) => "Assignment submitted!".into(),
                Err(e) => format!("Assignment submission failed: {e}"),
            };
            let _ = tx.send_blocking(AppMsg::TransferFinished {
                id: transfer_id,
                message,
            });
            let _ = tx.send_blocking(AppMsg::AssignmentSubmitted {
                nav,
                course_id,
                folder_id,
                result: res,
            });
            if let Some(w) = &waker {
                w();
            }
            let Some(sent) = sent else { return };
            let result = client
                .assignment_detail(course_id, folder_id)
                .map_err(|e| e.to_string());
            let detail = result.as_ref().ok().cloned();
            let _ = tx.send_blocking(AppMsg::AssignmentSubmissionRefreshed {
                course_id,
                folder_id,
                result,
            });
            if let Some(w) = &waker {
                w();
            }
            receipts::after_upload(&client, receipt, sent, detail, &tx, &waker);
        });
    }

    pub fn pick_assignment_files(&mut self, tx: &mut Tx) {
        let nav = self.navigation;
        tx.pick_files(
            rune::FileDialogOptions::default(),
            move |s: &mut RustZone, res, _| {
                if nav == s.navigation
                    && let Ok(Some(handles)) = res
                {
                    s.add_assignment_files(handles);
                }
            },
        );
    }

    fn add_assignment_files(&mut self, handles: Vec<rune::FileHandle>) {
        let Some(a) = &mut self.assignment else {
            return;
        };
        a.drop_hover = false;
        if a.submitting || a.loading || a.detail.is_none() {
            return;
        }
        let nav = self.navigation;
        self.spawn_bulk(move |tx, waker| {
            let paths: Vec<_> = handles
                .iter()
                .filter_map(|handle| lecturer_files::materialize_file(handle).ok())
                .filter(|path| path.is_file())
                .collect();
            let failed = handles.len() - paths.len();
            let _ = tx.send_blocking(AppMsg::AssignmentFiles(nav, paths, failed));
            if let Some(w) = waker {
                w();
            }
        });
    }

    fn update_assessment_status(
        &mut self,
        kind: api::DeadlineKind,
        course_id: u64,
        id: u64,
        submitted: bool,
        score: Option<String>,
    ) {
        if let Some(list) = self.deadlines_cache.get_mut(&course_id)
            && let Some(deadline) = list.iter_mut().find(|d| d.kind == kind && d.id == id)
        {
            let confirmed = Some(submitted || deadline.submitted == Some(true));
            if deadline.submitted == confirmed && (score.is_none() || deadline.score == score) {
                return;
            }
            deadline.submitted = confirmed;
            if score.is_some() {
                deadline.score = score;
            }
            if !self.is_demo_scene {
                cache::save_deadlines(course_id, list);
            }
        }
        self.bump_data_rev();
    }

    pub fn submit_assignment_work(&mut self) {
        let Some(a) = &mut self.assignment else {
            return;
        };
        if a.submitting || a.selected_files.is_empty() {
            return;
        }
        let files = a.selected_files.clone();
        if let Some(detail) = a.detail.clone()
            && self.recheck_uploads(&detail, &files)
        {
            return;
        }
        let Some(a) = &mut self.assignment else {
            return;
        };
        let client = self.client.clone();
        if client.is_none() && !self.is_demo_scene {
            a.error = Some("Not connected".into());
            return;
        }
        a.submitting = true;
        a.error = None;
        a.success = None;
        a.measure_files();
        let nav = self.navigation;
        let course_id = a.course_id;
        let folder_id = a.folder_id;
        let files = a.selected_files.clone();
        let comment = self.assignment_comment_edit.text.clone();
        let before = a.detail.clone().unwrap_or_else(|| AssignmentDetail {
            id: folder_id,
            course_id,
            ..Default::default()
        });
        let receipt = self.new_receipt(&before);
        let label = if files.len() == 1 {
            files[0]
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            format!("{} files", files.len())
        };
        let transfer_id = self.transfers.begin_upload(label);
        if let Some(a) = &mut self.assignment {
            a.flow = views::submission::SubmitFlow {
                transfer: Some(transfer_id),
                sizes: std::mem::take(&mut a.flow.sizes),
                ..Default::default()
            };
        }
        let Some(client) = client else {
            self.simulate_submission(transfer_id, comment);
            return;
        };
        self.spawn_dedicated(move |tx, waker| {
            let res = client
                .submit_assignment(
                    course_id,
                    folder_id,
                    &comment,
                    &files,
                    transfer::reporter(transfer_id, tx.clone(), waker.clone()),
                )
                .map_err(|e| e.to_string());
            let (res, sent) = match res {
                Ok(sent) => (Ok(()), Some(sent)),
                Err(e) => (Err(e), None),
            };
            let message = match &res {
                Ok(()) => "Assignment submitted!".into(),
                Err(e) => format!("Assignment submission failed: {e}"),
            };
            let _ = tx.send_blocking(AppMsg::TransferFinished {
                id: transfer_id,
                message,
            });
            let _ = tx.send_blocking(AppMsg::AssignmentSubmitted {
                nav,
                course_id,
                folder_id,
                result: res,
            });
            if let Some(w) = &waker {
                w();
            }
            let Some(sent) = sent else { return };
            let result = client
                .assignment_detail(course_id, folder_id)
                .map_err(|e| e.to_string());
            let detail = result.as_ref().ok().cloned();
            let _ = tx.send_blocking(AppMsg::AssignmentSubmissionRefreshed {
                course_id,
                folder_id,
                result,
            });
            if let Some(w) = &waker {
                w();
            }
            receipts::after_upload(&client, receipt, sent, detail, &tx, &waker);
        });
    }

    pub fn resource(&mut self, topic: Arc<Topic>, open: bool, reveal: bool) {
        let rev = cache::topic_revision(&topic);
        if let Some(path) = self.downloads.get_existing(topic.topic_id, &rev) {
            if reveal {
                let _ = platform::show_in_folder(&path);
            } else if open {
                if platform::open_target(&path).is_ok() {
                    self.record_file_read(topic.topic_id);
                }
            } else {
                self.record_file_read(topic.topic_id);
                self.push_toast(format!("Already downloaded: {}", topic.title));
            }
            return;
        }
        let Some(client) = self.client.clone() else {
            self.push_toast("Offline — cannot download file");
            return;
        };
        let topic_id = topic.topic_id;
        let title = topic.title.clone();
        if !self.downloading.insert(topic_id) {
            return;
        }
        let transfer_id = self.transfers.begin(title.clone());
        self.spawn_download(move |tx, waker| {
            let res = client
                .download_with_progress(
                    &topic,
                    transfer::reporter(transfer_id, tx.clone(), waker.clone()),
                )
                .map_err(|e| e.to_string());
            let _ = tx.send_blocking(AppMsg::TopicDownloaded {
                transfer_id,
                topic_id,
                title,
                revision: rev,
                open,
                reveal,
                result: res,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn download_visible_resources(&mut self) {
        self.download_resources(false);
    }

    pub(crate) fn cancel_batch_download(&mut self) {
        if let Some(cancel) = &self.batch_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn download_resources(&mut self, selected_only: bool) {
        if self.batch_cancel.is_some() {
            return;
        }
        let Some(client) = self.client.clone() else {
            self.push_toast("Offline — cannot download files");
            return;
        };
        let topics: Vec<Arc<Topic>> = self
            .course_search
            .file_indices(&self.rows)
            .iter()
            .map(|&i| &self.rows[i])
            .filter(|r| !selected_only || self.selected_downloads.contains(&r.topic.topic_id))
            .filter(|r| r.topic.file() && !r.is_cached && self.downloading.insert(r.topic.topic_id))
            .map(|r| Arc::clone(&r.topic))
            .collect();
        self.run_batch_download(client, topics);
    }

    /// Downloads files that may not be in the list on screen, such as a folder's.
    fn download_topics(&mut self, mut topics: Vec<Arc<Topic>>) {
        if self.batch_cancel.is_some() {
            self.push_toast("Other files are still downloading");
            return;
        }
        let Some(client) = self.client.clone() else {
            self.push_toast("Offline — cannot download files");
            return;
        };
        topics.retain(|t| self.downloading.insert(t.topic_id));
        self.run_batch_download(client, topics);
    }

    fn run_batch_download(&mut self, client: Client, topics: Vec<Arc<Topic>>) {
        if topics.is_empty() {
            self.push_toast("All visible files are already downloaded");
            return;
        }
        for topic in &topics {
            self.selected_downloads.remove(&topic.topic_id);
        }
        self.push_toast(format!("Downloading {} files…", topics.len()));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.batch_cancel = Some(Arc::clone(&cancel));
        self.spawn_bulk(move |tx, waker| {
            let ids: Vec<_> = topics.iter().map(|t| t.topic_id).collect();
            let work = Mutex::new(topics.into_iter());
            let saved = Mutex::new(Vec::new());
            let error = Mutex::new(None);
            std::thread::scope(|scope| {
                for _ in 0..ids.len().min(4) {
                    scope.spawn(|| {
                        while !cancel.load(Ordering::Relaxed) {
                            let Some(t) = work.lock().unwrap_or_else(|e| e.into_inner()).next()
                            else {
                                break;
                            };
                            match client.download_with_progress_cancel(&t, Some(&cancel), |_, _| {})
                            {
                                Ok(path) => saved.lock().unwrap_or_else(|e| e.into_inner()).push((
                                    t.topic_id,
                                    path,
                                    cache::topic_revision(&t),
                                )),
                                Err(e) => {
                                    error
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .get_or_insert(e.to_string());
                                }
                            }
                        }
                    });
                }
            });
            let saved = saved.into_inner().unwrap_or_else(|e| e.into_inner());
            let failed = ids.len() - saved.len();
            let _ = tx.send_blocking(AppMsg::BatchDownloadDone {
                cancelled: failed > 0 && cancel.load(Ordering::Relaxed),
                ids,
                saved,
                failed,
                error: error.into_inner().unwrap_or_else(|e| e.into_inner()),
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    fn header(
        &self,
        is_mobile: bool,
        viewport_w: f32,
        safe_top: f32,
        safe_left: f32,
        safe_right: f32,
        chrome_insets: rune::ChromeInsets,
    ) -> El {
        let p = palette();
        // Below this the search field and sign-in collapse to icons so the tabs keep their labels.
        let show_signin = self.offline && !self.session_pending();
        // Tab widths are set here so one thumb can glide between them. They come from the
        // measured label, at the active weight, so every tab has the same side padding.
        const TAB_ICON: f32 = 14.0;
        const TAB_GAP: f32 = 7.0;
        const TAB_PAD_X: f32 = 14.0;
        let tab_w = |label: &str| {
            let (label_w, _) = rune::text::measure(label, &[], font_ui(12.5, 600.0), None);
            (TAB_PAD_X * 2.0 + TAB_ICON + TAB_GAP + label_w).ceil()
        };
        let tabs_w: f32 = ["Courses", "Deadlines", "News", "Grades", "Calendar"]
            .map(tab_w)
            .iter()
            .sum();
        let compact = viewport_w
            < tabs_w
                + 550.0
                + chrome_insets.leading
                + chrome_insets.trailing
                + if show_signin { 100.0 } else { 0.0 };
        // Utility icons sit back on desktop so the tabs lead.
        let action_fg = if is_mobile {
            rgb(p.foreground)
        } else {
            tint(p.foreground, 0xb4)
        };
        let nav_tabs = || {
            const TABS: [(&str, &str, &str, View); 5] = [
                ("nav/courses", "Courses", "grid", View::Courses),
                ("nav/deadlines", "Deadlines", "clock", View::Deadlines),
                ("nav/announcements", "News", "news", View::Announcements),
                ("nav/grades", "Grades", "grade", View::Grades),
                ("nav/calendar", "Calendar", "calendar-day", View::Calendar),
            ];
            const PAD: f32 = 3.0;
            const TAB_H: f32 = 28.0;
            let mut tabs = row().items_center();
            let mut thumb = None;
            let mut x = PAD;
            for (key, label, icon_name, target) in TABS {
                let active = self.view == target;
                let w = tab_w(label);
                if active {
                    thumb = Some((x, w));
                }
                x += w;
                let fg = if active { rgb(p.accent) } else { rgb(p.muted) };
                let mut tab = row()
                    .key(key)
                    .role("tab")
                    .size(w, TAB_H)
                    .shrink_by(0.0)
                    .center()
                    .gap(TAB_GAP)
                    .radius(r_sm())
                    .continuous_corners()
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.set_view(target))
                    .on_double_press_tx(move |_: &mut RustZone, tx: &mut Tx| {
                        if let Some(sk) = Destination::Page(target).scroll_key() {
                            tx.scroll_to(sk, 0.0, 0.0);
                        }
                    })
                    .child(icon(icon_name, TAB_ICON, fg))
                    .child(
                        text(label)
                            .font(font_ui(12.5, if active { 600.0 } else { 500.0 }))
                            .color(fg),
                    );
                if !active {
                    tab = tab.hover_fill(tint(p.foreground, 0x0c));
                }
                tabs = tabs.child(motion::interactive(tab));
            }
            let mut track = el()
                .key("header/tabs")
                .h(TAB_H + PAD * 2.0)
                .padding(PAD)
                .shrink_by(0.0)
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, ui::divider_subtle());
            if let Some((left, w)) = thumb {
                track = track.child(
                    el().key("header/tab-thumb")
                        .absolute(left, PAD)
                        .size(w, TAB_H)
                        .radius(r_sm())
                        .continuous_corners()
                        .fill(tint(p.accent, 0x22))
                        .border(1.0, tint(p.accent, 0x50))
                        .motion(motion::glide()),
                );
            }
            track.child(tabs)
        };

        let has_subview = self.doc_preview.is_some()
            || self.reader.is_some()
            || self.quiz.is_some()
            || self.assignment.is_some();

        let navigation_controls = |in_course: bool| {
            let nav_btn = |key: &str, name: &str, hint: &str| {
                let btn = icon_button(key, name, hint).size(30.0, 30.0);
                if is_mobile {
                    btn.radius(15.0)
                } else {
                    btn.radius(ui::r_sm())
                }
            };
            let back = self.can_navigate_back();
            let forward = self.can_navigate_forward();
            let mut items = Vec::with_capacity(3);
            if back || !is_mobile {
                let mut btn = nav_btn("header/back", "back", "Back")
                    .on_press(|s: &mut RustZone| s.navigate_back())
                    .disabled(!back)
                    .opacity(if back { 1.0 } else { 0.32 });
                if !is_mobile {
                    btn = btn.help_keys([ui::alt_key(), "←"]);
                }
                items.push(btn);
            }
            if forward || !is_mobile {
                let mut btn = nav_btn("header/forward", "arrow", "Forward")
                    .on_press(|s: &mut RustZone| s.navigate_forward())
                    .disabled(!forward)
                    .opacity(if forward { 1.0 } else { 0.32 });
                if !is_mobile {
                    btn = btn.help_keys([ui::alt_key(), "→"]);
                }
                items.push(btn);
            }
            if in_course {
                items.push(
                    nav_btn("header/home", "home", "Home").on_press(|s: &mut RustZone| s.home()),
                );
            }
            let group = row().key("header/navigation");
            let mut controls = if is_mobile {
                if items.len() <= 1 {
                    let (fill, rim, shadow) = ui::glass_tokens();
                    group
                        .size(36.0, 36.0)
                        .center()
                        .radius(18.0)
                        .continuous_corners()
                        .fill(fill)
                        .border(1.0, rim)
                        .shadow(4.0, 14.0, shadow)
                        .shrink_by(0.0)
                } else {
                    ui::glass_capsule(group)
                }
            } else {
                group.h(34.0).gap(2.0).items_center().shrink_by(0.0)
            };
            for item in items {
                controls = controls.child(item);
            }
            controls
        };
        let mobile_course = self
            .course
            .as_ref()
            .filter(|_| is_mobile && !has_subview && self.view == View::Course);
        let left = if mobile_course.is_some() {
            navigation_controls(true)
        } else if let Some(course) = &self.course
            && (self.view == View::Course || has_subview)
        {
            let controls = if has_subview {
                ui::bar_back_button("header/back").on_press(|s: &mut RustZone| s.navigate_back())
            } else {
                navigation_controls(true)
            };
            let title = col()
                .gap(1.0)
                .child(
                    text(course.title())
                        .font(font_ui(13.5, 600.0))
                        .color(rgb(p.foreground))
                        .truncate(),
                )
                .child(
                    row()
                        .min_w(0.0)
                        .items_center()
                        .gap(10.0)
                        .child(
                            text(course.label())
                                .font(font_ui(11.0, 400.0))
                                .color(rgb(p.muted))
                                .min_w(0.0)
                                .truncate(),
                        )
                        .children(self.group_label(course.id)),
                );
            row()
                .items_center()
                .gap(10.0)
                .grow(1.0)
                .min_w(0.0)
                .child(controls)
                .child(title.grow(1.0).min_w(0.0))
        } else if has_subview {
            let subview_title: Option<(String, Option<String>)> = if let Some(a) = &self.assignment
            {
                let t = a
                    .detail
                    .as_ref()
                    .map(|d| d.name.clone())
                    .or_else(|| a.topic.as_ref().map(|t| t.title.clone()))
                    .unwrap_or_else(|| "Assignment".into());
                let sub = self
                    .courses
                    .iter()
                    .find(|c| c.id == a.course_id)
                    .map(|c| c.title().to_owned());
                Some((t, sub))
            } else if let Some(q) = &self.quiz {
                self.courses
                    .iter()
                    .find(|c| c.id == q.course_id)
                    .map(|c| (c.title().to_owned(), Some(c.label().to_owned())))
            } else {
                None
            };

            let mut r = row()
                .items_center()
                .gap(10.0)
                .grow(1.0)
                .min_w(0.0)
                .child(if is_mobile {
                    ui::glass_circle_button("header/back", "back", "Back (Esc)")
                        .on_press(|s: &mut RustZone| s.navigate_back())
                } else {
                    ui::bar_back_button("header/back")
                        .on_press(|s: &mut RustZone| s.navigate_back())
                });
            if let Some((title, subtitle)) = subview_title {
                let mut title_col = col().grow(1.0).min_w(0.0).gap(1.0).child(
                    text(title)
                        .font(font_ui(13.5, 600.0))
                        .color(rgb(p.foreground))
                        .truncate(),
                );
                if let Some(sub) = subtitle {
                    title_col = title_col.child(
                        text(sub)
                            .font(font_ui(11.0, 400.0))
                            .color(rgb(p.muted))
                            .truncate(),
                    );
                }
                r = r.child(title_col);
            }
            r
        } else if is_mobile {
            let title = match self.view {
                View::Courses => "Courses",
                View::Deadlines => "Deadlines",
                View::Announcements => "News",
                View::Grades => "Grades",
                View::Calendar => "Calendar",
                View::Course => "Course",
            };
            text(title)
                .key("header/page-title")
                .font(font_ui(24.0, 700.0))
                .color(rgb(p.foreground))
                .truncate()
                .grow(1.0)
                .min_w(0.0)
        } else {
            nav_tabs()
        };

        let left = if self.view != View::Course
            && !has_subview
            && (!is_mobile || self.can_navigate_back() || self.can_navigate_forward())
        {
            let mut r = row()
                .items_center()
                .gap(if is_mobile { 8.0 } else { 12.0 })
                .child(navigation_controls(false))
                .child(left);
            if is_mobile {
                r = r.grow(1.0).min_w(0.0);
            }
            r
        } else {
            left
        };

        let mobile_search_active = is_mobile && (self.searching || !self.query().is_empty());
        let search_box = if self.searching || !self.query().is_empty() {
            let mut wrap = row()
                .key("topbar/search-wrap")
                .h(34.0)
                .px(10.0)
                .items_center()
                .gap(6.0)
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, tint(p.accent, 0x80))
                .motion(motion::snappy())
                .child(icon("search", 13.5, rgb(p.muted)))
                .child(
                    text_input(&self.search_edit, font_ui(12.5, 400.0))
                        .key("topbar/search")
                        .label("Filter courses or resources")
                        .single_line()
                        .grow(1.0)
                        .color(rgb(p.foreground))
                        .placeholder("Filter…", rgb(p.muted))
                        .on_edit(|s: &mut RustZone| &mut s.search_edit),
                )
                .child(
                    el().key("topbar/search-clear")
                        .size(22.0, 22.0)
                        .center()
                        .radius(4.0)
                        .cursor(Cursor::Pointer)
                        .hover_fill(tint(p.foreground, 0x16))
                        .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                            s.searching = false;
                            s.search_edit.clear();
                            s.rebuild_visible_courses();
                            s.rebuild_rows();
                            tx.blur();
                        })
                        .child(icon("close", 12.0, rgb(p.muted))),
                );
            if is_mobile {
                wrap = wrap.w_full();
            } else {
                wrap = wrap.w(248.0);
            }
            wrap
        } else if is_mobile || compact {
            let mut btn = icon_control(
                "topbar/palette-trigger",
                "Search",
                icon("search", 16.0, action_fg),
            )
            .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                s.open_palette(tx);
            });
            if !is_mobile {
                btn = btn.help_keys([ui::cmd_key(), "K"]);
            }
            btn
        } else {
            motion::interactive(
                row()
                    .key("topbar/palette-trigger")
                    .w(248.0)
                    .h(34.0)
                    .pl(11.0)
                    .pr(7.0)
                    .items_center()
                    .gap(8.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, ui::divider_subtle())
                    .hover_fill(rgb(p.raised))
                    .hover_border(tint(p.foreground, 0x26))
                    .cursor(Cursor::Pointer)
                    .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                        s.open_palette(tx);
                    })
                    .child(icon("search", 13.5, rgb(p.muted)))
                    .child(
                        text("Jump or search…")
                            .font(font_ui(12.5, 400.0))
                            .color(rgb(p.muted))
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(kbd(format!("{}K", platform::MOD_PREFIX))),
            )
        };

        let fetch = self.visible_fetch();
        let is_refreshing = fetch.is_some()
            || self.session_pending()
            || self.reader.as_ref().is_some_and(|r| r.loading)
            || self.doc_preview.as_ref().is_some_and(|p| p.loading)
            || self.assignment.as_ref().is_some_and(|a| a.loading)
            || self.quiz.as_ref().is_some_and(|q| q.loading);
        let mut refresh_hint = "Refresh (R)".to_owned();
        let refresh_icon = if is_refreshing {
            let mut spinner = icon("loader", 14.0, rgb(p.accent))
                .key("header/fetch")
                .animate_if_enabled(LoopSpec::rotation(1.0))
                .role("progressbar");
            if self.session_pending() {
                refresh_hint = self.session_progress_label().to_owned();
            } else if let Some(progress) = fetch {
                let base = progress.label.trim_end_matches('…');
                refresh_hint = match (progress.detail.as_deref(), progress.fraction) {
                    (Some(course), Some(fraction)) => {
                        spinner = spinner.range_value(fraction as f64, 0.0, 1.0);
                        format!("{base}: {course} ({:.0}%)", fraction * 100.0)
                    }
                    (Some(course), None) => format!("{base}: {course}"),
                    (None, Some(fraction)) => {
                        spinner = spinner.range_value(fraction as f64, 0.0, 1.0);
                        format!("{base} ({:.0}%)", fraction * 100.0)
                    }
                    (None, None) => progress.label,
                };
            }
            spinner.label(&refresh_hint)
        } else {
            icon("refresh", 16.0, action_fg).key("header/refresh-icon")
        };

        let unread = self.has_notifications();
        let mut bell = el().size(22., 22.).center().child(icon(
            "bell",
            if is_mobile { 20. } else { 17. },
            if self.notification_limit > 0 {
                rgb(p.accent)
            } else {
                action_fg
            },
        ));
        if unread {
            bell = bell.child(
                el().key("header/unread")
                    .absolute(13., -1.)
                    .size(10., 10.)
                    .radius(5.)
                    .fill(rgb(p.accent))
                    .border(2., rgb(p.panel)),
            );
        }
        let notifications = if has_subview {
            el()
        } else {
            icon_control(
                "header/notifications",
                if unread {
                    "Notifications (unread)"
                } else {
                    "Notifications"
                },
                bell,
            )
            .on_press(|s: &mut RustZone| s.open_notifications())
        };

        let refresh = icon_control("header/refresh", &refresh_hint, refresh_icon)
            .on_press(|s: &mut RustZone| s.refresh());
        let (right, mobile_search_row) = if let Some(course) = mobile_course {
            let folder = (self.course_tab == CourseTab::Content
                && self.lecturer.content_mode == lecturer::ContentMode::Browse)
                .then(|| self.open_folder_names())
                .flatten();
            let title = if let Some((name, parent)) = folder {
                // The back button beside it goes up to the folder this one is in.
                let place = parent.unwrap_or_else(|| course.title().to_owned());
                col()
                    .key("header/folder")
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        text(name.as_str())
                            .help(name.as_str())
                            .font(font_ui(14.5, 650.0))
                            .color(rgb(p.foreground))
                            .truncate(),
                    )
                    .child(
                        text(place)
                            .font(font_ui(11.5, 400.0))
                            .color(tint(p.foreground, 0x90))
                            .truncate(),
                    )
            } else {
                let group = self.group_label(course.id);
                let title = text(course.title())
                    .key("header/course-title")
                    .help(course.title())
                    .font(font_ui(13.5, 600.0).lh(17.0))
                    .color(rgb(p.foreground))
                    .min_w(0.0);
                match group {
                    Some(group) => col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(title.truncate())
                        .child(group),
                    None => title.wrap().max_lines(2).grow(1.0),
                }
            };
            let controls = row()
                .grow(1.0)
                .min_w(0.0)
                .items_center()
                .gap(8.0)
                .child(title)
                .child(ui::glass_capsule(row()).child(refresh));
            (controls, None)
        } else if is_mobile {
            let mut glass_group = ui::glass_capsule(row().key("header/actions"));
            let search_row = if mobile_search_active {
                Some(search_box)
            } else {
                glass_group = glass_group.child(search_box);
                None
            };
            if show_signin {
                glass_group = glass_group.child(
                    icon_control("header/signin", "Sign in", icon("key", 15.0, rgb(p.yellow)))
                        .fill(tint(p.yellow, 0x22))
                        .border(1.0, tint(p.yellow, 0x48))
                        .on_press(|s: &mut RustZone| s.cookie_modal = true),
                );
            }
            if !has_subview {
                glass_group = glass_group.child(notifications);
            }
            (
                glass_group.child(refresh).child(
                    icon_button("header/settings", "settings", "Settings")
                        .on_press(|s: &mut RustZone| s.open_settings()),
                ),
                search_row,
            )
        } else {
            let mut r = row().items_center().gap(4.0).child(search_box);
            if !compact {
                r = r.child(el().w(4.0));
            }
            if show_signin && compact {
                r = r.child(
                    icon_control("header/signin", "Sign in", icon("key", 15.0, rgb(p.yellow)))
                        .fill(tint(p.yellow, 0x22))
                        .on_press(|s: &mut RustZone| s.cookie_modal = true),
                );
            } else if show_signin {
                r = r.child(motion::interactive(
                    row()
                        .key("header/signin")
                        .px(10.0)
                        .py(6.0)
                        .items_center()
                        .gap(6.0)
                        .radius(r_md())
                        .continuous_corners()
                        .fill(tint(p.yellow, 0x26))
                        .border(1.0, tint(p.yellow, 0x55))
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut RustZone| s.cookie_modal = true)
                        .child(icon("key", 13.5, rgb(p.yellow)))
                        .child(
                            text("Sign in")
                                .font(font_ui(12.0, 600.0))
                                .color(rgb(p.yellow)),
                        ),
                ));
            }
            // An empty slot here would still take a gap and push the icons apart.
            if !has_subview {
                r = r.child(notifications);
            }
            (
                r.child(refresh.help_keys([ui::cmd_key(), "R"]))
                    .child(
                        icon_control(
                            "header/settings",
                            "Settings",
                            icon("settings", 16.0, action_fg),
                        )
                        .help_keys([ui::cmd_key(), ","])
                        .on_press(|s: &mut RustZone| s.open_settings()),
                    )
                    .child(
                        icon_control(
                            "header/help",
                            "Keyboard shortcuts",
                            icon("help", 16.0, action_fg),
                        )
                        .help_keys(["?"])
                        .on_press_tx(|s: &mut RustZone, tx: &mut Tx| s.toggle_help(tx)),
                    ),
                None,
            )
        };

        let desktop_course_actions = if !is_mobile
            && !has_subview
            && self.view == View::Course
            && let Some(course) = &self.course
        {
            let course_id = course.id;
            Some(
                row()
                    .items_center()
                    .gap(4.0)
                    .child(self.offline_button(course_id))
                    .child(
                        icon_button("course/web", "external", "Open in LearningZone").on_press(
                            move |s: &mut RustZone| {
                                s.open_url(&format!("/d2l/home/{course_id}"));
                            },
                        ),
                    ),
            )
        } else {
            None
        };

        let mut hdr = col()
            .key("app/header")
            .w_full()
            .pt(safe_top)
            .pl(safe_left)
            .pr(safe_right)
            .window_drag();
        if is_mobile {
            let inset = 16.0;
            hdr = hdr.fill(rgb(p.background)).child(
                row()
                    .w_full()
                    .pt(10.0)
                    .pb(if mobile_search_row.is_some() {
                        4.0
                    } else {
                        6.0
                    })
                    .pl(inset + chrome_insets.leading)
                    .pr(inset + chrome_insets.trailing)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(left)
                    .child(right),
            );
            if let Some(search_row) = mobile_search_row {
                hdr = hdr.child(
                    row()
                        .w_full()
                        .pt(2.0)
                        .pb(6.0)
                        .pl(inset + chrome_insets.leading)
                        .pr(inset + chrome_insets.trailing)
                        .child(search_row),
                );
            }
        } else if let Some(course_actions) = desktop_course_actions {
            hdr = hdr
                .fill(rgb(p.sidebar))
                .border_sides([0.0, 0.0, 1.0, 0.0], divider_color())
                .child(
                    row()
                        .w_full()
                        .h(52.0)
                        .pl(16.0 + chrome_insets.leading)
                        .pr(16.0 + chrome_insets.trailing)
                        .items_center()
                        .justify_between()
                        .gap(12.0)
                        .child(left)
                        .child(
                            row()
                                .items_center()
                                .gap(6.0)
                                .shrink_by(0.0)
                                .child(course_actions)
                                .child(el().w(1.0).h(18.0).mx(2.0).fill(ui::divider_subtle()))
                                .child(right),
                        ),
                );
        } else {
            hdr = hdr
                .fill(rgb(p.sidebar))
                .border_sides([0.0, 0.0, 1.0, 0.0], divider_color())
                .child(
                    row()
                        .w_full()
                        .h(52.0)
                        .pl(16.0 + chrome_insets.leading)
                        .pr(16.0 + chrome_insets.trailing)
                        .items_center()
                        .justify_between()
                        .gap(12.0)
                        .child(left)
                        .child(right.shrink_by(0.0)),
                );
        }
        hdr
    }

    /// What the phone's bar offers on this page, the most used first.
    fn phone_nav_items(&self) -> Vec<NavItem> {
        use NavTarget::{Page, SwitchTeaching, Tab};
        use lecturer_manage::ManageTab;
        if self.view != View::Course {
            return vec![
                ("mnav/courses", "Courses", "grid", Page(View::Courses)),
                (
                    "mnav/deadlines",
                    "Deadlines",
                    "clock",
                    Page(View::Deadlines),
                ),
                (
                    "mnav/calendar",
                    "Calendar",
                    "calendar-day",
                    Page(View::Calendar),
                ),
                (
                    "mnav/announcements",
                    "News",
                    "news",
                    Page(View::Announcements),
                ),
                ("mnav/grades", "Grades", "grade", Page(View::Grades)),
            ];
        }
        let teaching = |tab| Tab(CourseTab::Teaching(tab));
        if matches!(self.course_tab, CourseTab::Teaching(_)) {
            return vec![
                (
                    "cmnav/create",
                    "Create",
                    "plus",
                    teaching(ManageTab::Create),
                ),
                (
                    "cmnav/manage",
                    "Manage",
                    "settings",
                    teaching(ManageTab::Items),
                ),
                (
                    "cmnav/marking",
                    "Marking",
                    "clipboard-check",
                    teaching(ManageTab::Marking),
                ),
                (
                    "cmnav/classlist",
                    "Classlist",
                    "people",
                    teaching(ManageTab::Classlist),
                ),
                (
                    "cmnav/at-risk",
                    "At risk",
                    "eye",
                    teaching(ManageTab::AtRisk),
                ),
                ("cmnav/teach", "Back to course", "layers", SwitchTeaching),
            ];
        }
        let mut items = vec![
            (
                "cmnav/activity",
                "Activity",
                "bell",
                Tab(CourseTab::Activity),
            ),
            (
                "cmnav/content",
                "Content",
                "layers",
                Tab(CourseTab::Content),
            ),
            ("cmnav/files", "Files", "folder", Tab(CourseTab::Files)),
            (
                "cmnav/quizzes",
                "Quizzes",
                "clipboard-check",
                Tab(CourseTab::Quizzes),
            ),
            ("cmnav/grades", "Grades", "grade", Tab(CourseTab::Grades)),
            ("cmnav/tools", "Tools", "grid", Tab(CourseTab::Tools)),
        ];
        if self
            .course
            .as_ref()
            .is_some_and(|c| self.has_teaching_access(c.id))
        {
            items.push(("cmnav/teach", "Teach", "cap", SwitchTeaching));
        }
        items
    }

    fn nav_target_active(&self, target: NavTarget) -> bool {
        match target {
            NavTarget::Page(view) => self.view == view,
            NavTarget::Tab(tab) => self.course_tab == tab,
            NavTarget::SwitchTeaching => false,
        }
    }

    fn go_to_nav_target(&mut self, target: NavTarget, tx: &mut Tx) {
        self.nav_more_open = false;
        match target {
            NavTarget::Page(view) => self.set_view(view),
            NavTarget::Tab(tab) => self.press_course_tab(tab, tx),
            NavTarget::SwitchTeaching => self.switch_teaching_tabs(),
        }
    }

    /// The floating bar at the bottom of a phone: a few big tabs, and More for the others.
    fn phone_nav(
        &self,
        key: &str,
        [viewport_w, viewport_h]: [f32; 2],
        [safe_left, safe_right, safe_bottom]: [f32; 3],
    ) -> El {
        const HEIGHT: f32 = 66.0;
        const PAD: f32 = 5.0;
        let p = palette();
        let items = self.phone_nav_items();
        let (pinned, others) = items.split_at(NAV_PINNED);
        let active = pinned
            .iter()
            .position(|item| self.nav_target_active(item.3));
        // While one of the others is open, its name stands in for More.
        let other = others.iter().find(|item| self.nav_target_active(item.3));
        let room = (viewport_w - safe_left - safe_right).max(1.0);
        let bar_w = (room - 24.0).clamp(1.0, 420.0);
        let tab_w = (bar_w - PAD * 2.0) / (NAV_PINNED + 1) as f32;
        let tab_h = HEIGHT - PAD * 2.0;
        // One size for every label, smaller on the narrowest phones to keep them whole.
        let width = |label| rune::text::measure(label, &[], font_ui(11.5, 650.0), None).0;
        let widest = items.iter().map(|item| width(item.1));
        let widest = widest.take(NAV_PINNED).fold(1.0, f32::max);
        let size = (11.5 * (tab_w - 8.0) / widest).clamp(9.0, 11.5);
        let tab = |key: &str, label: &str, glyph: &str, active: bool| {
            let fg = if active {
                rgb(p.accent)
            } else {
                tint(p.foreground, 0xb4)
            };
            motion::interactive(
                col()
                    .key(key)
                    .role("tab")
                    .size(tab_w, tab_h)
                    .center()
                    .gap(4.0)
                    .radius(tab_h * 0.5)
                    .cursor(Cursor::Pointer)
                    .child(icon(glyph, 21.0, fg))
                    .child(
                        text(label)
                            .max_w((tab_w - 6.0).max(1.0))
                            .truncate()
                            .font(font_ui(size, if active { 650.0 } else { 500.0 }))
                            .color(fg),
                    ),
            )
        };
        let mut tabs = row().absolute(PAD, PAD).size(bar_w - PAD * 2.0, tab_h);
        for &(key, label, glyph, target) in pinned {
            tabs = tabs.child(
                tab(key, label, glyph, self.nav_target_active(target))
                    .on_press_tx(move |s: &mut RustZone, tx| s.go_to_nav_target(target, tx)),
            );
        }
        let (label, glyph) = other.map_or(("More", "more"), |item| (item.1, item.2));
        tabs = tabs.child(
            tab("nav/more", label, glyph, other.is_some())
                .label("More pages")
                .has_popup(rune::HasPopup::Menu)
                .on_press(|s: &mut RustZone| s.nav_more_open = !s.nav_more_open),
        );
        let mut bar = el()
            .key(key)
            .absolute(
                safe_left + (room - bar_w) * 0.5,
                (viewport_h - HEIGHT - safe_bottom.max(10.0) - 10.0).max(0.0),
            )
            .size(bar_w, HEIGHT)
            .radius(HEIGHT * 0.5)
            .continuous_corners()
            // Solid, so that the page doesn't show through the labels.
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x24))
            .shadow(10.0, 28.0, tint(0x000000, 0x5c));
        if let Some(ix) = active.or(other.map(|_| NAV_PINNED)) {
            bar = bar.child(
                el().key("nav/active-pill")
                    .absolute(PAD + ix as f32 * tab_w, PAD)
                    .size(tab_w, tab_h)
                    .radius(tab_h * 0.5)
                    .continuous_corners()
                    .fill(tint(p.accent, 0x24))
                    .border(1.0, tint(p.accent, 0x52))
                    .motion(motion::pop()),
            );
        }
        bar.child(tabs)
    }

    /// The pages that don't fit in the phone's bar.
    fn phone_nav_menu(&self) -> El {
        let p = palette();
        let mut rows = col().w_full().gap(2.0);
        for (key, label, glyph, target) in self.phone_nav_items().split_off(NAV_PINNED) {
            let active = self.nav_target_active(target);
            let fg = rgb(if active { p.accent } else { p.foreground });
            rows = rows.child(motion::interactive_row(
                row()
                    .key(key)
                    .role("menuitem")
                    .w_full()
                    .h(50.0)
                    .px(14.0)
                    .gap(14.0)
                    .items_center()
                    .radius(r_md())
                    .continuous_corners()
                    .fill(if active {
                        tint(p.accent, 0x20)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(tint(p.foreground, 0x10))
                    .cursor(Cursor::Pointer)
                    .on_press_tx(move |s: &mut RustZone, tx| s.go_to_nav_target(target, tx))
                    .child(icon(glyph, 21.0, fg))
                    .child(text(label).font(font_ui(14.5, 550.0)).color(fg)),
            ));
        }
        let menu = col()
            .key("nav/more-menu")
            .role("menu")
            .label("More pages")
            .w(210.0)
            .padding(6.0)
            .radius(ui::r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x24))
            .box_shadow(ui::modal_shadow())
            .transition(motion::menu_transition([1.0, 1.0], false))
            .anchored_fit("nav/more", rune::Side::Top, rune::Align::End, 12.0)
            .modal(true, |s: &mut RustZone| s.nav_more_open = false)
            .child(rows);
        el().key("nav/more-backdrop")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(menu)
    }

    fn mobile_bottom_nav(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        safe_bottom: f32,
        safe_left: f32,
        safe_right: f32,
    ) -> El {
        self.phone_nav(
            "app/mobile-bottom-nav",
            [viewport_w, viewport_h],
            [safe_left, safe_right, safe_bottom],
        )
        .transition(motion::toast_transition())
        .transition_motion(motion::pop(), motion::snappy())
    }

    fn press_course_tab(&mut self, target: CourseTab, tx: &mut Tx) {
        // Pressing Content while in one of its folders goes back to the modules.
        if target == CourseTab::Content
            && self.course_tab == target
            && self.lecturer.content_mode == lecturer::ContentMode::Browse
        {
            self.open_folder(None, tx);
        } else {
            self.set_course_tab(target);
        }
    }

    /// Between a course's own tabs and the ones for teaching it.
    fn switch_teaching_tabs(&mut self) {
        let target = if matches!(self.course_tab, CourseTab::Teaching(_)) {
            self.last_student_tab
        } else {
            CourseTab::Teaching(self.last_teaching_tab)
        };
        self.set_course_tab(target);
    }

    fn course_bottom_nav(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        safe_bottom: f32,
        safe_left: f32,
        safe_right: f32,
    ) -> El {
        if viewport_w < 720.0 {
            // A status line sits under the bar.
            let lift = if self.status_message.is_some() {
                34.0
            } else {
                0.0
            };
            return self
                .phone_nav(
                    "app/mobile-course-nav",
                    [viewport_w, viewport_h - lift],
                    [safe_left, safe_right, safe_bottom],
                )
                .transition(rune::Transition::identity());
        }
        let p = palette();
        let bg_luma = (((p.background >> 16) & 0xff) as f32 * 0.299)
            + (((p.background >> 8) & 0xff) as f32 * 0.587)
            + ((p.background & 0xff) as f32 * 0.114);
        let is_light = bg_luma > 128.0;

        let teaching = self
            .course
            .as_ref()
            .is_some_and(|c| self.has_teaching_access(c.id));
        let in_teaching = teaching && matches!(self.course_tab, CourseTab::Teaching(_));
        let tabs: Vec<(&str, &str, &str, CourseTab)> = if in_teaching {
            vec![
                (
                    "cmnav/create",
                    "Create",
                    "plus",
                    CourseTab::Teaching(lecturer_manage::ManageTab::Create),
                ),
                (
                    "cmnav/manage",
                    "Manage",
                    "settings",
                    CourseTab::Teaching(lecturer_manage::ManageTab::Items),
                ),
                (
                    "cmnav/marking",
                    "Marking",
                    "clipboard-check",
                    CourseTab::Teaching(lecturer_manage::ManageTab::Marking),
                ),
                (
                    "cmnav/classlist",
                    // Five tabs leave no room for the full word on a phone.
                    if viewport_w < 480.0 {
                        "Class"
                    } else {
                        "Classlist"
                    },
                    "cap",
                    CourseTab::Teaching(lecturer_manage::ManageTab::Classlist),
                ),
                (
                    "cmnav/at-risk",
                    "At risk",
                    "eye",
                    CourseTab::Teaching(lecturer_manage::ManageTab::AtRisk),
                ),
            ]
        } else {
            vec![
                ("cmnav/activity", "Activity", "bell", CourseTab::Activity),
                ("cmnav/content", "Content", "layers", CourseTab::Content),
                ("cmnav/files", "Files", "folder", CourseTab::Files),
                (
                    "cmnav/quizzes",
                    "Quizzes",
                    "clipboard-check",
                    CourseTab::Quizzes,
                ),
                ("cmnav/grades", "Grades", "grade", CourseTab::Grades),
                ("cmnav/tools", "Tools", "grid", CourseTab::Tools),
            ]
        };
        let horiz_margin = 12.0;
        let inner_w_avail = (viewport_w - safe_left - safe_right).max(1.0);
        let bar_h = 62.0;
        let bar_radius = 31.0;
        let pill_gap = if teaching { 10.0 } else { 0.0 };
        let compact_toggle = inner_w_avail < 560.0;
        let toggle_w = if !teaching {
            0.0
        } else if compact_toggle {
            70.0
        } else {
            98.0
        };
        let main_max_w = if in_teaching { 384.0 } else { 504.0 };
        let main_w =
            (inner_w_avail - horiz_margin * 2.0 - toggle_w - pill_gap).clamp(1.0, main_max_w);
        let total_w = main_w + pill_gap + toggle_w;
        let group_left = safe_left + ((inner_w_avail - total_w) * 0.5).max(horiz_margin);
        let status_lift = if self.status_message.is_some() {
            34.0
        } else {
            0.0
        };
        let bar_bottom_gap = safe_bottom.max(10.0) + 10.0 + status_lift;
        let bar_top = (viewport_h - bar_h - bar_bottom_gap).max(0.0);
        let pad = 5.0;
        let tab_w = (main_w - pad * 2.0) / tabs.len() as f32;
        let pill_h = 52.0;
        let tab_radius = pill_h * 0.5;
        let active_ix = tabs
            .iter()
            .position(|entry| entry.3 == self.course_tab)
            .unwrap_or(0);
        let pill_x = pad + active_ix as f32 * tab_w;
        let liquid_spring = motion::pop();

        let show_alt = self.alt_hints_visible;
        let tab = |idx: usize, key: &str, label: &str, icon_name: &str, target: CourseTab| {
            let active = self.course_tab == target;
            let fg = if active { rgb(p.accent) } else { rgb(p.muted) };
            let mut inner = col()
                .key(key)
                .role("tab")
                .w(tab_w)
                .h(pill_h)
                .center()
                .gap(2.5)
                .radius(tab_radius)
                .continuous_corners()
                .hover_fill(if active {
                    Color::TRANSPARENT
                } else {
                    tint(p.foreground, 0x0d)
                })
                .motion(motion::snappy())
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| s.press_course_tab(target, tx))
                .child(icon(icon_name, 16.5, fg))
                .child(
                    text(label)
                        .max_w((tab_w - 6.0).max(1.0))
                        .truncate()
                        .font(font_ui(10.0, if active { 600.0 } else { 500.0 }))
                        .color(fg),
                );
            if show_alt {
                let badge = format!("{}", idx + 1);
                inner = inner.child(
                    el().absolute(tab_w - 18.0, 4.0)
                        .child(ui::alt_keycap(&badge)),
                );
            }
            motion::interactive(inner)
        };

        let glass_fill = tint(p.panel, if is_light { 0xec } else { 0xe6 });
        let glass_rim = if is_light {
            tint(0xffffff, 0x8C)
        } else {
            tint(0xffffff, 0x28)
        };
        let glass_shadow = if is_light {
            tint(0x000000, 0x24)
        } else {
            tint(0x000000, 0x5C)
        };
        let pill_fill = if is_light {
            tint(p.accent, 0x26)
        } else {
            tint(p.accent, 0x24)
        };
        let pill_rim = if is_light {
            tint(p.accent, 0x4A)
        } else {
            tint(p.accent, 0x52)
        };

        let mut tab_row = row().w_full().h_full().px(pad).py(pad).items_center();
        for (idx, (key, label, icon_name, target)) in tabs.into_iter().enumerate() {
            tab_row = tab_row.child(tab(idx, key, label, icon_name, target));
        }
        let main_bar = el()
            .key("app/mobile-course-nav-main")
            .size(main_w, bar_h)
            .radius(bar_radius)
            .continuous_corners()
            .fill(glass_fill)
            .border(1.0, glass_rim)
            .shadow(10.0, 28.0, glass_shadow)
            .clip_rounded(bar_radius)
            .child(
                el().key("cmnav/active-pill")
                    .absolute(pill_x, pad)
                    .size(tab_w, pill_h)
                    .radius(tab_radius)
                    .continuous_corners()
                    .fill(pill_fill)
                    .border(1.0, pill_rim)
                    .motion(liquid_spring),
            )
            .child(tab_row);

        let mut nav_group = row()
            .key("app/mobile-course-nav")
            // Rune defaults to a fade, which isolates the backdrop blur during entry.
            .transition(rune::Transition::identity())
            .absolute(group_left, bar_top)
            .size(total_w, bar_h)
            .gap(pill_gap)
            .items_center()
            .child(main_bar);

        if teaching {
            let (toggle_icon, toggle_label, toggle_hint) = if in_teaching {
                ("layers", "Course", "Switch to course tabs")
            } else {
                ("cap", "Teach", "Switch to teaching tools")
            };
            let toggle_body = if compact_toggle {
                col()
                    .w_full()
                    .h_full()
                    .center()
                    .gap(2.5)
                    .child(icon(toggle_icon, 16.5, rgb(p.accent)))
                    .child(
                        text(toggle_label)
                            .font(font_ui(10.0, 600.0))
                            .color(rgb(p.foreground)),
                    )
            } else {
                row()
                    .w_full()
                    .h_full()
                    .center()
                    .gap(6.0)
                    .child(icon(toggle_icon, 16.0, rgb(p.accent)))
                    .child(
                        text(toggle_label)
                            .font(font_ui(12.0, 600.0))
                            .color(rgb(p.foreground)),
                    )
            };

            let mode_toggle = motion::interactive(
                el().key("cmnav/teach")
                    .role("button")
                    .label(toggle_hint)
                    .help(toggle_hint)
                    .size(toggle_w, bar_h)
                    .radius(bar_radius)
                    .continuous_corners()
                    .fill(glass_fill)
                    .border(1.0, glass_rim)
                    .hover_fill(tint(p.accent, 0x20))
                    .hover_border(pill_rim)
                    .shadow(10.0, 28.0, glass_shadow)
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut RustZone| s.switch_teaching_tabs())
                    .child(toggle_body),
            );
            nav_group = nav_group.child(mode_toggle);
        }

        nav_group
    }

    fn save_ui_zoom(&mut self) {
        let scale = self.ui_zoom.value();
        if self.state.ui_zoom != scale {
            self.state.ui_zoom = scale;
            if !self.is_demo_scene {
                self.state.save();
            }
        }
    }

    fn adjust_ui_zoom(&mut self, factor: f32, tx: &mut Tx) {
        // The PDF canvas owns document zoom; gestures elsewhere in its view must
        // not resize the surrounding application chrome.
        let in_pdf = self.doc_preview.as_ref().is_some_and(|preview| {
            preview.kind.eq_ignore_ascii_case("pdf") || preview.document.is_some()
        });
        if in_pdf || !factor.is_finite() || factor <= 0.0 {
            tx.live_only();
            return;
        }
        if self.ui_zoom.retarget(factor) {
            tx.request_poll();
        }
        tx.live_only();
    }

    fn with_ui_zoom(target: El) -> El {
        target
            .on_magnify(|s: &mut RustZone, ev: rune::MagnifyEvent, tx: &mut Tx| {
                if !ev.wheel {
                    return false;
                }
                s.adjust_ui_zoom(1.0 + ev.delta, tx);
                true
            })
            .on_wheel(|s: &mut RustZone, ev: rune::WheelEvent, tx: &mut Tx| {
                if !ev.mods.ctrl && !ev.mods.cmd {
                    return false;
                }
                let factor = match ev.ticks {
                    Some(ticks) => 1.2_f32.powf(ticks),
                    None => (ev.dy * 0.0045).clamp(-0.16, 0.16).exp(),
                };
                s.adjust_ui_zoom(factor, tx);
                true
            })
    }

    fn hover_peek_card(&self, safe_right: f32, bottom_inset: f32) -> Option<El> {
        let target = self
            .hover_peek
            .lock()
            .ok()
            .and_then(|hp| hp.visible.clone())?;
        let p = palette();
        let (rim_top, rim_bot) = ui::rim_colors();
        let (badge, title, subtitle, meta) = match target {
            HoverPeekTarget::Topic {
                title,
                subtitle,
                kind,
                cached,
                has_note,
                ..
            } => {
                let mut meta = Vec::new();
                if !kind.is_empty() {
                    meta.push(kind);
                }
                meta.push(if cached {
                    "Cached locally".into()
                } else {
                    "Online".into()
                });
                if has_note {
                    meta.push("Has note".into());
                }
                ("PEEK", title, subtitle, meta)
            }
            HoverPeekTarget::Deadline {
                title,
                course,
                kind,
                due,
                submitted,
            } => {
                let mut meta = vec![kind];
                if let Some(d) = due {
                    meta.push(format!("Due {d}"));
                }
                if submitted {
                    meta.push("Submitted".into());
                }
                ("DEADLINE", title, course, meta)
            }
        };
        let card =
            col()
                .key("app/hover-peek-card")
                .w(310.0)
                .px(12.0)
                .py(10.0)
                .gap(4.0)
                .radius(ui::r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border_gradient(1.0, rim_top, rim_bot)
                .box_shadow(ui::card_shadow())
                .transition(motion::modal_transition())
                .transition_motion(motion::snappy(), motion::snappy())
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(text(badge).font(font_mono(9.5, 700.0)).color(rgb(p.accent)))
                        .child(row().min_w(0.0).gap(12.0).children(meta.into_iter().map(
                            |detail| {
                                text(detail)
                                    .font(font_mono(10.0, 500.0))
                                    .color(rgb(p.muted))
                                    .min_w(0.0)
                                    .truncate()
                            },
                        ))),
                )
                .child(
                    text(title)
                        .font(font_ui(12.5, 600.0))
                        .color(rgb(p.foreground))
                        .truncate(),
                )
                .child(
                    text(subtitle)
                        .font(font_ui(11.0, 400.0))
                        .color(rgb(p.muted))
                        .truncate(),
                );
        Some(
            el().key("app/hover-peek-wrap")
                .pin(
                    None,
                    None,
                    Some(14.0 + safe_right),
                    Some(14.0 + bottom_inset),
                )
                .child(card),
        )
    }

    fn mru_switcher_modal(&self) -> El {
        let p = palette();
        let (rim_top, rim_bot) = ui::rim_colors();
        let selected = self
            .mru_switcher_selected
            .min(self.mru_entries.len().saturating_sub(1));
        let mut list = col().w_full().padding(6.0).gap(2.0);
        for (ix, entry) in self.mru_entries.iter().enumerate() {
            let active = ix == selected;
            let target = entry.target.clone();
            list = list.child(
                row()
                    .key(format!("mru/item/{ix}"))
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .radius(ui::r_sm())
                    .continuous_corners()
                    .fill(if active {
                        tint(p.accent, 0x22)
                    } else {
                        Color::TRANSPARENT
                    })
                    .border(
                        1.0,
                        if active {
                            tint(p.accent, 0x55)
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.activate_mru(target.clone()))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(entry.title.as_str())
                                    .font(font_ui(13.0, if active { 600.0 } else { 500.0 }))
                                    .color(rgb(p.foreground))
                                    .truncate(),
                            )
                            .child(
                                text(entry.subtitle.as_str())
                                    .font(font_ui(11.0, 400.0))
                                    .color(rgb(p.muted))
                                    .truncate(),
                            ),
                    )
                    .child(
                        text(entry.badge)
                            .font(font_mono(10.0, if active { 600.0 } else { 500.0 }))
                            .color(if active { rgb(p.accent) } else { rgb(p.muted) })
                            .shrink_by(0.0),
                    ),
            );
        }
        let card = col()
            .key("modal/mru-card")
            .w_full()
            .max_w(440.0)
            .radius(ui::r_lg())
            .continuous_corners()
            .clip_rounded(ui::r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(ui::modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::snappy(), motion::snappy())
            .child(
                row()
                    .w_full()
                    .px(12.0)
                    .py(8.0)
                    .items_center()
                    .justify_between()
                    .fill(rgb(p.sidebar))
                    .child(
                        text("Quick Switch")
                            .font(font_ui(12.0, 600.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(ui::mono_caption("Release Ctrl to open, Esc to cancel")),
            )
            .child(ui::h_divider())
            .child(list);

        RustZone::with_ui_zoom(
            col()
                .key("modal/mru-switcher")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .px(16.0)
                .py(16.0)
                .items_center()
                .fill(Color::BLACK.alpha(0.36))
                .modal(true, |s: &mut RustZone| {
                    s.mru_switcher_open = false;
                })
                .child(el().h(72.0).shrink_by(0.0))
                .child(card),
        )
    }

    fn render_view(&self, cx: &mut Cx<Self>) -> El {
        let ui_zoom = self.ui_zoom.value();
        cx.zoom(ui_zoom);
        #[cfg(target_os = "android")]
        android_bridge::set_ui_zoom(ui_zoom);
        let p = palette();

        let (viewport_w, viewport_h) = cx.window_size();
        let metrics = (viewport_w, cx.env().scale);
        let display_changed = {
            let mut display = self
                .preview_display
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let changed = *display != metrics;
            if self.view == View::Course
                && self.course_tab == CourseTab::Content
                && (display.0 >= 1100.) != (viewport_w >= 1100.)
            {
                self.send_bg(AppMsg::InspectorVisibilityChanged);
            }
            *display = metrics;
            changed
        };
        if display_changed
            && self.doc_preview.is_some()
            && let Some(waker) = &self.waker
        {
            waker();
        }
        let chrome_insets = cx.chrome_insets();
        cx.caption_color(rgb(p.foreground));
        #[cfg(target_os = "android")]
        let [safe_top, safe_right, safe_bottom, safe_left] = cx.safe_area().map(|v| v / ui_zoom);
        #[cfg(not(target_os = "android"))]
        let [safe_top, safe_right, safe_bottom, safe_left] = cx.safe_area();
        #[cfg(target_os = "android")]
        let kb_inset = cx.keyboard_inset() / ui_zoom;
        #[cfg(not(target_os = "android"))]
        let kb_inset = cx.keyboard_inset();
        let bottom_inset = safe_bottom.max(kb_inset);
        let is_mobile = viewport_w > 0.0 && viewport_w < 720.0;
        let has_subview = self.quiz.is_some()
            || self.doc_preview.is_some()
            || self.reader.is_some()
            || self.assignment.is_some();
        let show_mobile_nav =
            is_mobile && !has_subview && self.view != View::Course && kb_inset <= 0.0;
        let show_course_nav = !has_subview && self.view == View::Course && kb_inset <= 0.0;

        // Main workspace body
        let safe_area = [safe_top, safe_right, safe_bottom, safe_left];
        let (body_key, body_content) = if self.quiz.is_some() {
            let _s = crate::prof_span!("view::quiz");
            (
                "body/quiz",
                self.quiz_view(is_mobile, safe_area, chrome_insets, viewport_w),
            )
        } else if self.doc_preview.is_some() {
            let _s = crate::prof_span!("view::doc_preview");
            (
                "body/doc-preview",
                self.doc_preview_view(viewport_w, viewport_h, is_mobile, safe_area, chrome_insets),
            )
        } else if self.reader.is_some() {
            let _s = crate::prof_span!("view::reader");
            (
                "body/reader",
                self.reader_view(is_mobile, safe_area, chrome_insets),
            )
        } else if self.assignment.is_some() {
            let _s = crate::prof_span!("view::assignment");
            (
                "body/assignment",
                self.assignment_view(is_mobile, safe_area, viewport_w),
            )
        } else {
            match self.view {
                View::Courses => {
                    let _s = crate::prof_span!("view::dashboard");
                    ("body/courses", self.dashboard(viewport_w))
                }
                View::Deadlines => {
                    let _s = crate::prof_span!("view::deadlines");
                    ("body/deadlines", self.deadlines_view(is_mobile, viewport_w))
                }
                View::Announcements => {
                    let _s = crate::prof_span!("view::announcements");
                    (
                        "body/announcements",
                        self.announcements_view(is_mobile, viewport_w),
                    )
                }
                View::Grades => {
                    let _s = crate::prof_span!("view::grades");
                    ("body/grades", self.all_grades_view(is_mobile, viewport_w))
                }
                View::Calendar => {
                    let _s = crate::prof_span!("view::calendar");
                    (
                        "body/calendar",
                        self.calendar_view(
                            is_mobile,
                            [viewport_w, viewport_h - safe_top - bottom_inset],
                        ),
                    )
                }
                View::Course => {
                    let _s = crate::prof_span!("view::course");
                    (
                        "body/course",
                        self.course_view(is_mobile, viewport_w, viewport_h),
                    )
                }
            }
        };

        let animated_body = col()
            .key(body_key)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .transition(motion::view_transition())
            .transition_motion(motion::snappy(), motion::snappy())
            .child(body_content);

        let subview_has_own_bar =
            self.quiz.is_some() || self.doc_preview.is_some() || self.reader.is_some();
        let mut root = col()
            .key("app/root")
            .w_full()
            .h_full()
            .fill(rgb(p.background))
            .motion(motion::smooth());
        if !(is_mobile && has_subview) && !subview_has_own_bar {
            root = root.child(self.header(
                is_mobile,
                viewport_w,
                safe_top,
                safe_left,
                safe_right,
                chrome_insets,
            ));
        }

        // Dismissible update banner when a newer GitHub Release is available
        if let Some(info) = &self.update_available
            && !self.update_dismissed
        {
            let release_url = info.html_url.clone();
            let installing = self.update_installing;
            let update_prog = self.update_progress.as_ref();
            let prog_frac = update_prog.and_then(|pr| pr.fraction);
            let prog_stage = update_prog
                .map(|pr| pr.stage.clone())
                .unwrap_or_else(|| format!("Updating to v{}…", info.version));
            let prog_bytes = update_prog.and_then(|pr| match pr.total {
                Some(t) if pr.downloaded > 0 => Some(format!(
                    "{} / {}",
                    cache::format_bytes(pr.downloaded),
                    cache::format_bytes(t)
                )),
                _ if pr.downloaded > 0 => Some(cache::format_bytes(pr.downloaded)),
                _ => None,
            });
            let prog_pct =
                prog_frac.map(|f| format!("{}%", (f.clamp(0.0, 1.0) * 100.0).round() as u32));

            let banner = if installing {
                let mut header_row = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                icon("loader", 14.0, rgb(p.accent))
                                    .key("update/banner-spin")
                                    .animate_if_enabled(LoopSpec::rotation(0.9)),
                            )
                            .child(
                                text(prog_stage)
                                    .font(font_ui(12.5, 600.0))
                                    .color(rgb(p.foreground))
                                    .truncate(),
                            ),
                    );
                let mut meta = row().items_center().gap(8.0).shrink_by(0.0);
                if let Some(bytes) = prog_bytes {
                    meta = meta.child(ui::caption(bytes));
                }
                if let Some(pct) = prog_pct {
                    meta = meta.child(
                        el().px(7.0)
                            .py(2.0)
                            .radius(ui::r_pill())
                            .continuous_corners()
                            .fill(tint(p.accent, 0x28))
                            .child(
                                text(pct)
                                    .font(ui::font_mono(11.0, 600.0))
                                    .color(rgb(p.accent)),
                            ),
                    );
                }
                header_row = header_row.child(meta);
                col()
                    .key("app/update-banner")
                    .w_full()
                    .px(if is_mobile { 12.0 } else { 16.0 })
                    .py(8.0)
                    .gap(7.0)
                    .fill(tint(p.accent, 0x1e))
                    .border_sides([0.0, 0.0, 1.0, 0.0], tint(p.accent, 0x44))
                    .child(header_row)
                    .child(ui::progress_bar("update/banner-bar", prog_frac, 6.0))
            } else if is_mobile {
                col()
                    .key("app/update-banner")
                    .w_full()
                    .px(12.0)
                    .py(8.0)
                    .gap(8.0)
                    .fill(tint(p.accent, 0x22))
                    .border_sides([0.0, 0.0, 1.0, 0.0], tint(p.accent, 0x44))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(8.0)
                            .child(
                                row()
                                    .items_center()
                                    .gap(8.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(icon("download", 14.0, rgb(p.accent)))
                                    .child(
                                        text(format!("RustZone v{} is available", info.version))
                                            .font(font_ui(12.5, 600.0))
                                            .color(rgb(p.foreground))
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .truncate(),
                                    ),
                            )
                            .child(icon_button("update/dismiss", "close", "Dismiss").on_press(
                                |s: &mut RustZone| {
                                    s.update_dismissed = true;
                                },
                            )),
                    )
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.0)
                            .child(
                                ui::button_accent(
                                    "update/install",
                                    format!("Update to v{}", info.version),
                                )
                                .grow(1.0)
                                .justify_center()
                                .on_press(|s: &mut RustZone| s.install_available_update()),
                            )
                            .child(
                                ui::button_icon("update/notes", "external", "Notes").on_press(
                                    move |_: &mut RustZone| {
                                        let _ = platform::open_target(&release_url);
                                    },
                                ),
                            ),
                    )
            } else {
                row()
                    .key("app/update-banner")
                    .w_full()
                    .px(16.0)
                    .py(7.0)
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .fill(tint(p.accent, 0x22))
                    .border_sides([0.0, 0.0, 1.0, 0.0], tint(p.accent, 0x44))
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(icon("download", 14.0, rgb(p.accent)))
                            .child(
                                text(format!(
                                    "RustZone v{} is available (current v{})",
                                    info.version,
                                    updater::CURRENT_VERSION
                                ))
                                .font(font_ui(12.5, 600.0))
                                .color(rgb(p.foreground))
                                .truncate(),
                            ),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(6.0)
                            .child(
                                ui::button_accent(
                                    "update/install",
                                    format!("Update to v{}", info.version),
                                )
                                .on_press(|s: &mut RustZone| s.install_available_update()),
                            )
                            .child(
                                ui::button_icon("update/notes", "external", "Notes").on_press(
                                    move |_: &mut RustZone| {
                                        let _ = platform::open_target(&release_url);
                                    },
                                ),
                            )
                            .child(icon_button("update/dismiss", "close", "Dismiss").on_press(
                                |s: &mut RustZone| {
                                    s.update_dismissed = true;
                                },
                            )),
                    )
            };
            root = root.child(banner);
        }

        let body_bottom_pad = if show_mobile_nav || show_course_nav || self.status_message.is_some()
        {
            0.0
        } else {
            bottom_inset
        };
        root = root.child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pl(safe_left)
                .pr(safe_right)
                .pb(body_bottom_pad)
                .child(animated_body),
        );

        // Status banner (auth in progress or offline sync)
        if let Some(status) = &self.status_message {
            root = root.child(
                row()
                    .key("app/status-bar")
                    .w_full()
                    .pl(16.0 + safe_left)
                    .pr(16.0 + safe_right)
                    .pt(6.0)
                    .pb(if show_mobile_nav {
                        6.0
                    } else {
                        6.0 + bottom_inset
                    })
                    .items_center()
                    .gap(8.0)
                    .fill(tint(p.accent, 0x20))
                    .border_sides([1.0, 0.0, 0.0, 0.0], tint(p.accent, 0x44))
                    .child(
                        text(status.as_str())
                            .font(font_ui(12.0, 500.0))
                            .color(rgb(p.foreground)),
                    ),
            );
        }

        // Modals & Overlays (with frosted backdrop + spring pop, respecting safe areas & keyboard)
        let mut shell = el()
            .key("app/shell")
            .w_full()
            .h_full()
            .on_secondary_press_local(|s: &mut RustZone, point, tx| {
                s.open_workspace_context(point, tx)
            })
            .child(root);
        if show_mobile_nav && viewport_h > 0.0 {
            shell = shell.child(self.mobile_bottom_nav(
                viewport_w,
                viewport_h,
                safe_bottom,
                safe_left,
                safe_right,
            ));
        } else if show_course_nav && viewport_h > 0.0 {
            shell = shell.child(self.course_bottom_nav(
                viewport_w,
                viewport_h,
                safe_bottom,
                safe_left,
                safe_right,
            ));
        }
        // Mount modals directly on `shell` (no fading wrapper ancestor) so each modal's
        // `backdrop_blur` blurs the live app content from frame 1 instead of being isolated
        // behind a parent opacity transition.
        let safe_pad = |modal: El| {
            modal
                .pt(safe_top + 16.0)
                .pr(safe_right + 16.0)
                .pb(bottom_inset + 16.0)
                .pl(safe_left + 16.0)
        };
        if self.notification_limit > 0 {
            shell = shell.child(self.notification_panel(
                [viewport_w - safe_left, viewport_h - bottom_inset],
                [safe_top + 58., safe_right + chrome_insets.trailing + 10.],
                [safe_top, bottom_inset],
            ));
        }
        if self.palette_open {
            shell = shell.child(safe_pad(self.palette_modal()));
        }
        if self.mru_switcher_open && !self.mru_entries.is_empty() {
            shell = shell.child(safe_pad(self.mru_switcher_modal()));
        }
        if !is_mobile
            && !self.palette_open
            && !self.mru_switcher_open
            && !self.settings_modal
            && self.context_menu.is_none()
            && let Some(peek) = self.hover_peek_card(safe_right, bottom_inset)
        {
            shell = shell.child(peek);
        }
        if self.settings_modal {
            shell = shell.child(safe_pad(self.settings_modal(is_mobile)));
        }
        if self.calendars.dialog {
            shell = shell.child(safe_pad(self.calendar_dialog()));
        }
        if self.calendars.open.is_some() {
            shell = shell.child(safe_pad(self.calendar_event_modal()));
        }
        if self.cookie_modal {
            shell = shell.child(safe_pad(self.cookie_modal(is_mobile)));
        }
        if self.note_editor.is_some() {
            shell = shell.child(safe_pad(self.note_modal()));
        }
        if self.flashcard_drill.is_some() {
            shell = shell.child(safe_pad(self.flashcard_drill_modal()));
        }
        if self.help_open {
            shell = shell.child(safe_pad(self.help_modal(viewport_w)));
        }
        if self.onboarding_open {
            shell = shell.child(safe_pad(self.onboarding_modal()));
        }
        if let Some(lightbox) = self.image_lightbox() {
            shell = shell.child(lightbox);
        }

        // Respect side safe areas as well as the keyboard and bottom controls.
        let toast_bottom = bottom_inset
            + if show_mobile_nav || show_course_nav {
                88.0
            } else if self.doc_preview.is_some() {
                76.0
            } else {
                24.0
            };
        let toast_width = (viewport_w - safe_left - safe_right).max(1.0);
        let toast_height = (viewport_h - safe_top - toast_bottom - 12.0).max(1.0);
        if let Some(card) = self.notification_pill(toast_width, toast_height) {
            shell = shell.child(
                row()
                    .key("app/toast-wrap")
                    .pin(Some(0.0), None, Some(0.0), Some(toast_bottom))
                    .pl(16.0 + safe_left)
                    .pr(16.0 + safe_right)
                    .justify_center()
                    .child(card),
            );
        }

        if let Some(menu) = self.content_add_menu() {
            shell = shell.child(menu);
        }
        if self.nav_more_open && is_mobile && (show_mobile_nav || show_course_nav) {
            shell = shell.child(self.phone_nav_menu());
        }
        if self.deadline_filter_open && self.view == View::Deadlines {
            shell = shell.child(self.deadline_type_menu());
        }
        if self.dashboard_filter_open && self.view == View::Courses {
            shell = shell.child(self.dashboard_type_menu());
        }
        if self.resource_filters_open
            && self.view == View::Course
            && self.course_tab == CourseTab::Files
        {
            shell = shell.child(self.file_options_menu());
        }
        if let Some(popover) = self.lecturer_popover_layer() {
            shell = shell.child(popover);
        }
        if let Some(menu) = self.context_menu_view(
            [viewport_w, viewport_h],
            [safe_top, safe_right, bottom_inset, safe_left],
            is_mobile,
        ) {
            shell = shell.child(menu);
        }
        let shell = if self.attachment_target().is_some() {
            shell
                .on_drop_file_handles(|s: &mut RustZone, handles, _| {
                    s.add_lecturer_attachment_handles(handles);
                })
                .on_drop_hover_within(|s: &mut RustZone, active, _| {
                    s.lecturer.attachment_hover = active
                })
        } else if self.view == View::Calendar {
            shell.on_drop_file_handles(|s: &mut RustZone, files, _| {
                s.add_calendar_files(files.to_vec())
            })
        } else {
            shell
        };
        Self::with_ui_zoom(shell)
    }
}

fn demo_scene_palette(s: &mut RustZone) {
    demo_scene_grades(s);
    s.palette_open = true;
}

fn demo_scene_palette_search(s: &mut RustZone) {
    demo_scene_palette(s);
    s.palette_edit.text = "pro".into();
    (s.palette_edit.focus, s.palette_edit.anchor) = (3, 3);
}

fn demo_scene_course_quizzes(s: &mut RustZone) {
    demo_scene_populate(s);
    use quiz::QuizAvailability::*;
    let day = |days: i64| Some(api::utc_iso(api::now_unix_secs() + days * 86_400));
    let quiz = |quiz_id, name: &str, availability, end_date, limit, scores: &[u32], ongoing| {
        let mut records: Vec<_> = scores
            .iter()
            .enumerate()
            .map(|(ix, score)| quiz::QuizAttemptRecord {
                attempt_id: ix as u64 + 1,
                label: format!("Attempt {}", ix + 1),
                score: format!("{score}/100  {score}%"),
                in_progress: false,
            })
            .collect();
        if ongoing {
            records.push(quiz::QuizAttemptRecord {
                attempt_id: 99,
                label: "Attempt".into(),
                score: String::new(),
                in_progress: true,
            });
        }
        let best = scores.iter().max().map(|v| format!("{v}/100  {v}%"));
        quiz::QuizListItem {
            history: (!records.is_empty()).then(|| quiz::QuizHistory::from_records(&records, best)),
            grade_item_id: None,
            course_id: 101,
            quiz_id,
            name: name.into(),
            start_date: day(3),
            end_date,
            due_date: None,
            time_limit_minutes: Some(40),
            attempts_allowed: limit,
            unlimited_attempts: limit.is_none(),
            requires_password: quiz_id == 13,
            availability,
        }
    };
    let practice = [
        55, 76, 79, 87, 100, 0, 0, 0, 0, 96, 100, 92, 100, 84, 90, 97,
    ];
    s.course_quizzes.insert(
        101,
        vec![
            quiz(
                11,
                "Mock Phase Test 1",
                Open,
                None,
                Some(3),
                &[71, 97],
                true,
            ),
            quiz(
                12,
                "Practice Phase Test 1",
                Open,
                day(15),
                None,
                &practice,
                false,
            ),
            quiz(13, "Phase Test 1", NotYetOpen, day(4), Some(1), &[], false),
            quiz(
                14,
                "Induction Quiz",
                Closed,
                day(-60),
                Some(2),
                &[35, 62],
                false,
            ),
        ],
    );
    if let Some(c) = s.courses.first().cloned() {
        s.open_course(c);
        s.set_course_tab(CourseTab::Quizzes);
    }
}

fn demo_scene_course_grades(s: &mut RustZone) {
    demo_scene_course_quizzes(s);
    s.grades_cache.insert(
        101,
        serde_json::from_value(serde_json::json!([
            {"GradeObjectName":"Phase Test 1","GradeObjectIdentifier":"1","DisplayedGrade":"82.5 %","PointsNumerator":33,"PointsDenominator":40,"WeightedNumerator":16.5,"WeightedDenominator":20,"ReleasedDate":"2026-11-14T10:00:00Z","LastModified":"2026-11-14T10:00:00Z"},
            {"GradeObjectName":"Coursework 1: Memory Allocator","GradeObjectIdentifier":"2","DisplayedGrade":"68 %","PointsNumerator":34,"PointsDenominator":50,"WeightedNumerator":20.4,"WeightedDenominator":30,"ReleasedDate":"2026-12-19T15:30:00Z","LastModified":"2026-12-19T15:30:00Z","Comments":{"Text":"Clear design and good tests. Coalescing misses the case where both neighbours are free, so fragmentation grows over long runs."}},
            {"GradeObjectName":"Lab participation","GradeObjectIdentifier":"3","DisplayedGrade":"Pass"},
            {"GradeObjectName":"Group presentation","GradeObjectIdentifier":"4","DisplayedGrade":"38 %","PointsNumerator":19,"PointsDenominator":50,"WeightedNumerator":3.8,"WeightedDenominator":10,"LastModified":"2026-12-02T15:30:00Z"},
            {"GradeObjectName":"Final exam","GradeObjectIdentifier":"5"}
        ]))
        .unwrap_or_default(),
    );
    s.set_course_tab(CourseTab::Grades);
    s.bump_data_rev();
}

fn demo_scene_activity(s: &mut RustZone) {
    demo_scene_deadlines(s);
    s.set_view(View::Courses);
    let file = |name: &str, kind: &str| api::ActivityAttachment {
        name: name.into(),
        url: String::new(),
        kind: kind.into(),
    };
    let long = "Dear all,\n\nPhase Test 1 is now open for practice in the Quizzes tab. It covers stacks, queues and complexity, and you can attempt it as many times as you like before the real test.\n\nPlease work through the week 3 and week 4 lab sheets first, because several questions build directly on the code you wrote there. If you missed either session, the recordings are in Content under Lecture Materials.\n\nThe real test takes place in your normal lab slot. Arrive ten minutes early, bring your student card, and make sure you can sign in to the lab machines beforehand.\n\nIf you have a support plan with extra time, email me by Friday so that I can book a separate room for you.\n\nGood luck,\nMartin";
    let posts = [
        (
            "Martin Webb",
            long,
            vec![
                file("Practice guide.pdf", "PDF"),
                file("Lab 3 starter code.zip", "ZIP"),
            ],
        ),
        (
            "Priya Nair",
            "One quick update. The exam will be two hours long, not three.",
            vec![],
        ),
        (
            "Martin Webb",
            "Slides for this week are up.",
            vec![file(
                "Week 5 - Semaphores and the Bridge Problem.pptx",
                "PPTX",
            )],
        ),
        (
            "Priya Nair",
            "I have an urgent request: please fill in the module survey before the end of the week. It takes about five minutes and it decides what we change next term.",
            vec![file("Module survey", "Link")],
        ),
        (
            "Martin Webb",
            "No lab on Thursday. Use the time to finish the coursework.",
            vec![],
        ),
    ];
    s.activity_cache.insert(
        101,
        (0..20)
            .map(|i| {
                let (author, text, attachments) = posts[i % posts.len()].clone();
                ActivityPost {
                    id: i.to_string(),
                    author: author.into(),
                    author_image: None,
                    published: Some(api::utc_iso(api::now_unix_secs() - i as i64 * 50_000)),
                    html: String::new(),
                    text: text.into(),
                    attachments,
                }
            })
            .collect(),
    );
    if let Some(c) = s.courses.first().cloned() {
        s.open_course(c);
        s.set_course_tab(CourseTab::Activity);
        s.news_cache.insert(
            101,
            serde_json::from_value(serde_json::json!([
                {"Id": 1, "Title": "Welcome", "StartDate": "2026-01-25T09:00:00Z"},
                {"Id": 2, "Title": "Labs move to Gateway House from next week", "StartDate": "2026-01-19T09:00:00Z"}
            ]))
            .unwrap_or_default(),
        );
    }
}

fn demo_scene_populate(s: &mut RustZone) {
    s.is_demo_scene = true;
    s.state.transient = true;
    s.loading = false;
    s.offline = false;
    s.courses = vec![
        Course {
            id: 101,
            name: "COMP3401 Operating Systems - 2026_27".into(),
            code: "COMP3401".into(),
            image_url: String::new(),
        },
        Course {
            id: 102,
            name: "COMP3402 Distributed Systems - 2026_27".into(),
            code: "COMP3402".into(),
            image_url: String::new(),
        },
        Course {
            id: 103,
            name: "COMP3403 Compiler Construction - 2026_27".into(),
            code: "COMP3403".into(),
            image_url: String::new(),
        },
        Course {
            id: 104,
            name: "COMP3404 Machine Learning - 2026_27".into(),
            code: "COMP3404".into(),
            image_url: String::new(),
        },
    ];
    // Pictures for website screenshots: course-101.png and so on.
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("RUSTZONE_DEMO_COURSE_IMAGES").map(PathBuf::from) {
        for c in &s.courses {
            let path = dir.join(format!("course-{}.png", c.id));
            if path.is_file() {
                s.images.insert(c.id, path);
            }
        }
    }
    s.year = Some(2026);
    s.state.pinned_courses = vec![101];
    s.state.recent_topics = vec![
        cache::RecentTopic {
            course_id: 101,
            course_title: "COMP3401 Operating Systems".into(),
            topic_id: 1001,
            title: "Week 4 — Virtual Memory & Page Tables".into(),
            kind: "PDF".into(),
        },
        cache::RecentTopic {
            course_id: 102,
            course_title: "COMP3402 Distributed Systems".into(),
            topic_id: 2001,
            title: "Raft Consensus Walkthrough".into(),
            kind: "HTML".into(),
        },
    ];
    s.content_cache.insert(
        101,
        Arc::new(Toc {
            modules: vec![
                Module {
                    module_id: 1,
                    title: "Week 1 — Processes & Scheduling".into(),
                    is_locked: false,
                    is_hidden: false,
                    description: Default::default(),
                    modules: vec![],
                    topics: vec![
                        Topic {
                            media_course: 0,
                            topic_id: 1001,
                            title: "Lecture 1 Slides — Kernel Threads.pdf".into(),
                            url: "/d2l/file/1001.pdf".into(),
                            type_identifier: "File".into(),
                            is_locked: false,
                            is_hidden: false,
                            created_date: None,
                            last_modified_date: Some("2026-10-05T10:00:00Z".into()),
                            tool_item_id: None,
                            activity_type: None,
                            unread: Some(false),
                        },
                        Topic {
                            media_course: 0,
                            topic_id: 1002,
                            title: "Lab 1 — Process Scheduler Overview".into(),
                            url: "/d2l/page/1002.html".into(),
                            type_identifier: "File".into(),
                            is_locked: false,
                            is_hidden: false,
                            created_date: None,
                            last_modified_date: Some("2026-10-06T12:00:00Z".into()),
                            tool_item_id: None,
                            activity_type: None,
                            unread: Some(true),
                        },
                    ],
                },
                Module {
                    module_id: 2,
                    title: "Week 2 — Virtual Memory".into(),
                    is_locked: false,
                    is_hidden: false,
                    description: Default::default(),
                    modules: vec![],
                    topics: vec![Topic {
                        media_course: 0,
                        topic_id: 1003,
                        title: "Coursework 1 — Memory Allocator".into(),
                        url: "/d2l/lms/dropbox/user/folder_submit_files.d2l?db=501".into(),
                        type_identifier: "Link".into(),
                        is_locked: false,
                        is_hidden: false,
                        created_date: None,
                        last_modified_date: Some("2026-10-12T09:00:00Z".into()),
                        tool_item_id: Some(501),
                        activity_type: Some(3),
                        unread: Some(true),
                    }],
                },
            ],
        }),
    );
    s.rebuild_visible_courses();
}

/// A marked attempt with answers long enough to need wrapping on a phone.
pub(crate) fn demo_scene_quiz_result(s: &mut RustZone) {
    demo_scene_quiz_attempts(s);
    let blank = |answer: &str, expected: &str, correct| quiz::QuizResultBlank {
        user_answer: answer.into(),
        expected: Some(expected.into()),
        correct: Some(correct),
    };
    let option = |label: &str, selected, is_expected| quiz::QuizResultOption {
        label_doc: None,
        label: label.into(),
        selected,
        is_multi: false,
        correct_mark: selected.then_some(false),
        is_expected,
    };
    let ranked = |label: &str, rank: &str, expected: &str| quiz::QuizResultOrderItem {
        label: label.into(),
        user_rank: rank.into(),
        expected_rank: Some(expected.into()),
        correct: Some(rank == expected),
    };
    let question = |number, prompt: &str| quiz::QuizResultQuestion {
        number,
        score: "0 / 3 points".into(),
        prompt: prompt.into(),
        prompt_doc: None,
        options: vec![],
        matches: vec![],
        blanks: vec![],
        order_items: vec![],
        answers: vec![],
        feedback: Some("The question tests time complexity of array and list operations".into()),
        correct: Some(false),
    };
    let questions = vec![
        quiz::QuizResultQuestion {
            blanks: vec![
                blank("", "1, constant, O(1), O (1)", false),
                blank(
                    "log n",
                    "1, constant, O(1), O (1), constant time, order of one",
                    false,
                ),
                blank("n2", "n2", true),
            ],
            ..question(
                1,
                "Fill in the blanks: insertTail is [1], deleteBefore is [2] and bubble sort is [3].",
            )
        },
        quiz::QuizResultQuestion {
            options: vec![
                option("8, 12, 4, 17, 6, 9, 21, 34, 55, 89", true, false),
                option("6, 8, 12, 17, 4, 9, 21, 34, 55, 89", false, true),
                option("6, 12, 8, 17, 4, 9", false, false),
            ],
            ..question(2, "What is the resultant array after the second step?")
        },
        quiz::QuizResultQuestion {
            order_items: vec![
                ranked("O(n log n) comparisons in the average case", "1", "3"),
                ranked("O(1)", "2", "2"),
            ],
            ..question(3, "Order these from fastest to slowest.")
        },
        quiz::QuizResultQuestion {
            answers: vec!["std::collections::HashMap::with_capacity_and_hasher".into()],
            ..question(4, "Name the constructor.")
        },
    ];
    if let Some(quiz) = &mut s.quiz {
        quiz.attempt_result = Some(quiz::QuizAttemptResult {
            course_id: quiz.course_id,
            quiz_id: quiz.quiz_id,
            attempt_id: 1,
            attempt_label: "Attempt 1".into(),
            written: "Dec 24, 2026 2:10 PM - Dec 24, 2026 2:31 PM".into(),
            attempt_score: "3 / 30  10%".into(),
            overall_grade: "3 / 30  10%".into(),
            questions,
        });
    }
}

/// A practice test taken many times.
pub(crate) fn demo_scene_quiz_submit(s: &mut RustZone, step: views::quiz::SubmitStep) {
    demo_scene_quiz_attempts(s);
    let quiz = s.quiz.as_mut().unwrap();
    let done = step == views::quiz::SubmitStep::Results;
    quiz.confirm_submit = true;
    quiz.submit_step = Some(step);
    quiz.submitting = !done;
    quiz.submitted = done;
    quiz.loading = done;
}

fn demo_scene_quiz_attempts(s: &mut RustZone) {
    demo_scene_populate(s);
    let scores = [55, 76, 79, 87, 100, 0, 0, 0, 0, 96, 100, 92, 100, 84];
    s.quiz = Some(views::quiz::QuizSession {
        pending: None,
        nav: None,
        course_id: 101,
        quiz_id: 443997,
        summary: Some(quiz::QuizSummary {
            start_form: None,
            course_id: 101,
            quiz_id: 443997,
            name: "Practice Phase Test 1".into(),
            description: String::new(),
            instructions: "Specific Test Instructions\n\nThere are 10 questions to attempt totaling 100 marks. The questions are randomised.\nThe test takes 40 minutes. If you qualify for extra time, the extra time will be applied automatically to you.\nDO NOT use the browser's back button. You will not be able to resume the test.\nDo not refer to lab worksheets, tutorial solutions or questions, lecture slides, or any other notes during the test.\nDo not attempt to communicate with any other students.\n\nThe Phase Test has 10 questions. Answer all the questions.".into(),
            start_date: None,
            end_date: None,
            due_date: None,
            time_limit_minutes: Some(40),
            attempts_allowed: None,
            unlimited_attempts: true,
            in_progress_attempt_id: None,
            completed_attempts: scores.len(),
            attempts: scores
                .iter()
                .enumerate()
                .map(|(ix, score)| quiz::QuizAttemptRecord {
                    attempt_id: ix as u64 + 1,
                    label: format!("Attempt {}", ix + 1),
                    score: format!("{score}/100  {score}%"),
                    in_progress: false,
                })
                .collect(),
            overall_grade: Some("100/100  100%".into()),
            requires_password: false,
            availability: quiz::QuizAvailability::Open,
            can_take: true,
            retake_incorrect_only: false,
            retake_questions_count: None,
        }),
        page_data: None,
        attempt_result: None,
        export_open: false,
        all_attempts: false,
        order_target: None,
        loading: false,
        saving: false,
        submitting: false,
        submitted: false,
        confirm_submit: false,
        submit_step: None,
        focused_question: 0,
        started_at: None,
        timer: None,
        last_timer_display_secs: None,
        timer_label: rune::LiveText::new(String::new()),
        pending_text_save: None,
        error: None,
    });
}

/// Open quizzes, undated work and a pile of overdue labs.
fn demo_scene_deadlines(s: &mut RustZone) {
    demo_scene_populate(s);
    let work = |id, kind, title: &str, due: Option<&str>, submitted| api::Deadline {
        id,
        course_id: 101,
        kind,
        title: title.into(),
        start_date: None,
        end_date: None,
        due_date: due.map(str::to_owned),
        url: String::new(),
        submitted,
        score: None,
    };
    use api::DeadlineKind::{Assignment, Quiz};
    let mut items = vec![
        work(911, Quiz, "Mock Phase Test 1", None, Some(true)),
        work(912, Quiz, "Practice Phase Test 1", None, Some(true)),
        work(913, Quiz, "Practice Phase Test 2", None, None),
        work(914, Assignment, "Mock Test 1", None, Some(false)),
        work(915, Assignment, "Who Gets the Next Ride", None, None),
    ];
    items[0].start_date = Some("2026-12-16T12:00:00Z".into());
    items[1].start_date = Some("2026-12-12T12:00:00Z".into());
    items.extend((0..11).map(|i| {
        let due = format!("2026-01-{:02}T12:00:00Z", 10 + i);
        work(
            920 + i,
            Assignment,
            &format!("Lab {}", i + 1),
            Some(&due),
            Some(false),
        )
    }));
    s.deadlines_cache.clear();
    s.deadlines_cache.insert(101, items);
    s.bump_data_rev();
    s.set_view(View::Deadlines);
}

/// This month with a timetable and a personal calendar, and work due in the same week.
fn demo_scene_calendar(s: &mut RustZone) {
    demo_scene_populate(s);
    let now = api::now_unix_secs();
    let noon = now - now.rem_euclid(86_400) + 12 * 3600;
    let work = |id, title: &str, days: i64, submitted| api::Deadline {
        id,
        course_id: 101,
        kind: api::DeadlineKind::Assignment,
        title: title.into(),
        start_date: None,
        end_date: None,
        due_date: Some(api::utc_iso(noon + days * 86_400)),
        url: String::new(),
        submitted,
        score: None,
    };
    s.deadlines_cache.clear();
    s.deadlines_cache.insert(
        101,
        vec![
            work(941, "Scheduler report", 0, Some(false)),
            work(942, "Lab 4", -2, Some(true)),
            work(943, "Memory coursework", 6, Some(false)),
        ],
    );
    calendars::demo(s);
    s.bump_data_rev();
    s.set_view(View::Calendar);
}

/// Marks from three years, with the dashboard showing only the latest.
fn demo_scene_grades(s: &mut RustZone) {
    demo_scene_populate(s);
    for (id, name, year) in [
        (201, "Object Oriented Programming", 2025),
        (202, "Database Design", 2025),
        (203, "Computer Networks", 2025),
        (301, "Academic and Study Skills in English 1", 2024),
        (302, "Academic and Study Skills in English 2", 2024),
        (303, "Introduction to Application Design", 2024),
        (304, "Introduction to Globalisation and Global", 2024),
        (305, "Introduction to Computing and Applied Ma", 2024),
        (306, "Problem Solving and Programming", 2024),
    ] {
        s.courses.push(Course {
            id,
            name: format!("{name} - CTEC{id}_{year}_601"),
            code: String::new(),
            image_url: String::new(),
        });
    }
    for (course, marks) in [
        (101, &[("The Back Button", 99., 100.)][..]),
        (
            102,
            &[
                ("SAP", 92., 100.),
                ("Portfolio", 47., 50.),
                (
                    "Assessment 2 - GUI/OO Specification, Module Selector",
                    45.,
                    50.,
                ),
            ],
        ),
        (103, &[("Lexer", 31., 50.), ("Parser", 11.5, 25.)]),
        (
            201,
            &[("Phase Test 1", 16., 20.), ("Coursework", 68., 100.)],
        ),
        (202, &[("Schema Report", 55., 100.)]),
        (203, &[("Packet Lab", 9., 10.), ("Exam", 71., 100.)]),
        (
            301,
            &[
                ("SAP", 74.5, 100.),
                ("Presentation", 77., 100.),
                ("Essay", 72., 100.),
            ],
        ),
        (302, &[("Assignment 1: Problem Solution Essay", 72., 100.)]),
        (
            303,
            &[
                ("SAP", 86.83, 100.),
                ("Project", 86., 100.),
                ("Phase Test 1", 87.65, 100.),
            ],
        ),
        (
            304,
            &[
                ("SAP", 88.57, 100.),
                ("Poster Presentation", 80., 100.),
                ("Exam", 97.14, 100.),
            ],
        ),
        (
            305,
            &[
                ("SAP", 85.8, 100.),
                ("Coursework Assignment", 88., 100.),
                ("Phase Test 1", 78., 100.),
                ("Phase Test 2", 90., 100.),
            ],
        ),
        (
            306,
            &[
                ("SAP", 90.93, 100.),
                ("Phase Test 1", 97., 100.),
                ("Project", 91., 100.),
                ("Phase Test 2", 20.75, 30.),
                ("Phase Test 2- Part 2 (Problem-Solving Task)", 64., 70.),
            ],
        ),
    ] {
        let grades = marks.iter().enumerate().map(|(ix, (name, earned, total))| {
            let mut grade = serde_json::json!({
                "GradeObjectIdentifier": (course * 10 + ix as u64).to_string(),
                "GradeObjectName": name,
                "DisplayedGrade": format!("{:.0} %", earned / total * 100.),
                "PointsNumerator": earned,
                "PointsDenominator": total,
            });
            if ix == 1 {
                grade["Comments"] =
                    serde_json::json!({"Text": "Clear structure, well argued.", "Html": ""});
            }
            serde_json::from_value(grade).unwrap()
        });
        s.grades_cache.insert(course, grades.collect());
    }
    s.year = Some(2026);
    s.rebuild_visible_courses();
    s.set_view(View::Grades);
}

/// The dashboard's content list with a bit of everything in it.
/// The Content tab with an assignment, a quiz or a folder picked.
fn demo_scene_course_content(s: &mut RustZone, picked: &str) {
    views::submission::demo_scene(s, "sent");
    let detail = s.assignment.take().and_then(|a| a.detail);
    let topic = |id: u64, title: &str, kind: &str, url: &str, done: bool| {
        serde_json::json!({
            "TopicId": id, "Title": title, "TypeIdentifier": kind, "Url": url, "Unread": !done,
            "ToolItemId": id % 100,
            "ActivityType": if kind == "Dropbox" { 3 } else { 1 }
        })
    };
    let toc = serde_json::json!({ "Modules": [
        {"ModuleId": 9390, "Title": "Welcome", "Topics": [topic(9391, "Module Handbook", "File", "/content/a.pdf", true)]},
        {"ModuleId": 9392, "Title": "Assessment Information", "Modules": [
            {"ModuleId": 9393, "Title": "Mock Test Uploads", "Topics": [
                topic(9442, "Mock Test Phase 1", "Dropbox", "/d2l/lms/dropbox/user/folder_submit_files.d2l?ou=101&db=42", true),
                topic(9477, "Mock Phase Test 2", "Quiz", "/d2l/lms/quizzing/user/quiz_summary.d2l?ou=101&qi=77", true),
                topic(9394, "Mock Test Coursework Brief", "File", "/content/brief.docx", false),
                topic(9395, "Marking Guide", "File", "/content/guide.pdf", false)
            ]}
        ]}
    ]});
    let course = s.courses[0].clone();
    let toc = Arc::new(serde_json::from_value(toc).expect("demo content"));
    s.content_cache.insert(course.id, toc);
    // Stands in for the module pictures.
    let picture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/screenshots/dashboard.png"
    );
    s.images.insert(course.id, picture.into());
    s.open_course_at(course, CourseTab::Content);
    s.state.sidebar_open = true;
    s.rebuild_rows();
    s.select_module(Some(if picked == "folder" { 9392 } else { 9393 }));
    s.content_selected = usize::from(picked == "quiz");
    s.load_module_banners();
    if let Some(mut detail) = detail {
        detail.submission_type = "File submission".into();
        detail.allowed_files = "No restrictions".into();
        detail.submissions_rule = "All submissions are kept".into();
        s.content_previews.insert(
            9442,
            ContentPreview::Assignment {
                detail: Box::new(detail),
                instructions: None,
                submit: AssignmentSubmitState::default(),
            },
        );
    }
    let attempt = |id, score: &str| quiz::QuizAttemptRecord {
        attempt_id: id,
        label: format!("Attempt {id}"),
        score: score.into(),
        in_progress: false,
    };
    s.content_previews.insert(
        9477,
        ContentPreview::Quiz(Box::new(quiz::QuizSummary {
            start_form: None,
            course_id: 101,
            quiz_id: 77,
            name: "Mock Phase Test 2".into(),
            description: String::new(),
            instructions: "Answer all questions within the time limit.".into(),
            start_date: None,
            end_date: None,
            due_date: Some("2027-01-10T12:00:00Z".into()),
            time_limit_minutes: Some(45),
            attempts_allowed: None,
            unlimited_attempts: true,
            in_progress_attempt_id: None,
            completed_attempts: 2,
            attempts: vec![attempt(1, "7 / 10 (70%)"), attempt(2, "9 / 10 (90%)")],
            overall_grade: Some("9 / 10".into()),
            requires_password: false,
            availability: quiz::QuizAvailability::Open,
            can_take: true,
            retake_incorrect_only: false,
            retake_questions_count: None,
        })),
    );
}

fn demo_scene_files(s: &mut RustZone) {
    demo_scene_content(s);
    // Not whichever view was last used in the real app.
    s.state.resource_view_mode = cache::ResourceViewMode::List;
    let now = api::now_unix_secs();
    let mut id = 9300;
    let mut folder = |title: &str, items: &[(&str, &str, i64)]| {
        id += 1;
        let module = id;
        let topics: Vec<_> = items
            .iter()
            .map(|&(title, file, days)| {
                id += 1;
                let link = file.is_empty();
                serde_json::json!({
                    "TopicId": id,
                    "Title": title,
                    "TypeIdentifier": if link { "Link" } else { "File" },
                    "Url": if link { "https://example.com/page".into() } else { format!("/content/{file}") },
                    "LastModifiedDate": api::utc_iso(now - days * 86_400)
                })
            })
            .collect();
        serde_json::json!({"ModuleId": module, "Title": title, "Topics": topics})
    };
    let mut week = folder("Week 4", &[]);
    week["Modules"] = serde_json::json!([folder(
        "Lecture Materials",
        &[
            (
                "The Bridge Problem: General Semaphores Workshop",
                "a.pptx",
                1
            ),
            ("Concurrent Programs and Race Conditions", "b.pptx", 9),
        ],
    )]);
    let modules = [
        folder("Week 5 Pre-Read", &[("Week 5 Pre Reading", "c.docx", 0)]),
        week,
        folder(
            "Week 3 Labs",
            &[
                ("Sorting Workbench", "d.html", 10),
                (
                    "CTEC2711_Lab8_Practical8_Part1_Selection_and_Insertion_Sort (1)",
                    "f.docx",
                    10,
                ),
                ("How this course helped a student get an internship", "", 10),
                ("Phase Test 2 Mock Test", "e.xlsx", 40),
            ],
        ),
    ];
    let course = s.courses[0].clone();
    let toc = serde_json::from_value(serde_json::json!({ "Modules": modules }));
    s.content_cache
        .insert(course.id, Arc::new(toc.expect("demo files")));
    s.open_course_at(course, CourseTab::Files);
    s.rebuild_rows();
}

fn demo_scene_content(s: &mut RustZone) {
    demo_scene_populate(s);
    let now = api::now_unix_secs();
    for (n, (course, title, file, days, unread)) in [
        (101, "Week 5 Pre Reading", "reading.docx", 0, Some(true)),
        (
            102,
            "The Bridge Problem - Semaphores",
            "bridge.pptx",
            0,
            Some(true),
        ),
        (
            101,
            "Threads, Locks and Races",
            "threads.pptx",
            1,
            Some(false),
        ),
        (103, "Parser Worksheet", "parser.pdf", 2, Some(true)),
        (102, "Mock Phase Test 1", "", 3, None),
        (
            104,
            "How this course helped a student get an internship",
            "",
            8,
            None,
        ),
        (104, "Regression Data", "data.xlsx", 9, Some(false)),
        (103, "Grammar Notes", "grammar.pdf", 30, Some(true)),
        (101, "Course Handbook", "handbook.pdf", 60, Some(false)),
    ]
    .into_iter()
    .enumerate()
    {
        let link = file.is_empty();
        let mut topic: Topic = serde_json::from_value(serde_json::json!({
            "TopicId": 9100 + n,
            "Title": title,
            "Url": if link { "https://example.com/page".into() } else { format!("/content/{file}") },
            "TypeIdentifier": if link { "Link" } else { "File" },
            "LastModifiedDate": api::utc_iso(now - days * 86_400),
        }))
        .expect("demo topic");
        topic.unread = unread;
        let toc = s.content_cache.entry(course).or_insert_with(|| {
            Arc::new(serde_json::from_value(serde_json::json!({ "Modules": [] })).expect("demo"))
        });
        let toc = Arc::make_mut(toc);
        if toc.modules.is_empty() {
            toc.modules.push(
                serde_json::from_value(
                    serde_json::json!({ "ModuleId": course, "Title": "Week 5", "Topics": [], "Modules": [] }),
                )
                .expect("demo module"),
            );
        }
        toc.modules[0].topics.push(topic);
    }
    for (id, course, title, hours, submitted, score) in [
        (
            9201,
            101,
            "Practical 4: Deadlock Detection",
            20,
            false,
            None,
        ),
        (9202, 103, "Lexer Assignment", 60, false, None),
        (9203, 102, "Consensus Essay", 200, false, None),
        (9204, 104, "Regression Report", 300, false, None),
        (9205, 101, "Practical 3: Schedulers", 190, true, None),
        (9206, 102, "Practical 2: Clocks", 190, true, None),
        (9207, 103, "Missed Worksheet", -200, false, None),
        (9208, 101, "The Back Button", -220, true, Some("99/100")),
        (
            9209,
            104,
            "Assessment 2 - Specification and Models",
            -320,
            true,
            Some("45/50"),
        ),
        (
            9210,
            102,
            "Assessment 1 - Portfolio",
            -400,
            true,
            Some("47/50"),
        ),
    ] {
        s.deadlines_cache.entry(course).or_default().push(Deadline {
            id,
            course_id: course,
            kind: api::DeadlineKind::Assignment,
            title: title.into(),
            start_date: None,
            due_date: Some(api::utc_iso(now + hours * 3_600)),
            end_date: None,
            url: String::new(),
            submitted: Some(submitted),
            score: score.map(str::to_owned),
        });
    }
    for (id, course, title, body, days) in [
        (
            9301,
            101,
            "Lab moved to room 2.14",
            "Thursday’s lab is in Gateway House 2.14 this week. Bring your laptop and last week’s notes.",
            1,
        ),
        (9302, 104, "Welcome", "Welcome", 330),
    ] {
        let item = serde_json::from_value(serde_json::json!({
            "Id": id,
            "Title": title,
            "Body": { "Text": body, "Html": format!("<p>{body}</p>") },
            "StartDate": api::utc_iso(now - days * 86_400),
            "IsPublished": true
        }))
        .expect("demo announcement");
        s.news_cache.entry(course).or_default().push(item);
    }
    s.new_announcements.insert(9301);
    s.bump_data_rev();
}

/// A document preview held at one point of its download.
fn demo_scene_loading(s: &mut RustZone, label: &str, downloading: bool) {
    demo_scene_populate(s);
    // Waiting for the course list keeps the preview from starting real work.
    s.fetches.listing = true;
    let topic: Topic = serde_json::from_value(serde_json::json!({
        "TopicId": 1009,
        "Title": "Lecture 2 - Scheduling.pptx",
        "Url": "/d2l/file/1009.pptx",
        "TypeIdentifier": "File"
    }))
    .expect("demo topic");
    s.open_doc_preview(Arc::new(topic));
    if let Some(prev) = &mut s.doc_preview {
        prev.pending_nav = None;
        prev.progress = Some(LoadProgress {
            label: label.into(),
            detail: downloading.then(|| "696 KB / 999 KB   335 KB/s   1s left".into()),
            fraction: downloading.then_some(0.7),
        });
    }
}

#[cfg(debug_assertions)]
fn demo_scene_viewer(s: &mut RustZone, kind: &str) {
    demo_scene_populate(s);
    s.fetches.listing = true;
    if let Some(c) = s.courses.first().cloned() {
        s.course = Some(c);
    }
    let make_topic = |id: u64, title: &str, url: &str| -> Arc<Topic> {
        Arc::new(
            serde_json::from_value(serde_json::json!({
                "TopicId": id,
                "Title": title,
                "Url": url,
                "TypeIdentifier": "File"
            }))
            .expect("demo viewer topic"),
        )
    };
    match kind {
        "pdf" | "slides" => {
            let is_slides = kind == "slides";
            let topic = if is_slides {
                make_topic(
                    2001,
                    "Lecture 5 — Threads, Locks & Deadlocks.pptx",
                    "/d2l/file/lecture5.pptx",
                )
            } else {
                make_topic(
                    2002,
                    "Week 4 — Virtual Memory & Page Tables.pdf",
                    "/d2l/file/week4-vm.pdf",
                )
            };
            s.open_doc_preview(topic);
            if let Some(prev) = &mut s.doc_preview {
                prev.pending_nav = None;
                prev.loading = false;
                prev.progress = None;
                prev.error = None;
                prev.total_pages = if is_slides { 18 } else { 14 };
                prev.loaded_pages = 1;
                prev.page_label.set(format!("1 / {}", prev.total_pages));
                if let Ok(path) = std::env::var("RUSTZONE_DEMO_PAGE_PNG")
                    && let Ok(img) = image::open(&path)
                {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let aspect = (h as f32) / (w.max(1) as f32);
                    let image = preview::Raster::new(w, h, rgba.into_raw()).tiles();
                    prev.page_images.insert(0, image);
                    prev.page_layouts = (0..prev.total_pages)
                        .map(|_| preview::PdfPageLayout {
                            aspect,
                            words: Vec::new(),
                            links: Vec::new(),
                        })
                        .collect();
                }
            }
        }
        "sheet" => {
            let topic = make_topic(
                2003,
                "Lab 3 — Scheduler Benchmarks.xlsx",
                "/d2l/file/lab3-benchmarks.xlsx",
            );
            s.open_doc_preview(topic);
            if let Some(prev) = &mut s.doc_preview {
                prev.pending_nav = None;
                prev.loading = false;
                prev.progress = None;
                prev.error = None;
                prev.office = Some(office::demo_workbook());
            }
        }
        "html" => {
            let topic = make_topic(
                2004,
                "Week 4 — Virtual Memory & Page Tables",
                "/d2l/file/week4-notes.html",
            );
            let html = r#"
                <h1>Virtual Memory &amp; Page Tables</h1>
                <p>Virtual memory separates the addresses a process uses from physical RAM frames, giving every process an isolated linear address space.</p>
                <h2>Address Translation</h2>
                <p>On each memory access, the MMU splits a virtual address into a <strong>virtual page number (VPN)</strong> and an offset within the page. Multi-level page tables avoid allocating entries for unused regions of the address space.</p>
                <blockquote><strong>Key takeaway:</strong> Keep frequently used translations hot in the TLB — a TLB miss costs an extra memory walk per page-table level.</blockquote>
                <h2>Page Replacement</h2>
                <ul>
                  <li><strong>Clock (Second-Chance):</strong> Approximates LRU with a single hardware reference bit.</li>
                  <li><strong>Working Set:</strong> Tracks pages referenced within the last Δ instructions to avoid thrashing.</li>
                  <li><strong>Copy-on-Write:</strong> Shares read-only pages across <code>fork()</code> until either process writes.</li>
                </ul>
                <h2>Lab Exercise</h2>
                <pre><code>fn translate(vpn: usize, pt: &amp;[PageTableEntry]) -&gt; Option&lt;usize&gt; {
    pt.get(vpn).filter(|e| e.present).map(|e| e.frame)
}</code></pre>
            "#;
            let doc = Arc::new(reader::Document::parse(
                html,
                url::Url::parse(crate::instance::origin()).unwrap(),
            ));
            s.reader = Some(reader_ui::Reader {
                course_id: Some(101),
                topic,
                document: Some(doc),
                loading: false,
                outline: true,
                error: None,
                is_announcement: false,
                attachments: Vec::new(),
                copied_block: None,
            });
        }
        "code" => {
            let topic = make_topic(2005, "allocator.rs", "/d2l/file/allocator.rs");
            s.open_doc_preview(topic);
            if let Some(prev) = &mut s.doc_preview {
                prev.pending_nav = None;
                prev.loading = false;
                prev.progress = None;
                prev.error = None;
                let code = r#"//! Free-list block allocator for Coursework 1 (COMP3401).

use std::ptr::NonNull;

#[repr(C)]
struct BlockHeader {
    size: usize,
    free: bool,
    next: Option<NonNull<BlockHeader>>,
}

pub struct Allocator {
    head: Option<NonNull<BlockHeader>>,
    allocated_bytes: usize,
}

impl Allocator {
    /// Find the first free block that fits `requested` bytes and split if needed.
    pub unsafe fn alloc(&mut self, requested: usize) -> Option<NonNull<u8>> {
        let aligned = (requested + 15) & !15;
        let mut cursor = self.head;

        while let Some(mut node) = cursor {
            let block = unsafe { node.as_mut() };
            if block.free && block.size >= aligned {
                block.free = false;
                self.allocated_bytes += block.size;
                let payload = unsafe { (node.as_ptr() as *mut u8).add(size_of::<BlockHeader>()) };
                return NonNull::new(payload);
            }
            cursor = block.next;
        }
        None
    }

    /// Return a block to the free list and coalesce adjacent free neighbours.
    pub unsafe fn dealloc(&mut self, ptr: NonNull<u8>) {
        let header_ptr = unsafe { ptr.as_ptr().sub(size_of::<BlockHeader>()) as *mut BlockHeader };
        let block = unsafe { &mut *header_ptr };
        block.free = true;
        self.allocated_bytes = self.allocated_bytes.saturating_sub(block.size);
        self.coalesce();
    }
}
"#;
                prev.source = preview::listing::read_source(std::io::Cursor::new(code)).ok();
            }
        }
        "zip" => {
            let topic = make_topic(
                2006,
                "coursework1-starter.zip",
                "/d2l/file/coursework1-starter.zip",
            );
            s.open_doc_preview(topic);
            if let Some(prev) = &mut s.doc_preview {
                prev.pending_nav = None;
                prev.loading = false;
                prev.progress = None;
                prev.error = None;
                use preview::archive::{Entry, Listing};
                prev.zip = Some(Listing {
                    files: 9,
                    bytes: 48_620,
                    rows: vec![
                        Entry::Folder("coursework1-starter/".into()),
                        Entry::File {
                            index: 0,
                            crc: 1,
                            name: "README.md".into(),
                            size: 3_840,
                        },
                        Entry::File {
                            index: 1,
                            crc: 2,
                            name: "Makefile".into(),
                            size: 1_120,
                        },
                        Entry::Folder("coursework1-starter/src/".into()),
                        Entry::File {
                            index: 2,
                            crc: 3,
                            name: "allocator.c".into(),
                            size: 9_450,
                        },
                        Entry::File {
                            index: 3,
                            crc: 4,
                            name: "allocator.h".into(),
                            size: 2_180,
                        },
                        Entry::File {
                            index: 4,
                            crc: 5,
                            name: "free_list.c".into(),
                            size: 6_320,
                        },
                        Entry::Folder("coursework1-starter/tests/".into()),
                        Entry::File {
                            index: 5,
                            crc: 6,
                            name: "coalesce_test.c".into(),
                            size: 4_890,
                        },
                        Entry::File {
                            index: 6,
                            crc: 7,
                            name: "stress_bench.c".into(),
                            size: 7_210,
                        },
                        Entry::Folder("coursework1-starter/docs/".into()),
                        Entry::File {
                            index: 7,
                            crc: 8,
                            name: "specification.pdf".into(),
                            size: 11_420,
                        },
                        Entry::File {
                            index: 8,
                            crc: 9,
                            name: "rubric.xlsx".into(),
                            size: 2_190,
                        },
                    ],
                });
            }
        }
        _ => {}
    }
}

fn init_state() -> RustZone {
    let options = CLI_OPTIONS
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|mut g| g.take())
        .unwrap_or_else(|| cli::CliOptions {
            cookie: cache::default_cookie_path(),
            initial_course: None,
            initial_page: None,
            benchmark: false,
            scroll_check: false,
            onboarding: false,
        });
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--lecturer-ui") {
        let mut app = RustZone::from_state(
            options,
            cache::AppState {
                onboarded: true,
                ..Default::default()
            },
        );
        app.populate_lecturer_debug_ui();
        return app;
    }
    RustZone::new(options)
}

impl RustZone {
    /// The learner's group in a course, when its lecturer has made groups.
    fn group_label(&self, course: u64) -> Option<El> {
        let name = self.account.enrolments.groups.get(&course)?;
        let color = rgb(palette().muted);
        Some(
            row()
                .key("header/group")
                .min_w(0.0)
                .items_center()
                .gap(4.0)
                .help(format!("Your group: {name}"))
                .child(icon("people", 11.0, color))
                .child(
                    text(name.as_str())
                        .font(font_ui(11.0, 500.0))
                        .color(color)
                        .min_w(0.0)
                        .truncate(),
                ),
        )
    }
}

fn view(s: &RustZone, cx: &mut Cx<RustZone>) -> El {
    let _span = crate::prof_span!("view");
    motion::set_reduced_motion(s.state.reduced_motion);
    ui::set_alternating_rows(s.state.alternating_rows);
    #[cfg(not(target_os = "android"))]
    cx.help_look(ui::tooltip_look());
    let view = s.render_view(cx);
    startup::first_render();
    if let Some(benchmark) = &s.benchmark {
        benchmark.borrow_mut().frame();
    }
    prof::frame_mark();
    view
}

fn build_app_spec() -> AppSpec<RustZone> {
    startup::record("app spec");
    AppSpec::<RustZone> {
        title: "RustZone",
        size: (1240.0, 820.0),
        min_size: Some((780.0, 560.0)),
        init: init_state,
        view,
        setup: Some(|s, waker| s.setup(waker)),
        poll: Some(|s, now, tx| s.poll(now, tx)),
        on_key: Some(|s, ev, tx| s.on_key(ev, tx)),
        scenes: &[
            ("demo", demo_scene_populate),
            ("download-progress", |s| {
                demo_scene_populate(s);
                let id = s.transfers.begin("Case 2 — submission.zip".into());
                s.transfers.update(id, 851_968, Some(2_302_616));
            }),
            ("content", demo_scene_content),
            ("content-assignment", |s| {
                demo_scene_course_content(s, "assignment")
            }),
            ("content-form", |s| {
                demo_scene_course_content(s, "assignment");
                if let Some(ContentPreview::Assignment { submit, .. }) =
                    s.content_previews.get_mut(&9442)
                {
                    submit.show_submission_form = true;
                    submit.selected_files = vec!["growth-charts.xlsx".into()];
                }
            }),
            #[cfg(debug_assertions)]
            ("content-zip", |s| {
                demo_scene_viewer(s, "zip");
                let zip = s.doc_preview.take().and_then(|doc| doc.zip);
                demo_scene_course_content(s, "assignment");
                s.content_selected = 2;
                s.content_previews
                    .extend(zip.map(|zip| (9394, ContentPreview::Archive(zip))));
            }),
            ("content-quiz", |s| demo_scene_course_content(s, "quiz")),
            ("content-folder", |s| demo_scene_course_content(s, "folder")),
            ("content-plain", |s| {
                demo_scene_course_content(s, "assignment");
                s.state.alternating_rows = false;
            }),
            ("grades", demo_scene_grades),
            ("files", demo_scene_files),
            ("files-search", |s| {
                demo_scene_files(s);
                s.course_search.edit.text = "week sort".into();
                let (course, inside) = (s.courses[0].id, s.rows[0].topic.topic_id);
                s.full_text.upsert_doc(full_text::IndexedDoc {
                    course_id: course,
                    topic_id: inside,
                    title: s.rows[0].title.clone(),
                    kind: s.rows[0].kind.clone(),
                    is_note: false,
                    modified_secs: 0,
                    byte_len: 0,
                    pages: vec![
                        String::new(),
                        "By the end of the week you can compare a merge sort with a quick sort."
                            .into(),
                    ],
                });
            }),
            ("files-picked", |s| {
                demo_scene_files(s);
                let files = s.rows.iter().filter(|r| r.topic.file()).take(2);
                s.selected_downloads = files.map(|r| r.topic.topic_id).collect();
            }),
            ("files-grid", |s| {
                demo_scene_files(s);
                s.state.resource_view_mode = cache::ResourceViewMode::Grid;
            }),
            ("files-condensed", |s| {
                demo_scene_files(s);
                s.state.resource_view_mode = cache::ResourceViewMode::Compact;
            }),
            ("files-options", |s| {
                demo_scene_files(s);
                s.resource_filters_open = true;
            }),
            ("files-folders", |s| {
                s.state.resource_sort = cache::ResourceSort::CourseOrder;
                demo_scene_files(s);
                for row in s.rows.iter_mut().step_by(3) {
                    row.is_cached = true;
                }
            }),
            ("content-folder", |s| {
                demo_scene_content(s);
                if let Some(c) = s.courses.first().cloned() {
                    s.open_course(c);
                }
                s.set_course_tab(CourseTab::Content);
                s.toc = serde_json::from_value(serde_json::json!({"Modules": [
                    {"ModuleId": 11, "Title": "Module Information", "Modules": [
                        {"ModuleId": 12, "Title": "Learning Materials", "Modules": [
                            {"ModuleId": 13, "Title": "Week 3", "Modules": [
                                {"ModuleId": 14, "Title": "Lecture Materials", "Topics": [
                                    {"TopicId": 9201, "Title": "Linked Lists.pptx", "TypeIdentifier": "File", "Url": "/content/lists.pptx"},
                                    {"TopicId": 9202, "Title": "Worked Examples.pdf", "TypeIdentifier": "File", "Url": "/content/examples.pdf"}
                                ]}]}]}]}]}))
                .ok()
                .map(Arc::new);
                s.select_module(Some(14));
            }),
            ("deadlines-overdue", |s| {
                demo_scene_deadlines(s);
                s.show_overdue_deadlines = true;
                s.show_done_deadlines = true;
            }),
            ("dashboard-news", |s| {
                demo_scene_content(s);
                s.set_view(View::Courses);
            }),
            ("news", |s| {
                demo_scene_content(s);
                s.set_view(View::Announcements);
            }),
            ("deadlines", demo_scene_deadlines),
            ("calendar", demo_scene_calendar),
            ("calendar-empty", |s| {
                demo_scene_populate(s);
                s.set_view(View::Calendar);
            }),
            ("calendar-week", |s| {
                demo_scene_calendar(s);
                s.calendars.saved.week = true;
            }),
            ("calendar-import", |s| {
                demo_scene_calendar(s);
                s.open_calendar_dialog();
            }),
            ("calendar-event", |s| {
                demo_scene_calendar(s);
                let call = |e: &&Arc<ics::Event>| e.title == "Project call";
                let event = s.calendars.saved.list[1].events.iter().find(call).cloned();
                s.calendars.open = event.map(|event| (2, event));
            }),
            ("calendar-class", |s| {
                demo_scene_calendar(s);
                let today = api::now_unix_secs();
                let class =
                    |e: &&Arc<ics::Event>| e.title.ends_with("Systems lecture") && e.start > today;
                let event = s.calendars.saved.list[0].events.iter().find(class).cloned();
                s.calendars.open = event.map(|event| (1, event));
            }),
            ("dashboard-quizzes", |s| {
                demo_scene_deadlines(s);
                s.set_view(View::Courses);
            }),
            ("loading", |s| {
                demo_scene_loading(s, "Downloading PPTX…", true)
            }),
            ("loading-start", |s| {
                demo_scene_loading(s, "Opening PPTX…", false)
            }),
            ("turnitin", |s| {
                demo_scene_populate(s);
                s.assignment = Some(AssignmentView {
                    course_id: 101,
                    folder_id: 42,
                    topic: None,
                    detail: Some(AssignmentDetail {
                        course_id: 101,
                        id: 42,
                        submitted: true,
                        name: "Report".into(),
                        due_date: Some("2025-11-18T05:00:00Z".into()),
                        feedback_page: Some("/d2l/demo".into()),
                        score: Some("89 / 100".into()),
                        feedback_date: Some("08 December 2025 8:34 AM".into()),
                        submissions: api::parse_submission_history_html(
                            r#"<table><tr><th>Submission ID</th><th>Submission(s)</th><th>Turnitin Similarity</th><th>Inline Feedback</th><th>Date Submitted</th></tr>
                        <tr><td>12345</td><td><a href="/d2l/common/viewFile.d2lfile/Report.docx">Report.docx</a> (220 KB)</td><td>21 % Similar 21 % No Report</td>
                        <td><a href="/d2l/demo">View Turnitin Online Grading</a></td><td>15 November 2025 8:36 PM</td></tr></table>"#,
                        ),
                        ..Default::default()
                    }),
                    instructions_doc: None,
                    loading: false,
                    submitting: false,
                    error: None,
                    success: None,
                    selected_files: vec![],
                    pending_nav: None,
                    drop_hover: false,
                    show_submission_form: false,
                    expanded_rubrics: Default::default(),
                    flow: Default::default(),
                });
            }),
            ("submission", |s| {
                views::submission::demo_scene(s, "history")
            }),
            ("submission-new", |s| {
                views::submission::demo_scene(s, "new")
            }),
            ("submission-form", |s| {
                views::submission::demo_scene(s, "form")
            }),
            ("submission-upload", |s| {
                views::submission::demo_scene(s, "upload")
            }),
            ("submission-done", |s| {
                views::submission::demo_scene(s, "done")
            }),
            ("rubric", |s| {
                demo_scene_populate(s);
                s.assignment = Some(AssignmentView {
                    course_id: 101,
                    folder_id: 42,
                    topic: None,
                    detail: Some(AssignmentDetail {
                        course_id: 101,
                        id: 42,
                        submitted: true,
                        name: "Assessment 2 – Module Selector".into(),
                        score: Some("45 / 50".into()),
                        rubrics: vec![rubric::demo_report()],
                        ..Default::default()
                    }),
                    instructions_doc: None,
                    loading: false,
                    submitting: false,
                    error: None,
                    success: None,
                    selected_files: vec![],
                    pending_nav: None,
                    drop_hover: false,
                    show_submission_form: false,
                    expanded_rubrics: Default::default(),
                    flow: Default::default(),
                });
            }),
            // A marked rubric beside work that Turnitin has checked.
            ("rubric-work", |s| {
                views::submission::demo_scene(s, "history");
                if let Some(d) = s.assignment.as_mut().and_then(|a| a.detail.as_mut()) {
                    d.rubrics = vec![rubric::demo_report()];
                    d.submissions[0].files[0].turnitin = Some(api::Turnitin {
                        similarity: Some(21),
                        report_url: Some("/d2l/demo".into()),
                        grading_url: Some("/d2l/demo".into()),
                        ..Default::default()
                    });
                    d.submissions[1].files[0].turnitin = Some(api::Turnitin {
                        pending: true,
                        ..Default::default()
                    });
                }
            }),
            ("activity", demo_scene_activity),
            ("course-quizzes", demo_scene_course_quizzes),
            ("palette", demo_scene_palette),
            ("palette-search", demo_scene_palette_search),
            ("course-grades", demo_scene_course_grades),
            ("notifications", |s| {
                demo_scene_populate(s);
                s.activity_cache.insert(101, (0..10).map(|i| ActivityPost {
                    id: i.to_string(), author: "Course team".into(), author_image: None,
                    published: Some(api::utc_iso(api::now_unix_secs() - i * i * 9000)),
                    text: ["This week’s lab covers threads and scheduling. Bring your notes from Tuesday.", "The practice exam is available in Quizzes.", "Updated reading list"][i as usize % 3].into(),
                    html: String::new(), attachments: vec![],
                }).collect());
                s.grades_cache.insert(
                    101,
                    vec![serde_json::from_value(serde_json::json!({
                    "GradeObjectIdentifier":"42","GradeObjectName":"The Back Button",
                    "DisplayedGrade":"99 %","LastModified":api::utc_iso(api::now_unix_secs()-4000)
                })).unwrap()],
                );
                let due = |id, title: &str, hours: i64, submitted| api::Deadline {
                    start_date: None,
                    end_date: None,
                    id,
                    course_id: 101,
                    kind: api::DeadlineKind::Assignment,
                    title: title.into(),
                    due_date: Some(api::utc_iso(api::now_unix_secs() + hours * 3600)),
                    url: String::new(),
                    submitted: Some(submitted),
                    score: None,
                };
                s.deadlines_cache.entry(101).or_default().extend([
                    due(9001, "Practical 2: Process Scheduling", 6, false),
                    due(9002, "Practical 1: Threads and Locks", 7, true),
                    due(9003, "Practical 1: Threads and Locks (Part 2)", 7, true),
                ]);
                s.bump_data_rev();
                s.notification_limit = 8;
            }),
            ("tools", |s| {
                demo_scene_populate(s);
                if let Some(c) = s.courses.first().cloned() {
                    s.open_course(c);
                    s.set_course_tab(CourseTab::Tools);
                }
            }),
            ("course", |s| {
                demo_scene_populate(s);
                if let Some(c) = s.courses.first().cloned() {
                    s.open_course(c);
                }
            }),
            ("palette", |s| {
                demo_scene_populate(s);
                s.palette_open = true;
            }),
            ("course-downloading", |s| {
                demo_scene_content(s);
                s.open_course(s.courses[0].clone());
                if let Some(id) = s.course.as_ref().map(|c| c.id) {
                    s.course_sync = Some(CourseSyncState {
                        course_id: id,
                        completed: 12,
                        total: 40,
                        fraction: 0.34,
                        cancel: Default::default(),
                    });
                }
            }),
            ("course-offline", |s| {
                demo_scene_content(s);
                s.open_course(s.courses[0].clone());
                s.mark_course_offline_for_demo();
            }),
            ("shortcuts", |s| {
                demo_scene_populate(s);
                s.help_open = true;
            }),
            ("settings", |s| {
                demo_scene_populate(s);
                s.open_settings();
            }),
            ("quiz-attempts", demo_scene_quiz_attempts),
            // More attempts than a phone's chart has room for.
            ("quiz-attempts-many", |s| {
                demo_scene_quiz_attempts(s);
                let summary = s.quiz.as_mut().and_then(|q| q.summary.as_mut());
                if let Some(summary) = summary {
                    for id in 15..=30 {
                        let mut attempt = summary.attempts[id % 14].clone();
                        attempt.attempt_id = id as u64;
                        attempt.label = format!("Attempt {id}");
                        summary.attempts.push(attempt);
                    }
                    summary.completed_attempts = summary.attempts.len();
                }
            }),
            ("quiz-first-attempt", |s| {
                demo_scene_quiz_attempts(s);
                let summary = s.quiz.as_mut().and_then(|q| q.summary.as_mut());
                if let Some(summary) = summary {
                    summary.attempts.clear();
                    summary.completed_attempts = 0;
                    summary.overall_grade = None;
                    summary.unlimited_attempts = false;
                    summary.due_date = Some(api::utc_iso(api::now_unix_secs() + 5 * 86_400));
                }
            }),
            ("quiz-result", demo_scene_quiz_result),
            ("quiz-submitting", |s| {
                demo_scene_quiz_submit(s, views::quiz::SubmitStep::Sending)
            }),
            ("quiz-submitted", |s| {
                demo_scene_quiz_submit(s, views::quiz::SubmitStep::Results)
            }),
            ("quiz", |s| {
                demo_scene_populate(s);
                s.quiz = Some(views::quiz::QuizSession {
                    pending: None,
                    nav: None,
                    course_id: 101,
                    quiz_id: 443997,
                    summary: Some(quiz::QuizSummary {
                        start_form: None,
                        course_id: 101,
                        quiz_id: 443997,
                        name: "CTEC2711 Mock Quiz — Stacks & Big O".into(),
                        description: String::new(),
                        instructions: String::new(),
                        start_date: None,
                        end_date: None,
                        due_date: Some("2026-12-08T16:59:00Z".into()),
                        time_limit_minutes: Some(35),
                        attempts_allowed: Some(1),
                        unlimited_attempts: false,
                        in_progress_attempt_id: Some(657918),
                        completed_attempts: 0,
                        attempts: vec![],
                        overall_grade: None,
                        requires_password: false,
                        availability: quiz::QuizAvailability::Open,
                        can_take: true,
                        retake_incorrect_only: false,
                        retake_questions_count: None,
                    }),
                    page_data: Some(quiz::QuizPageData {
                        course_id: 101,
                        quiz_id: 443997,
                        attempt_id: 657918,
                        page: 1,
                        total_pages: 1,
                        questions: vec![
                            quiz::QuizQuestion {
                                number: 1,
                                object_id: "1".into(),
                                tid: "1".into(),
                                tvid: "1".into(),
                                points: "4 points".into(),
                                prompt: "What is the time complexity of pushing an element onto an array-backed stack (amortised)?".into(),
                                prompt_doc: None,
                                segments: vec![],
                                kind: quiz::QuestionKind::SingleChoice,
                                options: vec![
                                    quiz::QuizOption { label_doc: None, input_name: "t1".into(), value: "o1".into(), label: "O(1)".into() },
                                    quiz::QuizOption { label_doc: None, input_name: "t1".into(), value: "o2".into(), label: "O(log n)".into() },
                                    quiz::QuizOption { label_doc: None, input_name: "t1".into(), value: "o3".into(), label: "O(n)".into() },
                                ],
                                inputs: vec![],
                                selected_values: vec!["o1".into()],
                                saved: true,
                                flagged: false,
                                is_retake: false,
                                eliminated: HashSet::new(),
                            },
                            quiz::QuizQuestion {
                                number: 2,
                                object_id: "2".into(),
                                tid: "2".into(),
                                tvid: "2".into(),
                                points: "4 points".into(),
                                prompt: "Which data structure follows Last-In, First-Out (LIFO) ordering?".into(),
                                prompt_doc: None,
                                segments: vec![],
                                kind: quiz::QuestionKind::SingleChoice,
                                options: vec![
                                    quiz::QuizOption { label_doc: None, input_name: "t2".into(), value: "o1".into(), label: "Queue".into() },
                                    quiz::QuizOption { label_doc: None, input_name: "t2".into(), value: "o2".into(), label: "Stack".into() },
                                    quiz::QuizOption { label_doc: None, input_name: "t2".into(), value: "o3".into(), label: "Hash Map".into() },
                                ],
                                inputs: vec![],
                                selected_values: vec![],
                                saved: false,
                                flagged: true,
                                is_retake: false,
                                eliminated: HashSet::from(["o1".into()]),
                            },
                        ],
                        nav_slots: vec![
                            quiz::QuizNavSlot { number: 1, question_ix: Some(0) },
                            quiz::QuizNavSlot { number: 2, question_ix: Some(1) },
                        ],
                        retake_incorrect_only: false,
                        time_limit_minutes: Some(35),
                        remaining_seconds: Some(35 * 60),
                        hidden_fields: vec![],
                        xsrf_token: String::new(),
                        hit_code_seed: String::new(),
                    }),
                    attempt_result: None,
                    loading: false,
                    saving: false,
                    submitting: false,
                    submitted: false,
                    confirm_submit: false,
                    submit_step: None,
            order_target: None,
            export_open: false,
            all_attempts: false,
                    focused_question: 1,
                    started_at: Some(Instant::now()),
                    timer: Some(views::quiz::QuizTimer {
                        attempt_id: 657918,
                        synced_remaining_secs: 35 * 60,
                        synced_at: Instant::now(),
                        total_limit_secs: Some(35 * 60),
                    }),
                    last_timer_display_secs: None,
                    timer_label: rune::LiveText::new(String::new()),
                    pending_text_save: None,
                    error: None,
                });
                let page = s.quiz.as_mut().and_then(|q| q.page_data.as_mut()).unwrap();
                let mut order = page.questions[1].clone();
                order.kind = quiz::QuestionKind::Ordering;
                order.prompt = "Put the statements of the factorial program in order.".into();
                order.options.clear();
                order.flagged = false;
                order.inputs = [
                    "return num * factorial(num-1); }",
                    "}",
                    "public int factorial(int num){",
                ]
                .into_iter()
                .enumerate()
                .map(|(ix, label)| quiz::AnswerField {
                    name: format!("order{ix}"),
                    label: label.into(),
                    label_doc: None,
                    value: String::new(),
                    choices: (1..=3).map(|n| (n.to_string(), n.to_string())).collect(),
                    multiline: false,
                })
                .collect();
                for ix in 2..10 {
                    let mut question = if ix == 2 {
                        order.clone()
                    } else {
                        page.questions[0].clone()
                    };
                    question.number = ix + 1;
                    if ix > 4 {
                        question.selected_values.clear();
                    }
                    page.questions.push(question);
                    page.nav_slots.push(quiz::QuizNavSlot {
                        number: ix + 1,
                        question_ix: Some(ix),
                    });
                }
            }),
            #[cfg(debug_assertions)]
            ("lecturer-create", |s| s.populate_lecturer_scene("create")),
            #[cfg(debug_assertions)]
            ("lecturer-quiz", |s| s.populate_lecturer_scene("quiz")),
            #[cfg(debug_assertions)]
            ("lecturer-manage", |s| s.populate_lecturer_scene("manage")),
            #[cfg(debug_assertions)]
            ("lecturer-marking", |s| s.populate_lecturer_scene("marking")),
            #[cfg(debug_assertions)]
            ("lecturer-classlist", |s| {
                s.populate_lecturer_scene("classlist")
            }),
            #[cfg(debug_assertions)]
            ("lecturer-at-risk", |s| s.populate_lecturer_scene("at-risk")),
            #[cfg(debug_assertions)]
            ("viewer-pdf", |s| demo_scene_viewer(s, "pdf")),
            #[cfg(debug_assertions)]
            ("viewer-slides", |s| demo_scene_viewer(s, "slides")),
            #[cfg(debug_assertions)]
            ("viewer-sheet", |s| demo_scene_viewer(s, "sheet")),
            #[cfg(debug_assertions)]
            ("viewer-html", |s| demo_scene_viewer(s, "html")),
            #[cfg(debug_assertions)]
            ("viewer-code", |s| demo_scene_viewer(s, "code")),
            #[cfg(debug_assertions)]
            ("viewer-zip", |s| demo_scene_viewer(s, "zip")),
        ],
        ..AppSpec::new("RustZone", (1240.0, 820.0), init_state, view)
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn is_tiling_linux_desktop() -> bool {
    for var in [
        "HYPRLAND_INSTANCE_SIGNATURE",
        "SWAYSOCK",
        "I3SOCK",
        "NIRI_SOCKET",
    ] {
        if std::env::var_os(var).is_some_and(|v| !v.is_empty()) {
            return true;
        }
    }
    for var in ["XDG_CURRENT_DESKTOP", "DESKTOP_SESSION"] {
        if let Ok(val) = std::env::var(var) {
            let lower = val.to_ascii_lowercase();
            if [
                "hyprland",
                "sway",
                "niri",
                "i3",
                "bspwm",
                "river",
                "awesome",
                "dwm",
                "qtile",
                "xmonad",
                "herbstluftwm",
                "leftwm",
                "spectrwm",
            ]
            .iter()
            .any(|wm| lower.contains(wm))
            {
                return true;
            }
        }
    }
    false
}

pub fn main_desktop() -> anyhow::Result<()> {
    prof::init();
    let _instance_lock;
    #[cfg(target_os = "linux")]
    rune::set_app_id("rustzone");
    let app = {
        let _startup_span = crate::prof_span!("main_desktop::startup");
        {
            let _s = crate::prof_span!("instance::configure");
            instance::configure()?;
        }
        startup::init();

        // Only run RustZone's own CLI flags when not invoked with Rune headless flags (--snap, --tree, --scene, etc.)
        let args: Vec<String> = std::env::args().collect();
        cli::validate_lecturer_ui_flag(&args)?;
        let is_rune_tooling = args.iter().any(|a| {
            matches!(
                a.as_str(),
                "--snap"
                    | "--tree"
                    | "--scene"
                    | "--list-scenes"
                    | "--script"
                    | "--trace"
                    | "--video"
            )
        });

        if !is_rune_tooling {
            match cli::parse_and_maybe_run()? {
                cli::CliAction::Exit => return Ok(()),
                cli::CliAction::RunGui(opts) => {
                    #[cfg(target_os = "windows")]
                    unsafe {
                        if !cfg!(debug_assertions) && std::env::args_os().nth(1).is_some() {
                            windows_sys::Win32::System::Console::FreeConsole();
                        }
                        if !updater::updates_managed_by_package() {
                            let id = "RustZone\0".encode_utf16().collect::<Vec<_>>();
                            windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
                                id.as_ptr(),
                            );
                        }
                    }
                    let dir = cache::state_dir();
                    api::private_dir(&dir)?;
                    _instance_lock = std::fs::File::options()
                        .read(true)
                        .write(true)
                        .create(true)
                        .truncate(false)
                        .open(dir.join("gui.lock"))?;
                    // The version that installed this one may still be closing.
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while args.iter().any(|a| a == cli::AFTER_UPDATE)
                        && Instant::now() < deadline
                        && matches!(
                            _instance_lock.try_lock(),
                            Err(std::fs::TryLockError::WouldBlock)
                        )
                    {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    _instance_lock.try_lock().map_err(|e| {
                        anyhow::anyhow!(
                            "Cannot lock RustZone state (another window may be running): {e}"
                        )
                    })?;
                    let _ = CLI_OPTIONS.set(Mutex::new(Some(opts)));
                }
            }
        }

        {
            let _s = crate::prof_span!("rune::prewarm_gpu");
            rune::prewarm_gpu();
        }
        let titlebar = rune::Titlebar::new(52.0);
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        let titlebar = if !is_tiling_linux_desktop() {
            titlebar.own_frame(true)
        } else {
            titlebar
        };
        let _s = crate::prof_span!("build_app_spec");
        rune::App::new(build_app_spec())
            .titlebar(titlebar)
            .modifier_keys()
            .on_key_capture(|s, ev, tx| !s.palette_open && s.on_key_preview(ev, tx))
    };
    app.run();
    cache::flush_writes();
    api::bench::print_summary();
    Ok(())
}

#[cfg(target_os = "android")]
pub fn android_entry() {
    startup::init();
    // Currently a no-op on surface-dependent backends.
    rune::prewarm_gpu();
    rune::App::new(build_app_spec())
        .on_key_capture(|s, ev, tx| !s.palette_open && s.on_key_preview(ev, tx))
        .run();
    cache::flush_writes();
}

#[cfg(target_os = "android")]
rune::android_main!(android_entry);

#[cfg(test)]
mod assignment_submission_tests {
    use super::*;

    pub(crate) fn runtime() -> rune::Runtime<RustZone> {
        let mut state = RustZone::from_state(
            cli::CliOptions {
                cookie: PathBuf::from("/tmp/rustzone-submission-test-no-cookie"),
                initial_course: None,
                initial_page: None,
                benchmark: false,
                scroll_check: false,
                onboarding: false,
            },
            cache::AppState {
                onboarded: true,
                ..Default::default()
            },
        );
        demo_scene_populate(&mut state);
        state.deadlines_cache.insert(
            101,
            vec![api::Deadline {
                id: 42,
                course_id: 101,
                kind: api::DeadlineKind::Assignment,
                start_date: None,
                end_date: None,
                title: "Assignment".into(),
                due_date: None,
                url: String::new(),
                submitted: Some(false),
                score: None,
            }],
        );
        state.assignment = Some(AssignmentView {
            course_id: 101,
            folder_id: 42,
            topic: None,
            detail: Some(AssignmentDetail {
                id: 42,
                course_id: 101,
                ..Default::default()
            }),
            instructions_doc: None,
            loading: false,
            submitting: true,
            error: None,
            success: None,
            selected_files: vec![PathBuf::from("work.pdf")],
            expanded_rubrics: Default::default(),
            flow: Default::default(),
            pending_nav: None,
            drop_hover: false,
            show_submission_form: true,
        });
        rune::Runtime::new(
            state,
            crate::view,
            (800.0, 600.0),
            rune::Env::new(true, 1.0),
        )
    }

    #[test]
    fn assignment_drop_attaches_unique_files_without_submitting() {
        for y in [210., 500.] {
            let mut rt = runtime();
            let a = rt.state.assignment.as_mut().unwrap();
            a.submitting = false;
            a.selected_files.clear();
            let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
            let other = file.with_file_name("Cargo.lock");
            rt.frame(0.);
            rt.drop_files(
                vec![
                    file.clone(),
                    file.clone(),
                    other.clone(),
                    file.parent().unwrap().into(),
                ],
                Some((400., y)),
            );
            rt.frame(0.1);
            for i in 1..101 {
                rt.update(|s, tx| {
                    s.poll(0.1 + i as f64 * 0.01, tx);
                });
                if !rt
                    .state
                    .assignment
                    .as_ref()
                    .unwrap()
                    .selected_files
                    .is_empty()
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let a = rt.state.assignment.as_ref().unwrap();
            assert_eq!(a.selected_files, vec![file, other]);
            assert!(!a.submitting);
        }
    }

    #[test]
    fn mobile_course_header_stays_on_one_row() {
        for width in [360., 390., 412., 496.] {
            for with_forward in [false, true] {
                let mut rt = runtime();
                rt.set_viewport((width, 800.), 1.);
                rt.update(|s, tx| {
                    s.courses[0].name = "Data Structures and Algorithms".into();
                    s.open_course(s.courses[0].clone());
                    if with_forward {
                        s.set_course_tab(CourseTab::Grades);
                        s.navigate_back();
                    }
                    tx.instant();
                });
                rt.frame(0.1);
                let (nav, _) = rt.presented("header/navigation").unwrap();
                assert!(rt.find("header/actions").is_none());
                let (refresh, _) = rt.presented("header/refresh").unwrap();
                assert!(refresh[0] + refresh[2] <= width - 15.0);
                let (title, _) = rt.presented("header/course-title").unwrap();
                let (header, _) = rt.presented("app/header").unwrap();
                assert!(
                    header[3] <= nav[3] + 17.0,
                    "width={width} header={header:?}"
                );

                assert!(
                    nav[0] + nav[2] < title[0] && title[0] + title[2] < refresh[0],
                    "width={width} with_forward={with_forward} nav={nav:?} title={title:?}"
                );
            }
        }
    }

    #[test]
    fn mobile_top_level_header_stays_on_one_row_with_forward_and_offline() {
        for width in [360., 390., 412., 496.] {
            for offline in [false, true] {
                let mut rt = runtime();
                rt.set_viewport((width, 800.), 1.);
                rt.update(|s, tx| {
                    s.offline = offline;
                    s.open_course(s.courses[0].clone());
                    s.navigate_back();
                    tx.instant();
                });
                rt.frame(0.1);
                let (nav, _) = rt.presented("header/navigation").unwrap();
                let (title, _) = rt.presented("header/page-title").unwrap();
                let (actions, _) = rt.presented("header/actions").unwrap();
                assert!(
                    rt.find("header/back").is_none(),
                    "mobile home header should not show disabled back button"
                );
                assert!(rt.find("header/forward").is_some());
                assert!(
                    nav[0] + nav[2] <= title[0] && title[0] + title[2] <= actions[0],
                    "width={width} offline={offline} nav={nav:?} title={title:?} actions={actions:?}"
                );
                assert!(
                    (nav[1] - actions[1]).abs() < 1.0 && (title[1] - actions[1]).abs() < 14.0,
                    "header wrapped! width={width} offline={offline} nav={nav:?} title={title:?} actions={actions:?}"
                );
                assert!(actions[0] + actions[2] <= width);
            }
        }
    }

    #[test]
    fn course_nav_is_visible_on_first_frame() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, _| s.home());
        rt.frame(0.0);
        rt.update(|s, _| s.open_course(s.courses[0].clone()));
        rt.frame(0.1);
        let (_, opacity) = rt.presented("app/mobile-course-nav").unwrap();
        assert_eq!(opacity, 1.0);
    }

    #[test]
    fn dashboard_topic_returns_to_dashboard_not_course() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.home();
        assert_eq!(s.view, View::Courses);
        let course_id = s.courses[0].id;
        let pdf_topic = Topic {
            media_course: 0,
            topic_id: 9001,
            title: "Lecture_Notes.pdf".into(),
            url: "/content/enforced/101/Lecture_Notes.pdf".into(),
            type_identifier: "File".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: None,
            tool_item_id: None,
            activity_type: None,
            unread: None,
        };
        let html_topic = Topic {
            media_course: 0,
            topic_id: 9002,
            title: "Overview.html".into(),
            url: "/content/enforced/101/Overview.html".into(),
            type_identifier: "File".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: None,
            tool_item_id: None,
            activity_type: None,
            unread: None,
        };
        s.content_cache.insert(
            course_id,
            Arc::new(Toc {
                modules: vec![Module {
                    module_id: 1,
                    title: "Week 1".into(),
                    is_hidden: false,
                    is_locked: false,
                    description: Default::default(),
                    modules: Vec::new(),
                    topics: vec![pdf_topic, html_topic],
                }],
            }),
        );

        s.open_course_topic(course_id, 9001);
        assert_eq!(s.view, View::Courses);
        assert!(s.course.is_none());
        let prev = s
            .doc_preview
            .as_ref()
            .expect("PDF topic should open in doc_preview");
        assert_eq!(prev.course_id, Some(course_id));
        assert!(
            s.state
                .recent_topics
                .iter()
                .any(|r| r.course_id == course_id && r.topic_id == 9001)
        );
        s.navigate_back();
        assert_eq!(s.view, View::Courses);
        assert!(s.course.is_none());
        assert!(s.doc_preview.is_none());

        s.open_course_topic(course_id, 9002);
        assert_eq!(s.view, View::Courses);
        assert!(s.course.is_none());
        let reader = s.reader.as_ref().expect("HTML topic should open in reader");
        assert_eq!(reader.course_id, Some(course_id));
        s.navigate_back();
        assert_eq!(s.view, View::Courses);
        assert!(s.course.is_none());
        assert!(s.reader.is_none());
    }

    #[test]
    fn files_folder_selects_standalone_assessment_in_content() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, _| {
            s.open_course_at(s.courses[0].clone(), CourseTab::Files);
        });
        rt.frame(0.);
        rt.frame(0.8);
        let tid = rt
            .state
            .rows
            .iter()
            .rev()
            .find(|r| r.folder == "Assessments")
            .unwrap()
            .topic
            .topic_id;
        rt.click(&format!("files/folder/{tid}"));
        rt.frame(1.);
        assert_eq!(rt.state.course_tab, CourseTab::Content);
        assert_eq!(rt.state.course_search.query(), "Assessments");
        assert_eq!(rt.state.selected_content_topic().unwrap().topic_id, tid);
        assert!(rt.state.assignment.is_none());
        rt.update(|s, tx| {
            assert!(s.on_key(
                &rune::KeyEvent {
                    key: rune::Key::Escape,
                    mods: Default::default(),
                },
                tx
            ));
        });
        rt.frame(1.2);
        assert_eq!(rt.state.course_tab, CourseTab::Files);
        assert!(rt.state.course_search.query().is_empty());
    }

    #[test]
    fn files_folder_opens_content_at_the_selected_topic() {
        use cache::{ResourceSort::*, ResourceViewMode::*};
        // The folder is a column, a line under the name or a card's heading.
        for (width, mode, sort) in [
            (1280., Compact, DateNewest),
            (1280., List, DateNewest),
            (1280., List, CourseOrder),
            (390., List, DateNewest),
            (390., List, CourseOrder),
        ] {
            let mut rt = runtime();
            rt.set_viewport((width, 740.), 1.);
            rt.update(|s, _| {
                s.state.resource_view_mode = mode;
                s.state.resource_sort = sort;
                let course = s.courses[0].clone();
                let toc = serde_json::from_str(r#"{"Modules":[
                {"ModuleId":1,"Title":"Week","Modules":[
                    {"ModuleId":2,"Title":"Part 2","Topics":[
                        {"TopicId":21,"Title":"A.pdf","TypeIdentifier":"File","Url":"/content/a.pdf"},
                        {"TopicId":22,"Title":"B.pdf","TypeIdentifier":"File","Url":"/content/b.pdf"}
                    ]}
                ]}
            ]}"#).unwrap();
                s.content_cache.insert(course.id, Arc::new(toc));
                s.open_course_at(course, CourseTab::Files);
                s.course_search.edit.text = "B.pdf".into();
            });
            rt.frame(0.);
            rt.frame(0.8);
            rt.click("files/folder/22");
            rt.frame(1.);
            assert_eq!(rt.state.course_tab, CourseTab::Content);
            assert_eq!(rt.state.module, Some(2));
            assert_eq!(rt.state.selected_content_topic().unwrap().topic_id, 22);
            assert!(rt.state.doc_preview.is_none());
            rt.frame(1.5);
            rt.click("header/back");
            rt.frame(1.6);
            assert_eq!(rt.state.course_tab, CourseTab::Files);
            assert_eq!(rt.state.course_search.query(), "B.pdf");
        }
    }

    #[test]
    fn a_failed_load_says_why_and_a_bulk_download_can_be_cancelled() {
        for width in [412., 1280.] {
            let mut rt = runtime();
            rt.set_viewport((width, 740.), 1.);
            rt.update(|s, _| {
                let course = s.courses[0].clone();
                s.open_course_at(course, CourseTab::Files);
            });
            rt.frame(0.);
            rt.frame(0.8);
            assert!(rt.state.fetch_failure().is_none());

            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            rt.update(|s, _| {
                let id = s.course.as_ref().unwrap().id;
                for &kind in fetch::resources_for_tab(CourseTab::Files) {
                    s.fetches
                        .fail_for_test((id, kind), "The server did not answer.");
                }
                s.batch_cancel = Some(Arc::clone(&cancel));
            });
            rt.frame(1.);
            rt.frame(1.8);
            assert_eq!(
                rt.state.fetch_failure().unwrap().1,
                "The server did not answer."
            );
            rt.click("course/load-retry");
            rt.click("files/download-cancel");
            assert!(cancel.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn a_lost_connection_shows_that_it_is_being_tried_again() {
        for width in [412., 1280.] {
            let mut rt = runtime();
            rt.set_viewport((width, 740.), 1.);
            rt.update(|s, _| {
                let course = s.courses[0].clone();
                s.open_course_at(course, CourseTab::Content);
            });
            rt.frame(0.);
            rt.frame(0.8);
            rt.update(|s, _| {
                let job = (s.course.as_ref().unwrap().id, fetch::Resource::Content);
                s.fetches.fail_for_test(job, "Lost.");
                s.fetches.note_result(
                    job,
                    Some(fetch::LoadError {
                        why: "Lost.".into(),
                        lost: true,
                    }),
                );
            });
            rt.frame(1.);
            rt.frame(1.8);
            assert!(rt.presented("course/load-retry").is_some());
            rt.click("course/load-retry");
            rt.frame(2.);
            rt.frame(2.8);
            // The message stays while the request runs, with a moving icon for the button.
            assert!(rt.state.reconnecting() && rt.state.fetch_failure().is_some());
            assert!(rt.presented("course/load-retrying").is_some());
            assert!(rt.presented("course/load-retry").is_none());
        }
    }

    #[test]
    fn a_lost_connection_is_tried_again_without_a_click() {
        let mut rt = runtime();
        rt.update(|s, _| {
            let course = s.courses[0].clone();
            s.open_course_at(course, CourseTab::Content);
        });
        rt.frame(0.);
        rt.frame(0.8);
        let job = (
            rt.state.course.as_ref().unwrap().id,
            fetch::Resource::Content,
        );
        rt.update(|s, _| {
            s.fetches.fail_for_test(job, "Lost.");
            s.fetches.note_result(
                job,
                Some(fetch::LoadError {
                    why: "Lost.".into(),
                    lost: true,
                }),
            );
            s.client = Some(Client::test_with_teaching_courses(&[]));
        });
        rt.update(|s, tx| {
            s.poll(1., tx);
        });
        assert!(!rt.state.fetches.contains(job), "it waits first");
        rt.update(|s, tx| {
            s.fetches.lost_job_due_for_test(job);
            s.poll(1.2, tx);
        });
        assert!(rt.state.fetches.contains(job));
    }

    #[test]
    fn files_menu_sorts_and_keeps_download_selection_by_topic() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, _| {
            s.state.resource_view_mode = cache::ResourceViewMode::Compact;
            s.state.resource_sort = cache::ResourceSort::CourseOrder;
            let course = s.courses[0].clone();
            let toc = serde_json::from_str(r#"{"Modules":[
                {"ModuleId":1,"Title":"A","Topics":[{"TopicId":21,"Title":"Zulu.pdf","CreatedDate":"2026-03-10T00:00:00Z","TypeIdentifier":"File","Url":"/content/21.pdf"}]},
                {"ModuleId":2,"Title":"B","Topics":[{"TopicId":22,"Title":"alpha.txt","DateCreated":"2026-01-01T00:00:00Z","TypeIdentifier":"File","Url":"/content/22.txt"}]}
            ]}"#).unwrap();
            s.content_cache.insert(course.id, Arc::new(toc));
            s.open_course_at(course, CourseTab::Files);
        });
        // The course fixture also includes standalone assessments.
        let first_file =
            |rows: &[ResourceRow]| rows.iter().find(|r| r.topic.file()).unwrap().topic.topic_id;
        rt.frame(0.);
        rt.frame(0.8);
        rt.click("files/select/21");
        rt.frame(1.);
        assert!(rt.state.selected_downloads.contains(&21));
        let sort = |rt: &mut rune::Runtime<RustZone>, by: &str| {
            rt.click("files/filter");
            rt.frame(0.5);
            rt.click(&format!("files/sort-{by}"));
            rt.frame(0.5);
            assert!(!rt.state.resource_filters_open);
        };
        sort(&mut rt, "Name");
        assert_eq!(first_file(&rt.state.rows), 22);
        assert!(rt.state.selected_downloads.contains(&21));
        rt.click("files/select-all");
        rt.frame(0.5);
        assert_eq!(rt.state.selected_downloads.len(), 2);
        rt.click("files/select-none");
        rt.frame(0.5);
        assert!(rt.state.selected_downloads.is_empty());
        assert!(rt.find("files/selection").is_none());
        // The column headings sort too, the other way when pressed again.
        for (column, first, second) in [
            ("Name", 22, 21),
            ("Type", 21, 22),
            ("Date created", 21, 22),
            ("Folder", 21, 22),
        ] {
            for expected in [first, second] {
                // The menu left the list sorted by name already.
                if column == "Name" && expected == first {
                    continue;
                }
                rt.click(&format!("files/sort/{column}"));
                rt.frame(0.5);
                assert_eq!(first_file(&rt.state.rows), expected, "{column}");
            }
        }
        for (by, first) in [
            ("Type", 21),
            ("DateOldest", 22),
            ("DateNewest", 21),
            ("CourseOrder", 21),
        ] {
            sort(&mut rt, by);
            assert_eq!(first_file(&rt.state.rows), first, "{by}");
        }
    }

    #[test]
    fn files_scroll_position_is_restored_after_opening_topic() {
        let mut rt = runtime();
        rt.set_viewport((1280.0, 740.0), 1.0);
        let course = rt.state.courses[0].clone();
        let course_id = course.id;
        let topics: Vec<Topic> = (0..60)
            .map(|i| Topic {
                media_course: 0,
                topic_id: 20_000 + i,
                title: format!("Lecture_{i:02}.pdf"),
                url: format!("/content/enforced/{course_id}/Lecture_{i:02}.pdf"),
                type_identifier: "File".into(),
                is_locked: false,
                is_hidden: false,
                created_date: None,
                last_modified_date: None,
                tool_item_id: None,
                activity_type: None,
                unread: None,
            })
            .collect();
        rt.update(|s, _| {
            s.content_cache.insert(
                course_id,
                Arc::new(Toc {
                    modules: vec![Module {
                        module_id: 1,
                        title: "All".into(),
                        is_hidden: false,
                        is_locked: false,
                        description: Default::default(),
                        modules: Vec::new(),
                        topics: topics.clone(),
                    }],
                }),
            );
            s.open_course_at(course.clone(), CourseTab::Files);
        });
        rt.frame(0.0);
        rt.update(|s, tx| {
            s.poll(0.1, tx);
            tx.scroll_to_instant("scroll/resources", 0.0, 600.0);
        });
        rt.frame(0.1);
        rt.update(|s, tx| {
            s.poll(0.2, tx);
        });
        rt.frame(0.2);

        let dest = Destination::Course(course_id, CourseTab::Files);
        let saved_before = rt
            .state
            .scroll_memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .offsets
            .get(&dest)
            .copied()
            .unwrap_or([0.0, 0.0]);
        assert!(
            (saved_before[1] - 600.0).abs() < 2.0,
            "expected saved scroll y ~600, got {saved_before:?}"
        );

        // Open a file partway down the list, then navigate back.
        rt.update(|s, tx| {
            s.open_topic(Arc::new(topics[20].clone()));
            s.poll(0.3, tx);
        });
        rt.frame(0.3);
        assert!(rt.state.doc_preview.is_some());

        rt.update(|s, tx| {
            s.navigate_back();
            s.poll(0.4, tx);
        });
        rt.frame(0.4);
        rt.update(|s, tx| {
            s.poll(0.5, tx);
        });
        rt.frame(0.5);

        assert!(rt.state.doc_preview.is_none());
        let saved_after = rt
            .state
            .scroll_memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .offsets
            .get(&dest)
            .copied()
            .unwrap_or([0.0, 0.0]);
        assert!(
            (saved_after[1] - 600.0).abs() < 2.0,
            "expected restored scroll y ~600 after back, got {saved_after:?}"
        );
        // Row 20 should be visible in the viewport around y=600, whereas row 0 should be scrolled off.
        assert!(
            rt.find("file-row/20020").is_some(),
            "expected file-row/20020 to be mounted at restored scroll position"
        );
    }

    #[test]
    fn direct_course_link_returns_to_source_and_replays_exact_tab() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.home();
        s.set_view(View::Grades);
        let course = s.courses[0].clone();
        let id = course.id;
        s.open_course_at(course, CourseTab::Grades);
        s.navigate_back();
        assert_eq!(s.view, View::Grades);
        assert!(s.course.is_none());
        s.navigate_back();
        assert_eq!(s.view, View::Courses);
        s.navigate_forward();
        assert_eq!(s.view, View::Grades);
        s.navigate_forward();
        assert_eq!(s.destination(), Destination::Course(id, CourseTab::Grades));
        s.navigate_back();
        s.set_view(View::Grades);
        assert!(!s.forward_history.is_empty());
        s.set_view(View::Deadlines);
        assert!(s.forward_history.is_empty());
        s.navigate_back();
        assert_eq!(s.view, View::Grades);
    }

    #[test]
    fn course_switch_remembers_tab_and_skips_removed_course() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.home();
        let first = s.courses[0].clone();
        let mut second = first.clone();
        second.id = 999999;
        s.courses.push(second.clone());
        s.open_course_at(first.clone(), CourseTab::Files);
        s.open_course(second.clone());
        s.set_view(View::Announcements);
        s.navigate_back();
        assert_eq!(
            s.destination(),
            Destination::Course(second.id, CourseTab::Activity)
        );
        s.navigate_back();
        assert_eq!(
            s.destination(),
            Destination::Course(first.id, CourseTab::Files)
        );
        s.courses.pop();
        s.navigate_forward();
        assert_eq!(s.view, View::Announcements);
    }

    #[test]
    fn course_header_back_forward_and_home() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, tx| {
            s.open_course(s.courses[0].clone());
            s.set_course_tab(CourseTab::Grades);
            s.set_course_tab(CourseTab::Files);
            tx.instant();
        });
        rt.frame(0.1);
        for (i, (key, expected)) in [
            ("header/back", Some(CourseTab::Grades)),
            ("header/back", Some(CourseTab::Activity)),
            ("header/back", None),
            ("header/forward", Some(CourseTab::Activity)),
            ("header/forward", Some(CourseTab::Grades)),
            ("header/forward", Some(CourseTab::Files)),
            ("header/back", Some(CourseTab::Grades)),
            ("header/home", None),
        ]
        .into_iter()
        .enumerate()
        {
            rt.click(key);
            rt.frame(i as f64 + 1.);
            if expected.is_some() {
                assert!(rt.presented("header/navigation").is_some());
            } else if !rt.state.forward_history.is_empty() {
                let (courses, _) = rt.find("nav/courses").unwrap();
                let (back, _) = rt.find("header/back").unwrap();
                let (forward, _) = rt.find("header/forward").unwrap();
                assert!(back < forward && forward < courses);
            }
            assert_eq!(
                rt.state.course.as_ref().map(|_| rt.state.course_tab),
                expected
            );
        }
        assert_eq!(rt.state.view, View::Courses);
        assert!(rt.state.forward_history.is_empty());
    }

    #[test]
    fn desktop_bars_share_one_back_button_position() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, tx| {
            s.home();
            tx.instant();
        });
        rt.frame(0.1);
        let (home, _) = rt.presented("header/back").unwrap();
        rt.update(|s, tx| {
            s.open_quiz(101, 22);
            tx.instant();
        });
        rt.frame(0.2);
        let (quiz, _) = rt.presented("quiz/back").unwrap();
        for i in 0..4 {
            assert!((home[i] - quiz[i]).abs() < 0.6, "{home:?} {quiz:?}");
        }
    }

    #[test]
    fn desktop_back_and_forward_stay_anchored_across_course_transitions() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, tx| {
            s.home();
            tx.instant();
        });
        rt.frame(0.1);
        let (back_home, _) = rt.presented("header/back").unwrap();
        let (fwd_home, _) = rt.presented("header/forward").unwrap();
        let (courses_home, _) = rt.presented("nav/courses").unwrap();

        rt.update(|s, tx| {
            s.set_view(View::Deadlines);
            tx.instant();
        });
        rt.frame(0.2);
        let (back_deadlines, _) = rt.presented("header/back").unwrap();
        let (fwd_deadlines, _) = rt.presented("header/forward").unwrap();
        let (courses_deadlines, _) = rt.presented("nav/courses").unwrap();
        assert!((back_home[0] - back_deadlines[0]).abs() < 0.1);
        assert!((fwd_home[0] - fwd_deadlines[0]).abs() < 0.1);
        assert!((courses_home[0] - courses_deadlines[0]).abs() < 0.1);

        rt.update(|s, tx| {
            s.open_course(s.courses[0].clone());
            tx.instant();
        });
        rt.frame(0.3);
        let (back_course, _) = rt.presented("header/back").unwrap();
        let (fwd_course, _) = rt.presented("header/forward").unwrap();
        let (home_course, _) = rt.presented("header/home").unwrap();
        assert!((back_course[0] - back_deadlines[0]).abs() < 0.1);
        assert!((fwd_course[0] - fwd_deadlines[0]).abs() < 0.1);
        assert!(back_course[0] < fwd_course[0] && fwd_course[0] < home_course[0]);
    }

    #[test]
    fn mobile_single_nav_button_is_circular_and_content_module_steps_back() {
        let mut rt = runtime();
        rt.set_viewport((390., 800.), 1.);
        rt.update(|s, tx| {
            s.home();
            s.set_view(View::Deadlines);
            tx.instant();
        });
        rt.frame(0.1);
        let (nav, _) = rt.presented("header/navigation").unwrap();
        assert!(
            (nav[2] - nav[3]).abs() < 0.1,
            "single mobile nav button should be circular: {nav:?}"
        );

        rt.update(|s, tx| {
            s.open_course_at(s.courses[0].clone(), CourseTab::Content);
            s.module = Some(42);
            tx.instant();
        });
        rt.frame(0.2);
        rt.click("header/back");
        rt.frame(0.3);
        assert_eq!(rt.state.view, View::Course);
        assert_eq!(rt.state.course_tab, CourseTab::Content);
        assert_eq!(rt.state.module, None);
    }

    #[test]
    fn desktop_content_back_and_escape_walk_parents_before_tab_history() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, tx| {
            s.open_course_at(s.courses[0].clone(), CourseTab::Files);
            s.set_course_tab(CourseTab::Content);
            s.toc = Some(Arc::new(
                serde_json::from_str(
                    r#"{"Modules":[
                {"ModuleId":1,"Title":"Module","Modules":[
                    {"ModuleId":2,"Title":"Week","Modules":[{"ModuleId":3,"Title":"Labs"}]}
                ]}
            ]}"#,
                )
                .unwrap(),
            ));
            s.rebuild_rows();
            s.select_module(Some(3));
            tx.instant();
        });
        rt.frame(0.1);
        rt.click("header/back");
        assert_eq!(rt.state.module, Some(2));
        for expected in [Some(1), None] {
            rt.update(|s, tx| {
                assert!(s.on_key(
                    &rune::KeyEvent {
                        key: rune::Key::Escape,
                        mods: Default::default(),
                    },
                    tx
                ));
            });
            assert_eq!(rt.state.module, expected);
            assert_eq!(rt.state.course_tab, CourseTab::Content);
        }
        rt.state.navigate_back();
        assert_eq!(rt.state.course_tab, CourseTab::Files);
    }

    #[test]
    fn escape_stops_at_courses_home_while_back_button_uses_history() {
        let mut rt = runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, tx| {
            s.home();
            s.set_view(View::Grades);
            s.set_view(View::Courses);
            tx.instant();
        });
        rt.frame(0.1);
        let mut handled = false;
        rt.update(|s, tx| {
            handled = s.on_key(
                &rune::KeyEvent {
                    key: rune::Key::Escape,
                    mods: Default::default(),
                },
                tx,
            );
        });
        assert!(!handled);
        assert_eq!(rt.state.view, View::Courses);

        rt.click("header/back");
        rt.frame(0.2);
        assert_eq!(rt.state.view, View::Grades);
    }

    #[test]
    fn long_activity_posts_expand_and_reset_with_the_course() {
        for width in [412.0, 1280.0] {
            let mut rt = runtime();
            rt.set_viewport((width, 740.), 1.);
            rt.update(|s, tx| {
                s.assignment = None;
                demo_scene_activity(s);
                s.bump_data_rev();
                tx.instant();
            });
            rt.frame(0.1);
            rt.frame(0.8);
            // The second post is short, so only the first one folds.
            assert!(rt.presented("activity-more/1").is_none());
            rt.click("activity-more/0");
            rt.frame(1.0);
            rt.frame(1.8);
            assert!(rt.state.expanded_posts.contains("activity/0"));
            rt.update(|s, _| {
                let course = s.courses[1].clone();
                s.open_course(course);
            });
            assert!(rt.state.expanded_posts.is_empty());
        }
    }

    #[test]
    fn activity_calendar_browses_independently() {
        for width in [412.0, 1280.0] {
            let mut rt = runtime();
            rt.set_viewport((width, 740.), 1.);
            rt.update(|s, tx| {
                s.assignment = None;
                s.course = Some(s.courses[0].clone());
                s.activity_cache.clear();
                s.course_tab = CourseTab::Activity;
                s.view = View::Course;
                s.bump_data_rev();
                tx.instant();
            });
            rt.frame(0.1);
            rt.frame(0.8);
            assert!(rt.presented("course-dl/active/0").is_some());
            rt.click("activity/cal-next");
            rt.frame(1.0);
            rt.frame(1.8);
            assert_eq!(rt.state.course_month_offset, 1);
            assert_eq!(rt.state.cal_month_offset, 0);
            rt.click("activity/cal-reset");
            rt.frame(2.);
            assert_eq!(rt.state.course_month_offset, 0);
            let (year, month, _) = crate::api::today_local_ymd();
            rt.update(|s, tx| {
                let item = &mut s.deadlines_cache.get_mut(&101).unwrap()[0];
                item.due_date = Some(format!("{year:04}-{month:02}-15"));
                item.submitted = Some(true);
                s.bump_data_rev();
                tx.instant();
            });
            rt.frame(2.8);
            for (day, time) in [(14, 3.), (15, 4.)] {
                rt.click(&format!("activity/cal-day/{year}-{month}-{day}"));
                rt.frame(time);
                rt.frame(time + 0.8);
                assert_eq!(rt.state.course_calendar_day, Some((year, month, day)));
                assert_eq!(rt.state.cal_selected_day, None);
                assert_eq!(rt.presented("course-dl/day/0").is_some(), day == 15);
            }
        }
    }

    /// Courses 1 to `count`, each with a realistic amount of everything the feeds show.
    fn busy_courses(s: &mut RustZone, count: u64) {
        let day = |n: u64| api::utc_iso(1_790_000_000 + n as i64 * 86_400);
        s.courses = (1..=count)
            .map(|id| {
                serde_json::from_value(serde_json::json!({
                    "Id": id, "Name": format!("Module {id} - CTEC_2026"), "Code": "", "ImageUrl": ""
                }))
                .unwrap()
            })
            .collect();
        s.content_cache.clear();
        s.news_cache.clear();
        s.grades_cache.clear();
        s.deadlines_cache.clear();
        for id in 1..=count {
            let topics: Vec<_> = (0..60)
                .map(|n| {
                    serde_json::json!({
                        "TopicId": id * 1000 + n, "Title": format!("Lecture {n} slides.pdf"),
                        "TypeIdentifier": "File", "Url": format!("/content/{id}/{n}.pdf"),
                    })
                })
                .collect();
            let toc: api::Toc = serde_json::from_value(serde_json::json!({
                "Modules": [{"ModuleId": id, "Title": "Week", "Modules": [], "Topics": topics}]
            }))
            .unwrap();
            s.content_cache.insert(id, Arc::new(toc));
            s.deadlines_cache.insert(
                id,
                (0..16)
                    .map(|n| api::Deadline {
                        id: id * 1000 + n,
                        course_id: id,
                        kind: if n % 2 == 0 {
                            api::DeadlineKind::Assignment
                        } else {
                            api::DeadlineKind::Quiz
                        },
                        title: format!("Coursework {n} for module {id}"),
                        url: String::new(),
                        start_date: None,
                        due_date: Some(day(id + n * 7)),
                        end_date: None,
                        submitted: None,
                        score: None,
                    })
                    .collect(),
            );
            s.news_cache.insert(
                id,
                (0..20)
                    .map(|n| {
                        serde_json::from_value(serde_json::json!({
                            "Id": id * 1000 + n, "Title": format!("News {n}"), "StartDate": day(n)
                        }))
                        .unwrap()
                    })
                    .collect(),
            );
            s.grades_cache.insert(
                id,
                (0..16)
                    .map(|n| {
                        serde_json::from_value(serde_json::json!({
                            "GradeObjectName": format!("Coursework {n} for module {id}"),
                            "GradeObjectIdentifier": format!("{}", id * 5000 + n),
                            "DisplayedGrade": "60 %", "LastModified": day(n * 7),
                        }))
                        .unwrap()
                    })
                    .collect(),
            );
        }
        s.bump_data_rev();
    }

    #[test]
    fn one_course_arriving_rebuilds_only_its_part_of_the_feed() {
        let mut rt = runtime();
        let s = &mut rt.state;
        for count in [20, 40] {
            busy_courses(s, count);
            s.feed_index();
            let began = Instant::now();
            for id in 1..=count {
                s.bump_course_rev(fetch::Resource::Deadlines, id);
                s.feed_index();
            }
            let each = began.elapsed() / count as u32;
            eprintln!("{count} courses: {each:?} a rebuild");
        }

        let before = s.feed_index();
        let moved = &mut s.deadlines_cache.get_mut(&7).unwrap()[3];
        moved.title = "Moved".into();
        moved.due_date = Some("2020-01-02T10:00:00Z".into());
        s.bump_course_rev(fetch::Resource::Deadlines, 7);
        let after = s.feed_index();
        let same = |id| std::ptr::eq(before.course(id).unwrap(), after.course(id).unwrap());
        assert!(!same(7));
        assert!((1..=40).filter(|id| *id != 7).all(same));

        // The feeds don't show activity posts, so those leave even an older part alone.
        s.bump_course_rev(fetch::Resource::Activity, 9);
        s.bump_course_rev(fetch::Resource::Deadlines, 7);
        let later = s.feed_index();
        assert!(std::ptr::eq(
            after.course(9).unwrap(),
            later.course(9).unwrap()
        ));

        // The joined lists are what starting over would give.
        *s.feed_index.borrow_mut() = None;
        let fresh = s.feed_index();
        assert!(after.same_order(&fresh));
        assert!(!after.same_order(&before));
        assert!(after.calendar.contains_key("2020-01-"));

        // Anything not known to belong to one course still rebuilds them all.
        s.bump_data_rev();
        let all = s.feed_index();
        assert!(
            (1..=40).all(|id| !std::ptr::eq(all.course(id).unwrap(), fresh.course(id).unwrap()))
        );
    }

    #[test]
    fn many_small_folders_mount_only_the_rows_near_the_viewport() {
        for width in [412.0, 1280.0] {
            let mut rt = runtime();
            rt.set_viewport((width, 740.), 1.);
            rt.update(|s, tx| {
                s.assignment = None;
                s.course = Some(s.courses[0].clone());
                s.course_tab = CourseTab::Files;
                s.view = View::Course;
                s.state.resource_view_mode = cache::ResourceViewMode::List;
                let template = &s.content_cache[&101].modules[0].topics[0];
                s.rows = (0..400)
                    .map(|i| {
                        let mut topic = template.clone();
                        topic.topic_id = 10000 + i;
                        ResourceRow {
                            topic: Arc::new(topic),
                            title: format!("Example {i}"),
                            folder: format!("Week {}", i / 8),
                            kind: "PDF".into(),
                            is_cached: false,
                        }
                    })
                    .collect();
                tx.instant();
            });
            rt.frame(0.1);
            rt.frame(0.8);
            let began = Instant::now();
            for i in 0..20 {
                rt.update(|_, _| {});
                rt.frame(1.0 + f64::from(i) * 0.02);
            }
            let each = began.elapsed() / 20;
            let mounted = rt
                .elements()
                .into_iter()
                .filter(|el| {
                    el.key
                        .as_deref()
                        .and_then(|k| k.strip_prefix("file-row/"))
                        .is_some_and(|id| !id.contains('/'))
                })
                .count();
            eprintln!("{width}: {mounted} mounted, {each:?} a frame");
            assert!((4..100).contains(&mounted), "{width}: {mounted} of 400");
            assert!(rt.presented("file-row/10000").is_some());
            assert!(rt.presented("file-row/10399").is_none());

            // Folders past the first screen are built on the way down.
            for i in 0..80 {
                rt.wheel(width / 2., 600., if i % 2 == 0 { -900. } else { -300. });
                rt.frame(2.0 + f64::from(i) * 0.1);
            }
            rt.frame(11.0);
            assert!(rt.presented("file-row/10399").is_some());
            assert!(rt.presented("file-row/10000").is_none());
        }
    }

    #[test]
    fn large_views_mount_rows_near_the_viewport() {
        for width in [412.0, 1280.0] {
            let mut rt = runtime();
            rt.set_viewport((width, 740.), 1.);
            rt.update(|s, _| {
                s.assignment = None;
                s.course = Some(s.courses[0].clone());
                s.course_tab = CourseTab::Files;
                s.view = View::Course;
                s.show_other_deadlines = true;
                let template = &s.content_cache[&101].modules[0].topics[0];
                s.rows = (0..400)
                    .map(|i| {
                        let mut topic = template.clone();
                        topic.topic_id = 10000 + i;
                        ResourceRow {
                            topic: Arc::new(topic),
                            title: format!("Example {i}"),
                            folder: "Samples".into(),
                            kind: "PDF".into(),
                            is_cached: false,
                        }
                    })
                    .collect();
                let d = s.deadlines_cache[&101][0].clone();
                s.deadlines_cache.insert(
                    101,
                    (0..400)
                        .map(|i| api::Deadline {
                            id: i,
                            title: format!("Exercise {i}"),
                            ..d.clone()
                        })
                        .collect(),
                );
                s.news_cache.insert(
                    101,
                    (0..400)
                        .map(|i| {
                            serde_json::from_value(
                                serde_json::json!({"Id":i,"Title":format!("News {i}")}),
                            )
                            .unwrap()
                        })
                        .collect(),
                );
                s.activity_cache.insert(
                    101,
                    (0..400)
                        .map(|i| api::ActivityPost {
                            id: i.to_string(),
                            author: "Teacher".into(),
                            published: None,
                            html: String::new(),
                            text: "Update".into(),
                            author_image: None,
                            attachments: vec![],
                        })
                        .collect(),
                );
                s.grades_cache.insert(
                    101,
                    (0..400)
                        .map(|i| {
                            serde_json::from_value(
                                serde_json::json!({"GradeObjectName":format!("Exercise {i}")}),
                            )
                            .unwrap()
                        })
                        .collect(),
                );
                s.bump_data_rev();
            });
            for (i, (view, tab, mode, prefix)) in [
                (
                    View::Course,
                    CourseTab::Files,
                    cache::ResourceViewMode::List,
                    "file-row/",
                ),
                (
                    View::Course,
                    CourseTab::Files,
                    cache::ResourceViewMode::Compact,
                    "file-row/",
                ),
                (
                    View::Course,
                    CourseTab::Files,
                    cache::ResourceViewMode::Grid,
                    if width < 500. {
                        "file-row/"
                    } else {
                        "file-grid/"
                    },
                ),
                (
                    View::Course,
                    CourseTab::Grades,
                    cache::ResourceViewMode::List,
                    "cgrade/101/",
                ),
                (
                    View::Course,
                    CourseTab::Activity,
                    cache::ResourceViewMode::List,
                    "activity/comment/",
                ),
                (
                    View::Deadlines,
                    CourseTab::Activity,
                    cache::ResourceViewMode::List,
                    "deadline/undated/101/",
                ),
                (
                    View::Announcements,
                    CourseTab::Activity,
                    cache::ResourceViewMode::List,
                    "news/101/",
                ),
                (
                    View::Grades,
                    CourseTab::Activity,
                    cache::ResourceViewMode::List,
                    "grade/101/",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                rt.update(|s, tx| {
                    s.view = view;
                    s.course_tab = tab;
                    s.state.resource_view_mode = mode;
                    tx.instant();
                });
                rt.frame(i as f64 + 0.1);
                rt.frame(i as f64 + 0.8);
                let count = rt
                    .elements()
                    .into_iter()
                    .filter(|el| {
                        el.key.as_deref().is_some_and(|k| {
                            k.starts_with(prefix) && !k[prefix.len()..].contains('/')
                        })
                    })
                    .count();
                eprintln!("{width} {view:?} {tab:?} {mode:?}: {count} mounted");
                assert!(
                    (1..200).contains(&count),
                    "{width} {view:?} {tab:?} {mode:?} mounted {count} of 400 rows"
                );
            }
        }
    }

    #[test]
    fn scaled_rasters_and_eviction_keep_recent_images() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.image_cache = Some(Arc::new(ImageCache::new(Arc::new(|| {}))));
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packaging/msix/logo-150.png");
        let original = s.image_cache.as_ref().unwrap().file(&path, 16., 2.);
        original.wait().unwrap();
        assert_eq!(original.size(), Some([150, 150]));
        s.ensure_image_loaded_sized(path.clone(), 16.);
        let image = s.cached_image(&path).unwrap();
        image.wait().unwrap();
        assert_eq!(image.size(), Some([16, 16]));
        // Reserve the budget without loading large fixture files.
        let image = image.clone();
        for id in 0..2 {
            s.decoded_images.insert(
                PathBuf::from(format!("fixture-{id}")),
                CachedImage {
                    image: image.clone(),
                    bytes: 32 * 1024 * 1024,
                    used: std::cell::Cell::new(id),
                },
            );
        }
        s.cached_image(&path);
        let second = path.with_file_name("logo-50.png");
        s.ensure_avatar_loaded(second);
        assert!(!s.decoded_images.contains_key(&PathBuf::from("fixture-0")));
        assert!(s.cached_image(&path).is_some());
        assert!(s.decoded_images.values().map(|e| e.bytes).sum::<usize>() <= 64 * 1024 * 1024);
    }

    #[test]
    fn navigation_releases_inline_previews_and_invalidates_pending_work() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.content_previews
            .insert(5, ContentPreview::Error("sample".into()));
        s.content_preview_pending.insert(6);
        let before = s.content_preview_gen.load(Ordering::Relaxed);
        s.set_view(View::Courses);
        assert!(s.content_previews.is_empty() && s.content_preview_pending.is_empty());
        assert_ne!(s.content_preview_gen.load(Ordering::Relaxed), before);
    }

    #[test]
    fn cached_revision_opens_before_manifest_finishes() {
        let mut rt = runtime();
        let s = &mut rt.state;
        let mut client = Client::test_with_teaching_courses(&[]);
        client.cache = cache::unique_temp_path(&std::env::temp_dir().join("rz-preview-startup"));
        let mut topic: Topic = serde_json::from_value(serde_json::json!({
            "TopicId": 871, "Title": "Demo.java", "TypeIdentifier": "File",
            "Url": "/content/enforced/101/Demo.java", "LastModifiedDate": "2026-01-01T00:00:00Z"
        }))
        .unwrap();
        let path = cache::resource_target_path(&client.cache, &topic).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "class Demo {}").unwrap();
        s.started_data_load = true;
        s.downloads.loading = true;
        s.client = Some(client.clone());
        s.open_doc_preview(Arc::new(topic.clone()));
        assert!(s.doc_preview.as_ref().unwrap().pending_nav.is_none());
        loop {
            if let AppMsg::DocPreviewReady {
                local_path, error, ..
            } = s.rx_msg.recv_blocking().unwrap()
            {
                assert_eq!(local_path, path);
                assert_eq!(error, None);
                break;
            }
        }
        topic.last_modified_date = Some("2026-02-01T00:00:00Z".into());
        s.open_doc_preview(Arc::new(topic));
        assert!(s.doc_preview.as_ref().unwrap().pending_nav.is_some());
        std::fs::remove_dir_all(client.cache).unwrap();
    }

    #[test]
    fn submission_preview_waits_for_startup_and_reads_history_link() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.client = None;
        s.started_data_load = true;
        s.downloads.loading = true;
        s.fetches.listing = true;
        let url = "/d2l/common/viewFile.d2lfile/Database/123/Player.java?ou=101";
        s.open_assignment_file("Player.java".into(), url.into(), false);
        let nav = s.navigation;
        assert_eq!(s.doc_preview.as_ref().unwrap().pending_nav, Some(nav));
        s.downloads.loading = false;
        s.resume_pending_preview();
        assert_eq!(s.doc_preview.as_ref().unwrap().pending_nav, Some(nav));

        let mut client = Client::test_with_teaching_courses(&[]);
        client.cache = cache::unique_temp_path(&std::env::temp_dir().join("rz-history"));
        let path = cache::assignment_file_cache_path(&client.cache, "Player.java", url);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "class Player {}").unwrap();
        s.client = Some(client.clone());
        s.fetches.listing = false;
        s.resume_pending_preview();
        assert!(s.doc_preview.as_ref().unwrap().pending_nav.is_none());
        let start = Instant::now();
        loop {
            if let Ok(AppMsg::DocPreviewReady {
                nav: ready,
                local_path,
                error,
                ..
            }) = s.rx_msg.try_recv()
            {
                assert_eq!(ready, nav);
                assert_eq!(error, None);
                assert_eq!(local_path, path);
                break;
            }
            assert!(start.elapsed().as_secs() < 10, "preview did not resume");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.close_doc_preview();
        std::fs::remove_dir_all(client.cache).unwrap();
    }

    #[test]
    fn java_preview_is_selectable_code_with_a_wrap_toggle() {
        let mut rt = runtime();
        let code = "public class Demo {\n    int value = 1;\n}\n";
        assert!(!crate::syntax::highlight(Some("java"), code, (1, 2, 3, 4, 5)).is_empty());
        let s = &mut rt.state;
        s.client = None;
        s.fetches.listing = true;
        s.open_assignment_file(
            "Demo.java".into(),
            "/d2l/common/viewFile.d2lfile/Demo.java".into(),
            false,
        );
        let pr = s.doc_preview.as_mut().unwrap();
        pr.pending_nav = None;
        pr.loading = false;
        pr.source = Some(preview::listing::read_source(code.as_bytes()).unwrap());
        rt.frame(0.);
        assert!(rt.find("source/copy").is_some());
        assert!(rt.find("preview/zoom-in").is_none());
        let (x, y) = rt.find("source/wrap").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert!(
            rt.state
                .doc_preview
                .as_ref()
                .unwrap()
                .source
                .as_ref()
                .unwrap()
                .wrap
                .is_some()
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn archive_folders_fold_and_open_again() {
        let mut rt = runtime();
        rt.set_viewport((1280., 800.), 1.);
        rt.update(|s, tx| {
            demo_scene_viewer(s, "zip");
            tx.instant();
        });
        rt.frame(0.1);
        let shown = |rt: &rune::Runtime<RustZone>, row: usize| {
            rt.presented(&format!("zip/row/{row}")).is_some()
        };
        assert!(shown(&rt, 1) && shown(&rt, 4) && shown(&rt, 9));
        rt.click("zip/folder/coursework1-starter/src");
        rt.frame(0.5);
        assert!(shown(&rt, 1) && !shown(&rt, 4) && shown(&rt, 9));
        rt.click("zip/folder/coursework1-starter/src");
        rt.frame(1.0);
        assert!(shown(&rt, 4));
    }

    #[test]
    fn back_restores_archive_after_member_preview() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.client = None;
        s.fetches.listing = true;
        s.open_assignment_file(
            "Case.zip".into(),
            "/d2l/common/viewFile.d2lfile/Case.zip".into(),
            false,
        );
        let parent = s.doc_preview.as_mut().unwrap();
        parent.pending_nav = None;
        parent.loading = false;
        parent.zip = Some(preview::archive::Listing {
            rows: vec![],
            files: 1,
            bytes: 10,
        });
        s.preview_member(0, 42, "test-run.png".into());
        assert_eq!(s.doc_preview.as_ref().unwrap().kind, "PNG");
        let member_nav = s.navigation;
        s.navigate_back();
        assert_ne!(member_nav, s.navigation);
        let parent = s.doc_preview.as_ref().unwrap();
        assert_eq!(parent.topic.title, "Case.zip");
        assert_eq!(parent.zip.as_ref().unwrap().files, 1);
        s.navigate_back();
        assert!(s.doc_preview.is_none());
    }

    #[test]
    fn missing_session_requests_recovery_on_mobile_and_desktop() {
        assert!(looks_like_auth_error(ANDROID_SESSION_MISSING));
        assert!(looks_like_auth_error("Cannot read session file /example"));
        assert!(looks_like_auth_error("Your LearningZone session expired."));
        assert!(!looks_like_auth_error("Network unreachable"));
    }

    #[test]
    fn cancelled_silent_login_does_not_launch_a_followup_browser() {
        for outcome in [
            auth::LoginOutcome::MfaRequired,
            auth::LoginOutcome::NeedsInteractive("startup timed out".into()),
        ] {
            let mut rt = runtime();
            let s = &mut rt.state;
            s.auth_in_progress = true;
            s.has_saved_credentials = true;
            s.auth_cancel = Some(Arc::new(std::sync::atomic::AtomicBool::new(false)));
            s.cancel_browser_login();
            s.tx_msg
                .try_send(AppMsg::AuthFinished {
                    silent: true,
                    from_credentials_form: false,
                    saved_username: None,
                    result: Ok(auth::LoginReport {
                        outcome,
                        credentials_saved: false,
                        keyring_warning: None,
                    }),
                })
                .unwrap();
            rt.update(|s, tx| {
                s.poll(0.1, tx);
            });
            assert!(!rt.state.auth_in_progress);
            assert!(rt.state.auth_cancel.is_none());
            assert!(rt.state.status_message.is_none());
        }
    }

    #[test]
    fn unreachable_sign_in_can_be_retried_without_opening_a_window() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.silent_reauth_tried = true;
        s.has_saved_credentials = true;
        s.auth_in_progress = true;
        s.tx_msg
            .try_send(AppMsg::AuthFinished {
                silent: true,
                from_credentials_form: false,
                saved_username: None,
                result: Ok(auth::LoginOutcome::Offline.into()),
            })
            .unwrap();
        rt.update(|s, tx| {
            s.poll(0.1, tx);
        });
        assert!(!rt.state.silent_reauth_tried);
        assert!(!rt.state.auth_in_progress);
        assert!(rt.state.error.as_deref().unwrap().contains("connection"));
    }

    #[test]
    fn enter_signs_in_from_the_focused_credential_fields() {
        for (onboarding, prefix) in [(true, "onboard"), (false, "settings")] {
            let mut rt = runtime();
            rt.set_viewport((1200.0, 800.0), 1.0);
            rt.update(|s, tx| {
                s.assignment = None;
                s.onboarding_open = onboarding;
                s.onboarding_step = 1;
                s.onboarding_signed_in = false;
                s.client = None;
                s.settings_modal = !onboarding;
                s.settings_tab = 1;
                s.cred_username_edit = TextEdit::new("p1234567");
                tx.instant();
            });
            let enter = || rune::KeyEvent {
                key: rune::Key::Enter,
                mods: Default::default(),
            };
            rt.frame(0.0);
            rt.update(|_, tx| tx.focus(format!("{prefix}/username"), false));
            rt.frame(0.1);
            rt.key(enter());
            rt.frame(0.2);
            let password = format!("{prefix}/password");
            rt.update(|s, tx| {
                assert_eq!(tx.focused(), Some(password.as_str()));
                assert!(!s.auth_in_progress);
            });
            rt.key(rune::KeyEvent {
                key: rune::Key::Text("fixture".into()),
                mods: Default::default(),
            });
            rt.frame(0.3);
            rt.key(enter());
            rt.frame(0.4);
            assert!(rt.state.auth_in_progress, "{prefix}: Enter should sign in");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn refresh_can_recheck_an_unavailable_keyring() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.silent_reauth_tried = true;
        s.has_saved_credentials = false;
        s.auth_in_progress = true;
        s.tx_msg
            .try_send(AppMsg::AuthFinished {
                silent: true,
                from_credentials_form: false,
                saved_username: None,
                result: Ok(auth::LoginReport {
                    outcome: auth::LoginOutcome::NeedsInteractive(auth::KEYRING_UNAVAILABLE.into()),
                    credentials_saved: false,
                    keyring_warning: None,
                }),
            })
            .unwrap();
        rt.update(|s, tx| {
            s.poll(0.1, tx);
        });
        assert!(!rt.state.silent_reauth_tried);
        assert!(!rt.state.auth_in_progress);
        assert!(rt.state.error.as_deref().unwrap().contains("refresh"));
    }

    #[test]
    fn assignment_waits_through_startup_and_reauthentication() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.client = None;
        s.fetches.listing = true;
        s.open_assignment(101, 42, None);
        let nav = s.navigation;
        s.fetches.listing = false;
        s.checking_reauth = true;
        s.resume_pending_assignment();
        s.checking_reauth = false;
        s.auth_in_progress = true;
        s.resume_pending_assignment();
        let a = s.assignment.as_ref().unwrap();
        assert!(a.loading && a.error.is_none());
        assert_eq!(a.pending_nav, Some(nav));
        s.auth_in_progress = false;
        s.resume_pending_assignment();
        let a = s.assignment.as_ref().unwrap();
        assert!(!a.loading && a.error.is_some() && a.pending_nav.is_none());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn assignment_resumes_after_connection_unless_closed() {
        for close in [false, true] {
            let mut rt = runtime();
            let s = &mut rt.state;
            s.lecturer_ui = true; // Suppress live requests in the test.
            s.client = None;
            s.fetches.listing = true;
            s.open_assignment(101, 42, None);
            if close {
                s.close_assignment();
            }
            s.fetches.listing = false;
            s.client = Some(Client::test_with_teaching_courses(&[]));
            s.tx_msg.try_send(AppMsg::Ui(Box::new(|_| {}))).unwrap();
            rt.update(|s, tx| {
                s.poll(0.1, tx);
            });
            if close {
                assert!(rt.state.assignment.is_none());
            } else {
                let a = rt.state.assignment.as_ref().unwrap();
                assert!(a.loading && a.error.is_none() && a.pending_nav.is_none());
            }
        }
    }

    #[test]
    fn quiz_waits_for_the_connection_unless_closed() {
        use views::quiz::PendingQuiz;
        for review in [None, Some(7)] {
            let mut rt = runtime();
            let s = &mut rt.state;
            s.client = None;
            s.fetches.listing = true;
            s.open_quiz_view(101, 42, review);
            // Still connecting, first to the course list and then by signing in.
            s.fetches.listing = false;
            s.auth_in_progress = true;
            s.resume_pending_quiz();
            let q = s.quiz.as_ref().unwrap();
            assert!(q.loading && q.error.is_none() && q.pending.is_some());
            // Signing in failed.
            s.auth_in_progress = false;
            s.resume_pending_quiz();
            let q = s.quiz.as_ref().unwrap();
            assert!(!q.loading && q.error.is_some() && q.pending.is_none());
        }
        for close in [false, true] {
            let mut rt = runtime();
            let s = &mut rt.state;
            s.client = None;
            s.fetches.listing = true;
            s.open_quiz(101, 42);
            if close {
                s.close_quiz();
            }
            s.fetches.listing = false;
            s.client = Some(Client::test_with_teaching_courses(&[]));
            s.resume_pending_quiz();
            assert_eq!(s.quiz.is_none(), close);
            if let Some(q) = &s.quiz {
                assert!(q.loading && q.error.is_none() && q.pending.is_none());
            }
        }
        // Starting from a cached page waits too.
        let mut rt = runtime();
        let s = &mut rt.state;
        demo_scene_quiz_attempts(s);
        s.client = None;
        s.fetches.listing = true;
        s.start_or_continue_quiz(1);
        let q = s.quiz.as_ref().unwrap();
        assert!(q.loading && matches!(q.pending, Some((_, PendingQuiz::Page(1)))));
    }

    #[test]
    fn closing_a_waiting_preview_cancels_it() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.client = None;
        s.fetches.listing = true;
        s.open_assignment_file(
            "demo.java".into(),
            "/d2l/common/viewFile.d2lfile/demo.java".into(),
            false,
        );
        assert!(s.doc_preview.as_ref().unwrap().pending_nav.is_some());
        s.close_doc_preview();
        s.fetches.listing = false;
        s.resume_pending_preview();
        assert!(s.doc_preview.is_none());
    }

    #[test]
    fn startup_queue_counts_visible_jobs_and_preserves_pins() {
        use fetch::Resource::{Content, Deadlines, Grades, Image, News};
        let mut rt = runtime();
        let s = &mut rt.state;
        s.client = None;
        s.year = Some(2026);
        s.state.pinned_courses = vec![20];
        s.courses = (1..=20)
            .map(|id| Course {
                id,
                name: format!("Sample {id} - {}_27", if id <= 4 { 2026 } else { 2025 }),
                code: String::new(),
                image_url: "/banner".to_owned(),
            })
            .collect();
        s.rebuild_visible_courses();
        let visible = [1, 2, 3, 4, 20];
        let jobs: Vec<_> = (1..=20)
            .flat_map(|id| [Image, News, Deadlines, Content, Grades].map(|kind| (id, kind)))
            .collect();
        let count = |s: &RustZone| jobs.iter().filter(|&&job| s.fetches.contains(job)).count();
        s.fetches.startup = true;
        s.fetches.fresh.extend(jobs.iter().copied());
        s.queue_refresh();
        assert_eq!(count(s), 0);
        s.queue_refresh();
        assert_eq!(count(s), 25);
        for (id, kind) in jobs {
            assert_eq!(s.fetches.contains((id, kind)), visible.contains(&id));
        }
        // The Grades page lists every year, whichever one the dashboard shows.
        s.view = View::Grades;
        s.queue_refresh();
        assert!((1..=20).all(|id| s.fetches.contains((id, Grades))));
        assert!(!s.fetches.contains((5, News)));
        // A graded module from another year needs its picture too.
        assert!(!s.fetches.contains((5, Image)));
        s.grades_cache
            .insert(5, vec![serde_json::from_str("{}").unwrap()]);
        s.load_grade_picture(5);
        assert!(s.fetches.contains((5, Image)));
    }

    #[test]
    fn startup_skips_fresh_and_archived_resources_but_manual_refresh_revalidates() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.client = None;
        s.visible_courses_cache = vec![s.courses[0].clone()];
        let id = s.courses[0].id;
        let archive = s.courses[1].id;
        s.fetches.startup = true;
        s.fetches.fresh.insert((id, fetch::Resource::News));
        s.queue_refresh();
        assert!(!s.fetches.contains((id, fetch::Resource::News)));
        assert!(!s.fetches.contains((archive, fetch::Resource::Content)));
        assert!(s.fetches.contains((id, fetch::Resource::Content)));
        s.queue_refresh();
        assert!(s.fetches.contains((id, fetch::Resource::News)));
    }

    #[test]
    fn submitted_without_files_keeps_history_visible_and_upload_optional() {
        let mut rt = runtime();
        rt.update(|s, _| {
            let a = s.assignment.as_mut().unwrap();
            a.submitting = false;
            a.selected_files.clear();
            a.show_submission_form = false;
            let d = a.detail.as_mut().unwrap();
            d.submitted = true;
            d.score = Some("72 / 100".into());
        });
        rt.frame(0.);
        assert!(rt.find("assign/history-web").is_some());
        assert!(rt.find("assign/choose-files").is_none());
        let (x, y) = rt.find("assign/show-form").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert!(rt.find("assign/choose-files").is_some());
    }

    #[test]
    fn dashboard_graded_quiz_opens_quiz_and_can_retry() {
        let mut rt = runtime();
        rt.set_viewport((1440., 1000.), 1.);
        rt.update(|s, tx| {
            s.assignment = None;
            s.view = View::Courses;
            s.client = None;
            let mut quiz = s.deadlines_cache.remove(&101).unwrap().remove(0);
            quiz.kind = api::DeadlineKind::Quiz;
            quiz.score = Some("9/10".into());
            s.deadlines_cache.clear();
            s.deadlines_cache.insert(101, vec![quiz]);
            s.bump_data_rev();
            tx.instant();
        });
        rt.frame(0.);
        rt.frame(1.);
        rt.click("dash/mark/0");
        rt.frame(2.);
        let quiz = rt.state.quiz.as_ref().unwrap();
        assert_eq!((quiz.course_id, quiz.quiz_id), (101, 42));
        assert!(rt.state.assignment.is_none());
        let nav = rt.state.navigation;
        rt.click("quiz/retry");
        assert_eq!(rt.state.navigation, nav + 1);
    }

    #[test]
    fn manual_sign_in_waits_for_automatic_login_and_course_reload() {
        for width in [390., 1280.] {
            let mut rt = runtime();
            rt.set_viewport((width, 900.), 1.);
            rt.update(|s, tx| {
                s.assignment = None;
                s.view = View::Courses;
                s.courses.clear();
                s.visible_courses_cache.clear();
                s.offline = true;
                s.loading = false;
                s.checking_reauth = true;
                tx.instant();
            });
            for stage in 0..3 {
                rt.update(|s, tx| {
                    s.checking_reauth = stage == 0;
                    s.auth_in_progress = stage == 1;
                    s.fetches.listing = stage == 2;
                    tx.instant();
                });
                rt.frame(stage as f64);
                assert!(rt.find("header/fetch").is_some());
                for key in ["header/signin", "courses/sign-in", "courses/paste-cookie"] {
                    assert!(rt.find(key).is_none(), "{width} {stage} {key}");
                }
            }
            rt.update(|s, tx| {
                s.fetches.listing = false;
                tx.instant();
            });
            rt.frame(4.);
            assert!(rt.find("header/signin").is_some());
            assert!(rt.find("courses/sign-in").is_some());
        }
    }

    #[test]
    fn refresh_progress_stays_inside_header() {
        let mut rt = runtime();
        rt.update(|s, _| {
            s.assignment = None;
            s.view = View::Courses;
            s.loading = false;
            s.fetches.listing = true;
        });
        rt.frame(0.0);
        let spinner = rt
            .elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("header/fetch"))
            .unwrap()
            .rect;
        assert!(spinner[2] <= 16.0 && spinner[3] <= 16.0);
        assert!(rt.find("fetch/status").is_none());
        assert!(rt.find("dashboard/revalidate/track").is_none());
        rt.update(|s, _| s.fetches.listing = false);
        rt.frame(1.0);
        assert!(rt.find("header/fetch").is_none());
    }

    #[test]
    fn assessment_loading_shows_reported_stages_and_ignores_old_navigation() {
        let mut rt = runtime();
        rt.update(|s, tx| {
            s.assignment.as_mut().unwrap().loading = true;
            let mut report = assessment_progress_reporter(s.navigation, s.tx_msg.clone(), None);
            report("Loading submission history…", 1, 3);
            s.poll(0.0, tx);
        });
        rt.frame(0.0);
        assert!(rt.find("loading/assignment/circle").is_some());
        let progress = rt.state.assessment_load_progress.as_ref().unwrap();
        assert_eq!(progress.label, "Loading submission history…");
        assert_eq!(progress.fraction, Some(1.0 / 3.0));
        rt.update(|s, tx| {
            let mut stale = assessment_progress_reporter(s.navigation - 1, s.tx_msg.clone(), None);
            stale("Outdated quiz", 2, 3);
            s.poll(1.0, tx);
        });
        assert_eq!(
            rt.state.assessment_load_progress.as_ref().unwrap().label,
            "Loading submission history…"
        );
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(AppMsg::AssignmentLoaded {
                    instructions: None,
                    nav: s.navigation,
                    result: Err("Connection failed".into()),
                })
                .unwrap();
            s.poll(2.0, tx);
        });
        rt.frame(2.0);
        assert!(!rt.state.assignment.as_ref().unwrap().loading);
        assert!(rt.find("loading/assignment/circle").is_none());
    }

    #[test]
    fn upload_bar_shows_progress_until_server_completion() {
        let mut rt = runtime();
        let id = rt.state.transfers.begin_upload("work.pdf".into());
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(AppMsg::TransferProgress {
                    id,
                    downloaded: 512,
                    total: Some(1024),
                })
                .unwrap();
            s.poll(0.0, tx);
        });
        rt.frame(0.0);
        assert!(rt.find("upload/percent").is_some());
        assert!(rt.find(&format!("upload/progress/{id}/track")).is_some());
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(AppMsg::TransferProgress {
                    id,
                    downloaded: 1024,
                    total: Some(1024),
                })
                .unwrap();
            s.poll(1.0, tx);
        });
        rt.frame(1.0);
        assert!(rt.find("upload/percent").is_some());
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(AppMsg::TransferFinished {
                    id,
                    message: "Assignment submitted!".into(),
                })
                .unwrap();
            s.poll(2.0, tx);
        });
        rt.frame(2.0);
        assert!(rt.find("upload/percent").is_none());
        assert_eq!(rt.state.toast.as_ref().unwrap().0, "Assignment submitted!");
    }

    #[test]
    fn successful_upload_updates_status_then_displays_refreshed_history() {
        let mut rt = runtime();
        let rev = rt.state.data_rev;
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(AppMsg::AssignmentSubmitted {
                    nav: s.navigation,
                    course_id: 101,
                    folder_id: 42,
                    result: Ok(()),
                })
                .unwrap();
            s.poll(0.0, tx);
        });
        assert_eq!(rt.state.deadlines_cache[&101][0].submitted, Some(true));
        assert!(rt.state.data_rev > rev);
        let a = rt.state.assignment.as_ref().unwrap();
        assert!(a.detail.as_ref().unwrap().submitted);
        assert!(a.selected_files.is_empty());
        assert!(!a.submitting);
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(AppMsg::AssignmentSubmissionRefreshed {
                    course_id: 101,
                    folder_id: 42,
                    result: Ok(AssignmentDetail {
                        id: 42,
                        course_id: 101,
                        submissions: vec![api::SubmissionRecord {
                            id: 7,
                            files: vec![api::SubmissionFile {
                                file_id: 9,
                                file_name: "work.pdf".into(),
                                ..Default::default()
                            }],
                            ..Default::default()
                        }],
                        ..Default::default()
                    }),
                })
                .unwrap();
            s.poll(1.0, tx);
        });
        let detail = rt
            .state
            .assignment
            .as_ref()
            .unwrap()
            .detail
            .as_ref()
            .unwrap();
        assert!(detail.submitted);
        assert_eq!(detail.submissions[0].files[0].file_name, "work.pdf");
    }

    #[test]
    fn completion_after_navigation_updates_shared_status_without_clearing_another_form() {
        let mut rt = runtime();
        rt.update(|s, tx| {
            let nav = s.navigation;
            s.navigation += 1;
            s.assignment.as_mut().unwrap().folder_id = 99;
            s.tx_msg
                .try_send(AppMsg::AssignmentSubmitted {
                    nav,
                    course_id: 101,
                    folder_id: 42,
                    result: Ok(()),
                })
                .unwrap();
            s.tx_msg
                .try_send(AppMsg::AssignmentSubmissionRefreshed {
                    course_id: 101,
                    folder_id: 42,
                    result: Err("Offline".into()),
                })
                .unwrap();
            s.poll(0.0, tx);
        });
        assert_eq!(rt.state.deadlines_cache[&101][0].submitted, Some(true));
        let a = rt.state.assignment.as_ref().unwrap();
        assert_eq!(a.folder_id, 99);
        assert_eq!(a.selected_files.len(), 1);
        assert!(!a.detail.as_ref().unwrap().submitted);
    }
}

impl ResourceRow {
    fn date(&self, created: bool) -> Option<&str> {
        if created {
            self.topic.created_date.as_deref()
        } else {
            self.topic.last_modified_date.as_deref()
        }
        .filter(|s| !s.trim().is_empty())
    }

    fn folder_label(&self) -> &str {
        self.folder.rsplit('/').next().unwrap_or_default().trim()
    }
    fn selectable(&self, state: &RustZone) -> bool {
        self.topic.file() && !self.is_cached && !state.downloading.contains(&self.topic.topic_id)
    }
}

use crate::motion::MotionExt as _;

type PaletteCache = (u64, String, Vec<PaletteScope>, Arc<Vec<PaletteItem>>);

#[derive(Default)]
struct IndexQuery {
    text: String,
    course: Option<u64>,
    limit: usize,
    revision: u64,
    marker: Arc<()>,
    hits: Vec<full_text::FullTextHit>,
}

#[derive(Default)]
struct Recency<K>(std::collections::VecDeque<K>);
impl<K: Eq + std::hash::Hash + Clone> Recency<K> {
    fn touch(&mut self, key: &K) {
        self.0.retain(|old| old != key);
        self.0.push_back(key.clone());
    }
    fn make_room<V>(&mut self, cache: &mut HashMap<K, V>, key: &K, cap: usize) {
        self.0.retain(|k| cache.contains_key(k));
        if !cache.contains_key(key) {
            while cache.len() >= cap {
                let Some(old) = self.0.pop_front().or_else(|| cache.keys().next().cloned()) else {
                    break;
                };
                cache.remove(&old);
            }
        }
        self.touch(key);
    }
}

#[test]
fn recently_reused_entries_survive_eviction() {
    let mut order = Recency::default();
    let mut cache = HashMap::new();
    for key in [1, 2, 1, 3] {
        order.make_room(&mut cache, &key, 2);
        cache.insert(key, key);
    }
    assert_eq!(cache, HashMap::from([(1, 1), (3, 3)]));
}
