//! Course Content browser: module sidebar, topic list, and live inline preview pane.
use crate::{
    AppMsg, ContentPreview, LoadProgress, RustZone,
    api::{Toc, Topic},
    cache, motion, office, preview,
    theme::palette,
    ui::{
        breakable_name, button_accent, caption, divider_color, divider_subtle, font_ui,
        glass_capsule, h_divider, icon, icon_button, icon_control, pill, progress_card, r_md, r_sm,
        rgb, scroll_spec, tint,
    },
    views::topic_icon_and_color,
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
            && c.query == self.query()
        {
            return c.rows.clone();
        }
        let query = self.query().trim().to_lowercase();
        let matches = |title: &str| query.is_empty() || title.to_lowercase().contains(&query);
        let mut rows = Vec::new();
        let parent = self
            .module
            .and_then(|id| toc.modules.iter().find_map(|m| m.find(id)));
        let modules = parent.map_or(toc.modules.as_slice(), |m| m.modules.as_slice());
        for m in modules.iter().filter(|m| matches(&m.title)) {
            rows.push(Entry::Module(ModuleRow {
                module_id: m.module_id,
                title: m.title.clone(),
                is_hidden: m.is_hidden,
                completion: m.completion(&self.state.completed_topics),
            }));
        }
        if let Some(m) = parent {
            rows.extend(
                m.topics
                    .iter()
                    .filter(|t| matches(&t.title))
                    .map(|t| Entry::Topic(Arc::new(t.clone()))),
            );
        }
        let rows = Arc::new(rows);
        *cache = Some(ContentIndex {
            revision: self.data_rev,
            course,
            module: self.module,
            query: self.query().to_owned(),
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

const PAGE_WIDTH: f32 = 344.0;
const PAGE_GAP: f32 = 10.0;

fn inline_fits(px: &rune::Pixels) -> bool {
    let (w, h) = px.size();
    u64::from(w) * u64::from(h) <= 1_500_000
}

impl RustZone {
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
            || (!preview::is_previewable(&kind) && !office::is_native_office(&kind))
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

            let result = if preview::listing::is_source(&kind) {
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
                    PAGE_WIDTH * 2.0,
                    || gen_counter.load(Ordering::Relaxed) == my_gen,
                    |ix, px, aspect| {
                        if gen_counter.load(Ordering::Relaxed) != my_gen {
                            return false;
                        }
                        if inline_fits(&px) {
                            batch.push((ix, px, aspect));
                        }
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
        let all_active = self.module.is_none();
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
            let active = self.module == Some(mid);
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

        if let Some(mid) = self.module
            && let Some(m) = toc.modules.iter().find_map(|m| m.find(mid))
        {
            if is_mobile {
                list_col = list_col.child(
                    row()
                        .w_full()
                        .pb(6.0)
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(motion::interactive(
                            row()
                                .key("content/back-modules")
                                .px(10.0)
                                .py(6.0)
                                .items_center()
                                .gap(6.0)
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(rgb(p.panel))
                                .border(1.0, divider_subtle())
                                .hover_fill(rgb(p.raised))
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut RustZone| s.select_module(None))
                                .child(icon("back", 13.5, rgb(p.accent)))
                                .child(
                                    text("All Modules")
                                        .font(font_ui(12.5, 600.0))
                                        .color(rgb(p.foreground)),
                                ),
                        ))
                        .child(caption(format!("{} items", entries.len()))),
                );
                list_col = list_col.child(
                    text(m.title.as_str())
                        .w_full()
                        .pb(4.0)
                        .font(font_ui(16.0, 700.0))
                        .color(rgb(p.foreground))
                        .wrap(),
                );
            } else {
                list_col = list_col.child(
                    row()
                        .w_full()
                        .pb(8.0)
                        .items_center()
                        .justify_between()
                        .gap(10.0)
                        .child(
                            text(m.title.as_str())
                                .font(font_ui(16.0, 700.0))
                                .color(rgb(p.foreground))
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(caption(format!("{} items", entries.len()))),
                );
            }
        }

        if entries.is_empty() {
            list_col = list_col.child(
                col()
                    .w_full()
                    .py(48.0)
                    .center()
                    .child(caption("No items in this section.")),
            );
        } else {
            let rows = entries.clone();
            list_col = list_col.child(self.windowed_rows(
                col().w_full().gap(6.),
                format!("content/rows/{course_id}/{:?}", self.module),
                (0..rows.len()).collect(),
                55.,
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
                            let (ic, color) = topic_icon_and_color(topic, &kind);
                            let done = topic.is_completed() || s.state.is_topic_completed(tid);
                            let topic_open = Arc::clone(topic);
                            let title_note = topic.title.clone();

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
                                        if is_mobile || !show_inspector || s.content_selected == ix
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
                                            .child(
                                                el().size(30.0, 30.0)
                                                    .radius(r_sm())
                                                    .continuous_corners()
                                                    .fill(tint(color, 0x22))
                                                    .center()
                                                    .child(icon(ic, 15.0, rgb(color))),
                                            )
                                            .child(
                                                col()
                                                    .grow(1.0)
                                                    .min_w(0.0)
                                                    .gap(2.0)
                                                    .child(
                                                        text(topic.title.as_str())
                                                            .font(font_ui(13.0, 500.0))
                                                            .color(rgb(p.foreground))
                                                            .truncate(),
                                                    )
                                                    .child(
                                                        row()
                                                            .items_center()
                                                            .gap(6.0)
                                                            .child(pill(kind.clone(), color))
                                                            .child(if done {
                                                                icon("check", 12.0, rgb(p.green))
                                                            } else {
                                                                el()
                                                            }),
                                                    ),
                                            ),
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

        if is_mobile {
            return self.attach_pull_to_refresh(
                col()
                    .key("scroll/content-list")
                    .w_full()
                    .grow(1.0)
                    .h_full()
                    .min_h(0.0)
                    .scroll(scroll_spec())
                    .child(list_col),
            );
        }

        let middle = col()
            .key("scroll/content-list")
            .grow(1.0)
            .min_w(320.0)
            .h_full()
            .min_h(0.0)
            .scroll(scroll_spec())
            .child(list_col);

        // Right inspector / inline preview pane
        let inspector = if show_inspector {
            self.content_inspector_pane(&entries, course_id)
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

    fn content_inspector_pane(&self, entries: &[Entry], course_id: u64) -> El {
        let p = palette();
        let Some(entry) = entries.get(self.content_selected) else {
            return el();
        };

        let mut pane = col()
            .key("content/inspector")
            .w(380.0)
            .h_full()
            .min_h(0.0)
            .fill(rgb(p.panel))
            .border_sides([0.0, 0.0, 0.0, 1.0], divider_color());

        match entry {
            Entry::Module(m) => {
                let mid = m.module_id;
                let (done, total) = m.completion;
                pane = pane.child(
                    col()
                        .w_full()
                        .padding(20.0)
                        .gap(14.0)
                        .child(
                            row()
                                .items_center()
                                .gap(10.0)
                                .child(
                                    el().size(36.0, 36.0)
                                        .shrink_by(0.0)
                                        .radius(r_md())
                                        .continuous_corners()
                                        .fill(tint(p.accent, 0x24))
                                        .center()
                                        .child(icon("folder", 18.0, rgb(p.accent))),
                                )
                                .child(
                                    text(breakable_name(m.title.as_str()))
                                        .font(font_ui(15.0, 700.0))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .wrap(),
                                ),
                        )
                        .child(caption(format!("{done} of {total} items completed")))
                        .child(
                            button_accent("inspector/open-mod", "Open module")
                                .on_press(move |s: &mut RustZone| s.select_module(Some(mid))),
                        ),
                );
            }
            Entry::Topic(topic) => {
                let tid = topic.topic_id;
                let kind = topic.kind();
                let (ic, color) = topic_icon_and_color(topic, &kind);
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
                let mut icon_tools = row().items_center().gap(6.0).child(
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
                    icon_tools = icon_tools.child(
                        icon_button("inspector/copy", "copy", "Yank file to clipboard (y)")
                            .on_press(move |s: &mut RustZone| {
                                s.yank_file_to_clipboard(&path, "file");
                            }),
                    );
                }

                let actions =
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(button_accent("inspector/open", "Open").on_press(
                            move |s: &mut RustZone| s.open_topic(Arc::clone(&topic_open)),
                        ))
                        .child(icon_tools);

                let mut title = topic.title.clone();
                if topic.file() && !matches!(kind.as_str(), "FILE" | "ASSIGNMENT") {
                    let ext = format!(".{}", kind.to_ascii_lowercase());
                    if !title.to_ascii_lowercase().ends_with(&ext) {
                        title.push_str(&ext);
                    }
                }
                let mut inner = col()
                    .w_full()
                    .px(18.0)
                    .pt(18.0)
                    .pb(104.0)
                    .gap(14.0)
                    .child(
                        row()
                            .w_full()
                            .items_start()
                            .gap(10.0)
                            .child(
                                el().size(34.0, 34.0)
                                    .shrink_by(0.0)
                                    .radius(r_md())
                                    .continuous_corners()
                                    .fill(tint(color, 0x24))
                                    .center()
                                    .child(icon(ic, 17.0, rgb(color))),
                            )
                            .child(
                                text(breakable_name(&title))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .font(font_ui(13.5, 600.0))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            ),
                    )
                    .child(actions)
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

                // Inline PDF / Workbook preview if available

                if let Some(prev) = self.content_previews.get(&tid) {
                    match prev {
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
                                    height += (PAGE_WIDTH * aspect).clamp(160.0, 620.0) + PAGE_GAP;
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
                                    .size(PAGE_WIDTH, bottoms[ix] - top - PAGE_GAP)
                                    .radius(r_sm())
                                    .clip_rounded(r_sm())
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
                                .child(stack);
                            let badge = glass_capsule(
                                row().center().child(
                                    text(format!("{total} / {total}"))
                                        .font(crate::ui::font_mono(12.0, 600.0))
                                        .align(rune::Align::Center)
                                        .color(rgb(p.foreground))
                                        .live_text(label),
                                ),
                            )
                            .px(16.0);
                            return pane
                                .child(inner.pb(12.0).shrink_by(0.0))
                                .child(scroll)
                                .child(row().w_full().center().py(10.0).child(badge));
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
                pane = pane.child(scroll_col.child(inner));
            }
        }
        pane
    }
}
