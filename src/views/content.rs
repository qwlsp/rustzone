//! Course Content browser: module sidebar, topic list, and live inline preview pane.
use crate::{
    AppMsg, ContentPreview, LoadProgress, RustZone,
    api::{Toc, Topic},
    cache, motion, office, preview,
    theme::palette,
    ui::{
        breakable_name, button_accent, caption, contrast_text, divider_color, divider_subtle,
        font_ui, glass_tokens, h_divider, icon, icon_button, icon_control, progress_card, r_md,
        r_sm, rgb, scroll_spec, tint,
    },
    views::display_file_title,
};
use rune::{Color, Cursor, El, SurfaceFit, col, el, row, text};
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
    counts: std::collections::HashMap<u64, usize>,
    rows: Arc<Vec<Entry>>,
}
impl RustZone {
    fn content_rows(&self, toc: &Toc) -> Arc<Vec<Entry>> {
        let mut cache = self.content_index.borrow_mut();
        let course = self.course.as_ref().map(|c| c.id);
        if let Some(c) = cache.as_ref()
            && c.revision == self.data_rev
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
            revision: self.data_rev,
            course,
            module: self.module,
            query: self.course_search.query().to_owned(),
            counts: toc
                .modules
                .iter()
                .map(|m| (m.module_id, m.count()))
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
            crumb = crumb.child(icon("layers", 13., rgb(p.muted)));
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
        bar = bar.child(
            caption(format!(
                "{count} {}",
                if count == 1 { "item" } else { "items" }
            ))
            .shrink_by(0.),
        );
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
    let mut line = row()
        .w_full()
        .items_center()
        .help(title.to_owned())
        .child(label(stem).shrink().min_w(0.).truncate());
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
fn inline_raster_width(aspect: f32) -> f32 {
    1536.0_f32
        .min((4_000_000.0 / aspect.max(0.01)).sqrt())
        .min(8190.0 / aspect.max(0.01))
}

impl RustZone {
    pub(super) fn show_file_in_content(&mut self, tid: u64) {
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
        self.course_search.files_return = Some(std::mem::take(&mut self.course_search.edit));
        // Standalone assessments are indexed for search but have no module.
        if self.module.is_none() {
            self.course_search.edit.text = "Assessments".into();
        }
        // Consume this query change here so poll preserves the target selection.
        self.course_search.previous.clone_from(&self.course_search.edit.text);
        self.content_selected = self.content_rows(toc).iter().position(|entry| {
            matches!(entry, Entry::Topic(t) if t.topic_id == tid)
        }).unwrap_or(0);
        self.set_course_tab(crate::CourseTab::Content);
        if let Ok(mut mem) = self.scroll_memory.lock() {
            let y = self.content_selected.saturating_sub(1) as f32 * (CONTENT_ROW_HEIGHT + 6.);
            mem.offsets.insert(self.destination(), [0., y]);
        }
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
        let tid = topic.topic_id;
        if let Some(course) = &self.course {
            let key = (course.id, tid);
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
        if self.content_previews.contains_key(&tid) || self.content_preview_pending.contains(&tid) {
            return;
        }
        let kind = topic.kind();
        if preview::media::supported(&kind)
            || (!matches!(kind.as_str(), "HTML" | "HTM")
                && !preview::is_previewable(&kind)
                && !office::is_native_office(&kind))
        {
            return;
        }
        let rev = cache::topic_revision(&topic);
        let existing = self.downloads.get_existing(tid, &rev);
        if existing.is_none() && (!topic.file() || self.client.is_none()) {
            return;
        }
        self.clear_inline_previews();
        self.content_preview_pending.insert(tid);
        self.content_preview_progress.insert(
            tid,
            LoadProgress {
                label: if existing.is_some() {
                    format!("Preparing {} preview…", kind)
                } else {
                    format!("Downloading {}…", kind)
                },
                detail: None,
                fraction: Some(0.05),
            },
        );
        let client = self.client.clone();
        let cache_limit = self.state.preview_cache_limit_mb;
        let gen_counter = Arc::clone(&self.content_preview_gen);
        let my_gen = gen_counter.load(Ordering::Relaxed);
        self.spawn_dedicated(move |tx, waker| {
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

            let local_path = match existing {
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
                    match c.download_with_progress(&topic, |dl, total| {
                        let detail = meter.detail(dl, total);
                        let frac = total
                            .filter(|&t| t > 0)
                            .map(|t| (dl as f32 / t as f32).clamp(0.0, 1.0));
                        send_prog(format!("Downloading {k}…"), detail, frac);
                    }) {
                        Ok(p) => {
                            send(AppMsg::ContentPreviewCached {
                                topic_id: tid,
                                rev: rev.clone(),
                                path: p.clone(),
                            });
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
                    let (total, aspects) = doc.aspects()?;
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
        self.spawn_dedicated(move |tx, waker| {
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

    pub fn content_browser_view(&self, is_mobile: bool, viewport_w: f32) -> El {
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
        let mut sidebar_items = col().w_full().gap(4.0).padding(12.0);
        let searching = !self.course_search.query().is_empty();
        let all_active = searching || self.module.is_none();
        sidebar_items = sidebar_items.child(motion::interactive(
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
                .hover_fill(if all_active {
                    tint(p.accent, 0x30)
                } else {
                    tint(p.foreground, 0x10)
                })
                .motion(motion::SNAPPY)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut RustZone| s.select_module(None))
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(icon(
                            "layers",
                            14.0,
                            if all_active {
                                rgb(p.accent)
                            } else {
                                rgb(p.muted)
                            },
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
                .child(caption(format!("{}", toc.modules.len()))),
        ));

        let entries = self.content_rows(toc);
        let index = self.content_index.borrow();
        let index = index.as_ref().unwrap();
        for m in &toc.modules {
            let mid = m.module_id;
            let active = !searching && self.module == Some(mid);
            let count = index.counts[&mid];
            sidebar_items = sidebar_items.child(motion::interactive(
                row()
                    .key(format!("mod/{mid}"))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .radius(r_sm())
                    .continuous_corners()
                    .fill(if active {
                        tint(p.accent, 0x26)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(if active {
                        tint(p.accent, 0x30)
                    } else {
                        tint(p.foreground, 0x10)
                    })
                    .motion(motion::SNAPPY)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.select_module(Some(mid)))
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(icon(
                                if active { "folder_open" } else { "folder" },
                                14.0,
                                if active { rgb(p.accent) } else { rgb(p.muted) },
                            ))
                            .child(
                                text(m.title.as_str())
                                    .font(font_ui(12.5, if active { 600.0 } else { 400.0 }))
                                    .color(if active {
                                        rgb(p.foreground)
                                    } else {
                                        rgb(p.muted)
                                    })
                                    .truncate(),
                            ),
                    )
                    .child(caption(format!("{count}"))),
            ));
        }

        let sidebar = col()
            .key("scroll/modules")
            .w(268.0)
            .h_full()
            .min_h(0.0)
            .fill(rgb(p.sidebar))
            .border_sides([0.0, 1.0, 0.0, 0.0], divider_color())
            .scroll(scroll_spec())
            .child(sidebar_items);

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
                            let count = sub.completion.1;
                            motion::interactive(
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
                                            .gap(6.0)
                                            .child(caption(format!("{count} items")))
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

                            motion::interactive(
                                row()
                                    .key(format!("entry/topic/{tid}"))
                                    .on_secondary_press_local(crate::context_menu::topic_handler(
                                        course_id,
                                        Arc::clone(topic),
                                    ))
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
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |s: &mut RustZone| {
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
                                        icon_button(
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
        let list = col()
            .key("scroll/content-list")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(scroll_spec())
            .child(list_col);
        let middle = col()
            .grow(1.)
            .min_h(0.)
            .child(content_path(index, is_mobile))
            .child(search);
        if is_mobile {
            return middle.w_full().child(self.attach_pull_to_refresh(list));
        }
        let middle = middle.min_w(320.).h_full().child(list);

        // Right inspector / inline preview pane
        let inspector = if show_inspector {
            self.content_inspector_pane(&entries, course_id, viewport_w)
        } else {
            el()
        };

        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(sidebar)
            .child(middle)
            .child(inspector)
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

    fn content_inspector_pane(&self, entries: &[Entry], course_id: u64, viewport_w: f32) -> El {
        let pane_width = (viewport_w * 0.36).clamp(380., 720.);
        let p = palette();
        let Some(entry) = entries.get(self.content_selected) else {
            return el();
        };

        let mut pane = col()
            .key("content/inspector")
            .w(pane_width)
            .shrink_by(0.)
            .h_full()
            .min_h(0.0)
            .fill(rgb(p.panel))
            .border_sides([0.0, 0.0, 0.0, 1.0], divider_color());

        match entry {
            Entry::Module(m) => {
                let mid = m.module_id;
                let (done, total) = m.completion;
                let open = button_accent("inspector/open-mod", "Open module")
                    .shrink_by(0.)
                    .on_press(move |s: &mut RustZone| s.select_module(Some(mid)));
                let header = row()
                    .w_full()
                    .items_center()
                    .gap(12.)
                    .child(
                        el().size(38., 38.)
                            .shrink_by(0.)
                            .radius(r_md())
                            .fill(tint(p.accent, 0x20))
                            .center()
                            .child(icon("folder_open", 20., rgb(p.accent))),
                    )
                    .child(
                        text(breakable_name(&m.title))
                            .font(font_ui(16., 650.))
                            .color(rgb(p.foreground))
                            .grow(1.)
                            .min_w(0.)
                            .wrap(),
                    )
                    .child(open);
                let mut summary = col().w_full().padding(20.).gap(18.).child(header);
                if total > 0 {
                    let fraction = done as f32 / total as f32;
                    summary = summary.child(
                        col()
                            .w_full()
                            .gap(8.)
                            .child(
                                row()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .child(caption(format!("{done} of {total} completed")))
                                    .child(
                                        text(format!("{:.0}%", fraction * 100.))
                                            .font(font_ui(12., 600.))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(crate::ui::progress_bar(
                                "inspector/progress",
                                Some(fraction),
                                5.,
                            )),
                    );
                }
                let mut body = col()
                    .key(format!("inspector/module/{mid}"))
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .scroll(scroll_spec())
                    .child(summary)
                    .child(h_divider());
                if let Some(module) = self
                    .toc
                    .as_ref()
                    .and_then(|toc| toc.modules.iter().find_map(|m| m.find(mid)))
                {
                    const LIMIT: usize = 10;
                    let count = module.modules.len() + module.topics.len();
                    let mut contents = col().w_full().padding(12.).gap(2.);
                    let title = match count {
                        0 => "This module is empty".to_owned(),
                        1..=LIMIT => "In this module".to_owned(),
                        _ => format!("In this module · {LIMIT} of {count}"),
                    };
                    contents = contents.child(row().px(8.).py(8.).child(caption(title)));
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
                            .child(file_icon)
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
                                .key("scroll/content-preview")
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
                    inner = inner.child(progress_card(
                        format!("inspector-prog/{tid}"),
                        label,
                        detail,
                        frac,
                        true,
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
                    .key("scroll/content-preview")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(scroll_spec());
                pane = pane.child(scroll_col.child(inner)).child(actions);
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
    *s.preview_display.lock().unwrap() = (1440., 1.);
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
fn module_inspector_shows_progress_and_opens_nested_folders() {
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
    assert!(rt.presented("inspector/progress/track").is_some());
    assert!(rt.presented("inspector/topic/123").is_some());
    rt.click("inspector/folder/12");
    rt.frame(1.);
    assert_eq!(rt.state.module, Some(12));
}
