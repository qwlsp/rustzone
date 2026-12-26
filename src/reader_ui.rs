//! HTML page and announcement reader with rich blocks, slide-in outline, code copy, and lightbox.
use crate::{
    AppMsg, RustZone,
    api::{BASE, Topic},
    motion, office, preview,
    reader::{Block, Document, Span},
    theme::palette,
    ui::{
        button, caption, divider_color, divider_subtle, font_mono, font_prose, font_ui,
        glass_capsule, glass_circle_button, h_divider, icon, icon_button, pill, r_md, r_sm, rgb,
        scroll_spec, tint,
    },
};
use rune::{Cursor, El, SurfaceFit, Tx, col, el, row, text};
use std::sync::Arc;
use url::Url;

pub(crate) fn parse_page(path: &std::path::Path, url: &str) -> anyhow::Result<Arc<Document>> {
    use std::io::Read;
    const MAX_HTML_BYTES: u64 = 8 * 1024 * 1024;
    let file = std::fs::File::open(path)?;
    let cap = file
        .metadata()
        .map(|m| m.len().min(MAX_HTML_BYTES) as usize)
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(cap);
    file.take(MAX_HTML_BYTES).read_to_end(&mut bytes)?;
    let html = String::from_utf8_lossy(&bytes);
    let origin = Url::parse(crate::instance::origin())?;
    let base = origin.join(url).unwrap_or(origin);
    let mut doc = Document::parse(&html, base);
    doc.local_path = Some(path.to_path_buf());
    Ok(Arc::new(doc))
}

pub struct Reader {
    pub course_id: Option<u64>,
    pub topic: Arc<Topic>,
    pub document: Option<Arc<Document>>,
    pub loading: bool,
    pub outline: bool,
    pub error: Option<String>,
    pub is_announcement: bool,
    /// Files on an announcement.
    pub attachments: Vec<crate::api::FeedbackAttachment>,
    pub copied_block: Option<usize>,
}

impl RustZone {
    pub fn close_reader(&mut self) {
        self.reader_gen
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.reader = None;
        self.lightbox_image = None;
    }

    /// Opens a link clicked inside the HTML reader. Previewable LearningZone files
    /// (PDF, PPTX, DOCX, XLSX, RTF, images, Markdown, HTML, quizzes) open natively in-app;
    /// external links open in the default browser.
    pub fn open_reader_link(&mut self, url: &str, label: &str) {
        let is_lz = url.starts_with(&format!("{BASE}/")) || url.starts_with('/');
        if !is_lz {
            self.open_url(url);
            return;
        }
        let reader_course_id = self
            .reader
            .as_ref()
            .and_then(|r| r.course_id)
            .or_else(|| self.course.as_ref().map(|c| c.id));
        if url.contains("quizzing")
            && let Some(cid) = reader_course_id
            && let Some(qid) = url.split("qi=").nth(1).and_then(|s| {
                s.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u64>()
                    .ok()
            })
        {
            self.open_quiz(cid, qid);
            return;
        }
        let kind = link_file_kind(url);
        let is_file_url = url.contains("/content/")
            || preview::is_previewable(&kind)
            || office::is_native_office(&kind)
            || matches!(kind.as_str(), "HTML" | "HTM");
        if !is_file_url {
            self.open_url(url);
            return;
        }
        let topic_id = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            url.hash(&mut h);
            h.finish()
        };
        let title = if !label.trim().is_empty() {
            label.trim().to_owned()
        } else {
            link_filename(url)
        };
        let topic = Arc::new(Topic {
            media_course: 0,
            topic_id,
            title,
            url: url.to_owned(),
            type_identifier: "File".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: None,
            tool_item_id: None,
            activity_type: None,
            unread: None,
        });
        if preview::is_previewable(&kind) || office::is_native_office(&kind) {
            self.open_doc_preview_in_course(reader_course_id, topic);
        } else if kind == "HTML" || kind == "HTM" {
            self.read_page_in_course(reader_course_id, topic, true);
        } else {
            self.resource(topic, true, false);
        }
    }

    pub fn read_announcement(&mut self, title: String, html: String, url: String) {
        self.clear_active_scroll();
        let base = Url::parse(crate::instance::origin())
            .and_then(|b| b.join(&url))
            .unwrap_or_else(|_| Url::parse(crate::instance::origin()).unwrap());

        let topic = Arc::new(Topic {
            media_course: 0,
            topic_id: 0,
            title,
            url,
            type_identifier: "Announcement".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: None,
            tool_item_id: None,
            activity_type: None,
            unread: None,
        });
        self.reader = Some(Reader {
            course_id: self.course.as_ref().map(|c| c.id),
            topic,
            document: None,
            loading: true,
            outline: false,
            error: None,
            is_announcement: true,
            attachments: Vec::new(),
            copied_block: None,
        });
        self.navigation += 1;
        let nav = self.navigation;
        self.spawn_bg(move |tx, w| {
            let document = Arc::new(Document::parse(&html, base));
            let _ = tx.send_blocking(AppMsg::ReaderPageLoaded {
                nav,
                key: String::new(),
                result: Ok(document),
            });
            if let Some(w) = w {
                w();
            }
        });
    }

    pub fn read_page(&mut self, topic: Arc<Topic>) {
        self.read_page_inner(topic, true);
    }

    pub fn read_page_inner(&mut self, topic: Arc<Topic>, record_history: bool) {
        self.read_page_in_course(None, topic, record_history);
    }

    pub(crate) fn read_page_in_course(
        &mut self,
        course_id: Option<u64>,
        topic: Arc<Topic>,
        record_history: bool,
    ) {
        self.clear_active_scroll();
        let course_id = course_id
            .or_else(|| self.reader.as_ref().and_then(|r| r.course_id))
            .or_else(|| self.course.as_ref().map(|c| c.id));
        if record_history
            && let Some(prev) = self.reader.as_ref().filter(|r| !r.is_announcement)
            && prev.topic.topic_id != topic.topic_id
        {
            self.reader_history.push(Arc::clone(&prev.topic));
            if self.reader_history.len() > 50 {
                self.reader_history.remove(0);
            }
            self.reader_forward.clear();
        }
        self.lightbox_image = None;
        if let Some(cid) = course_id {
            self.remember_course_item(cid, topic.topic_id);
            self.new_topics.remove(&topic.topic_id);
        }
        let key = format!(
            "{}:{}",
            topic.url,
            topic.last_modified_date.as_deref().unwrap_or("")
        );
        if self.page_cache.contains_key(&key) {
            self.reader_order.touch(&key);
        }
        let cached = self.page_cache.get(&key).cloned().or_else(|| {
            match self.content_previews.get(&topic.topic_id) {
                Some(crate::ContentPreview::Html(doc)) => Some(doc.clone()),
                _ => None,
            }
        });
        let has_doc = cached.is_some();
        if let Some(doc) = &cached {
            let paths: Vec<_> = doc
                .blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Image { url, .. } => self.page_images.get(url).map(|path| {
                        self.image_order.touch(url);
                        path.clone()
                    }),
                    _ => None,
                })
                .collect();
            for path in paths {
                self.ensure_image_loaded(path);
            }
        }
        self.navigation += 1;
        let nav = self.navigation;
        self.reader = Some(Reader {
            course_id,
            topic: Arc::clone(&topic),
            document: cached,
            loading: !has_doc,
            outline: false,
            error: None,
            is_announcement: false,
            attachments: Vec::new(),
            copied_block: None,
        });
        if has_doc {
            self.record_file_read(topic.topic_id);
            return;
        }
        let Some(client) = self.client.clone() else {
            if let Some(r) = &mut self.reader {
                r.loading = false;
                r.error = Some("Offline and page not cached locally.".into());
            }
            return;
        };
        let url_str = topic.url.clone();
        self.spawn_bg(move |tx, waker| {
            let res = client
                .download(&topic)
                .and_then(|path| parse_page(&path, &url_str))
                .map_err(|e| e.to_string());
            let _ = tx.send_blocking(AppMsg::ReaderPageLoaded {
                nav,
                key,
                result: res,
            });
            if let Some(w) = &waker {
                w();
            }
        });
    }

    pub fn fetch_reader_images(&self, urls: Vec<String>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let mut seen = std::collections::HashSet::new();
        let urls = urls
            .into_iter()
            .filter(|url| seen.insert(url.clone()))
            .collect::<Vec<_>>();
        let generation = self
            .reader_gen
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        for group in 0..urls.len().min(3) {
            let gen_counter = self.reader_gen.clone();
            let client = client.clone();
            let batch = urls
                .iter()
                .skip(group)
                .step_by(3)
                .cloned()
                .collect::<Vec<_>>();
            self.spawn_bulk(move |tx, waker| {
                for url in batch {
                    if gen_counter.load(std::sync::atomic::Ordering::Relaxed) != generation
                        || tx.is_closed()
                    {
                        return;
                    }
                    if let Ok(path) = client.page_image(&url) {
                        let _ = tx.send_blocking(AppMsg::ReaderImageLoaded { url, path });
                        if let Some(w) = &waker {
                            w();
                        }
                    }
                }
            });
        }
    }

    pub fn render_doc_blocks(&self, doc: &Document, prose_size: f32) -> El {
        self.render_scoped_doc_blocks(doc, prose_size, "reader")
    }

    pub(crate) fn render_scoped_doc_blocks(
        &self,
        doc: &Document,
        prose_size: f32,
        scope: &str,
    ) -> El {
        self.render_block_range(doc, prose_size, scope, 0..doc.blocks.len())
    }

    fn reader_blocks(&self, doc: &Arc<Document>, size: f32) -> El {
        if doc.blocks.len() <= 24 {
            return self.render_doc_blocks(doc, size);
        }
        let doc = Arc::clone(doc);
        col()
            .w_full()
            .gap(10.)
            .key(format!("reader/blocks/{}", self.navigation))
            .growth(rune::GrowthSpec::default())
            .virtual_rows::<RustZone>(
                doc.blocks.len(),
                72.,
                |_, ix| format!("reader/row/{ix}").into(),
                move |s, ix| s.render_block_range(&doc, size, "reader", ix..ix + 1),
            )
    }

    fn render_block_range(
        &self,
        doc: &Document,
        prose_size: f32,
        scope: &str,
        range: std::ops::Range<usize>,
    ) -> El {
        let p = palette();
        let mut stack = col().w_full().gap(10.0);
        for ix in range {
            let block = &doc.blocks[ix];
            match block {
                Block::Heading { level, text: spans } => {
                    let sz = match level {
                        1 => prose_size + 8.0,
                        2 => prose_size + 4.5,
                        3 => prose_size + 2.0,
                        _ => prose_size + 0.5,
                    };
                    let top_pad = if ix == 0 {
                        0.0
                    } else if *level <= 2 {
                        10.0
                    } else {
                        6.0
                    };
                    let heading_style = font_prose(sz, 700.0).lh(crate::ui::fs(sz) * 1.28);
                    let el_h = render_rich_text(
                        Some(format!("{scope}/block/{ix}")),
                        spans,
                        heading_style,
                        rgb(p.foreground),
                    );
                    stack = stack.child(if top_pad > 0.0 {
                        el().w_full().pt(top_pad).child(el_h)
                    } else {
                        el_h
                    });
                }
                Block::Paragraph(spans) => {
                    let links = &doc.flat[ix].links;
                    if !links.is_empty() && is_links_only(spans) {
                        let mut list = col().w_full().gap(6.0);
                        for (l_ix, (lbl, href)) in links.iter().enumerate() {
                            list = list.child(reader_link_card(
                                format!("{scope}/link/{ix}/{l_ix}"),
                                lbl,
                                href,
                            ));
                        }
                        stack = stack.child(list);
                    } else if !doc.flat[ix].body.trim().is_empty() {
                        stack = stack.child(render_rich_text(
                            Some(format!("{scope}/block/{ix}")),
                            spans,
                            font_prose(prose_size, 400.0),
                            rgb(p.foreground),
                        ));
                    }
                }
                Block::Item {
                    marker,
                    depth,
                    text: spans,
                } => {
                    let indent = (*depth as f32) * 16.0;
                    let links = &doc.flat[ix].links;
                    let mut item_col = col().grow(1.0).min_w(0.0).gap(6.0);
                    if !links.is_empty() && is_links_only(spans) {
                        for (l_ix, (lbl, href)) in links.iter().enumerate() {
                            item_col = item_col.child(reader_link_card(
                                format!("{scope}/item-link/{ix}/{l_ix}"),
                                lbl,
                                href,
                            ));
                        }
                    } else {
                        item_col = item_col.child(render_rich_text(
                            None,
                            spans,
                            font_prose(prose_size, 400.0),
                            rgb(p.foreground),
                        ));
                    }
                    stack = stack.child(
                        row()
                            .w_full()
                            .pl(10.0 + indent)
                            .items_start()
                            .gap(8.0)
                            .child(
                                text(marker.as_str())
                                    .font(font_prose(prose_size, 600.0))
                                    .color(rgb(p.accent)),
                            )
                            .child(item_col),
                    );
                }
                Block::Embed { url, title } => {
                    stack =
                        stack.child(reader_embed_card(format!("{scope}/embed/{ix}"), url, title));
                }
                Block::Code(code) => {
                    let copy_text = code.clone();
                    let copied = self
                        .reader
                        .as_ref()
                        .is_some_and(|r| r.copied_block == Some(ix));
                    stack =
                        stack.child(
                            col()
                                .key(format!("{scope}/code/{ix}"))
                                .w_full()
                                .padding(14.0)
                                .gap(8.0)
                                .radius(r_md())
                                .continuous_corners()
                                .fill(rgb(p.sidebar))
                                .border(1.0, divider_color())
                                .child(
                                    row()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .child(caption("Code"))
                                        .child(
                                            button(
                                                format!("{scope}/copy/{ix}"),
                                                if copied { "Copied!" } else { "Copy" },
                                            )
                                            .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                                                tx.copy(copy_text.clone());
                                                if let Some(r) = &mut s.reader {
                                                    r.copied_block = Some(ix);
                                                }
                                                s.push_toast("Copied code block");
                                            }),
                                        ),
                                )
                                .child(
                                    text(code.as_str())
                                        .font(font_mono(12.5, 400.0))
                                        .color(rgb(p.foreground))
                                        .wrap()
                                        .selectable(true),
                                ),
                        );
                }
                Block::Quote(spans) => {
                    stack = stack.child(
                        row()
                            .w_full()
                            .px(14.0)
                            .py(10.0)
                            .gap(12.0)
                            .radius(r_md())
                            .continuous_corners()
                            .fill(tint(p.foreground, 0x08))
                            .child(
                                render_rich_text(
                                    None,
                                    spans,
                                    font_prose(prose_size, 400.0).italic(),
                                    rgb(p.foreground),
                                )
                                .grow(1.0)
                                .min_w(0.0),
                            ),
                    );
                }
                Block::Rule => {
                    stack = stack.child(el().w_full().py(4.0).child(h_divider()));
                }
                Block::Image { url, alt } => {
                    if let Some(path) = self.page_images.get(url)
                        && let Some(img) = self.cached_image(path)
                        && let Some([iw, ih]) = img.size()
                        && iw > 0
                        && ih > 0
                    {
                        let p_clone = path.clone();
                        let alt_clone = alt.clone();
                        let ratio = (iw as f32 / ih as f32).clamp(0.4, 6.0);
                        let mut img_col = col().w_full().gap(6.0).child(
                            el().key(format!("{scope}/img/{ix}"))
                                .w_full()
                                .max_w(iw as f32)
                                .aspect_ratio(ratio)
                                .max_h(360.0)
                                .radius(r_md())
                                .continuous_corners()
                                .clip_rounded(r_md())
                                .cursor(Cursor::Pointer)
                                .pixels_fit(img.pixels(), SurfaceFit::Fit)
                                .on_press(move |s: &mut RustZone| {
                                    s.lightbox_image = Some((p_clone.clone(), alt_clone.clone()));
                                }),
                        );
                        if !alt.is_empty() {
                            img_col = img_col.child(caption(alt.clone()));
                        }
                        stack = stack.child(img_col);
                    }
                }
                Block::Table(rows) => {
                    // Share column widths across rows. Reserve room for headers and
                    // give longer prose more of the remaining horizontal space.
                    let count = rows
                        .iter()
                        .map(|r| r.iter().map(|c| c.columns).sum::<usize>())
                        .max()
                        .unwrap_or(0);
                    let mut widths = vec![60_f32; count];
                    for (ri, cells) in rows.iter().enumerate() {
                        let mut start = 0;
                        for cell in cells {
                            let chars = cell.flat.body.chars().take(50).count() as f32;
                            let cap = if ri == 0 || cell.header { 200. } else { 320. };
                            let preferred = (chars * 8. + 8.).min(cap) / cell.columns as f32;
                            for width in &mut widths[start..start + cell.columns] {
                                *width = width.max(preferred);
                            }
                            start += cell.columns;
                        }
                    }
                    let minimum =
                        widths.iter().sum::<f32>() + 12. * count.saturating_sub(1) as f32 + 24.;
                    let mut table = col()
                        .w_full()
                        .min_w(minimum)
                        .shrink_by(0.)
                        .radius(r_md())
                        .continuous_corners()
                        .border(1.0, divider_color());
                    for (r_ix, r) in rows.iter().enumerate() {
                        let mut trow = row()
                            .w_full()
                            .px(10.0)
                            .py(8.0)
                            .gap(12.0)
                            .fill(if r_ix == 0 {
                                rgb(p.raised)
                            } else if r_ix % 2 == 1 {
                                rgb(p.panel)
                            } else {
                                rgb(p.background)
                            })
                            .border_sides([0.0, 0.0, 1.0, 0.0], divider_subtle());
                        let mut start = 0;
                        for (c_ix, cell) in r.iter().enumerate() {
                            let width = widths[start..start + cell.columns].iter().sum::<f32>();
                            start += cell.columns;
                            let cell_width = width + 12. * (cell.columns - 1) as f32;
                            let links = &cell.flat.links;
                            if !links.is_empty() && is_links_only(&cell.text) {
                                let mut ccol = col().w(cell_width).grow(width / 60.).gap(4.0);
                                for (l_ix, (lbl, href)) in links.iter().enumerate() {
                                    ccol = ccol.child(reader_link_card(
                                        format!("{scope}/tbl/{ix}/{r_ix}/{c_ix}/{l_ix}"),
                                        lbl,
                                        href,
                                    ));
                                }
                                trow = trow.child(ccol);
                            } else {
                                let weight = if cell.header || r_ix == 0 {
                                    650.0
                                } else {
                                    400.0
                                };
                                trow = trow.child(
                                    render_rich_text(
                                        Some(format!("{scope}/cell/{ix}/{r_ix}/{c_ix}")),
                                        &cell.text,
                                        font_prose(13.0, weight),
                                        rgb(p.foreground),
                                    )
                                    .w(cell_width)
                                    .grow(width / 60.),
                                );
                            }
                        }
                        table = table.child(trow);
                    }
                    stack = stack.child(row().w_full().min_w(0.).scroll_x().child(table));
                }
            }
        }
        stack
    }

    pub fn reader_view(
        &self,
        is_mobile: bool,
        safe_area: [f32; 4],
        chrome_insets: rune::ChromeInsets,
    ) -> El {
        let [safe_top, safe_right, _safe_bottom, safe_left] = safe_area;
        let p = palette();
        let Some(reader) = &self.reader else {
            return el();
        };
        let topic = Arc::clone(&reader.topic);
        let url_open = topic.url.clone();
        let course_id = reader.course_id.unwrap_or(0);
        let tid = topic.topic_id;
        let title_note = topic.title.clone();

        let interactive_local = reader
            .document
            .as_ref()
            .filter(|d| d.interactive)
            .and_then(|d| d.local_path.clone());
        let interactive_fallback = reader
            .document
            .as_ref()
            .map(|d| d.base.to_string())
            .unwrap_or_else(|| url_open.clone());

        let mut actions = row()
            .items_center()
            .gap(if is_mobile { 2.0 } else { 6.0 })
            .child(
                icon_button("reader/outline", "list", "Toggle outline").on_press(
                    |s: &mut RustZone| {
                        if let Some(r) = &mut s.reader {
                            r.outline = !r.outline;
                        }
                    },
                ),
            )
            .child(icon_button("reader/note", "file_text", "Notes").on_press(
                move |s: &mut RustZone| {
                    s.open_note_editor(course_id, tid, title_note.clone());
                },
            ));
        if let Some(local_path) = interactive_local {
            actions = actions.child(
                icon_button("reader/open-interactive", "play", "Open interactive page").on_press(
                    move |s: &mut RustZone| {
                        if let Err(err) = crate::platform::open_html_app(
                            Some(local_path.as_path()),
                            &interactive_fallback,
                        ) {
                            s.push_toast(format!("Could not open page: {err}"));
                        }
                    },
                ),
            );
        }
        let actions = actions.child(
            icon_button("reader/open-web", "external", "Open in browser").on_press(
                move |s: &mut RustZone| {
                    s.open_url(&url_open);
                },
            ),
        );

        let toolbar = if is_mobile {
            row()
                .key("reader/toolbar")
                .w_full()
                .pt(safe_top + 8.0)
                .pb(8.0)
                .pl(safe_left + 12.0)
                .pr(safe_right + 12.0)
                .items_center()
                .justify_between()
                .gap(10.0)
                .fill(rgb(p.background))
                .child(
                    glass_circle_button("reader/back", "back", "Back")
                        .on_press(|s: &mut RustZone| s.navigate_back()),
                )
                .child(
                    text(topic.title.as_str())
                        .font(font_ui(14.5, 600.0))
                        .color(rgb(p.foreground))
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(glass_capsule(actions))
        } else {
            let course_sub = reader
                .course_id
                .and_then(|cid| self.courses.iter().find(|c| c.id == cid))
                .map(|c| c.title().to_owned());
            let mut title_block = col().grow(1.0).min_w(0.0).gap(1.0).child(
                text(topic.title.as_str())
                    .font(font_ui(13.5, 600.0))
                    .color(rgb(p.foreground))
                    .truncate(),
            );
            if let Some(sub) = course_sub {
                title_block = title_block.child(
                    text(sub)
                        .font(font_ui(11.0, 400.0))
                        .color(rgb(p.muted))
                        .truncate(),
                );
            }

            row()
                .key("reader/toolbar")
                .w_full()
                .h(52.0)
                .pl(16.0 + chrome_insets.leading)
                .pr(16.0 + chrome_insets.trailing)
                .items_center()
                .justify_between()
                .gap(12.0)
                .fill(rgb(p.sidebar))
                .border_sides([0.0, 0.0, 1.0, 0.0], divider_color())
                .window_drag()
                .motion(motion::snappy())
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            crate::ui::bar_back_button("reader/back")
                                .on_press(|s: &mut RustZone| s.navigate_back()),
                        )
                        .child(title_block),
                )
                .child(actions)
        };

        let body = if reader.loading {
            crate::ui::loading_state("spinner/reader", "Loading page…")
        } else if let Some(err) = &reader.error {
            col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(10.0)
                .child(icon("lock", 26.0, rgb(p.red)))
                .child(caption(err.clone()))
        } else if let Some(doc) = &reader.document {
            let article = col()
                .key("scroll/reader")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col().w_full().items_center().px(32.0).py(28.0).child(
                        col()
                            .w_full()
                            .max_w(760.0)
                            .gap(16.0)
                            .child(
                                text(topic.title.as_str())
                                    .font(font_ui(24.0, 700.0))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            )
                            .child(h_divider())
                            .child(self.reader_blocks(doc, self.state.reader_font_size))
                            .children((!reader.attachments.is_empty()).then(|| {
                                self.request_attachment_icons(&reader.attachments);
                                col()
                                    .key("reader/attachments")
                                    .w_full()
                                    .gap(10.0)
                                    .child(h_divider())
                                    .child(self.attachment_list("news", &reader.attachments))
                            })),
                    ),
                );

            let article = if let Some(peak) = self.benchmark_scroll() {
                article.on_scroll_offset(move |pos: rune::ScrollPos| {
                    peak.fetch_max(
                        pos.offset[1].max(0.).to_bits(),
                        std::sync::atomic::Ordering::Relaxed,
                    );
                })
            } else {
                article
            };
            let mut split = row().w_full().grow(1.0).min_h(0.0).child(article);
            if reader.outline {
                let mut headings = col().w_full().padding(16.0).gap(8.0).child(
                    text("Outline")
                        .font(font_ui(12.0, 700.0))
                        .color(rgb(p.muted)),
                );
                for (ix, b) in doc.blocks.iter().enumerate() {
                    if let Block::Heading {
                        level: lvl,
                        text: _,
                    } = b
                    {
                        let target = if doc.blocks.len() > 24 {
                            format!("reader/row/{ix}")
                        } else {
                            format!("reader/block/{ix}")
                        };
                        let indent = ((*lvl).saturating_sub(1) as f32) * 10.0;
                        headings = headings.child(
                            el().key(format!("outline/{ix}"))
                                .w_full()
                                .pl(indent)
                                .py(4.0)
                                .radius(r_sm())
                                .hover_fill(tint(p.foreground, 0x10))
                                .cursor(Cursor::Pointer)
                                .on_press_tx(move |_: &mut RustZone, tx: &mut Tx| {
                                    tx.scroll_into_view(target.clone());
                                })
                                .child(
                                    text(doc.flat[ix].body.as_str())
                                        .font(font_ui(12.5, 500.0))
                                        .color(rgb(p.foreground))
                                        .truncate(),
                                ),
                        );
                    }
                }
                if is_mobile {
                    split = split.child(
                        col()
                            .key("reader/outline-drawer")
                            .w(220.0)
                            .h_full()
                            .min_h(0.0)
                            .fill(rgb(p.sidebar))
                            .border_sides([0.0, 0.0, 0.0, 1.0], divider_color())
                            .transition(motion::side_panel_transition())
                            .transition_motion(motion::smooth(), motion::snappy())
                            .scroll(scroll_spec())
                            .child(headings),
                    );
                } else {
                    let viewport_w = self.preview_display.lock().map(|d| d.0).unwrap_or(1080.0);
                    let (_left_w, right_w, splitter) = crate::layout::two_pane_horizontal_splitter(
                        "split/reader-outline",
                        crate::layout::SplitterStyle::Flush,
                        viewport_w,
                        1.0 - self.state.reader_outline_ratio,
                        0.80,
                        320.0,
                        180.0,
                        |s| 1.0 - s.state.reader_outline_ratio,
                        |s, r| s.state.reader_outline_ratio = (1.0 - r).clamp(0.12, 0.45),
                    );
                    split = split.child(splitter).child(
                        col()
                            .key("reader/outline-drawer")
                            .w(right_w.round())
                            .shrink_by(0.0)
                            .h_full()
                            .min_h(0.0)
                            .fill(rgb(p.sidebar))
                            .transition(motion::side_panel_transition())
                            .transition_motion(motion::smooth(), motion::snappy())
                            .scroll(scroll_spec())
                            .child(headings),
                    );
                }
            }
            split
        } else {
            col()
                .w_full()
                .grow(1.0)
                .center()
                .child(caption("Empty document"))
        };

        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(toolbar)
            .child(body)
    }
}

pub(crate) fn extract_links(spans: &[Span]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for s in spans {
        let Some(href) = &s.style.link else {
            continue;
        };
        if let Some(last) = out.last_mut()
            && last.1 == href.as_ref()
        {
            last.0.push_str(&s.text);
        } else {
            out.push((s.text.clone(), href.to_string()));
        }
    }
    for (lbl, href) in &mut out {
        *lbl = lbl.trim().to_owned();
        if lbl.is_empty() {
            *lbl = link_filename(href);
        }
    }
    out
}

fn is_links_only(spans: &[Span]) -> bool {
    let mut has_link = false;
    for s in spans {
        if s.style.link.is_some() {
            has_link = true;
        } else if !s.text.trim().is_empty() {
            return false;
        }
    }
    has_link
}

fn link_file_kind(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('.')
        .next()
        .filter(|s| !s.is_empty() && s.len() <= 6 && !s.contains('/'))
        .unwrap_or("")
        .to_ascii_uppercase()
}

fn link_filename(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(url)
        .to_owned()
}

fn reader_link_card(key: String, label: &str, url: &str) -> El {
    let p = palette();
    let kind = link_file_kind(url);
    let is_lz = url.starts_with(&format!("{BASE}/")) || url.starts_with('/');
    let is_in_app_doc = is_lz
        && (preview::is_previewable(&kind)
            || office::is_native_office(&kind)
            || matches!(kind.as_str(), "HTML" | "HTM"));
    let icon_name = if url.contains("quizzing") {
        "clipboard-check"
    } else {
        match kind.as_str() {
            "PDF" => "file-pdf",
            "PPTX" | "PPT" | "ODP" => "file-slides",
            "XLSX" | "XLS" | "CSV" | "ODS" => "file-sheet",
            "DOCX" | "DOC" | "RTF" | "ODT" | "TXT" | "MD" => "file_text",
            "ZIP" | "TAR" | "GZ" | "7Z" => "file-zip",
            _ if is_lz => "link",
            _ => "external",
        }
    };
    let href = url.to_owned();
    let lbl = label.to_owned();
    let mut card = row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(10.0)
        .items_center()
        .radius(r_md())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1.0, divider_color())
        .cursor(Cursor::Pointer)
        .hover_fill(rgb(p.raised))
        .press_fill(tint(p.accent, 0x18))
        .on_press(move |s: &mut RustZone| s.open_reader_link(&href, &lbl))
        .child(icon(icon_name, 15.0, rgb(p.accent)))
        .child(
            text(label)
                .font(font_ui(13.0, 500.0))
                .color(rgb(p.foreground))
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        );
    if is_in_app_doc && !kind.is_empty() {
        card = card.child(pill(&kind, p.accent));
    }
    card
}

fn render_rich_text(
    key: Option<String>,
    spans: &[Span],
    style: rune::TextStyle,
    base_color: rune::Color,
) -> El {
    let p = palette();
    let mut body = String::new();
    let mut rune_spans: Vec<rune::Span> = Vec::new();
    let mut links: Vec<(std::ops::Range<usize>, String)> = Vec::new();

    for s in spans {
        let start = body.len();
        body.push_str(&s.text);
        let end = body.len();
        if end == start {
            continue;
        }
        if s.style.bold || s.style.italic || s.style.code || s.style.link.is_some() {
            let mut rs = rune::Span::new(start, end);
            if s.style.bold {
                rs.weight = Some(680.0);
            }
            if s.style.italic {
                rs.italic = true;
            }
            if s.style.code {
                rs.mono = true;
                rs.bg = Some(tint(p.foreground, 0x16));
                rs.bg_pad = 3.0;
            }
            if let Some(href) = &s.style.link {
                rs.color = Some(rgb(p.accent));
                rs.underline = Some(tint(p.accent, 0x77));
                if let Some((prev_range, prev_href)) = links.last_mut()
                    && prev_href == href.as_ref()
                    && prev_range.end == start
                {
                    prev_range.end = end;
                } else {
                    links.push((start..end, href.to_string()));
                }
            }
            rune_spans.push(rs);
        }
    }

    let mut t = rune::rich(body, rune_spans)
        .font(style)
        .color(base_color)
        .w_full()
        .wrap()
        .selectable(true);
    if let Some(k) = key {
        t = t.key(k);
    }
    if !links.is_empty() {
        for (range, href) in links {
            t = t.link(
                rune::Link::new(range, href)
                    .hover(rune::LinkPaint::default().underline(rgb(p.accent))),
            );
        }
        t = t.on_link(|s: &mut RustZone, href: &str, _| {
            s.open_reader_link(href, "");
        });
    }
    t
}

pub(crate) fn reader_embed_card(key: String, url: &str, title: &str) -> El {
    let p = palette();
    let lower = url.to_ascii_lowercase();
    let title_lower = title.to_ascii_lowercase();
    let host = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();

    let (icon_name, provider, action_label) = if lower.contains("panopto.") {
        ("video", "Panopto", "Watch")
    } else if lower.contains("youtube.com") || lower.contains("youtu.be") {
        ("video", "YouTube", "Watch")
    } else if lower.contains("vimeo.com") {
        ("video", "Vimeo", "Watch")
    } else if lower.contains("quicklink.d2l") {
        let is_video = title_lower.contains("video")
            || title_lower.contains("panopto")
            || title_lower.contains("recording")
            || title_lower.contains("lecture")
            || title_lower.contains("part ");
        (
            if is_video { "video" } else { "play" },
            "Embedded tool",
            if is_video { "Watch" } else { "Open" },
        )
    } else {
        ("external", "Embedded page", "Open")
    };

    let display_title = if title.trim().is_empty() {
        provider
    } else {
        title.trim()
    };
    let subtitle = if host.is_empty() {
        provider.to_owned()
    } else {
        format!("{provider} from {host}")
    };

    let open_url = url.to_owned();
    let open_title = display_title.to_owned();
    let browser_url = crate::hosted::youtube_watch_url(url).unwrap_or_else(|| url.to_owned());

    let open_btn_url = open_url.clone();
    let open_btn_title = open_title.clone();

    row()
        .key(key.clone())
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .radius(r_md())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1.0, divider_color())
        .cursor(Cursor::Pointer)
        .hover_fill(rgb(p.raised))
        .press_fill(tint(p.accent, 0x16))
        .on_press(move |s: &mut RustZone| s.open_embed(&open_url, &open_title))
        .child(
            el().w(34.0)
                .h(34.0)
                .shrink_by(0.0)
                .center()
                .radius(r_sm())
                .continuous_corners()
                .fill(tint(p.accent, 0x1a))
                .child(icon(icon_name, 16.0, rgb(p.accent))),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(display_title)
                        .font(font_prose(13.5, 600.0))
                        .color(rgb(p.foreground))
                        .wrap(),
                )
                .child(
                    text(subtitle)
                        .font(font_ui(11.0, 400.0))
                        .color(rgb(p.muted))
                        .truncate(),
                ),
        )
        .child(
            row()
                .items_center()
                .gap(4.0)
                .shrink_by(0.0)
                .child(
                    crate::ui::button_icon_accent(
                        format!("{key}/play"),
                        if action_label == "Watch" {
                            "play"
                        } else {
                            "open"
                        },
                        action_label,
                    )
                    .on_press(move |s: &mut RustZone| {
                        s.open_embed(&open_btn_url, &open_btn_title);
                    }),
                )
                .child(
                    icon_button(
                        format!("{key}/browser"),
                        "external",
                        "Open in external browser",
                    )
                    .on_press(move |s: &mut RustZone| {
                        s.open_url(&browser_url);
                    }),
                ),
        )
}
