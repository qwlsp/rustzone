//! Course Content browser: module sidebar, topic list, and live inline preview pane.
use crate::{
    AppMsg, AssignmentSubmitState, ContentPane, ContentPreview, HoverPeekTarget, LoadProgress,
    RustZone,
    api::{self, Toc, Topic},
    cache, motion, office, preview,
    quiz::{QuizAvailability, QuizSummary},
    theme::palette,
    ui::{
        breakable_name, button_accent, button_icon_accent, caption, contrast_text, divider_color,
        divider_subtle, font_ui, glass_tokens, h_divider, icon, icon_button, icon_control, pill,
        progress_card, r_lg, r_md, r_sm, rgb, scroll_spec, tint,
    },
    views::{assignment::assignment_date, display_file_title},
};
use rune::{Color, Cursor, El, SurfaceFit, Tx, col, el, row, text, text_input};
use std::sync::{Arc, atomic::Ordering};

#[derive(Clone)]
enum Entry {
    Module(ModuleRow),
    Topic(Arc<Topic>),
}
#[derive(Clone)]
struct ModuleRow {
    module_id: u64,
    title: String,
    is_hidden: bool,
    completion: (usize, usize),
}
impl Entry {
    fn title(&self) -> &str {
        match self {
            Self::Module(m) => &m.title,
            Self::Topic(t) => &t.title,
        }
    }
}
pub(crate) struct ContentIndex {
    revision: u64,
    course: Option<u64>,
    module: Option<u64>,
    query: String,
    path: Vec<(u64, String)>,
    progress: std::collections::HashMap<u64, (usize, usize)>,
    rows: Arc<Vec<Entry>>,
}
impl RustZone {
    pub(crate) fn load_module_banners(&mut self) {
        self.module_banners.clear();
        if self.course_tab != crate::CourseTab::Content || self.clearing_file_cache {
            return;
        }
        let (Some(toc), Ok(base)) = (&self.toc, url::Url::parse(crate::instance::origin())) else {
            return;
        };
        let mut seen = std::collections::HashSet::new();
        let mut urls = Vec::new();
        for module in &toc.modules {
            if let Some(url) = crate::reader::module_banner(&module.description.html, &base) {
                self.module_banners.insert(module.module_id, url.clone());
                if seen.insert(url.clone()) {
                    urls.push(url);
                }
            }
        }
        if self.module_banners.len() < toc.modules.len()
            && let Some(path) = self
                .course
                .as_ref()
                .and_then(|c| self.images.get(&c.id))
                .cloned()
        {
            self.ensure_course_image_loaded(path);
        }
        let mut missing = Vec::new();
        for url in urls {
            if let Some(path) = self.page_images.get(&url).cloned() {
                self.ensure_image_loaded(path);
            } else {
                missing.push(url);
            }
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        if missing.is_empty() || self.is_demo_scene {
            return;
        }
        let offline = self.offline;
        // Keep disk hits independent of slow downloads, even on a cold app start.
        self.spawn_bulk(move |tx, waker| {
            static DOWNLOADS: std::sync::OnceLock<crate::fetch::Pool> = std::sync::OnceLock::new();
            for url in missing {
                if tx.is_closed() {
                    break;
                }
                let path = client.page_image_path(&url);
                let tx = tx.clone();
                let waker = waker.clone();
                let deliver = move |url, path| {
                    if tx
                        .send_blocking(AppMsg::ReaderImageLoaded { url, path })
                        .is_ok()
                        && let Some(wake) = waker
                    {
                        wake();
                    }
                };
                if path.is_file() {
                    deliver(url, path);
                } else if !offline {
                    let client = client.clone();
                    DOWNLOADS
                        .get_or_init(|| crate::fetch::Pool::new(3))
                        .submit(move || {
                            if let Ok(path) = client.page_image(&url) {
                                deliver(url, path);
                            }
                        });
                }
            }
        });
    }

    fn module_cover(&self, mid: u64) -> Option<&std::path::PathBuf> {
        let path = self.images.get(&self.course.as_ref()?.id)?;
        self.toc
            .as_ref()?
            .modules
            .iter()
            .any(|m| m.module_id == mid)
            .then_some(path)
    }

    fn module_art(&self, mid: u64) -> Option<El> {
        let path = match self.module_banners.get(&mid) {
            Some(url) => self.page_images.get(url),
            None => Some(self.module_cover(mid)?),
        };
        let image = path
            .and_then(|path| self.cached_image(path))
            .filter(|image| matches!(image.size(), Some([w, h]) if w > 0 && h > 0));
        // Reserve the standard 5:2 banner slot before the image is decoded.
        let slot = el()
            .key(format!("module/art/{mid}"))
            .w_full()
            .aspect_ratio(2.5)
            .max_h(180.)
            .radius(r_sm())
            .clip_rounded(r_sm())
            .fill(tint(palette().foreground, 0x0c));
        Some(if let Some(image) = image {
            slot.child(
                el().key(format!("module/image/{mid}"))
                    .w_full()
                    .h_full()
                    .transition(motion::backdrop_transition())
                    .transition_motion(motion::snappy(), motion::snappy())
                    .pixels_fit(image.pixels(), SurfaceFit::Fit),
            )
        } else {
            slot.items_center().justify_center().child(icon(
                "layers",
                22.,
                tint(palette().muted, 0x80),
            ))
        })
    }

    fn module_tile(
        &self,
        mid: u64,
        title: &str,
        (done, total): (usize, usize),
        active: bool,
        sidebar: bool,
    ) -> El {
        let p = palette();
        let key = if sidebar {
            format!("mod/{mid}")
        } else {
            format!("entry/mod/{mid}")
        };
        let mut tile = col()
            .key(key)
            .role("button")
            .label(format!("{title}, {done} of {total} topics completed"))
            .w_full()
            .padding(7.)
            .gap(8.)
            .radius(r_md())
            .continuous_corners()
            .fill(if active {
                tint(p.accent, 0x16)
            } else {
                rgb(p.panel)
            })
            .border(
                1.,
                if active {
                    tint(p.accent, 0x99)
                } else {
                    divider_subtle()
                },
            )
            .hover_fill(rgb(p.raised))
            .hover_border(tint(p.accent, 0x66))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut RustZone| {
                s.content_pane = if sidebar {
                    ContentPane::Modules
                } else {
                    ContentPane::Topics
                };
                s.select_module(Some(mid));
            });
        if let Some(art) = self.module_art(mid) {
            tile = tile.child(art);
        }
        let mut details = col().w_full().px(3.).py(3.).gap(7.).child(
            text(title)
                .font(font_ui(13., 600.))
                .color(rgb(p.foreground))
                .w_full()
                .wrap(),
        );
        if total > 0 {
            let color = if done == total { p.green } else { p.accent };
            details = details.child(
                row()
                    .w_full()
                    .gap(9.)
                    .items_center()
                    .child(
                        el().key(format!("mod/progress/{mid}"))
                            .grow(1.)
                            .min_w(0.)
                            .h(4.)
                            .radius(2.)
                            .fill(tint(p.foreground, 0x18))
                            .child(
                                el().h(4.)
                                    .w_frac(done as f32 / total as f32)
                                    .radius(2.)
                                    .fill(rgb(color)),
                            ),
                    )
                    .child(
                        text(format!("{done}/{total}"))
                            .font(font_ui(11., 500.))
                            .color(rgb(p.muted)),
                    ),
            );
        }
        motion::interactive_row(tile.child(details))
    }

    fn content_rows(&self, toc: &Toc) -> Arc<Vec<Entry>> {
        let mut cache = self.content_index.borrow_mut();
        let course = self.course.as_ref().map(|c| c.id);
        if let Some(c) = cache.as_ref()
            && c.revision == self.content_rev
            && c.course == course
            && c.module == self.module
            && c.query == self.course_search.query()
        {
            return c.rows.clone();
        }
        let mut rows = Vec::new();
        let mut path = Vec::new();
        if !self.course_search.query().is_empty() {
            let matches = self.course_search.matcher();
            rows.extend(
                self.course_search
                    .topics
                    .iter()
                    .filter(|item| matches(item))
                    .map(|item| Entry::Topic(item.topic.clone())),
            );
        } else {
            let parent = self
                .module
                .and_then(|id| module_path(&toc.modules, id, &mut path));
            let modules = parent.map_or(toc.modules.as_slice(), |m| m.modules.as_slice());
            for m in modules {
                rows.push(Entry::Module(ModuleRow {
                    module_id: m.module_id,
                    title: m.title.clone(),
                    is_hidden: m.is_hidden,
                    completion: m.completion(&self.state.completed_topics),
                }));
            }
            if let Some(m) = parent {
                rows.extend(m.topics.iter().map(|t| Entry::Topic(Arc::new(t.clone()))));
            }
        }
        let rows = Arc::new(rows);
        *cache = Some(ContentIndex {
            path,
            revision: self.content_rev,
            course,
            module: self.module,
            query: self.course_search.query().to_owned(),
            progress: toc
                .modules
                .iter()
                .map(|m| (m.module_id, m.completion(&self.state.completed_topics)))
                .collect(),
            rows: rows.clone(),
        });
        rows
    }
}

fn module_path<'a>(
    modules: &'a [crate::api::Module],
    target: u64,
    path: &mut Vec<(u64, String)>,
) -> Option<&'a crate::api::Module> {
    for module in modules {
        if module.module_id == target {
            path.push((target, module.title.clone()));
            return Some(module);
        }
        if let Some(found) = module_path(&module.modules, target, path) {
            path.push((module.module_id, module.title.clone()));
            return Some(found);
        }
    }
    None
}

fn pane_icon(id: &'static str, title: &'static str, glyph: El) -> El {
    let handle = el()
        .key(format!("content/drag/{id}"))
        .shrink_by(0.)
        .center()
        .label(format!("Move {title}"))
        .help(format!("Drag to move {title}"))
        .child(glyph);
    crate::layout::pane_drag_handle("content", id, title, handle)
}

fn content_path(index: &ContentIndex, mobile: bool) -> El {
    let p = palette();
    let searching = !index.query.is_empty();
    let mut trail = row().grow(1.).min_w(0.).items_center().flex_wrap().gap(2.);
    let root = std::iter::once((None, "All Modules"));
    let folders = index
        .path
        .iter()
        .rev()
        .map(|(id, name)| (Some(*id), name.as_str()));
    for (id, name) in root.chain(folders) {
        let current = !searching && id == index.module;
        let key = id.map_or_else(
            || "content/back-modules".to_owned(),
            |id| format!("content/path/{id}"),
        );
        let mut crumb = row()
            .key(key)
            .role("button")
            .focusable(true)
            .label(name)
            .help(name)
            .min_w(0.)
            .h(if mobile { 34. } else { 28. })
            .px(5.)
            .items_center()
            .gap(6.)
            .radius(r_sm())
            .hover_fill(rgb(p.raised))
            .cursor(Cursor::Pointer)
            .on_press_tx(move |s: &mut RustZone, tx: &mut rune::Tx| {
                s.select_module(id);
                tx.scroll_to_instant("scroll/content-list", 0., 0.);
            });
        if id.is_none() {
            let layers = icon("layers", 13., rgb(p.muted));
            crumb = crumb.child(if mobile {
                layers
            } else {
                pane_icon("topics", "Topics", layers)
            });
        } else {
            trail = trail.child(icon("chevron", 11., rgb(p.muted)));
        }
        trail = trail.child(
            crumb.child(
                text(name)
                    .font(font_ui(12.5, if current { 600. } else { 500. }))
                    .color(rgb(if current { p.foreground } else { p.muted }))
                    .min_w(0.)
                    .truncate(),
            ),
        );
    }
    if searching {
        trail = trail.child(icon("chevron", 11., rgb(p.muted))).child(
            text("Search results")
                .font(font_ui(12.5, 600.))
                .color(rgb(p.foreground)),
        );
    }
    let mut bar = row()
        .w_full()
        .items_center()
        .pt(8.)
        .px(if mobile { 7. } else { 11. })
        .gap(8.)
        .child(trail);
    if !mobile && !searching {
        let count = index.rows.len();
        bar = bar.child(crate::ui::count_badge(
            format!("{count} {}", if count == 1 { "item" } else { "items" }),
            false,
        ));
    }
    bar
}

// Reserve the suffix so a long filename still shows its type on narrow screens.
fn content_filename(tid: u64, title: &str, kind: &str, file: bool, done: bool) -> El {
    let p = palette();
    let (stem, suffix) = if file
        && title
            .to_ascii_lowercase()
            .ends_with(&format!(".{}", kind.to_ascii_lowercase()))
    {
        title.split_at(title.len() - kind.len() - 1)
    } else {
        (title, "")
    };
    let label = |name: &str| text(name).font(font_ui(13., 500.)).color(rgb(p.foreground));
    let mut line = row().w_full().items_center().child(
        label(stem)
            .shrink()
            .min_w(0.)
            .truncate()
            .help_when_truncated(title.to_owned()),
    );
    if !suffix.is_empty() {
        line = line.child(
            label(suffix)
                .key(format!("topic-extension/{tid}"))
                .shrink_by(0.),
        );
    }
    if done {
        line = line.child(
            el().pl(6.)
                .shrink_by(0.)
                .child(icon("check", 12., rgb(p.green))),
        );
    }
    line
}

const CONTENT_ROW_HEIGHT: f32 = 55.;
const PAGE_GAP: f32 = 2.0;

// Keep the visible window sharp on high-density displays while bounding tall pages.
fn inspector_pool() -> &'static crate::fetch::Pool {
    static POOL: std::sync::OnceLock<crate::fetch::Pool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| crate::fetch::Pool::new(4))
}
fn inline_raster_width(aspect: f32) -> f32 {
    1536.0_f32
        .min((4_000_000.0 / aspect.max(0.01)).sqrt())
        .min(8190.0 / aspect.max(0.01))
}

impl RustZone {
    pub(crate) fn focus_content_topic(&mut self, tid: u64) {
        fn containing_module(modules: &[crate::api::Module], tid: u64) -> Option<u64> {
            modules.iter().find_map(|m| {
                if m.topics.iter().any(|t| t.topic_id == tid) {
                    Some(m.module_id)
                } else {
                    containing_module(&m.modules, tid)
                }
            })
        }

        let Some(toc) = &self.toc else { return };
        self.module = containing_module(&toc.modules, tid);
        // Standalone assessments are indexed for search but have no module.
        if self.module.is_none() {
            self.course_search.edit.text = "Assessments".into();
        }
        // Consume this query change here so poll preserves the target selection.
        self.course_search
            .previous
            .clone_from(&self.course_search.edit.text);
        self.content_selected = self
            .content_rows(toc)
            .iter()
            .position(|entry| matches!(entry, Entry::Topic(t) if t.topic_id == tid))
            .unwrap_or(0);
        self.set_course_tab_inner(crate::CourseTab::Content, false);
        if let Ok(mut mem) = self.scroll_memory.lock() {
            let y = self.content_selected.saturating_sub(1) as f32 * (CONTENT_ROW_HEIGHT + 6.);
            mem.offsets.insert(self.destination(), [0., y]);
        }
    }

    pub(super) fn show_file_in_content(&mut self, tid: u64) {
        let previous = self.destination();
        self.course_search.files_return = Some(std::mem::take(&mut self.course_search.edit));
        self.focus_content_topic(tid);
        self.record_departure(previous);
    }

    pub fn selected_content_topic(&self) -> Option<Arc<Topic>> {
        let toc = self.toc.as_ref()?;
        let entries = self.content_rows(toc);
        match entries.get(self.content_selected)? {
            Entry::Topic(topic) => Some(Arc::clone(topic)),
            _ => None,
        }
    }

    pub fn ensure_content_preview_for_selected(&mut self) {
        if self
            .preview_display
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            < 1100.
        {
            self.clear_inline_previews();
            return;
        }
        if self.clearing_file_cache
            || self.course_tab != crate::CourseTab::Content
            || self.doc_preview.is_some()
        {
            return;
        }
        let Some(toc) = self.toc.clone() else {
            return;
        };
        let entries = self.content_rows(&toc);
        let Some(Entry::Topic(topic)) = entries.get(self.content_selected).cloned() else {
            return;
        };
        if self.inspector_comment_topic != Some(topic.topic_id) {
            if self.assignment.is_none() {
                self.assignment_comment_edit.clear();
            }
            self.inspector_comment_topic = topic.dropbox_folder_id().map(|_| topic.topic_id);
        }
        let course_id = self.course.as_ref().map_or(0, |c| c.id);
        self.prefetch_topic_preview(course_id, topic);
    }

    /// Warms the note preview for a hovered or selected topic without touching active previews.
    pub(crate) fn warm_topic_note(&mut self, course_id: u64, tid: u64) {
        if course_id == 0 {
            return;
        }
        let key = (course_id, tid);
        if !self.note_previews.contains_key(&key) {
            if self.note_previews.len() >= 128 {
                self.note_previews.clear();
            }
            self.note_previews.insert(key, None);
            self.spawn_bg(move |tx, w| {
                let _ = tx.try_send(AppMsg::NoteLoaded(
                    key,
                    cache::load_topic_note(key.0, key.1),
                ));
                if let Some(w) = w {
                    w();
                }
            });
        }
    }

    /// Speculatively warms note preview and cached document/reader preview for the selected topic
    /// without blocking the UI thread.
    pub(crate) fn prefetch_topic_preview(&mut self, course_id: u64, topic: Arc<Topic>) {
        if self.clearing_file_cache || self.doc_preview.is_some() {
            return;
        }
        let tid = topic.topic_id;
        self.warm_topic_note(course_id, tid);
        if self.content_previews.contains_key(&tid) || self.content_preview_pending.contains(&tid) {
            self.preview_order.touch(&tid);
            return;
        }
        let assessment = (!topic.is_locked && course_id != 0)
            .then(|| topic.assessment_key())
            .flatten();
        let kind = topic.kind();
        let existing = if assessment.is_some() {
            if self.client.is_none() {
                return;
            }
            None
        } else {
            if preview::media::supported(&kind)
                || (!matches!(kind.as_str(), "HTML" | "HTM")
                    && !preview::is_previewable(&kind)
                    && !office::is_native_office(&kind))
            {
                return;
            }
            let rev = cache::topic_revision(&topic);
            let existing = self
                .downloads
                .get_recorded(tid, &rev)
                .map(std::path::Path::to_owned);
            if existing.is_none() && (!topic.file() || self.client.is_none()) {
                return;
            }
            existing
        };
        let rev = cache::topic_revision(&topic);
        // Cancel any in-flight inline preview and drop heavy rasterized page buffers,
        // while keeping lightweight parsed HTML/archive/source/assessment previews cached so
        // switching back between topics is instant and doesn't flicker.
        self.cancel_inline_preview_download(None);
        self.content_preview_gen.fetch_add(1, Ordering::Relaxed);
        let download_cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.content_preview_cancel = Some((tid, Arc::clone(&download_cancel)));
        self.content_preview_pending.clear();
        self.content_preview_progress.clear();
        self.inspector_read = None;
        self.content_previews.retain(|_, p| {
            !matches!(
                p,
                ContentPreview::Pages { .. } | ContentPreview::Workbook(_)
            )
        });
        let preview_cap = if cfg!(target_os = "android") { 8 } else { 16 };
        self.preview_order
            .make_room(&mut self.content_previews, &tid, preview_cap);
        self.content_preview_pending.insert(tid);
        self.content_preview_progress.insert(
            tid,
            LoadProgress {
                label: match assessment {
                    Some((api::DeadlineKind::Assignment, _)) => "Loading assignment…".into(),
                    Some((api::DeadlineKind::Quiz, _)) => "Loading quiz…".into(),
                    _ if existing.is_some() => format!("Preparing {} preview…", kind),
                    _ => format!("Downloading {}…", kind),
                },
                detail: None,
                fraction: None,
            },
        );
        let client = self.client.clone();
        let cache_limit = self.state.preview_cache_limit_mb;
        let gen_counter = Arc::clone(&self.content_preview_gen);
        let my_gen = gen_counter.load(Ordering::Relaxed);
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        inspector_pool().submit(move || {
            if download_cancel.load(Ordering::Acquire)
                || gen_counter.load(Ordering::Relaxed) != my_gen
            {
                return;
            }
            let send = |msg: AppMsg| {
                if gen_counter.load(Ordering::Relaxed) != my_gen {
                    return;
                }
                let _ = tx.send_blocking(msg);
                if let Some(w) = &waker {
                    w();
                }
            };
            let send_prog = |label: String, detail: Option<String>, fraction: Option<f32>| {
                send(AppMsg::ContentPreviewProgress {
                    topic_id: tid,
                    progress: LoadProgress {
                        label,
                        detail,
                        fraction,
                    },
                });
            };

            if let Some((assessment_kind, assessment_id)) = assessment {
                let Some(c) = client else {
                    send(AppMsg::ContentPreviewReady {
                        topic_id: tid,
                        preview: ContentPreview::Error("Offline — sign in to preview.".into()),
                    });
                    return;
                };
                let result = match assessment_kind {
                    api::DeadlineKind::Assignment => {
                        match c.assignment_detail_with_progress(
                            course_id,
                            assessment_id,
                            |label, completed, total| {
                                send_prog(
                                    label.to_owned(),
                                    Some(format!("{completed} of {total} loading steps complete")),
                                    Some(completed as f32 / total.max(1) as f32),
                                );
                            },
                        ) {
                            Ok(detail) => {
                                let instructions =
                                    (!detail.instructions_html.is_empty()).then(|| {
                                        Arc::new(crate::reader::Document::parse(
                                            &detail.instructions_html,
                                            url::Url::parse(crate::instance::origin()).unwrap(),
                                        ))
                                    });
                                ContentPreview::Assignment {
                                    detail: Box::new(detail),
                                    instructions,
                                    submit: AssignmentSubmitState::default(),
                                }
                            }
                            Err(e) => ContentPreview::Error(e.to_string()),
                        }
                    }
                    api::DeadlineKind::Quiz => {
                        match c.quiz_summary(course_id, assessment_id, |label, completed, total| {
                            send_prog(
                                label.to_owned(),
                                Some(format!("{completed} of {total} loading steps complete")),
                                Some(completed as f32 / total.max(1) as f32),
                            );
                        }) {
                            Ok(summary) => ContentPreview::Quiz(Box::new(summary)),
                            Err(e) => ContentPreview::Error(format!("{e:#}")),
                        }
                    }
                    api::DeadlineKind::Event => return,
                };
                send(AppMsg::ContentPreviewReady {
                    topic_id: tid,
                    preview: result,
                });
                return;
            }

            let local_path = match existing.filter(|p| p.is_file()) {
                Some(p) => {
                    send_prog(format!("Reading cached {}…", kind), None, Some(0.55));
                    p
                }
                None => {
                    let Some(c) = client else {
                        send(AppMsg::ContentPreviewReady {
                            topic_id: tid,
                            preview: ContentPreview::Error("Offline and not cached locally".into()),
                        });
                        return;
                    };
                    let k = kind.clone();
                    let mut meter = crate::DownloadMeter::default();
                    match c.download_with_progress_cancel(
                        &topic,
                        Some(download_cancel.as_ref()),
                        |dl, total| {
                            if gen_counter.load(Ordering::Relaxed) != my_gen {
                                return;
                            }
                            let detail = meter.detail(dl, total);
                            let frac = total
                                .filter(|&t| t > 0)
                                .map(|t| (dl as f32 / t as f32).clamp(0.0, 1.0));
                            send_prog(format!("Downloading {k}…"), detail, frac);
                        },
                    ) {
                        Ok(p) => {
                            let _ = tx.send_blocking(AppMsg::ContentPreviewCached {
                                topic_id: tid,
                                rev: rev.clone(),
                                path: p.clone(),
                            });
                            if let Some(w) = &waker {
                                w();
                            }
                            if gen_counter.load(Ordering::Relaxed) != my_gen {
                                return;
                            }
                            p
                        }
                        Err(e) => {
                            send(AppMsg::ContentPreviewReady {
                                topic_id: tid,
                                preview: ContentPreview::Error(e.to_string()),
                            });
                            return;
                        }
                    }
                }
            };

            let result = if matches!(kind.as_str(), "HTML" | "HTM") {
                match crate::reader_ui::parse_page(&local_path, &topic.url) {
                    Ok(doc) => ContentPreview::Html(doc),
                    Err(err) => ContentPreview::Error(err.to_string()),
                }
            } else if kind == "ZIP" {
                match preview::archive::list(&local_path) {
                    Ok(listing) => ContentPreview::Archive(listing),
                    Err(err) => ContentPreview::Error(err.to_string()),
                }
            } else if preview::listing::is_source(&kind) {
                match std::fs::File::open(&local_path)
                    .map_err(anyhow::Error::from)
                    .and_then(preview::listing::read_source)
                {
                    Ok(source) => ContentPreview::Source(source),
                    Err(err) => ContentPreview::Error(err.to_string()),
                }
            } else if office::is_native_office(&kind) {
                send_prog(format!("Parsing {} spreadsheet…", kind), None, None);
                match office::parse_office_file(&local_path, tid, &rev, &kind) {
                    Ok(wb) => ContentPreview::Workbook(wb),
                    Err(e) => ContentPreview::Error(e.to_string()),
                }
            } else {
                if kind != "PDF" {
                    send_prog(
                        format!("Preparing {kind}…"),
                        Some("Preparing document layout".into()),
                        None,
                    );
                } else {
                    send_prog("Preparing PDF…".into(), None, None);
                }
                let load = || -> anyhow::Result<ContentPreview> {
                    let source =
                        preview::prepare_pages(&local_path, tid, &rev, &kind, cache_limit, || {
                            gen_counter.load(Ordering::Relaxed) == my_gen
                        })?;
                    let doc = source.open()?;
                    let aspects_res = doc.aspects();
                    preview::release_thread_pdf(&doc);
                    let (total, aspects) = aspects_res?;
                    anyhow::ensure!(total > 0, "Empty document");
                    Ok(ContentPreview::Pages {
                        revision: rev.clone(),
                        source: doc,
                        aspects,
                        pages: Default::default(),
                        window: 0..0,
                        label: rune::LiveText::new(format!("1 / {total}")),
                        loading_more: false,
                    })
                };
                load().unwrap_or_else(|e| ContentPreview::Error(e.to_string()))
            };
            send(AppMsg::ContentPreviewReady {
                topic_id: tid,
                preview: result,
            });
        });
    }

    pub(crate) fn change_inline_pages(&mut self, topic_id: u64, next: std::ops::Range<usize>) {
        let Some(ContentPreview::Pages {
            source,
            aspects,
            pages,
            window,
            loading_more,
            ..
        }) = self.content_previews.get_mut(&topic_id)
        else {
            return;
        };
        if *loading_more || *window == next {
            return;
        }
        pages.retain(|ix, _| next.contains(ix));
        let missing: Vec<_> = next.clone().filter(|ix| !pages.contains_key(ix)).collect();
        *window = next;
        if missing.is_empty() {
            return;
        }
        let width = inline_raster_width(
            missing
                .iter()
                .filter_map(|&i| aspects.get(i))
                .copied()
                .fold(0.0, f32::max),
        );
        *loading_more = true;
        let source = source.clone();
        let gen_counter = Arc::clone(&self.content_preview_gen);
        let my_gen = gen_counter.load(Ordering::Relaxed);
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        inspector_pool().submit(move || {
            let mut batch = Vec::with_capacity(missing.len());
            {
                let doc = source;
                let _ = doc.stream(
                    &missing,
                    width,
                    || gen_counter.load(Ordering::Relaxed) == my_gen,
                    |ix, px, aspect| {
                        if gen_counter.load(Ordering::Relaxed) != my_gen {
                            return false;
                        }
                        batch.push((ix, px, aspect));
                        true
                    },
                );
                preview::release_thread_pdf(&doc);
            }
            if gen_counter.load(Ordering::Relaxed) != my_gen {
                return;
            }
            let _ = tx.send_blocking(AppMsg::ContentPreviewMorePages {
                topic_id,
                pages: batch,
                generation: my_gen,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub(crate) fn content_key(&mut self, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
        let Some(cid) = self.course.as_ref().map(|c| c.id) else {
            return false;
        };
        let Some(toc) = self.content_cache.get(&cid).cloned() else {
            return false;
        };

        // Direct pane focus shortcuts (Ctrl/Cmd+1/2/3)
        if event.is_command('1') {
            if !self.state.sidebar_open {
                self.state.sidebar_open = true;
                self.state.save();
            }
            self.content_pane = ContentPane::Modules;
            return true;
        }
        if event.is_command('2') {
            self.content_pane = ContentPane::Topics;
            return true;
        }
        if event.is_command('3') {
            let show_inspector = self
                .preview_display
                .lock()
                .map(|d| d.0 >= 1100.0)
                .unwrap_or(false);
            if show_inspector {
                self.content_pane = ContentPane::Inspector;
                return true;
            }
        }

        // Pane 1: Modules sidebar keyboard navigation
        if self.content_pane == ContentPane::Modules && self.state.sidebar_open {
            let mod_ids: Vec<Option<u64>> = std::iter::once(None)
                .chain(toc.modules.iter().map(|m| Some(m.module_id)))
                .collect();
            let cur_ix = mod_ids.iter().position(|&m| m == self.module).unwrap_or(0);
            match &event.key {
                rune::Key::Down => {
                    let next = (cur_ix + 1).min(mod_ids.len().saturating_sub(1));
                    let target = mod_ids[next];
                    self.select_module(target);
                    if let Some(mid) = target {
                        tx.scroll_into_view_in("scroll/modules", format!("mod/{mid}"));
                    }
                    return true;
                }
                rune::Key::Text(t) if t == "j" => {
                    let next = (cur_ix + 1).min(mod_ids.len().saturating_sub(1));
                    let target = mod_ids[next];
                    self.select_module(target);
                    if let Some(mid) = target {
                        tx.scroll_into_view_in("scroll/modules", format!("mod/{mid}"));
                    }
                    return true;
                }
                rune::Key::Up => {
                    let next = cur_ix.saturating_sub(1);
                    let target = mod_ids[next];
                    self.select_module(target);
                    if let Some(mid) = target {
                        tx.scroll_into_view_in("scroll/modules", format!("mod/{mid}"));
                    } else {
                        tx.scroll_to("scroll/modules", 0.0, 0.0);
                    }
                    return true;
                }
                rune::Key::Text(t) if t == "k" => {
                    let next = cur_ix.saturating_sub(1);
                    let target = mod_ids[next];
                    self.select_module(target);
                    if let Some(mid) = target {
                        tx.scroll_into_view_in("scroll/modules", format!("mod/{mid}"));
                    } else {
                        tx.scroll_to("scroll/modules", 0.0, 0.0);
                    }
                    return true;
                }
                rune::Key::Enter | rune::Key::Right => {
                    self.content_pane = ContentPane::Topics;
                    return true;
                }
                rune::Key::Text(t) if t == "l" => {
                    self.content_pane = ContentPane::Topics;
                    return true;
                }
                _ => {}
            }
        }

        let entries = self.content_rows(&toc);

        // Pane 3: Inspector pane keyboard navigation & scrolling
        if self.content_pane == ContentPane::Inspector {
            match &event.key {
                rune::Key::Down | rune::Key::PageDown => {
                    tx.scroll_page("scroll/content-preview", 1);
                    return true;
                }
                rune::Key::Text(t) if t == "j" => {
                    tx.scroll_page("scroll/content-preview", 1);
                    return true;
                }
                rune::Key::Up | rune::Key::PageUp => {
                    tx.scroll_page("scroll/content-preview", -1);
                    return true;
                }
                rune::Key::Text(t) if t == "k" => {
                    tx.scroll_page("scroll/content-preview", -1);
                    return true;
                }
                rune::Key::Text(t) if t == " " => {
                    tx.scroll_page(
                        "scroll/content-preview",
                        if event.mods.shift { -1 } else { 1 },
                    );
                    return true;
                }
                rune::Key::Home => {
                    tx.scroll_to("scroll/content-preview", 0.0, 0.0);
                    return true;
                }
                rune::Key::End => {
                    tx.scroll_to_bottom("scroll/content-preview");
                    return true;
                }
                rune::Key::Left | rune::Key::Backspace => {
                    self.content_pane = ContentPane::Topics;
                    return true;
                }
                rune::Key::Text(t) if t == "h" => {
                    self.content_pane = ContentPane::Topics;
                    return true;
                }
                rune::Key::Enter => {
                    if let Some(Entry::Topic(topic)) = entries.get(self.content_selected).cloned() {
                        self.open_topic(topic);
                        return true;
                    }
                }
                _ => {}
            }
        }

        // Pane 2: Topics list keyboard navigation
        let move_row = |s: &mut RustZone, next: usize, tx: &mut rune::Tx| {
            s.content_pane = ContentPane::Topics;
            s.content_selected = next;
            s.ensure_content_preview_for_selected();
            if let Some(entry) = entries.get(next) {
                let key = match entry {
                    Entry::Module(sub) => format!("entry/mod/{}", sub.module_id),
                    Entry::Topic(t) => {
                        s.prefetch_candidate = Some((cid, t.topic_id, std::time::Instant::now()));
                        tx.wake_after(std::time::Duration::from_millis(120));
                        format!("entry/topic/{}", t.topic_id)
                    }
                };
                tx.scroll_into_view_in("scroll/content-list", key);
            }
        };
        let show_inspector = self
            .preview_display
            .lock()
            .map(|d| d.0 >= 1100.0)
            .unwrap_or(false);
        match &event.key {
            rune::Key::Down => {
                if !entries.is_empty() {
                    let next = (self.content_selected + 1).min(entries.len() - 1);
                    move_row(self, next, tx);
                    return true;
                }
            }
            rune::Key::Text(t) if t == "j" => {
                if !entries.is_empty() {
                    let next = (self.content_selected + 1).min(entries.len() - 1);
                    move_row(self, next, tx);
                    return true;
                }
            }
            rune::Key::Up => {
                if !entries.is_empty() {
                    let next = self.content_selected.saturating_sub(1);
                    move_row(self, next, tx);
                    return true;
                }
            }
            rune::Key::Text(t) if t == "k" => {
                if !entries.is_empty() {
                    let next = self.content_selected.saturating_sub(1);
                    move_row(self, next, tx);
                    return true;
                }
            }
            rune::Key::Enter => {
                if let Some(entry) = entries.get(self.content_selected).cloned() {
                    match entry {
                        Entry::Module(sub) => self.select_module(Some(sub.module_id)),
                        Entry::Topic(topic) => self.open_topic(topic),
                    }
                    return true;
                }
            }
            rune::Key::Right => {
                if let Some(entry) = entries.get(self.content_selected).cloned() {
                    match entry {
                        Entry::Module(sub) => self.select_module(Some(sub.module_id)),
                        Entry::Topic(topic) => {
                            if show_inspector {
                                self.content_pane = ContentPane::Inspector;
                            } else {
                                self.open_topic(topic);
                            }
                        }
                    }
                    return true;
                }
            }
            rune::Key::Text(t) if t == "l" => {
                if let Some(entry) = entries.get(self.content_selected).cloned() {
                    match entry {
                        Entry::Module(sub) => self.select_module(Some(sub.module_id)),
                        Entry::Topic(topic) => {
                            if show_inspector {
                                self.content_pane = ContentPane::Inspector;
                            } else {
                                self.open_topic(topic);
                            }
                        }
                    }
                    return true;
                }
            }
            rune::Key::Backspace | rune::Key::Left => {
                if let Some(id) = self.module {
                    self.parent_module(id);
                    return true;
                } else if self.state.sidebar_open {
                    self.content_pane = ContentPane::Modules;
                    return true;
                }
            }
            rune::Key::Text(t) if t == "h" => {
                if let Some(id) = self.module {
                    self.parent_module(id);
                    return true;
                } else if self.state.sidebar_open {
                    self.content_pane = ContentPane::Modules;
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    pub fn content_browser_view(&self, is_mobile: bool, viewport_w: f32, viewport_h: f32) -> El {
        let p = palette();
        let show_inspector = !is_mobile && viewport_w >= 1100.0;
        let Some(toc) = &self.toc else {
            return col()
                .w_full()
                .grow(1.0)
                .center()
                .child(caption("Loading course content…"));
        };
        let course_id = self.course.as_ref().map_or(0, |c| c.id);

        // Left sidebar: top-level modules
        let mut sidebar_items = col().w_full().gap(10.).px(12.).pt(8.).pb(20.);
        let searching = !self.course_search.query().is_empty();
        let all_active = searching || self.module.is_none();
        sidebar_items = sidebar_items.child(motion::interactive_row(
            row()
                .key("mod/all")
                .w_full()
                .px(10.0)
                .py(8.0)
                .items_center()
                .justify_between()
                .radius(r_sm())
                .continuous_corners()
                .fill(if all_active {
                    tint(p.accent, 0x26)
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if all_active {
                        tint(p.accent, 0x55)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover_fill(if all_active {
                    tint(p.accent, 0x30)
                } else {
                    tint(p.foreground, 0x10)
                })
                .hover_border(if all_active {
                    tint(p.accent, 0x66)
                } else {
                    tint(p.foreground, 0x1c)
                })
                .motion(motion::snappy())
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut RustZone| s.select_module(None))
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(pane_icon(
                            "modules",
                            "Modules",
                            icon(
                                "layers",
                                14.,
                                rgb(if all_active { p.accent } else { p.muted }),
                            ),
                        ))
                        .child(
                            text("All Modules")
                                .font(font_ui(12.5, if all_active { 600.0 } else { 500.0 }))
                                .color(if all_active {
                                    rgb(p.foreground)
                                } else {
                                    rgb(p.muted)
                                }),
                        ),
                )
                .child(crate::ui::count_badge(
                    format!("{}", toc.modules.len()),
                    all_active,
                )),
        ));

        let entries = self.content_rows(toc);
        let index = self.content_index.borrow();
        let index = index.as_ref().unwrap();
        for m in &toc.modules {
            let mid = m.module_id;
            let active = !searching && self.module == Some(mid);
            sidebar_items = sidebar_items.child(self.module_tile(
                mid,
                &m.title,
                index.progress[&mid],
                active,
                true,
            ));
        }

        let sidebar = col()
            .w_full()
            .h_full()
            .min_w(0.0)
            .min_h(0.0)
            .fill(rgb(p.sidebar))
            .child(
                col()
                    .key("scroll/modules")
                    .w_full()
                    .grow(1.0)
                    .min_w(0.0)
                    .min_h(0.0)
                    .motion(motion::snappy())
                    .scroll(scroll_spec())
                    .scroll_edge_fade(20.0)
                    .scroll_margin(24.0)
                    .child(sidebar_items),
            );

        // Middle: entries list for selected module
        let mut list_col = col()
            .w_full()
            .px(if is_mobile { 12.0 } else { 16.0 })
            .pt(if is_mobile { 12.0 } else { 16.0 })
            .pb(104.0)
            .gap(6.0);
        if self.has_teaching_access(course_id) {
            list_col = list_col.child(self.content_author_toolbar());
        }

        if entries.is_empty() {
            list_col = list_col.child(col().w_full().py(48.0).center().child(caption(
                if searching {
                    "No matching files"
                } else {
                    "No items in this section."
                },
            )));
        } else {
            let show_tiles = is_mobile || !self.state.sidebar_open;
            let rows = entries.clone();
            list_col = list_col.child(self.windowed_rows(
                col().w_full().gap(6.),
                format!("content/rows/{course_id}/{:?}", self.module),
                (0..rows.len()).collect(),
                CONTENT_ROW_HEIGHT,
                |_, i, _| format!("content/entry/{i}"),
                move |s, ix, _| {
                    let entry = &rows[ix];
                    let p = palette();
                    let selected = ix == s.content_selected;
                    match entry {
                        Entry::Module(sub) => {
                            let sid = sub.module_id;
                            if show_tiles && !s.has_teaching_access(course_id)
                                && (s.module_banners.contains_key(&sid) || s.module_cover(sid).is_some())
                            {
                                return s.module_tile(sid, &sub.title, sub.completion, selected, false);
                            }
                            let count = sub.completion.1;
                            motion::interactive_row(
                                row()
                                    .key(format!("entry/mod/{sid}"))
                                    .w_full()
                                    .px(14.0)
                                    .py(11.0)
                                    .items_center()
                                    .justify_between()
                                    .gap(10.0)
                                    .radius(r_md())
                                    .continuous_corners()
                                    .fill(if selected {
                                        tint(p.accent, 0x1e)
                                    } else {
                                        rgb(p.panel)
                                    })
                                    .border(
                                        1.0,
                                        if selected {
                                            tint(p.accent, 0x66)
                                        } else {
                                            divider_subtle()
                                        },
                                    )
                                    .hover_fill(rgb(p.raised))
                                    .hover_border(tint(p.foreground, 0x26))
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |s: &mut RustZone| s.select_module(Some(sid)))
                                    .child(
                                        row()
                                            .items_center()
                                            .gap(10.0)
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .child(
                                                el().size(30.0, 30.0)
                                                    .radius(r_sm())
                                                    .continuous_corners()
                                                    .fill(tint(p.accent, 0x22))
                                                    .center()
                                                    .child(icon("folder", 15.0, rgb(p.accent))),
                                            )
                                            .child(
                                                text(sub.title.as_str())
                                                    .font(font_ui(13.0, 600.0))
                                                    .color(rgb(p.foreground))
                                                    .help_when_truncated(sub.title.as_str())
                                                    .truncate(),
                                            ),
                                    )
                                    .child(s.content_author_actions(
                                        crate::lecturer::Kind::Module,
                                        sid,
                                        sub.is_hidden,
                                    ))
                                    .child(
                                        row()
                                            .items_center()
                                            .gap(8.0)
                                            .child(crate::ui::count_badge(
                                                format!(
                                                    "{count} {}",
                                                    if count == 1 { "item" } else { "items" }
                                                ),
                                                selected,
                                            ))
                                            .child(icon("chevron", 14.0, rgb(p.muted))),
                                    ),
                            )
                        }
                        Entry::Topic(topic) => {
                            let tid = topic.topic_id;
                            let kind = topic.kind();
                            let (file_icon, _) = s.topic_icon(topic, &kind, 30.0);
                            let done = topic.is_completed() || s.state.is_topic_completed(tid);
                            let topic_open = Arc::clone(topic);
                            let title_note = topic.title.clone();

                            let title = display_file_title(&topic.title, &kind, topic.file());
                            let mut labels = col()
                                .grow(1.)
                                .min_w(0.)
                                .gap(2.)
                                .child(content_filename(tid, &title, &kind, topic.file(), done));
                            if searching {
                                let folder = s.course_search.folder(tid);
                                let name = folder.rsplit(" / ").next().unwrap_or(folder);
                                labels = labels.child(
                                    row()
                                        .w_full()
                                        .items_center()
                                        .gap(5.0)
                                        .help(folder.to_owned())
                                        .child(icon("folder", 11.0, rgb(p.muted)))
                                        .child(
                                            text(name)
                                                .font(font_ui(11.5, 400.0))
                                                .color(rgb(p.muted))
                                                .min_w(0.0)
                                                .truncate(),
                                        ),
                                );
                            }

                            let peek_title = title.clone();
                            let peek_kind = kind.clone();
                            let peek_sub = if searching {
                                s.course_search.folder(tid).to_owned()
                            } else {
                                s.course
                                    .as_ref()
                                    .map(|c| c.title().to_owned())
                                    .unwrap_or_default()
                            };
                            let peek_cached = s.downloads.entries.contains_key(&tid)
                                || s.content_previews.contains_key(&tid);
                            let peek_has_note = s.note_previews.contains_key(&(course_id, tid));

                            motion::interactive_row(
                                row()
                                    .key(format!("entry/topic/{tid}"))
                                    .on_hover_change(move |s: &mut RustZone, inside, tx: &mut rune::Tx| {
                                        if is_mobile {
                                            return;
                                        }
                                        let now = std::time::Instant::now();
                                        if inside {
                                            s.prefetch_candidate = Some((course_id, tid, now));
                                            if let Ok(mut hp) = s.hover_peek.lock() {
                                                let suppressed = hp
                                                    .suppressed_until
                                                    .is_some_and(|until| now < until);
                                                if !suppressed {
                                                    hp.candidate = Some((
                                                        HoverPeekTarget::Topic {
                                                            course_id,
                                                            topic_id: tid,
                                                            title: peek_title.clone(),
                                                            subtitle: peek_sub.clone(),
                                                            kind: peek_kind.clone(),
                                                            cached: peek_cached,
                                                            has_note: peek_has_note,
                                                        },
                                                        now,
                                                    ));
                                                }
                                            }
                                            tx.wake_after(std::time::Duration::from_millis(120));
                                        } else {
                                            if s.prefetch_candidate
                                                .is_some_and(|(_, t, _)| t == tid)
                                            {
                                                s.prefetch_candidate = None;
                                            }
                                            if let Ok(mut hp) = s.hover_peek.lock() {
                                                if matches!(
                                                    &hp.candidate,
                                                    Some((HoverPeekTarget::Topic { topic_id, .. }, _))
                                                        if *topic_id == tid
                                                ) {
                                                    hp.candidate = None;
                                                }
                                                if matches!(
                                                    &hp.visible,
                                                    Some(HoverPeekTarget::Topic { topic_id, .. })
                                                        if *topic_id == tid
                                                ) {
                                                    hp.visible = None;
                                                }
                                            }
                                        }
                                    })
                                    .on_secondary_press_local(crate::context_menu::topic_handler(
                                        course_id,
                                        Arc::clone(topic),
                                    ))
                                    .on_middle_press({
                                        let url = topic.url.clone();
                                        move |s: &mut RustZone, _| {
                                            if !url.is_empty() {
                                                s.open_url(&url);
                                            }
                                        }
                                    })
                                    .has_popup(rune::HasPopup::Menu)
                                    .w_full()
                                    .px(14.0)
                                    .py(11.0)
                                    .items_center()
                                    .justify_between()
                                    .gap(10.0)
                                    .radius(r_md())
                                    .continuous_corners()
                                    .fill(if selected {
                                        tint(p.accent, 0x1e)
                                    } else {
                                        rgb(p.panel)
                                    })
                                    .border(
                                        1.0,
                                        if selected {
                                            tint(p.accent, 0x66)
                                        } else {
                                            divider_subtle()
                                        },
                                    )
                                    .hover_fill(rgb(p.raised))
                                    .hover_border(tint(p.foreground, 0x26))
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |s: &mut RustZone| {
                                        s.content_pane = ContentPane::Topics;
                                        if is_mobile
                                            || !show_inspector
                                            || topic_open.hosted_video()
                                            || s.content_selected == ix
                                        {
                                            s.content_selected = ix;
                                            s.open_topic(Arc::clone(&topic_open));
                                        } else {
                                            s.content_selected = ix;
                                            s.ensure_content_preview_for_selected();
                                            s.inspector_read = None;
                                            if s.content_preview_pending.contains(&tid) {
                                                s.inspector_read = Some(tid);
                                            } else if s.content_previews.get(&tid).is_some_and(
                                                |p| !matches!(p, ContentPreview::Error(_)),
                                            ) {
                                                s.record_file_read(tid);
                                            }
                                        }
                                    })
                                    .child(
                                        row()
                                            .items_center()
                                            .gap(10.0)
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .child(file_icon)
                                            .child(labels),
                                    )
                                    .child(s.content_author_actions(
                                        crate::lecturer::Kind::Lesson,
                                        tid,
                                        topic.is_hidden,
                                    ))
                                    .child(
                                        crate::ui::quiet_icon_button(
                                            format!("topic-note/{tid}"),
                                            "file_text",
                                            "Topic notes",
                                        )
                                        .on_press(
                                            move |s: &mut RustZone| {
                                                s.open_note_editor(
                                                    course_id,
                                                    tid,
                                                    title_note.clone(),
                                                );
                                            },
                                        ),
                                    ),
                            )
                        }
                    }
                },
            ));
        }

        let search = self.course_search_bar(entries.len(), is_mobile);
        let peek_scroll = Arc::clone(&self.hover_peek);
        let list = col()
            .key("scroll/content-list")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(scroll_spec())
            .scroll_edge_fade(20.0)
            .scroll_margin(24.0)
            .on_scroll_offset(move |_: rune::ScrollPos| {
                if let Ok(mut hp) = peek_scroll.lock() {
                    hp.suppressed_until =
                        Some(std::time::Instant::now() + std::time::Duration::from_millis(220));
                    hp.candidate = None;
                    hp.visible = None;
                }
            })
            .child(list_col);
        let middle = col()
            .grow(1.)
            .min_h(0.)
            .child(content_path(index, is_mobile))
            .child(search);
        if is_mobile {
            return middle.w_full().child(self.attach_pull_to_refresh(list));
        }
        let middle = middle.w_full().h_full().min_w(0.).child(list);

        let sidebar_cell = std::cell::RefCell::new(Some(sidebar));
        let middle_cell = std::cell::RefCell::new(Some(middle));
        let sidebar_open = self.state.sidebar_open;
        let avail_h = (viewport_h - 52.0).max(240.0);

        crate::layout::render_split_tree(
            &self.state.content_layout,
            "content",
            viewport_w,
            avail_h,
            &self.pane_drag,
            |id| match id {
                "modules" => sidebar_open,
                "inspector" => show_inspector,
                _ => true,
            },
            |id| match id {
                "modules" => crate::layout::MinSize { w: 170.0, h: 150.0 },
                "topics" => crate::layout::MinSize { w: 260.0, h: 180.0 },
                "inspector" => crate::layout::MinSize { w: 280.0, h: 180.0 },
                _ => crate::layout::MinSize { w: 160.0, h: 140.0 },
            },
            |s| &mut s.state.content_layout,
            &|id, solved_w, _solved_h| match id {
                "modules" => sidebar_cell.borrow_mut().take().unwrap_or_else(el),
                "topics" => middle_cell.borrow_mut().take().unwrap_or_else(el),
                "inspector" => {
                    self.content_inspector_pane(&entries, course_id, viewport_w, solved_w)
                }
                _ => el(),
            },
        )
    }

    fn inline_assignment(
        &self,
        tid: u64,
        detail: &api::AssignmentDetail,
        instructions: Option<&Arc<crate::reader::Document>>,
        submit: &AssignmentSubmitState,
    ) -> El {
        let p = palette();
        let has_feedback =
            detail.feedback_text.is_some() || !detail.feedback_attachments.is_empty();

        let badge = |glyph: &str, value: &str, color: u32| {
            row()
                .items_center()
                .gap(5.0)
                .px(8.0)
                .py(4.0)
                .radius(r_sm())
                .fill(tint(color, 0x20))
                .child(icon(glyph, 12.5, rgb(color)))
                .child(
                    text(value.to_owned())
                        .font(font_ui(11.5, 600.0))
                        .color(rgb(color)),
                )
        };

        let mut badges =
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .flex_wrap()
                .child(if detail.submitted {
                    badge("check", "Submitted", p.green)
                } else {
                    badge("upload", "Not submitted", p.foreground)
                });
        if let Some(date) = &detail.due_date {
            badges = badges.child(badge(
                "calendar",
                &format!("Due {}", assignment_date(date)),
                p.yellow,
            ));
        }
        if let Some(score) = &detail.score {
            badges = badges.child(badge("award", &format!("Grade {score}"), p.accent));
        }
        if let Some(date) = &detail.feedback_date
            && !has_feedback
        {
            badges = badges.child(badge(
                "discussion",
                &format!("Feedback {}", assignment_date(date)),
                p.blue,
            ));
        }

        let mut body = col()
            .key(format!("inspector/assignment/{tid}"))
            .w_full()
            .gap(12.0)
            .child(badges);

        if has_feedback {
            let mut fb_hdr = row()
                .w_full()
                .items_center()
                .gap(6.0)
                .flex_wrap()
                .child(icon("discussion", 14.0, rgb(p.green)))
                .child(
                    text("Feedback")
                        .font(font_ui(13.0, 650.0))
                        .color(rgb(p.foreground)),
                );
            if let Some(date) = &detail.feedback_date {
                fb_hdr = fb_hdr.child(caption(assignment_date(date)));
            }
            let mut fb = col()
                .w_full()
                .padding(12.0)
                .gap(8.0)
                .radius(r_md())
                .continuous_corners()
                .fill(tint(p.green, 0x0c))
                .border(1.0, tint(p.green, 0x32))
                .child(fb_hdr);
            if let Some(txt) = &detail.feedback_text {
                fb = fb.child(
                    text(txt.as_str())
                        .w_full()
                        .font(font_ui(12.5, 400.0).lh(18.5))
                        .color(rgb(p.foreground))
                        .wrap()
                        .selectable(true),
                );
            }
            if !detail.feedback_attachments.is_empty() {
                let mut atts = col().w_full().gap(5.0);
                for (ix, att) in detail.feedback_attachments.iter().enumerate() {
                    let name = att.name.clone();
                    let url = att.url.clone();
                    atts = atts.child(motion::interactive(
                        row()
                            .key(format!("inspector/assign-fb/{tid}/{ix}"))
                            .w_full()
                            .px(10.0)
                            .py(7.0)
                            .items_center()
                            .gap(8.0)
                            .radius(r_sm())
                            .continuous_corners()
                            .fill(rgb(p.panel))
                            .border(1.0, tint(p.green, 0x32))
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| {
                                s.open_assignment_file(name.clone(), url.clone(), false);
                            })
                            .child(icon("file_text", 13.5, rgb(p.green)))
                            .child(
                                text(breakable_name(&att.name))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .font(font_ui(12.5, 500.0))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            ),
                    ));
                }
                fb = fb.child(atts);
            }
            body = body.child(fb);
        }

        if !detail.rubrics.is_empty() {
            let mut rubrics = col().w_full().gap(6.0);
            for report in &detail.rubrics {
                let mut hdr = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(
                        text(report.name.as_str())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(font_ui(12.5, 600.0))
                            .color(rgb(p.foreground))
                            .wrap(),
                    );
                if !report.overall.trim().is_empty() {
                    hdr = hdr.child(pill(report.overall.trim(), p.accent));
                }
                let mut card = col()
                    .w_full()
                    .padding(12.0)
                    .gap(4.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(hdr);
                if !report.rows.is_empty() {
                    let n = report.rows.len();
                    card = card.child(caption(format!(
                        "{n} {} — click Open to view full rubric",
                        if n == 1 { "criterion" } else { "criteria" }
                    )));
                }
                rubrics = rubrics.child(card);
            }
            body = body.child(rubrics);
        }

        if let Some(doc) = instructions {
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(10.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(caption("Instructions"))
                    .child(h_divider())
                    .child(self.render_doc_blocks(doc, 13.0)),
            );
        } else if !detail.instructions_text.trim().is_empty() {
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(8.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(caption("Instructions"))
                    .child(
                        text(detail.instructions_text.trim())
                            .w_full()
                            .font(font_ui(12.5, 400.0).lh(19.0))
                            .color(rgb(p.foreground))
                            .wrap()
                            .selectable(true),
                    ),
            );
        }

        let info_fields: Vec<(&str, &str)> = [
            ("Submission type", detail.submission_type.trim()),
            ("Allowed files", detail.allowed_files.trim()),
            ("Submissions", detail.submissions_rule.trim()),
        ]
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .collect();
        if !info_fields.is_empty() {
            let mut card = col()
                .w_full()
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .clip_rounded(r_md());
            for (ix, (label, value)) in info_fields.into_iter().enumerate() {
                let mut r = row()
                    .w_full()
                    .flex_wrap()
                    .px(12.0)
                    .py(9.0)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(text(label).font(font_ui(12.0, 400.0)).color(rgb(p.muted)))
                    .child(
                        text(value)
                            .font(font_ui(12.0, 600.0))
                            .color(rgb(p.foreground))
                            .wrap(),
                    );
                if ix > 0 {
                    r = r.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                }
                card = card.child(r);
            }
            body = body.child(card);
        }

        // Submission card (drop zone, file picker, attached files, comment, submit)
        let drop_zone = motion::interactive(
            col()
                .key(format!("inspector/assign-choose/{tid}"))
                .w_full()
                .py(16.0)
                .px(12.0)
                .center()
                .gap(5.0)
                .radius(r_md())
                .continuous_corners()
                .fill(if submit.drop_hover {
                    tint(p.accent, 0x20)
                } else {
                    tint(p.foreground, 0x06)
                })
                .border(
                    1.0,
                    if submit.drop_hover {
                        rgb(p.accent)
                    } else {
                        divider_color()
                    },
                )
                .hover_fill(tint(p.accent, 0x10))
                .hover_border(tint(p.accent, 0x44))
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                    s.pick_inspector_assignment_files(tid, tx);
                })
                .child(icon("upload", 18.0, rgb(p.accent)))
                .child(
                    text(if submit.drop_hover {
                        "Drop files to attach"
                    } else if submit.selected_files.is_empty() {
                        "Choose files"
                    } else {
                        "Add more files"
                    })
                    .font(font_ui(13.0, 600.0))
                    .color(rgb(p.foreground)),
                )
                .child(
                    caption(if cfg!(target_os = "macos") {
                        "Drag files here or press Command+V to paste"
                    } else {
                        "Drag files here or press Ctrl+V to paste"
                    })
                    .wrap(),
                ),
        );

        let mut sub_card = col()
            .key(format!("inspector/assign-form/{tid}"))
            .w_full()
            .padding(12.0)
            .gap(10.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .child(
                text(if detail.submitted {
                    "New submission"
                } else {
                    "Your submission"
                })
                .font(font_ui(13.5, 650.0))
                .color(rgb(p.foreground)),
            )
            .child(drop_zone);

        if !submit.selected_files.is_empty() {
            let mut files_col = col().w_full().gap(5.0);
            for (ix, path) in submit.selected_files.iter().enumerate() {
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_owned();
                files_col = files_col.child(
                    row()
                        .key(format!("inspector/assign-file/{tid}/{ix}"))
                        .on_secondary_press_local(crate::context_menu::local_file_handler(
                            path.clone(),
                        ))
                        .has_popup(rune::HasPopup::Menu)
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.raised))
                        .child(
                            text(breakable_name(&fname))
                                .font(font_ui(12.5, 500.0))
                                .color(rgb(p.foreground))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(
                            icon_button(
                                format!("inspector/assign-rm/{tid}/{ix}"),
                                "trash",
                                "Remove",
                            )
                            .on_press(move |s: &mut RustZone| {
                                if let Some(ContentPreview::Assignment { submit, .. }) =
                                    s.content_previews.get_mut(&tid)
                                    && ix < submit.selected_files.len()
                                {
                                    submit.selected_files.remove(ix);
                                }
                            }),
                        ),
                );
            }
            sub_card = sub_card.child(files_col);
        }

        sub_card = sub_card
            .child(
                el().w_full()
                    .min_h(56.0)
                    .padding(10.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.background))
                    .border(1.0, divider_subtle())
                    .child(
                        text_input(&self.assignment_comment_edit, font_ui(12.5, 400.0))
                            .key(format!("inspector/assign-comment/{tid}"))
                            .label("Submission comment")
                            .w_full()
                            .color(rgb(p.foreground))
                            .placeholder("Optional comment…", rgb(p.muted))
                            .on_edit(move |s: &mut RustZone| {
                                if s.inspector_comment_topic != Some(tid) {
                                    s.assignment_comment_edit.clear();
                                    s.inspector_comment_topic = Some(tid);
                                }
                                &mut s.assignment_comment_edit
                            }),
                    ),
            )
            .child(
                button_accent(
                    format!("inspector/assign-submit/{tid}"),
                    if submit.submitting {
                        "Submitting…"
                    } else {
                        "Submit"
                    },
                )
                .w_full()
                .justify_center()
                .py(9.0)
                .on_press(move |s: &mut RustZone| s.submit_inspector_assignment_work(tid)),
            );
        if let Some(ok) = &submit.success {
            sub_card = sub_card.child(pill(ok.clone(), p.green));
        } else if let Some(err) = &submit.error {
            sub_card = sub_card.child(pill(err.clone(), p.red));
        }

        let comment_empty = self.inspector_comment_topic != Some(tid)
            || self.assignment_comment_edit.text.is_empty();
        let collapsed = detail.submitted
            && !submit.show_submission_form
            && submit.selected_files.is_empty()
            && !submit.submitting
            && submit.success.is_none()
            && submit.error.is_none()
            && comment_empty;
        if !collapsed || submit.drop_hover {
            body = body.child(sub_card);
        }

        if detail.submitted || !detail.submissions.is_empty() {
            let course_id = detail.course_id;
            let folder_id = detail.id;
            let mut sub_hdr = row()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(8.0)
                .child(
                    text(if detail.submissions.is_empty() {
                        "SUBMISSIONS".to_owned()
                    } else {
                        format!("SUBMISSIONS ({})", detail.submissions.len())
                    })
                    .font(font_ui(11.0, 700.0))
                    .color(rgb(p.muted)),
                );
            if collapsed {
                sub_hdr = sub_hdr.child(
                    button_icon_accent(
                        format!("inspector/assign-show-form/{tid}"),
                        "upload",
                        "New submission",
                    )
                    .h(30.0)
                    .px(10.0)
                    .justify_center()
                    .on_press(move |s: &mut RustZone| {
                        if let Some(ContentPreview::Assignment { submit, .. }) =
                            s.content_previews.get_mut(&tid)
                        {
                            submit.show_submission_form = true;
                        }
                    }),
                );
            }
            let mut history: Vec<_> = detail.submissions.iter().enumerate().collect();
            let dated = history.iter().all(|(_, sub)| {
                sub.submission_date
                    .as_deref()
                    .and_then(api::parse_iso_unix)
                    .is_some()
            });
            history.sort_by_cached_key(|(_, sub)| {
                let timestamp = if dated {
                    sub.submission_date.as_deref().and_then(api::parse_iso_unix)
                } else {
                    None
                };
                std::cmp::Reverse((timestamp, sub.id))
            });

            let mut subs = col()
                .w_full()
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .clip_rounded(r_md());
            for (pos, (s_ix, sub)) in history.into_iter().enumerate() {
                let sub_id = sub.id;
                let mut item = col().w_full().px(12.0).py(9.0).gap(6.0);
                if pos > 0 {
                    item = item.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                }
                if let Some(date) = &sub.submission_date {
                    let mut hdr = row()
                        .w_full()
                        .items_center()
                        .gap(6.0)
                        .flex_wrap()
                        .child(caption(assignment_date(date)));
                    if pos == 0 {
                        hdr = hdr.child(pill("Latest", p.accent));
                    }
                    item = item.child(hdr);
                }
                if !sub.comment_text.trim().is_empty() {
                    item = item.child(
                        text(sub.comment_text.trim())
                            .w_full()
                            .font(font_ui(12.0, 400.0))
                            .color(rgb(p.muted))
                            .wrap()
                            .selectable(true),
                    );
                }
                for (f_ix, file) in sub.files.iter().enumerate() {
                    let fid = file.file_id;
                    let name_open = file.file_name.clone();
                    let name_dl = file.file_name.clone();
                    let url_open = file.download_url.clone();
                    let url_dl = file.download_url.clone();
                    let mut file_row = row()
                        .key(format!("inspector/assign-sub/{tid}/{s_ix}/{f_ix}"))
                        .on_secondary_press_local(crate::context_menu::submission_handler(
                            file.file_name.clone(),
                            file.download_url.clone(),
                            [course_id, folder_id, sub_id, fid],
                        ))
                        .has_popup(rune::HasPopup::Menu)
                        .w_full()
                        .px(8.0)
                        .py(6.0)
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.raised))
                        .hover_fill(tint(p.accent, 0x16))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| {
                            if let Some(url) = &url_open {
                                s.open_assignment_file(name_open.clone(), url.clone(), false);
                            } else {
                                s.open_submission_file(
                                    course_id,
                                    folder_id,
                                    sub_id,
                                    fid,
                                    name_open.clone(),
                                    false,
                                );
                            }
                        })
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .items_center()
                                .gap(6.0)
                                .child(icon("file_text", 13.0, rgb(p.accent)))
                                .child(
                                    text(breakable_name(&file.file_name))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .font(font_ui(12.5, 500.0))
                                        .color(rgb(p.foreground))
                                        .wrap(),
                                ),
                        );
                    let mut right = row().items_center().gap(4.0);
                    if file.size > 0 {
                        right = right.child(caption(cache::format_bytes(file.size)));
                    }
                    right = right.child(
                        icon_button(
                            format!("inspector/assign-sub-dl/{tid}/{s_ix}/{f_ix}"),
                            "download",
                            "Download to Downloads",
                        )
                        .on_press(move |s: &mut RustZone| {
                            if let Some(url) = &url_dl {
                                s.open_assignment_file(name_dl.clone(), url.clone(), true);
                            } else {
                                s.open_submission_file(
                                    course_id,
                                    folder_id,
                                    sub_id,
                                    fid,
                                    name_dl.clone(),
                                    true,
                                );
                            }
                        }),
                    );
                    file_row = file_row.child(right);
                    item = item.child(motion::interactive(file_row));
                    if let Some(info) = &file.turnitin {
                        let mut reports = row().w_full().items_center().flex_wrap().gap(6.0).child(
                            text("Turnitin")
                                .font(font_ui(11.5, 600.0))
                                .color(rgb(p.muted)),
                        );
                        if let Some(score) = info.similarity {
                            reports = reports.child(pill(format!("{score}% similarity"), p.blue));
                        } else if info.pending {
                            reports = reports.child(pill("Pending", p.muted));
                        }
                        item = item.child(reports);
                    }
                }
                subs = subs.child(item);
            }
            let mut section = col().w_full().gap(6.0).child(sub_hdr);
            if !detail.submissions.is_empty() {
                section = section.child(subs);
            }
            body = body.child(section);
        }

        body
    }

    fn inline_quiz(&self, tid: u64, s: &QuizSummary) -> El {
        let p = palette();
        let time_str = s
            .time_limit_minutes
            .map(|m| format!("{m} min"))
            .unwrap_or_else(|| "Unlimited".into());
        let attempts_str = if s.unlimited_attempts {
            format!("{} / ∞", s.completed_attempts)
        } else {
            format!(
                "{} / {}",
                s.completed_attempts,
                s.attempts_allowed.unwrap_or(1)
            )
        };
        let due_str = s.due_date.as_deref().map(assignment_date);

        let status_pill = if s.in_progress_attempt_id.is_some() {
            pill("In progress", p.yellow)
        } else {
            match s.availability {
                QuizAvailability::Open => pill("Ready", p.green),
                QuizAvailability::NotYetOpen => pill("Opens later", p.yellow),
                QuizAvailability::Closed => pill("Closed", p.red),
                QuizAvailability::Inactive => pill("Unavailable", p.muted),
                QuizAvailability::NoAttemptsLeft => pill("Completed", p.muted),
            }
        };

        let mut badges = row()
            .w_full()
            .items_center()
            .gap(6.0)
            .flex_wrap()
            .child(status_pill);
        if s.retake_incorrect_only {
            badges = badges.child(pill("Retake incorrect only", p.yellow));
        }
        if s.requires_password {
            badges = badges.child(pill("Password required", p.red));
        }
        if let Some(grade) = &s.overall_grade {
            badges = badges.child(
                row()
                    .items_center()
                    .gap(5.0)
                    .px(8.0)
                    .py(4.0)
                    .radius(r_sm())
                    .fill(tint(p.accent, 0x20))
                    .child(icon("award", 12.5, rgb(p.accent)))
                    .child(
                        text(format!("Grade {grade}"))
                            .font(font_ui(11.5, 600.0))
                            .color(rgb(p.accent)),
                    ),
            );
        }

        let info_row = |label: &str, value: String, top_border: bool| {
            let mut r = row()
                .w_full()
                .flex_wrap()
                .px(12.0)
                .py(9.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text(label).font(font_ui(12.0, 400.0)).color(rgb(p.muted)))
                .child(
                    text(value)
                        .font(font_ui(12.0, 600.0))
                        .color(rgb(p.foreground))
                        .wrap(),
                );
            if top_border {
                r = r.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
            }
            r
        };

        let mut meta_card = col()
            .w_full()
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .clip_rounded(r_md())
            .child(info_row("Time limit", time_str, false))
            .child(info_row("Attempts", attempts_str, true));
        if let Some(due) = due_str {
            meta_card = meta_card.child(info_row("Due", due, true));
        }
        if let Some(n) = s.retake_questions_count {
            meta_card = meta_card.child(info_row("Questions to answer", n.to_string(), true));
        }
        if matches!(
            s.availability,
            QuizAvailability::NotYetOpen | QuizAvailability::Closed
        ) {
            let avail = match (s.start_date.as_deref(), s.end_date.as_deref()) {
                (Some(start), _) if s.availability == QuizAvailability::NotYetOpen => {
                    format!("Opens {}", assignment_date(start))
                }
                (_, Some(end)) => format!("Closed {}", assignment_date(end)),
                _ => String::new(),
            };
            if !avail.is_empty() {
                meta_card = meta_card.child(info_row("Availability", avail, true));
            }
        }

        let mut body = col()
            .key(format!("inspector/quiz/{tid}"))
            .w_full()
            .gap(12.0)
            .child(badges)
            .child(meta_card);

        let desc = s.description.trim();
        let instr = s.instructions.trim();
        if !desc.is_empty() && desc != instr {
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(caption("Description"))
                    .child(
                        text(desc)
                            .w_full()
                            .font(font_ui(12.5, 400.0).lh(19.0))
                            .color(rgb(p.foreground))
                            .wrap()
                            .selectable(true),
                    ),
            );
        }
        if !instr.is_empty() {
            body = body.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(6.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(caption("Instructions"))
                    .child(
                        text(instr)
                            .w_full()
                            .font(font_ui(12.5, 400.0).lh(19.0))
                            .color(rgb(p.foreground))
                            .wrap()
                            .selectable(true),
                    ),
            );
        }

        if !s.attempts.is_empty() {
            let mut att_hdr = row()
                .w_full()
                .px(2.0)
                .items_center()
                .justify_between()
                .child(
                    text("ATTEMPTS")
                        .font(font_ui(11.0, 700.0))
                        .color(rgb(p.muted)),
                );
            if let Some(overall) = &s.overall_grade {
                att_hdr = att_hdr.child(
                    text(overall.as_str())
                        .font(font_ui(11.5, 700.0))
                        .color(rgb(p.accent)),
                );
            }
            let mut att_card = col()
                .w_full()
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .clip_rounded(r_md());
            let (course_id, quiz_id) = (s.course_id, s.quiz_id);
            for (ix, att) in s.attempts.iter().enumerate() {
                let ai = att.attempt_id;
                let in_prog = att.in_progress;
                let mut att_row = row()
                    .key(format!("inspector/quiz-attempt/{tid}/{ai}"))
                    .w_full()
                    .px(12.0)
                    .py(9.0)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| {
                        if in_prog {
                            s.open_quiz(course_id, quiz_id);
                        } else {
                            s.open_quiz_view(course_id, quiz_id, Some(ai));
                        }
                    })
                    .child(
                        text(att.label.as_str())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(font_ui(12.5, 500.0))
                            .color(rgb(p.foreground))
                            .wrap(),
                    )
                    .child(if in_prog {
                        pill("In progress", p.yellow)
                    } else if !att.score.is_empty() {
                        pill(att.score.as_str(), p.green)
                    } else {
                        caption("View")
                    });
                if ix > 0 {
                    att_row = att_row.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                }
                att_card = att_card.child(att_row);
            }
            body = body.child(col().w_full().gap(6.0).child(att_hdr).child(att_card));
        }

        body
    }

    fn inline_archive(&self, tid: u64, listing: &preview::archive::Listing) -> El {
        use preview::archive::Entry;
        let count = listing.files;
        let summary = row()
            .w_full()
            .items_center()
            .justify_between()
            .child(caption(format!(
                "{count} {}",
                if count == 1 { "file" } else { "files" }
            )))
            .child(caption(cache::format_bytes(listing.bytes)));
        let list = self.windowed_rows(
            col().w_full(),
            format!("archive/{tid}"),
            (0..listing.rows.len()).collect(),
            34.,
            move |_, ix, _| format!("archive/{tid}/{ix}"),
            move |s, ix, _| {
                let Some(ContentPreview::Archive(listing)) = s.content_previews.get(&tid) else {
                    return el();
                };
                let Some(entry) = listing.rows.get(ix) else {
                    return el();
                };
                let p = palette();
                let line = row()
                    .key(format!("archive/{tid}/{ix}"))
                    .w_full()
                    .h(34.)
                    .gap(8.)
                    .items_center();
                match entry {
                    Entry::Folder(path) => line
                        .help(path.clone())
                        .child(icon("folder", 15., rgb(p.accent)))
                        .child(
                            text(path.as_str())
                                .font(font_ui(12., 600.))
                                .color(rgb(p.foreground))
                                .min_w(0.)
                                .truncate(),
                        ),
                    Entry::File { name, size, .. } => {
                        let kind = name
                            .rsplit_once('.')
                            .map_or(String::new(), |(_, ext)| ext.to_ascii_uppercase());
                        let (glyph, color) = super::kind_icon_and_color(&kind);
                        line.help(name.clone())
                            .child(icon(glyph, 15., rgb(color)))
                            .child(
                                text(name.as_str())
                                    .font(font_ui(12., 400.))
                                    .color(rgb(p.foreground))
                                    .grow(1.)
                                    .min_w(0.)
                                    .truncate(),
                            )
                            .child(caption(cache::format_bytes(*size)).shrink_by(0.))
                    }
                }
            },
        );
        col().w_full().gap(6.).child(summary).child(list)
    }

    fn content_inspector_pane(
        &self,
        entries: &[Entry],
        course_id: u64,
        viewport_w: f32,
        pane_width: f32,
    ) -> El {
        let p = palette();
        let Some(entry) = entries.get(self.content_selected) else {
            return col()
                .key("content/inspector")
                .w_full()
                .h_full()
                .min_w(0.0)
                .min_h(0.0)
                .fill(rgb(p.panel));
        };

        let mut pane = col()
            .key("content/inspector")
            .w_full()
            .h_full()
            .min_w(0.0)
            .min_h(0.0)
            .fill(rgb(p.panel))
            .on_press(|s: &mut RustZone| {
                s.content_pane = ContentPane::Inspector;
            });

        match entry {
            Entry::Module(m) => {
                let mid = m.module_id;
                let open = button_accent("inspector/open-mod", "Open module")
                    .shrink_by(0.)
                    .on_press(move |s: &mut RustZone| s.select_module(Some(mid)));
                let header = row()
                    .w_full()
                    .items_center()
                    .gap(12.)
                    .child(pane_icon(
                        "inspector",
                        "Preview",
                        el().size(38., 38.)
                            .shrink_by(0.)
                            .radius(r_md())
                            .fill(tint(p.accent, 0x20))
                            .center()
                            .child(icon("folder_open", 20., rgb(p.accent))),
                    ))
                    .child(
                        text(breakable_name(&m.title))
                            .font(font_ui(16., 650.))
                            .color(rgb(p.foreground))
                            .grow(1.)
                            .min_w(0.)
                            .wrap(),
                    )
                    .child(open);
                let mut body = col()
                    .key(format!("inspector/module/{mid}"))
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .scroll(scroll_spec())
                    .child(header.px(20.).py(16.))
                    .child(h_divider());
                if let Some(module) = self
                    .toc
                    .as_ref()
                    .and_then(|toc| toc.modules.iter().find_map(|m| m.find(mid)))
                {
                    const LIMIT: usize = 10;
                    let mut contents = col().w_full().padding(12.).gap(2.);
                    if module.modules.is_empty() && module.topics.is_empty() {
                        contents = contents.child(caption("This module is empty"));
                    }
                    let line = |key: String, title: &str, glyph: El| {
                        row()
                            .key(key)
                            .role("button")
                            .focusable(true)
                            .label(title)
                            .help(title)
                            .w_full()
                            .h(44.)
                            .px(8.)
                            .gap(10.)
                            .items_center()
                            .radius(r_sm())
                            .cursor(Cursor::Pointer)
                            .hover_fill(rgb(p.raised))
                            .child(el().size(24., 24.).shrink_by(0.).center().child(glyph))
                            .child(
                                text(title)
                                    .font(font_ui(12.5, 500.))
                                    .color(rgb(p.foreground))
                                    .grow(1.)
                                    .min_w(0.)
                                    .truncate(),
                            )
                    };
                    for child in module.modules.iter().take(LIMIT) {
                        let id = child.module_id;
                        contents = contents.child(
                            line(
                                format!("inspector/folder/{id}"),
                                &child.title,
                                icon("folder", 17., rgb(p.accent)),
                            )
                            .child(icon("chevron", 13., rgb(p.muted)))
                            .on_press(move |s: &mut RustZone| s.select_module(Some(id))),
                        );
                    }
                    for topic in module
                        .topics
                        .iter()
                        .take(LIMIT.saturating_sub(module.modules.len()))
                    {
                        let id = topic.topic_id;
                        let kind = topic.kind();
                        let title = display_file_title(&topic.title, &kind, topic.file());
                        let (glyph, _) = self.topic_icon(topic, &kind, 24.);
                        let mut item = line(format!("inspector/topic/{id}"), &title, glyph);
                        if topic.is_completed() || self.state.completed_topics.contains(&id) {
                            item = item.child(icon("check", 14., rgb(p.green)));
                        }
                        let topic = Arc::new(topic.clone());
                        contents = contents.child(
                            item.on_press(move |s: &mut RustZone| s.open_topic(topic.clone())),
                        );
                    }
                    body = body.child(contents.pb(104.));
                }
                pane = pane.child(body);
            }
            Entry::Topic(topic) => {
                let tid = topic.topic_id;
                let kind = topic.kind();
                let (file_icon, _) = self.topic_icon(topic, &kind, 34.0);
                let topic_open = Arc::clone(topic);
                let topic_dl = Arc::clone(topic);
                let title_note = topic.title.clone();
                let rev = cache::topic_revision(topic);
                let cached_path = self.downloads.get_recorded(tid, &rev);
                let note_preview = self
                    .note_previews
                    .get(&(course_id, tid))
                    .cloned()
                    .flatten()
                    .unwrap_or_default();

                let topic_open_page = Arc::clone(topic);
                let mut icon_tools = row().items_center().gap(2.0).child(
                    icon_button("inspector/note", "file_text", "Notes").on_press(
                        move |s: &mut RustZone| {
                            s.open_note_editor(course_id, tid, title_note.clone());
                        },
                    ),
                );
                if topic.file() {
                    let is_cached = cached_path.is_some();
                    icon_tools = icon_tools.child(
                        icon_button(
                            "inspector/dl",
                            if is_cached { "folder_open" } else { "download" },
                            if is_cached {
                                "Show in folder"
                            } else {
                                "Download file"
                            },
                        )
                        .on_press(move |s: &mut RustZone| {
                            s.resource(Arc::clone(&topic_dl), false, is_cached);
                        }),
                    );
                }
                let is_pinned = self.state.is_topic_pinned(course_id, tid);
                icon_tools = icon_tools.child(
                    icon_control(
                        "inspector/pin",
                        if is_pinned {
                            "Unpin from dashboard"
                        } else {
                            "Pin to dashboard"
                        },
                        icon(
                            if is_pinned { "star_filled" } else { "star" },
                            16.0,
                            if is_pinned {
                                rgb(p.yellow)
                            } else {
                                rgb(p.foreground)
                            },
                        ),
                    )
                    .on_press(move |s: &mut RustZone| s.toggle_pin_topic_ui(course_id, tid)),
                );
                if let Some(ContentPreview::Html(doc)) = self.content_previews.get(&tid)
                    && doc.interactive
                    && let Some(local_path) = doc.local_path.clone()
                {
                    let fallback_url = doc.base.to_string();
                    icon_tools = icon_tools.child(
                        icon_button(
                            "inspector/open-interactive",
                            "play",
                            "Open interactive page in browser window",
                        )
                        .on_press(move |s: &mut RustZone| {
                            if let Err(err) = crate::platform::open_html_app(
                                Some(local_path.as_path()),
                                &fallback_url,
                            ) {
                                s.push_toast(format!("Could not open page: {err}"));
                            }
                        }),
                    );
                }
                if let Some(path) = cached_path.map(std::path::Path::to_owned) {
                    let copy_topic = topic.clone();
                    icon_tools = icon_tools.child(
                        icon_button("inspector/copy", "copy", "Yank file to clipboard (y)")
                            .on_press(move |s: &mut RustZone| {
                                s.yank_topic_path(&path, &copy_topic);
                            }),
                    );
                }

                let open = button_accent("inspector/open", "Open")
                    .h(34.)
                    .px(12.)
                    .radius(17.)
                    .justify_center()
                    .child(icon("open", 14.0, contrast_text(p.accent)))
                    .on_press(move |s: &mut RustZone| s.open_topic(Arc::clone(&topic_open)));
                let (fill, rim, shadow) = glass_tokens();
                let mut toolbar = row()
                    .key("inspector/toolbar")
                    .h(46.)
                    .px(6.)
                    .items_center()
                    .gap(6.)
                    .radius(23.)
                    .continuous_corners()
                    .fill(fill)
                    .border(1., rim)
                    .shadow(6., 18., shadow)
                    .child(open)
                    .child(icon_tools);
                if let Some(ContentPreview::Pages { label, aspects, .. }) =
                    self.content_previews.get(&tid)
                {
                    let total = aspects.len();
                    toolbar = toolbar
                        .child(el().w(1.).h(18.).fill(divider_color()))
                        .child(
                            el().px(7.).center().child(
                                text(format!("{total} / {total}"))
                                    .key("inspector/page-count")
                                    .font(crate::ui::font_mono(12., 600.))
                                    .align(rune::Align::Center)
                                    .color(rgb(p.foreground))
                                    .live_text(label),
                            ),
                        );
                }
                // Clear the centered course navigation on narrower desktop windows.
                let nav_width = if self.has_teaching_access(course_id) {
                    612.
                } else {
                    504.
                };
                let bottom = if viewport_w - pane_width - nav_width < 380. {
                    94.
                } else {
                    20.
                };
                let actions = row()
                    .pin(Some(0.), None, Some(0.), Some(bottom))
                    .justify_center()
                    .child(toolbar);

                let title = display_file_title(&topic.title, &kind, topic.file());
                let mut inner = col()
                    .w_full()
                    .px(18.0)
                    .pt(18.0)
                    .pb(bottom + 64.)
                    .gap(12.0)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(10.0)
                            .child(pane_icon("inspector", "Preview", file_icon))
                            .child(
                                text(breakable_name(&title))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .font(font_ui(13.5, 600.0))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            ),
                    )
                    .child(h_divider());

                if !note_preview.trim().is_empty() {
                    inner = inner.child(
                        col()
                            .w_full()
                            .padding(10.0)
                            .gap(4.0)
                            .radius(r_sm())
                            .fill(tint(p.accent, 0x12))
                            .border(1.0, tint(p.accent, 0x33))
                            .child(caption("Your notes"))
                            .child(
                                text(note_preview)
                                    .font(font_ui(12.0, 400.0))
                                    .color(rgb(p.foreground))
                                    .max_lines(5),
                            ),
                    );
                }

                if let Some(prev) = self.content_previews.get(&tid) {
                    match prev {
                        ContentPreview::Html(doc) => {
                            inner = inner.child(self.render_doc_blocks(doc, 14.0));
                        }
                        ContentPreview::Archive(listing) => {
                            inner = inner.child(self.inline_archive(tid, listing));
                        }
                        ContentPreview::Pages {
                            aspects,
                            pages,
                            window,
                            label,
                            loading_more,
                            ..
                        } => {
                            let mut height = 0.0;
                            let bottoms: Vec<_> = aspects
                                .iter()
                                .map(|aspect| {
                                    height += pane_width * aspect + PAGE_GAP;
                                    height
                                })
                                .collect();
                            let total = bottoms.len();
                            let mut stack = col().w_full().items_center().shrink_by(0.0);
                            let mut top = if window.start == 0 {
                                0.0
                            } else {
                                bottoms[window.start - 1]
                            };
                            if top > 0.0 {
                                stack = stack.child(el().h(top));
                            }
                            for ix in window.clone() {
                                let open = Arc::clone(&topic_open_page);
                                let page = el()
                                    .key(format!("inline-pdf/{tid}/{ix}"))
                                    .w_full()
                                    .h(bottoms[ix] - top - PAGE_GAP)
                                    .shrink_by(0.)
                                    .center()
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |s: &mut RustZone| {
                                        s.open_topic(Arc::clone(&open))
                                    });
                                let page = match pages.get(&ix) {
                                    Some(Some(px)) => {
                                        page.fill(rgb(0xffffff)).pixels_fit(px, SurfaceFit::Fit)
                                    }
                                    Some(None) => page.child(caption("Page unavailable")),
                                    None => page.child(caption("Rendering…")),
                                };
                                stack = stack.child(page).child(el().h(PAGE_GAP));
                                top = bottoms[ix];
                            }
                            if top < height {
                                stack = stack.child(el().h(height - top));
                            }
                            let tx = self.tx_msg.clone();
                            let wake = self.waker.clone();
                            let generation = self.content_preview_gen.load(Ordering::Relaxed);
                            let current = window.clone();
                            let busy = *loading_more;
                            let counter = label.clone();
                            let scroll = col()
                                .key(format!("scroll/content-preview/{tid}"))
                                .w_full()
                                .grow(1.0)
                                .min_h(0.0)
                                .scroll(scroll_spec())
                                .on_scroll_offset(move |pos: rune::ScrollPos| {
                                    let y = pos.offset[1];
                                    let h = pos.viewport[1];
                                    let ix = preview::compute_page_indicator(y, h, 0.0, &bottoms);
                                    counter.set(format!("{} / {total}", ix + 1));
                                    let (_, (start, end)) =
                                        preview::compute_visible_and_desired_range(y, h, &bottoms);
                                    if !busy && current != (start..end) {
                                        let _ = tx.try_send(AppMsg::ContentPreviewWindow {
                                            topic_id: tid,
                                            generation,
                                            window: start..end,
                                        });
                                        if let Some(w) = &wake {
                                            w();
                                        }
                                    }
                                })
                                .child(stack.pb(bottom + 64.));
                            return pane
                                .child(inner.pb(0.).shrink_by(0.))
                                .child(scroll)
                                .child(actions);
                        }
                        ContentPreview::Workbook(office::NativeOfficeDoc::Workbook(sheets)) => {
                            inner = inner.child(
                                row()
                                    .items_center()
                                    .gap(6.0)
                                    .child(icon("file-sheet", 13.5, rgb(p.green)))
                                    .child(caption(format!("{} sheets", sheets.len()))),
                            );
                        }
                        ContentPreview::Source(source) => {
                            inner = inner.child(super::preview::source_view(
                                source,
                                &topic.title,
                                &kind,
                                true,
                            ));
                            if source.truncated {
                                inner = inner.child(caption("Showing the first 512 KiB."));
                            }
                        }
                        ContentPreview::Assignment {
                            detail,
                            instructions,
                            submit,
                        } => {
                            inner = inner.child(self.inline_assignment(
                                tid,
                                detail,
                                instructions.as_ref(),
                                submit,
                            ));
                        }
                        ContentPreview::Quiz(summary) => {
                            inner = inner.child(self.inline_quiz(tid, summary));
                        }
                        ContentPreview::Error(e) => {
                            inner = inner.child(caption(format!("Preview error: {e}")));
                        }
                    }
                } else if self.content_preview_pending.contains(&tid) {
                    let prog = self.content_preview_progress.get(&tid);
                    let label = prog
                        .map(|pr| pr.label.as_str())
                        .unwrap_or("Preparing preview…");
                    let detail = prog.and_then(|pr| pr.detail.as_deref());
                    let frac = prog.and_then(|pr| pr.fraction);
                    let loading_body = match topic.assessment_key() {
                        Some((api::DeadlineKind::Quiz, _)) => crate::ui::assessment_loading_state(
                            "inspector/loading-quiz",
                            label,
                            prog,
                        ),
                        Some((api::DeadlineKind::Assignment, _)) => {
                            crate::ui::assessment_loading_state(
                                "inspector/loading-assignment",
                                label,
                                prog,
                            )
                        }
                        _ => progress_card(
                            format!("inspector-prog/{tid}"),
                            label,
                            detail,
                            frac,
                            Some(self.loading_art(&topic.kind())),
                            false,
                        )
                        .pb(bottom + 48.0),
                    };
                    return pane
                        .child(inner.pb(0.).shrink_by(0.))
                        .child(loading_body)
                        .child(actions);
                } else if topic.is_locked {
                    inner = inner.child(caption("This item is locked."));
                } else if topic.assessment_key().is_some() {
                    inner = inner.child(caption(if self.client.is_none() {
                        "Offline — sign in to preview."
                    } else {
                        "Click Open to view full content."
                    }));
                } else if let Some(url) = topic.learning_tool_url() {
                    inner = inner.child(crate::reader_ui::reader_embed_card(
                        format!("inspector/tool/{tid}"),
                        &url,
                        &topic.title,
                    ));
                } else if preview::is_previewable(&kind) || office::is_native_office(&kind) {
                    inner = inner.child(caption(if self.client.is_none() {
                        "Offline — not cached locally."
                    } else {
                        "Click Open to view full content."
                    }));
                } else {
                    inner = inner.child(caption("Click Open to view full content."));
                }

                let scroll_col = col()
                    .key(format!("scroll/content-preview/{tid}"))
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(scroll_spec());
                pane = pane.child(scroll_col.child(inner)).child(actions);
                if matches!(
                    self.content_previews.get(&tid),
                    Some(ContentPreview::Assignment { submit, .. }) if !submit.submitting
                ) && !self.palette_open
                    && !self.settings_modal
                    && !self.cookie_modal
                    && !self.help_open
                    && self.note_editor.is_none()
                    && self.context_menu.is_none()
                {
                    pane = pane
                        .on_drop_file_handles(move |s: &mut RustZone, handles, _| {
                            s.add_inspector_assignment_files(tid, handles.to_vec());
                        })
                        .on_drop_hover_within(move |s: &mut RustZone, active, _| {
                            if let Some(ContentPreview::Assignment { submit, .. }) =
                                s.content_previews.get_mut(&tid)
                            {
                                submit.drop_hover = active;
                            }
                        });
                }
            }
        }
        pane
    }
}

#[test]
fn long_content_names_keep_the_extension_and_zip_has_native_rows() {
    use preview::archive::{Entry as Member, Listing};
    for width in [360., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 800.), 1.);
        rt.update(|s, tx| {
            s.open_course(s.courses[0].clone());
            s.set_course_tab(crate::CourseTab::Content);
            let topic = &mut Arc::make_mut(s.toc.as_mut().unwrap()).modules[0].topics[0];
            topic.title = "CTEC2711_Lab4_Practical4_Stacks_Student_Guide".into();
            topic.url = "/content/guide.zip".into();
            s.rebuild_rows();
            s.course_search.edit.text = "lab4".into();
            s.content_previews.insert(
                1001,
                ContentPreview::Archive(Listing {
                    rows: vec![
                        Member::Folder("StackExercise".into()),
                        Member::File {
                            index: 1,
                            crc: 0,
                            name: "Stack.java".into(),
                            size: 110,
                        },
                    ],
                    files: 1,
                    bytes: 110,
                }),
            );
            tx.instant();
        });
        rt.frame(0.1);
        let (ext, _) = rt.presented("topic-extension/1001").unwrap();
        let (notes, _) = rt.presented("topic-note/1001").unwrap();
        assert!(
            ext[2] > 16. && ext[3] < 26. && ext[0] + ext[2] < notes[0],
            "{ext:?} {notes:?}"
        );
        if width > 1100. {
            let (folder, _) = rt.presented("archive/1001/0").unwrap();
            let (file, _) = rt.presented("archive/1001/1").unwrap();
            assert!(folder[1] + folder[3] <= file[1] && file[0] + file[2] <= width);
        }
    }
}

#[test]
fn cached_html_renders_in_inspector_and_opens_offline() {
    let mut rt = crate::assignment_submission_tests::runtime();
    rt.set_viewport((1440., 900.), 1.);
    let path = cache::unique_temp_path(&std::env::temp_dir().join("rustzone-inline.html"));
    std::fs::write(&path, "<h1>Overview</h1><p>Week one</p>").unwrap();
    let s = &mut rt.state;
    s.client = None;
    s.open_course(s.courses[0].clone());
    s.set_course_tab(crate::CourseTab::Content);
    let topic = &mut Arc::make_mut(s.toc.as_mut().unwrap()).modules[0].topics[0];
    topic.url = "/content/course/overview.html".into();
    let rev = cache::topic_revision(topic);
    s.downloads.record_unsaved(1001, path.clone(), rev);
    s.rebuild_rows();
    *s.preview_display.lock().unwrap_or_else(|e| e.into_inner()) = (1440., 1.);
    s.select_module(Some(1));
    assert!(s.content_preview_pending.contains(&1001));
    let start = std::time::Instant::now();
    loop {
        if let Ok(AppMsg::ContentPreviewReady {
            topic_id: 1001,
            preview,
        }) = s.rx_msg.try_recv()
        {
            assert!(matches!(preview, ContentPreview::Html(_)));
            s.content_previews.insert(1001, preview);
            break;
        }
        assert!(start.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::fs::remove_file(path).unwrap();
    rt.frame(0.1);
    assert!(rt.presented("reader/block/0").is_some());
    let topic = rt.state.selected_content_topic().unwrap();
    let mut linked = (*topic).clone();
    linked.topic_id = 2002;
    linked.url = "/content/course/slides.pdf".into();
    rt.state.open_doc_preview(Arc::new(linked));
    assert!(rt.state.doc_preview.is_some());
    rt.state.navigate_back();
    rt.frame(0.2);
    assert!(rt.presented("reader/block/0").is_some());
    rt.state.open_topic(topic);
    assert!(rt.state.reader.as_ref().unwrap().document.is_some());
}

#[test]
fn inline_pages_fill_the_inspector() {
    for width in [1100., 1800.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 900.), 1.);
        rt.update(|s, tx| {
            s.open_course(s.courses[0].clone());
            s.set_course_tab(crate::CourseTab::Content);
            s.module = Some(1);
            s.content_previews.insert(
                1001,
                ContentPreview::Pages {
                    revision: String::new(),
                    source: preview::PageDocument::Pdf(Default::default()),
                    aspects: vec![1.4],
                    pages: Default::default(),
                    window: 0..1,
                    label: rune::LiveText::new("1 / 1"),
                    loading_more: false,
                },
            );
            tx.instant();
        });
        rt.frame(0.1);
        let topic = rt.state.selected_content_topic().unwrap();
        rt.state.open_doc_preview(topic);
        assert!(rt.state.doc_preview.is_some());
        rt.state.navigate_back();
        rt.frame(0.2);
        let (pane, _) = rt.presented("content/inspector").unwrap();
        let (page, _) = rt.presented("inline-pdf/1001/0").unwrap();
        assert!(
            (pane[2] - page[2]).abs() <= 2. && (page[0] - pane[0]).abs() <= 2.,
            "{pane:?} {page:?}"
        );
        assert!(inline_raster_width(1.4) >= page[2] * 2.);
        let (bar, _) = rt.presented("inspector/toolbar").unwrap();
        let (count, _) = rt.presented("inspector/page-count").unwrap();
        let (nav, _) = rt.presented("app/mobile-course-nav").unwrap();
        assert!(
            bar[0] > pane[0] && bar[0] + bar[2] < pane[0] + pane[2] && bar[1] > 700.,
            "{bar:?} {pane:?}"
        );
        assert!(count[0] > bar[0] && count[0] + count[2] <= bar[0] + bar[2]);
        assert!(
            bar[1] + bar[3] <= nav[1] || nav[0] + nav[2] <= bar[0],
            "{bar:?} {nav:?}"
        );
    }
}

#[test]
fn breadcrumbs_navigate_nested_modules_and_clear_search() {
    for width in [412., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 800.), 1.);
        rt.update(|s, _| {
            s.open_course(s.courses[0].clone());
            s.set_course_tab(crate::CourseTab::Content);
            s.toc = Some(Arc::new(
                serde_json::from_str(
                    r#"{"Modules":[
                {"ModuleId":11,"Title":"Labs","Modules":[
                    {"ModuleId":12,"Title":"Week 1","Modules":[
                        {"ModuleId":13,"Title":"Exercises"}]}]}]}"#,
                )
                .unwrap(),
            ));
            s.select_module(Some(13));
        });
        rt.frame(0.);
        rt.frame(0.8);
        assert!(rt.presented("content/path/13").is_some());
        rt.click("content/path/11");
        rt.frame(1.);
        assert_eq!(rt.state.module, Some(11));
        rt.update(|s, _| s.course_search.edit.text = "example".into());
        rt.frame(1.2);
        rt.click("content/back-modules");
        rt.frame(1.4);
        assert!(rt.state.module.is_none());
        assert!(rt.state.course_search.query().is_empty());
    }
}

#[test]
fn module_inspector_opens_nested_folders_without_extra_headers() {
    let mut rt = crate::assignment_submission_tests::runtime();
    rt.set_viewport((1100., 800.), 1.);
    rt.update(|s, _| {
        s.open_course(s.courses[0].clone());
        s.set_course_tab(crate::CourseTab::Content);
        s.toc = Some(Arc::new(
            serde_json::from_str(
                r#"{"Modules":[
            {"ModuleId":11,"Title":"Learning Materials","Modules":[
                {"ModuleId":12,"Title":"Week 1"}],"Topics":[{"TopicId":123,"Title":"Intro"}]}]}"#,
            )
            .unwrap(),
        ));
        s.select_module(None);
    });
    rt.frame(0.);
    rt.frame(0.8);
    let (button, _) = rt.presented("inspector/open-mod").unwrap();
    assert!(button[2] < 180. && button[0] + button[2] <= 1100.);
    assert!(rt.presented("inspector/progress/track").is_none());
    for id in ["topics", "inspector"] {
        assert!(rt.presented(&format!("pane/hdr/content/{id}")).is_none());
        let bounds = rt.presented(&format!("content/drag/{id}")).unwrap().0;
        assert!(bounds[2] > 0. && bounds[3] > 0.);
    }
    assert!(rt.presented("inspector/topic/123").is_some());
    let [x, y, w, h] = rt.presented("content/drag/inspector").unwrap().0;
    let (x, y) = (x + w / 2., y + h / 2.);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 15., y);
    rt.frame(0.85);
    assert!(rt.state.pane_drag.active.is_some());
    rt.pointer_up(x + 15., y);
    rt.frame(0.9);
    assert!(rt.state.pane_drag.active.is_none());
    rt.click("inspector/folder/12");
    rt.frame(1.);
    assert_eq!(rt.state.module, Some(12));
}

#[test]
fn module_banner_preserves_spaces_and_skips_external_images() {
    let base = url::Url::parse("https://school.example/").unwrap();
    let html = r#"<img src="https://elsewhere.example/image"><p><img src="/shared/Template Media/Module/Tiles/Module Information.png"></p>"#;
    assert_eq!(
        crate::reader::module_banner(html, &base).as_deref(),
        Some(
            "https://school.example/shared/Template%20Media/Module/Tiles/Module%20Information.png"
        )
    );
    assert!(crate::reader::module_banner("<p>Introduction</p>", &base).is_none());
}

#[test]
fn module_tiles_render_art_progress_and_open_the_module() {
    for (width, sidebar) in [(390., false), (1280., true), (1280., false)] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 900.), 1.);
        rt.update(|s, tx| {
            s.open_course(s.courses[0].clone());
            s.state.sidebar_open = sidebar;
            s.set_course_tab(crate::CourseTab::Content);
            s.toc = Some(Arc::new(
                serde_json::from_value(serde_json::json!({
                    "Modules": [{"ModuleId": 11, "Title": "Welcome",
                        "Description": {"Html": "<img src='/shared/Welcome.png'>"},
                        "Topics": [{"TopicId": 122, "Title": "Intro", "Unread": false},
                                   {"TopicId": 123, "Title": "Next", "Unread": true}]},
                        {"ModuleId": 12, "Title": "Mock Tests", "Topics": []},
                        {"ModuleId": 13, "Title": "Module Assessment",
                         "Description": {"Html": "<p>Assessment details</p>"}, "Topics": []}]
                }))
                .unwrap(),
            ));
            s.rebuild_rows();
            s.select_module(None);
            s.load_module_banners();
            tx.instant();
        });
        rt.frame(0.);
        rt.frame(0.2);
        let before = rt.presented("mod/progress/11").unwrap().0;
        assert!(rt.presented("module/art/11").is_some());
        assert!(rt.presented("module/image/11").is_none());
        rt.update(|s, _| {
            let url = s.module_banners[&11].clone();
            let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("packaging/msix/logo-150.png");
            s.image_cache = Some(Arc::new(rune::ImageCache::new(Arc::new(|| {}))));
            s.images.insert(s.course.as_ref().unwrap().id, path.clone());
            s.page_images.insert(url, path.clone());
            s.load_module_banners();
            s.cached_image(&path).unwrap().wait().unwrap();
        });
        rt.frame(0.3);
        rt.frame(0.8);
        assert_eq!(before, rt.presented("mod/progress/11").unwrap().0);
        for key in [
            "module/art/11",
            "module/image/11",
            "mod/progress/11",
            "module/image/12",
            "module/image/13",
        ] {
            let b = rt
                .presented(key)
                .unwrap_or_else(|| panic!("missing {key} at {width} sidebar={sidebar}"))
                .0;
            assert!(
                b[2] > 0. && b[3] > 0. && b[0] + b[2] <= width + 1.,
                "{key} {b:?}"
            );
        }
        rt.click(if sidebar { "mod/11" } else { "entry/mod/11" });
        rt.frame(1.);
        assert_eq!(rt.state.module, Some(11));
    }
}

#[test]
fn resource_list_offers_a_live_tool_in_the_inspector() {
    let mut rt = crate::assignment_submission_tests::runtime();
    rt.set_viewport((1440., 900.), 1.);
    rt.update(|s, tx| {
        s.open_course(s.courses[0].clone());
        s.set_course_tab(crate::CourseTab::Content);
        let topic = &mut Arc::make_mut(s.toc.as_mut().unwrap()).modules[0].topics[0];
        topic.title = "Resources List".into();
        topic.type_identifier = "Link".into();
        topic.url =
            "/d2l/common/dialogs/quickLink/quickLink.d2l?ou=101&type=lti&rcode=example".into();
        assert_eq!(
            topic.learning_tool_url().unwrap(),
            format!("{}{}", crate::instance::origin(), topic.url)
        );
        let mut other = topic.clone();
        other.url = format!("https://unrelated.example{}", topic.url);
        assert!(other.learning_tool_url().is_none());
        other.url = topic.url.replace("type=lti", "type=other");
        assert!(other.learning_tool_url().is_none());
        other.url.clone_from(&topic.url);
        other.is_locked = true;
        assert!(other.learning_tool_url().is_none());
        s.rebuild_rows();
        s.select_module(Some(1));
        tx.instant();
    });
    rt.frame(0.);
    assert!(rt.presented("inspector/tool/1001/play").is_some());
    assert!(rt.presented("inspector/tool/1001/browser").is_some());
}

#[test]
fn quizzes_and_assignments_render_previews_and_promote_on_open() {
    use crate::quiz::QuizAttemptRecord;

    let mut rt = crate::assignment_submission_tests::runtime();
    rt.set_viewport((1440., 900.), 1.);
    let course_id = rt.state.courses[0].id;

    // 1. Assignment preview + promotion on Open
    rt.update(|s, tx| {
        s.open_course(s.courses[0].clone());
        s.set_course_tab(crate::CourseTab::Content);
        let topic = &mut Arc::make_mut(s.toc.as_mut().unwrap()).modules[0].topics[0];
        topic.title = "Mock Test Coursework".into();
        topic.type_identifier = "Dropbox".into();
        topic.activity_type = Some(3);
        topic.tool_item_id = Some(55);
        topic.url = format!("/d2l/lms/dropbox/user/folder_submit_files.d2l?ou={course_id}&db=55");
        s.rebuild_rows();
        s.select_module(Some(1));
        s.content_previews.insert(
            1001,
            ContentPreview::Assignment {
                detail: Box::new(api::AssignmentDetail {
                    id: 55,
                    course_id,
                    name: "Mock Test Coursework".into(),
                    due_date: Some("2026-12-20T17:00:00Z".into()),
                    instructions_text: "Submit your completed archive.".into(),
                    submission_type: "File submission".into(),
                    submitted: true,
                    score: Some("88 / 100".into()),
                    feedback_text: Some("Great structure and tests.".into()),
                    submissions: vec![api::SubmissionRecord {
                        id: 1,
                        submission_date: Some("2026-12-19T14:30:00Z".into()),
                        comment_text: String::new(),
                        files: vec![api::SubmissionFile {
                            file_id: 7,
                            file_name: "solution.zip".into(),
                            size: 2048,
                            download_url: Some("/files/solution.zip".into()),
                            turnitin: None,
                        }],
                    }],
                    ..Default::default()
                }),
                instructions: None,
                submit: AssignmentSubmitState::default(),
            },
        );
        tx.instant();
    });
    rt.frame(0.1);
    let (assign_box, _) = rt.presented("inspector/assignment/1001").unwrap();
    assert!(assign_box[2] > 100. && assign_box[3] > 80. && assign_box[0] + assign_box[2] <= 1441.);
    assert!(rt.presented("inspector/assign-sub/1001/0/0").is_some());
    // Submitted assignment starts with the submission form collapsed behind "New submission"
    assert!(rt.presented("inspector/assign-show-form/1001").is_some());
    assert!(rt.presented("inspector/assign-choose/1001").is_none());

    // Expand form, attach a file and comment, verify it renders and promotes on Open
    rt.click("inspector/assign-show-form/1001");
    rt.update(|s, tx| {
        s.tx_msg
            .try_send(AppMsg::InspectorAssignmentFiles(
                1001,
                vec![std::path::PathBuf::from("/tmp/final-submission.zip")],
                0,
            ))
            .unwrap();
        s.inspector_comment_topic = Some(1001);
        s.assignment_comment_edit.text = "Updated submission".into();
        s.poll(0.0, tx);
    });
    rt.frame(0.1);
    assert!(rt.presented("inspector/assign-choose/1001").is_some());
    assert!(rt.presented("inspector/assign-file/1001/0").is_some());
    assert!(rt.presented("inspector/assign-comment/1001").is_some());
    assert!(rt.presented("inspector/assign-submit/1001").is_some());

    rt.click("inspector/open");
    rt.frame(0.1);
    let a = rt.state.assignment.as_ref().expect("assignment opened");
    assert!(!a.loading && a.detail.as_ref().is_some_and(|d| d.id == 55 && d.submitted));
    assert_eq!(a.selected_files.len(), 1);
    assert_eq!(rt.state.assignment_comment_edit.text, "Updated submission");
    rt.update(|s, _| s.close_assignment());

    // 2. Quiz preview + promotion on Open
    rt.update(|s, tx| {
        let topic = &mut Arc::make_mut(s.toc.as_mut().unwrap()).modules[0].topics[0];
        topic.title = "Mock Test 1".into();
        topic.type_identifier = "Quiz".into();
        topic.activity_type = None;
        topic.tool_item_id = Some(77);
        topic.url = format!("/d2l/lms/quizzing/user/quiz_summary.d2l?ou={course_id}&qi=77");
        s.rebuild_rows();
        s.content_previews.insert(
            1001,
            ContentPreview::Quiz(Box::new(QuizSummary {
                start_form: None,
                course_id,
                quiz_id: 77,
                name: "Mock Test 1".into(),
                description: "Covers weeks 1 to 4.".into(),
                instructions: "Answer all questions within the time limit.".into(),
                start_date: None,
                end_date: None,
                due_date: Some("2026-12-22T12:00:00Z".into()),
                time_limit_minutes: Some(45),
                attempts_allowed: Some(2),
                unlimited_attempts: false,
                in_progress_attempt_id: None,
                completed_attempts: 1,
                attempts: vec![QuizAttemptRecord {
                    attempt_id: 901,
                    label: "Attempt 1".into(),
                    score: "9 / 10 (90%)".into(),
                    in_progress: false,
                }],
                overall_grade: Some("9 / 10".into()),
                requires_password: false,
                availability: QuizAvailability::Open,
                can_take: true,
                retake_incorrect_only: false,
                retake_questions_count: None,
            })),
        );
        tx.instant();
    });
    rt.frame(0.1);
    let (quiz_box, _) = rt.presented("inspector/quiz/1001").unwrap();
    assert!(quiz_box[2] > 100. && quiz_box[3] > 80. && quiz_box[0] + quiz_box[2] <= 1441.);
    assert!(rt.presented("inspector/quiz-attempt/1001/901").is_some());

    rt.click("inspector/open");
    rt.frame(0.1);
    let q = rt.state.quiz.as_ref().expect("quiz opened");
    assert!(!q.loading && q.summary.as_ref().is_some_and(|s| s.quiz_id == 77));
}
