//! Document previewer for PDF, Word, PowerPoint (via MuPDF -> Rune `Pixels`), and native Excel/ODS workbooks.
use crate::{
    PdfSelection, RustZone, motion, office, platform,
    theme::palette,
    ui::{
        button, button_icon, caption, contrast_text, divider_color, divider_subtle, font_mono,
        font_ui, glass_capsule, glass_circle_button, glass_tokens, icon, icon_button, icon_control,
        r_lg, r_md, r_pill, r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{
    Cursor, Drag, El, MagnifyEvent, Phase, ScrollPos, SurfaceFit, Tx, WheelEvent, col, el, row,
    text,
};
use std::sync::Arc;

impl RustZone {
    pub(crate) fn toggle_preview_text(&mut self) {
        if let Some(pr) = &mut self.doc_preview {
            pr.text_mode = !pr.text_mode;
            pr.page_texts.clear();
            if pr.text_mode {
                pr.page_texts
                    .resize_with(pr.page_layouts.len(), Default::default);
            }
        }
    }

    pub fn doc_preview_view(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        is_mobile: bool,
        safe_area: [f32; 4],
        chrome_insets: rune::ChromeInsets,
    ) -> El {
        let [safe_top, safe_right, safe_bottom, safe_left] = safe_area;
        let p = palette();
        let Some(prev) = &self.doc_preview else {
            return el();
        };
        let topic = Arc::clone(&prev.topic);
        let course_id = prev.course_id.unwrap_or(0);
        let tid = topic.topic_id;
        let title_note = topic.title.clone();
        let local_path = prev.local_path.clone();
        let zoom_pct = (prev.zoom_target * 100.0).round() as i32;

        let mut zoom_tools = row().items_center().gap(6.0);
        if prev.document.is_some() {
            let zoom_capsule = row()
                .items_center()
                .px(3.0)
                .py(2.0)
                .gap(2.0)
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.background))
                .border(1.0, divider_subtle())
                .child(
                    icon_button("preview/zoom-out", "minus", "Zoom out (J / -)").on_press(
                        |s: &mut RustZone| {
                            s.set_preview_zoom_target(1.0 / 1.18, None);
                        },
                    ),
                )
                .child(motion::interactive(
                    el().key("preview/zoom-reset")
                        .h(26.0)
                        .min_w(52.0)
                        .px(8.0)
                        .center()
                        .radius(r_sm())
                        .hover_fill(rgb(p.raised))
                        .cursor(Cursor::Pointer)
                        .help("Reset zoom to 100% (0)")
                        .on_press(|s: &mut RustZone| {
                            s.set_preview_zoom_target(0.0, None);
                        })
                        .child(
                            text(format!("{zoom_pct}%"))
                                .font(font_mono(11.5, 600.0))
                                .color(rgb(p.foreground)),
                        ),
                ))
                .child(
                    icon_button("preview/zoom-in", "plus", "Zoom in (K / +)").on_press(
                        |s: &mut RustZone| {
                            s.set_preview_zoom_target(1.18, None);
                        },
                    ),
                );
            let cur_page = self.current_preview_page().unwrap_or(0);
            let is_bookmarked =
                course_id != 0 && self.annotations.is_bookmarked(course_id, tid, cur_page);
            let ann_count = self
                .annotations
                .get(course_id, tid)
                .map_or(0, |a| a.bookmarks.len() + a.highlights.len());
            let can_extract_text = !(cfg!(target_os = "android")
                && matches!(prev.document, Some(crate::preview::PageDocument::Pdf(_))))
                || prev
                    .page_layouts
                    .iter()
                    .any(|layout| !layout.words.is_empty());
            zoom_tools = zoom_tools.child(zoom_capsule);
            if can_extract_text {
                zoom_tools = zoom_tools.child(
                    button(
                        "preview/text-mode",
                        if prev.text_mode { "Pages" } else { "Text" },
                    )
                    .on_press(|s: &mut RustZone| {
                        s.toggle_preview_text();
                    }),
                );
            }
            if course_id != 0 {
                let bm_tip = if is_bookmarked {
                    format!("Remove page bookmark ({}B)", crate::platform::MOD_PREFIX)
                } else {
                    format!("Bookmark page ({}B)", crate::platform::MOD_PREFIX)
                };
                zoom_tools = zoom_tools.child(
                    icon_control(
                        "preview/bookmark",
                        &bm_tip,
                        icon(
                            "book",
                            16.0,
                            rgb(if is_bookmarked {
                                p.accent
                            } else {
                                p.foreground
                            }),
                        ),
                    )
                    .fill(if is_bookmarked {
                        tint(p.accent, 0x1c)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .on_press(|s: &mut RustZone| s.toggle_current_preview_bookmark()),
                );
                if prev.selection.is_some() {
                    zoom_tools = zoom_tools.child(
                        icon_control(
                            "preview/highlight",
                            "Save selected text as highlight",
                            icon("edit", 16.0, rgb(p.accent)),
                        )
                        .fill(tint(p.accent, 0x1c))
                        .on_press(|s: &mut RustZone| s.highlight_current_preview_selection()),
                    );
                }
                let marks_active = self.annotations_drawer_open;
                let marks_tip = if ann_count > 0 {
                    format!("Bookmarks and highlights ({ann_count})")
                } else {
                    "Bookmarks and highlights".into()
                };
                zoom_tools = zoom_tools.child(
                    icon_control(
                        "preview/marks-drawer",
                        &marks_tip,
                        icon(
                            "layers",
                            16.0,
                            rgb(if marks_active || ann_count > 0 {
                                p.accent
                            } else {
                                p.foreground
                            }),
                        ),
                    )
                    .fill(if marks_active {
                        tint(p.accent, 0x1c)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .on_press(|s: &mut RustZone| {
                        s.annotations_drawer_open = !s.annotations_drawer_open;
                    }),
                );
            }
            zoom_tools = zoom_tools.child(el().w(1.0).h(18.0).mx(2.0).fill(divider_subtle()));
        }

        let can_pin = prev.archive_parent.is_none()
            && course_id != 0
            && !crate::api::is_assignment_file_url(&topic.url);
        let is_pinned = can_pin && self.state.is_topic_pinned(course_id, tid);
        let mut action_tools = row().items_center().gap(if is_mobile { 2.0 } else { 6.0 });
        if let Some(source) = &prev.source {
            let wrap = source.wrap.unwrap_or(is_mobile);
            action_tools = action_tools.child(
                button("source/wrap", if wrap { "Unwrap" } else { "Wrap" }).on_press(
                    move |s: &mut RustZone| {
                        if let Some(source) = s.doc_preview.as_mut().and_then(|p| p.source.as_mut())
                        {
                            source.wrap = Some(!wrap);
                        }
                    },
                ),
            );
            let copy = if is_mobile {
                icon_button("source/copy", "copy", "Copy code")
            } else {
                button(
                    "source/copy",
                    if source.truncated {
                        "Copy preview"
                    } else {
                        "Copy code"
                    },
                )
            };
            action_tools = action_tools.child(copy.on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                if let Some(source) = s.doc_preview.as_ref().and_then(|p| p.source.as_ref()) {
                    tx.copy(source.text.clone());
                    s.push_toast("Copied to clipboard");
                }
            }));
        }
        if matches!(prev.kind.as_str(), "TAR" | "TGZ" | "TAR.GZ") && prev.local_path.is_some() {
            action_tools = action_tools.child(
                icon_button("preview/extract", "archive", "Extract into Downloads")
                    .on_press(|s: &mut RustZone| s.extract_preview()),
            );
        }
        if can_pin {
            action_tools = action_tools.child(
                icon_control(
                    "preview/pin",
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
        }
        if prev.archive_parent.is_none() {
            action_tools = action_tools.child(
                icon_button("preview/note", "file_text", "Topic notes").on_press(
                    move |s: &mut RustZone| {
                        s.open_note_editor(course_id, tid, title_note.clone());
                    },
                ),
            );
        }
        if prev.kind == "MP4" && topic.file() && local_path.is_none() {
            let download = topic.clone();
            action_tools = action_tools.child(
                icon_button("media/download", "download", "Download video")
                    .on_press(move |s: &mut RustZone| s.resource(download.clone(), false, false)),
            );
        }
        if let Some(path) = local_path {
            let p_open = path.clone();
            let p_reveal = path.clone();
            let p_copy = path.clone();
            let copy_topic = topic.clone();
            action_tools = action_tools.child(
                icon_button("preview/copy", "copy", "Yank file to clipboard (y)").on_press(
                    move |s: &mut RustZone| {
                        s.yank_topic_path(&p_copy, &copy_topic);
                    },
                ),
            );
            if !cfg!(target_os = "android") {
                action_tools = action_tools.child(
                    icon_button("preview/folder", "folder_open", "Show in folder").on_press(
                        move |s: &mut RustZone| {
                            if let Err(error) = platform::show_in_folder(&p_reveal) {
                                s.push_toast(format!("Could not show file: {error}"));
                            }
                        },
                    ),
                );
            }
            if is_mobile {
                action_tools = action_tools.child(
                    icon_button("preview/open-ext", "external", "Open in external app").on_press(
                        move |s: &mut RustZone| {
                            if let Err(error) = platform::open_target(&p_open) {
                                s.push_toast(format!("Could not open file: {error}"));
                            }
                        },
                    ),
                );
            } else {
                action_tools = action_tools.child(
                    button_icon("preview/open-ext", "external", "Open").on_press(
                        move |s: &mut RustZone| {
                            if let Err(error) = platform::open_target(&p_open) {
                                s.push_toast(format!("Could not open file: {error}"));
                            }
                        },
                    ),
                );
            }
        }

        let toolbar = if is_mobile {
            let (glass_fill, glass_rim, glass_shadow) = glass_tokens();
            let mut right_tools = row().items_center().gap(6.0).shrink_by(0.0);
            if prev.document.is_some() && (prev.zoom - 1.0).abs() > 0.02 {
                right_tools = right_tools.child(motion::interactive(
                    el().key("preview/zoom-reset")
                        .h(36.0)
                        .px(10.0)
                        .center()
                        .radius(18.0)
                        .continuous_corners()
                        .fill(glass_fill)
                        .border(1.0, glass_rim)
                        .shadow(4.0, 14.0, glass_shadow)
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut RustZone| {
                            s.set_preview_zoom_target(0.0, None);
                        })
                        .child(
                            text(format!("{zoom_pct}%"))
                                .font(font_mono(11.5, 600.0))
                                .color(rgb(p.foreground)),
                        ),
                ));
            }
            let mut actions_inner = row().items_center().gap(2.0);
            if prev.document.is_some() {
                actions_inner = actions_inner.child(
                    icon_button(
                        "preview/text-mode",
                        if prev.text_mode { "layers" } else { "type" },
                        if prev.text_mode {
                            "Page view"
                        } else {
                            "Text view"
                        },
                    )
                    .on_press(|s: &mut RustZone| {
                        s.toggle_preview_text();
                    }),
                );
            }
            actions_inner = actions_inner.child(action_tools);
            right_tools = right_tools.child(glass_capsule(actions_inner));

            row()
                .key("preview/toolbar")
                .w_full()
                .pt(safe_top + 8.0)
                .pb(8.0)
                .pl(safe_left + 12.0 + chrome_insets.leading)
                .pr(safe_right + 12.0 + chrome_insets.trailing)
                .items_center()
                .gap(10.0)
                .fill(rgb(p.background))
                .child(
                    glass_circle_button("preview/back", "back", "Back")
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
                .child(right_tools)
        } else {
            let course_sub = prev
                .course_id
                .and_then(|cid| self.courses.iter().find(|c| c.id == cid))
                .map(|c| c.title().to_owned());
            let mut title_block = col().grow(1.0).min_w(0.0).clip_rounded(0.0).gap(1.0).child(
                text(topic.title.as_str())
                    .w_full()
                    .font(font_ui(13.5, 600.0))
                    .color(rgb(p.foreground))
                    .truncate(),
            );
            if let Some(sub) = course_sub {
                title_block = title_block.child(
                    text(sub)
                        .w_full()
                        .font(font_ui(11.0, 400.0))
                        .color(rgb(p.muted))
                        .truncate(),
                );
            }

            row()
                .key("preview/toolbar")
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
                            crate::ui::bar_back_button("preview/back")
                                .on_press(|s: &mut RustZone| s.navigate_back()),
                        )
                        .child(title_block),
                )
                .child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .shrink_by(0.0)
                        .child(zoom_tools)
                        .child(action_tools),
                )
        };

        let body = if prev.loading {
            let label = prev
                .progress
                .as_ref()
                .map(|pr| pr.label.as_str())
                .unwrap_or("Preparing preview…");
            let detail = prev.progress.as_ref().and_then(|pr| pr.detail.as_deref());
            let fraction = prev.progress.as_ref().and_then(|pr| pr.fraction);
            let art = self.loading_art(&prev.kind);
            crate::ui::progress_card("spinner/preview", label, detail, fraction, Some(art), false)
        } else if let Some(err) = &prev.error {
            col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(10.0)
                .child(icon("lock", 26.0, rgb(p.red)))
                .child(caption(err.clone()))
        } else if let Some(source) = &prev.source {
            let code = source_view(source, &topic.title, &prev.kind, is_mobile)
                .key(format!("source/{tid}"));
            let position = Arc::clone(&prev.scroll_pos);
            let mut body = col().w_full().grow(1.0).min_h(0.0).fill(rgb(p.background));
            if source.truncated {
                body = body.child(caption(
                    "Showing the first 512 KiB. Open the file externally to see the rest.",
                ));
            }
            body.child(
                col()
                    .key("scroll/preview")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(scroll_spec())
                    .on_scroll_offset(move |pos: ScrollPos| {
                        if let Ok(mut current) = position.lock() {
                            *current = (pos.offset, pos.viewport);
                        }
                    })
                    .child(code),
            )
        } else if let Some(img) = &prev.image {
            let frame = el().w_full().grow(1.0).min_h(0.0).fill(rgb(p.background));
            if img.error().is_some() {
                frame
                    .center()
                    .child(caption("Could not decode this image."))
            } else {
                frame.pixels_fit(img.pixels(), SurfaceFit::Fit)
            }
        } else if let Some(listing) = &prev.zip {
            self.archive_view(listing, is_mobile)
        } else if let Some(player) = &prev.player {
            crate::preview::media::view(player, prev.scrub, viewport_w)
        } else if let Some(office::NativeOfficeDoc::Workbook(sheets)) = &prev.office {
            self.render_native_workbook(sheets, prev.active_sheet)
        } else if prev.text_mode {
            let text_col = col()
                .key("preview/text-pages")
                .w_full()
                .max_w(820.0)
                .gap(18.0)
                .growth(rune::GrowthSpec::default())
                .virtual_rows::<RustZone>(
                    prev.page_texts.len(),
                    420.0,
                    |_, ix| format!("preview-txt/{ix}").into(),
                    |s, ix| {
                        let Some(pr) = &s.doc_preview else {
                            return el();
                        };
                        let Some((layout, slot)) =
                            pr.page_layouts.get(ix).zip(pr.page_texts.get(ix))
                        else {
                            return el();
                        };
                        let page_txt = slot.get_or_init(|| layout.plain_text());
                        let p = palette();
                        col()
                            .key(format!("preview-txt/{ix}"))
                            .w_full()
                            .padding(18.0)
                            .gap(10.0)
                            .radius(r_md())
                            .continuous_corners()
                            .fill(rgb(p.panel))
                            .border(1.0, divider_subtle())
                            .child(
                                row()
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .child(caption(format!("Page {}", ix + 1)))
                                    .child(
                                        button(format!("preview-copy/{ix}"), "Copy page")
                                            .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                                                let Some(value) = s
                                                    .doc_preview
                                                    .as_ref()
                                                    .and_then(|pr| pr.page_texts.get(ix))
                                                    .and_then(|slot| slot.get())
                                                else {
                                                    return;
                                                };
                                                tx.copy(value.clone());
                                                s.push_toast(format!(
                                                    "Copied page {} text",
                                                    ix + 1
                                                ));
                                            }),
                                    ),
                            )
                            .child(
                                text(page_txt.as_str())
                                    .font(font_ui(13.0, 400.0))
                                    .color(rgb(p.foreground))
                                    .wrap()
                                    .selectable(true),
                            )
                    },
                );
            col()
                .key("scroll/preview-text")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .child(
                    col()
                        .w_full()
                        .items_center()
                        .px(if is_mobile { 12.0 } else { 24.0 })
                        .py(if is_mobile { 14.0 } else { 24.0 })
                        .child(text_col),
                )
        } else {
            let base_page_w = if viewport_w > 0.0 {
                viewport_w.max(240.0)
            } else {
                960.0
            };
            let display_scale = crate::preview::preview_display_scale(
                self.preview_display
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .1,
            );
            let page_w = crate::preview::preview_page_width(base_page_w, prev.zoom, display_scale);
            let content_w = page_w.max(viewport_w);
            let mut pages_col = col()
                .w(content_w)
                .items_center()
                .pb(if is_mobile { safe_bottom + 64.0 } else { 0.0 })
                .gap(0.0)
                .motion(rune::Spring::NONE);

            let page_bottoms = prev.page_bottoms(page_w, display_scale);
            let start = prev.desired_range.0.saturating_sub(2).min(prev.total_pages);
            let end = (prev.desired_range.1 + 2).min(prev.total_pages);
            if start > 0 {
                pages_col = pages_col.child(el().size(page_w, page_bottoms[start - 1]));
            }
            for ix in start..end {
                let aspect = prev
                    .page_layouts
                    .get(ix)
                    .map_or(1.414, |layout| layout.aspect);
                let page_h = crate::preview::preview_page_height(page_w, aspect, display_scale);
                let page_sep = tint(0x000000, 0x1a);
                if let Some(px) = prev.page_images.get(&ix) {
                    let mut pg = el()
                        .key(format!("pdf-page/{ix}"))
                        .size(page_w, page_h)
                        .fill(rgb(0xffffff))
                        .pixels_fit(px, SurfaceFit::Fill)
                        .image_filter(
                            if (px.size().0 as f32 - page_w * display_scale).abs() <= 1.0 {
                                // MuPDF already antialiases vector text at this size.
                                // A second bilinear/mipmap pass softens those edges.
                                rune::ImageFilter::Nearest
                            } else {
                                rune::ImageFilter::Linear
                            },
                        );
                    if ix > 0 {
                        pg = pg.border_sides([1.0, 0.0, 0.0, 0.0], page_sep);
                    }
                    if let Some(sel) = prev.selection
                        && let Some(layout) = prev.page_layouts.get(ix)
                        && let Some((start, end)) = sel.page_range(ix, layout.words.len())
                    {
                        let hl = tint(p.accent, 0x48);
                        for [x0, y0, x1, y1] in layout.selection_rects(start, end) {
                            let rx = (x0 * page_w - 2.0).max(0.0);
                            let ry = (y0 * page_h - 1.5).max(0.0);
                            let rw = ((x1 - x0) * page_w + 4.0).min(page_w - rx).max(2.0);
                            let rh = ((y1 - y0) * page_h + 3.0).min(page_h - ry).max(4.0);
                            pg = pg.child(el().absolute(rx, ry).size(rw, rh).radius(2.5).fill(hl));
                        }
                    }
                    pages_col = pages_col.child(pg);
                } else {
                    let placeholder_msg = if prev.failed_pages.contains(&ix) {
                        format!("Could not render page {}", ix + 1)
                    } else {
                        format!("Rendering page {}…", ix + 1)
                    };
                    let mut pg = el()
                        .key(format!("pdf-placeholder/{ix}"))
                        .size(page_w, page_h)
                        .fill(rgb(p.panel))
                        .center()
                        .child(caption(placeholder_msg));
                    if ix > 0 {
                        pg = pg.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                    }
                    pages_col = pages_col.child(pg);
                }
            }

            if end < prev.total_pages {
                let before = if end == 0 { 0. } else { page_bottoms[end - 1] };
                pages_col =
                    pages_col.child(el().size(page_w, page_bottoms[prev.total_pages - 1] - before));
            }
            let page_x0 = (content_w - page_w) * 0.5;
            let drag_bottoms = page_bottoms.clone();
            if !is_mobile && !drag_bottoms.is_empty() {
                pages_col = pages_col.cursor(Cursor::Text).on_drag(
                    move |s: &mut RustZone, drag: &mut Drag, tx: &mut Tx| {
                        let Some(prev) = &mut s.doc_preview else {
                            return;
                        };
                        let total = drag_bottoms.len();
                        let max_y = drag_bottoms[total - 1];
                        let map_point = |x: f32, y: f32| -> Option<(usize, f32, f32)> {
                            if total == 0 {
                                return None;
                            }
                            let cy = y.clamp(0.0, (max_y - 0.5).max(0.0));
                            let page_ix = drag_bottoms.partition_point(|&b| b <= cy).min(total - 1);
                            let page_top = if page_ix == 0 {
                                0.0
                            } else {
                                drag_bottoms[page_ix - 1]
                            };
                            let page_h = (drag_bottoms[page_ix] - page_top).max(1.0);
                            let nx = ((x - page_x0) / page_w).clamp(0.0, 1.0);
                            let ny = ((cy - page_top) / page_h).clamp(0.0, 1.0);
                            Some((page_ix, nx, ny))
                        };

                        match drag.phase {
                            Phase::Down => {
                                let in_page = drag.x >= page_x0
                                    && drag.x <= page_x0 + page_w
                                    && drag.y >= 0.0
                                    && drag.y <= max_y;
                                prev.drag_anchor = None;
                                if !in_page {
                                    prev.selection = None;
                                    return;
                                }
                                let Some((page_ix, nx, ny)) = map_point(drag.x, drag.y) else {
                                    prev.selection = None;
                                    return;
                                };
                                let Some(layout) = prev.page_layouts.get(page_ix) else {
                                    prev.selection = None;
                                    return;
                                };
                                if drag.clicks >= 3 {
                                    if let Some(w) = layout.hit_word(nx, ny)
                                        && let Some((ls, le)) = layout.line_range(w)
                                    {
                                        prev.selection = Some(PdfSelection {
                                            anchor: (page_ix, ls),
                                            focus: (page_ix, le),
                                            dragging: false,
                                        });
                                    } else {
                                        prev.selection = None;
                                    }
                                } else if drag.clicks == 2 {
                                    if let Some(w) = layout.hit_word_exact(nx, ny) {
                                        prev.selection = Some(PdfSelection {
                                            anchor: (page_ix, w),
                                            focus: (page_ix, w),
                                            dragging: false,
                                        });
                                    } else {
                                        prev.selection = None;
                                    }
                                } else {
                                    // Single click immediately clears existing selection; dragging
                                    // past 3px activates a new selection from drag_anchor.
                                    prev.selection = None;
                                    if let Some(w) = layout.hit_word(nx, ny) {
                                        prev.drag_anchor = Some((page_ix, w));
                                    }
                                }
                            }
                            Phase::Move => {
                                if drag.clicks >= 2 {
                                    return;
                                }
                                let moved = drag.dx.hypot(drag.dy);
                                let anchor = match prev.drag_anchor {
                                    Some(a) => a,
                                    None => return,
                                };
                                if prev.selection.is_none() && moved < 3.0 {
                                    return;
                                }
                                let Some((page_ix, nx, ny)) = map_point(drag.x, drag.y) else {
                                    return;
                                };
                                let Some(layout) = prev.page_layouts.get(page_ix) else {
                                    return;
                                };
                                let Some(w) = layout.hit_word(nx, ny) else {
                                    return;
                                };
                                let next = PdfSelection {
                                    anchor,
                                    focus: (page_ix, w),
                                    dragging: true,
                                };
                                if prev.selection != Some(next) {
                                    prev.selection = Some(next);
                                }
                            }
                            Phase::Up => {
                                if drag.cancelled() {
                                    prev.selection = None;
                                    prev.drag_anchor = None;
                                    return;
                                }
                                let moved = drag.dx.hypot(drag.dy);
                                if drag.clicks == 1 && moved < 3.0 {
                                    prev.selection = None;
                                    prev.drag_anchor = None;
                                    if drag.x >= page_x0
                                        && drag.x <= page_x0 + page_w
                                        && drag.y >= 0.0
                                        && drag.y <= max_y
                                        && let Some((page_ix, nx, ny)) = map_point(drag.x, drag.y)
                                        && let Some(link) = prev
                                            .page_layouts
                                            .get(page_ix)
                                            .and_then(|l| l.hit_link(nx, ny))
                                    {
                                        if let Some(dest) = link.dest_page.filter(|&d| d < total) {
                                            let top = if dest == 0 {
                                                0.0
                                            } else {
                                                drag_bottoms[dest - 1]
                                            };
                                            tx.scroll_to("scroll/preview", 0.0, top);
                                        } else if !link.uri.is_empty() {
                                            let _ = platform::open_target(&link.uri);
                                        }
                                    }
                                    return;
                                }
                                prev.drag_anchor = None;
                                if let Some(sel) = &mut prev.selection {
                                    sel.dragging = false;
                                }
                            }
                        }
                    },
                );
            }

            let total_pages = prev.total_pages;
            let bottom_pad = if is_mobile { safe_bottom + 64.0 } else { 0.0 };
            let page_label = prev.page_label.clone();
            let last_label = Arc::clone(&prev.last_page);
            let scroll_pos = Arc::clone(&prev.scroll_pos);
            let last_scroll_window = Arc::clone(&prev.last_scroll_window);
            let tx_msg = self.tx_msg.clone();
            let waker = self.waker.clone();
            let nav = self.navigation;
            let scroll_el = col()
                .key("scroll/preview")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll_xy()
                .on_scroll_offset(move |pos: ScrollPos| {
                    if let Ok(mut g) = scroll_pos.lock() {
                        *g = (pos.offset, pos.viewport);
                    }
                    if total_pages == 0 {
                        return;
                    }
                    let ix = crate::preview::compute_page_indicator(
                        pos.offset[1],
                        pos.viewport[1],
                        bottom_pad,
                        &page_bottoms,
                    );
                    if last_label.swap(ix, std::sync::atomic::Ordering::Relaxed) != ix {
                        page_label.set(format!("{} / {total_pages}", ix + 1));
                    }

                    let ((vis_start, vis_end), (want_start, want_end)) =
                        crate::preview::compute_visible_and_desired_range(
                            pos.offset[1],
                            pos.viewport[1],
                            &page_bottoms,
                        );
                    let should_notify = last_scroll_window
                        .lock()
                        .map(|mut g| {
                            if *g != (want_start, want_end) {
                                *g = (want_start, want_end);
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                    if should_notify {
                        let _ = tx_msg.try_send(crate::AppMsg::DocPreviewEnsurePages {
                            nav,
                            vis_start,
                            vis_end,
                            start: want_start,
                            end: want_end,
                        });
                        if let Some(w) = &waker {
                            w();
                        }
                    }
                })
                .on_magnify(|s: &mut RustZone, ev: MagnifyEvent, tx: &mut Tx| {
                    if ev.delta.abs() > 0.0001 {
                        s.adjust_preview_zoom_immediate(1.0 + ev.delta, Some((ev.x, ev.y)), tx);
                    }
                    true
                })
                .on_wheel(|s: &mut RustZone, ev: WheelEvent, _tx: &mut Tx| {
                    if ev.mods.ctrl || ev.mods.cmd {
                        if ev.dy.abs() > 0.0001 {
                            let raw = (ev.dy * 0.0045).clamp(-0.16, 0.16);
                            let step = if raw.abs() < 0.04 {
                                0.04 * ev.dy.signum()
                            } else {
                                raw
                            };
                            s.set_preview_zoom_target(step.exp(), Some((ev.x, ev.y)));
                        }
                        return true;
                    }
                    false
                })
                .child(pages_col);

            if prev.total_pages > 0 && viewport_w > 0.0 && viewport_h > 0.0 {
                let (glass_fill, glass_rim, glass_shadow) = glass_tokens();
                let digits = prev.total_pages.to_string().len().max(1);
                let wide_sample = format!("{} / {}", "8".repeat(digits), "8".repeat(digits));
                let toolbar_h = if is_mobile { safe_top + 52.0 } else { 52.0 };
                let update_banner_h = if self.update_available.is_some() && !self.update_dismissed {
                    42.0
                } else {
                    0.0
                };
                let body_vp = [
                    viewport_w,
                    (viewport_h - toolbar_h - update_banner_h).max(120.0),
                ];
                if let Ok(mut g) = prev.scroll_pos.lock() {
                    g.1 = body_vp;
                }

                let pill_h = if is_mobile { 34.0 } else { 38.0 };
                let pill_w = if is_mobile {
                    (digits as f32 * 16.0 + 44.0).max(76.0)
                } else {
                    (digits as f32 * 16.0 + 108.0).max(136.0)
                };
                let pill_left = ((body_vp[0] - pill_w) * 0.5).max(12.0);
                let bottom_margin = if is_mobile {
                    safe_bottom.max(10.0) + 16.0
                } else {
                    20.0
                };
                let pill_top = (body_vp[1] - pill_h - bottom_margin).max(8.0);

                let floating_pill = if is_mobile {
                    el().key("preview/page-pill")
                        .absolute(pill_left, pill_top)
                        .size(pill_w, pill_h)
                        .center()
                        .radius(pill_h * 0.5)
                        .continuous_corners()
                        .fill(if cfg!(target_os = "android") {
                            tint(p.panel, 0xE8)
                        } else {
                            glass_fill
                        })
                        .border(1.0, glass_rim)
                        .shadow(8.0, 24.0, glass_shadow)
                        .child(
                            text(wide_sample)
                                .font(font_mono(12.0, 600.0))
                                .color(rgb(p.foreground))
                                .align(rune::Align::Center)
                                .live_text(&prev.page_label),
                        )
                } else {
                    row()
                        .key("preview/page-pill")
                        .absolute(pill_left, pill_top)
                        .size(pill_w, pill_h)
                        .px(6.0)
                        .items_center()
                        .justify_between()
                        .radius(pill_h * 0.5)
                        .continuous_corners()
                        .fill(glass_fill)
                        .border(1.0, glass_rim)
                        .shadow(8.0, 24.0, glass_shadow)
                        .child(motion::interactive(
                            el().key("preview/prev-page")
                                .size(26.0, 26.0)
                                .center()
                                .radius(13.0)
                                .hover_fill(tint(p.foreground, 0x16))
                                .cursor(Cursor::Pointer)
                                .help("Previous page")
                                .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                                    s.step_preview_page(-1, tx);
                                })
                                .child(icon("chevron-left", 14.0, rgb(p.foreground))),
                        ))
                        .child(
                            el().grow(1.0).min_w(0.0).center().child(
                                text(wide_sample)
                                    .w_full()
                                    .font(font_mono(12.5, 600.0))
                                    .color(rgb(p.foreground))
                                    .align(rune::Align::Center)
                                    .live_text(&prev.page_label),
                            ),
                        )
                        .child(motion::interactive(
                            el().key("preview/next-page")
                                .size(26.0, 26.0)
                                .center()
                                .radius(13.0)
                                .hover_fill(tint(p.foreground, 0x16))
                                .cursor(Cursor::Pointer)
                                .help("Next page")
                                .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                                    s.step_preview_page(1, tx);
                                })
                                .child(icon("chevron", 14.0, rgb(p.foreground))),
                        ))
                };

                el().w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .child(scroll_el)
                    .child(floating_pill)
            } else {
                scroll_el
            }
        };

        let mut main_area = row().w_full().grow(1.0).min_h(0.0).child(body);

        if !is_mobile && self.annotations_drawer_open && course_id != 0 {
            let ann = self.annotations.get(course_id, tid);
            let mut drawer_body = col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(12.0)
                .gap(10.0)
                .scroll(scroll_spec());

            let bookmarks = ann.map(|a| a.bookmarks.as_slice()).unwrap_or(&[]);
            let highlights = ann.map(|a| a.highlights.as_slice()).unwrap_or(&[]);
            if bookmarks.is_empty() && highlights.is_empty() {
                drawer_body = drawer_body.child(caption("None yet"));
            } else {
                if !bookmarks.is_empty() {
                    drawer_body = drawer_body.child(
                        text("Bookmarks")
                            .font(font_ui(11.5, 600.0))
                            .color(rgb(p.muted)),
                    );
                    for b in bookmarks {
                        let target_ix = b.page_ix;
                        let label = b.label.clone();
                        let label_rm = b.label.clone();
                        drawer_body = drawer_body.child(
                            row()
                                .key(format!("ann/bm/{tid}/{target_ix}"))
                                .w_full()
                                .items_center()
                                .justify_between()
                                .px(9.0)
                                .py(6.0)
                                .radius(r_sm())
                                .fill(tint(p.foreground, 0x06))
                                .hover_fill(tint(p.accent, 0x16))
                                .cursor(Cursor::Pointer)
                                .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                                    s.jump_preview_to_page(target_ix, Some(tx));
                                })
                                .child(
                                    text(label)
                                        .font(font_ui(12.5, 600.0))
                                        .color(rgb(p.foreground)),
                                )
                                .child(
                                    icon_button(
                                        format!("ann/bm-rm/{tid}/{target_ix}"),
                                        "close",
                                        "Remove",
                                    )
                                    .on_press(
                                        move |s: &mut RustZone| {
                                            s.annotations.toggle_bookmark(
                                                course_id,
                                                tid,
                                                target_ix,
                                                label_rm.clone(),
                                            );
                                        },
                                    ),
                                ),
                        );
                    }
                }
                if !highlights.is_empty() {
                    drawer_body = drawer_body.child(
                        text("Highlights")
                            .font(font_ui(11.5, 600.0))
                            .color(rgb(p.muted)),
                    );
                    for h in highlights {
                        let target_ix = h.page_ix;
                        let hid = h.id;
                        drawer_body =
                            drawer_body.child(
                                col()
                                    .key(format!("ann/hl/{tid}/{hid}"))
                                    .w_full()
                                    .padding(9.0)
                                    .gap(4.0)
                                    .radius(r_sm())
                                    .fill(tint(p.accent, 0x12))
                                    .border(1.0, tint(p.accent, 0x30))
                                    .cursor(Cursor::Pointer)
                                    .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                                        s.jump_preview_to_page(target_ix, Some(tx));
                                    })
                                    .child(
                                        text(h.text.as_str())
                                            .font(font_ui(12.0, 400.0))
                                            .color(rgb(p.foreground))
                                            .wrap()
                                            .max_lines(4),
                                    )
                                    .child(
                                        row()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .child(caption(format!("p. {}", target_ix + 1)))
                                            .child(
                                                icon_button(
                                                    format!("ann/hl-rm/{tid}/{hid}"),
                                                    "close",
                                                    "Remove",
                                                )
                                                .on_press(move |s: &mut RustZone| {
                                                    s.annotations
                                                        .remove_highlight(course_id, tid, hid);
                                                }),
                                            ),
                                    ),
                            );
                    }
                }
            }

            let drawer = col()
                .key("preview/annotations-drawer")
                .w(248.0)
                .h_full()
                .shrink_by(0.0)
                .fill(rgb(p.panel))
                .border_sides([0.0, 0.0, 0.0, 1.0], divider_color())
                .child(
                    row()
                        .w_full()
                        .px(12.0)
                        .py(10.0)
                        .items_center()
                        .justify_between()
                        .child(
                            text("Marks")
                                .font(font_ui(13.0, 700.0))
                                .color(rgb(p.foreground)),
                        )
                        .child(
                            icon_button("ann/close", "close", "Close")
                                .on_press(|s: &mut RustZone| s.annotations_drawer_open = false),
                        ),
                )
                .child(el().w_full().h(1.0).fill(divider_subtle()))
                .child(drawer_body)
                .child(el().w_full().h(1.0).fill(divider_subtle()))
                .child(
                    row().w_full().padding(10.0).child(
                        button("ann/export-revision", "Export Markdown")
                            .w_full()
                            .on_press(|s: &mut RustZone| s.export_course_revision_sheet()),
                    ),
                );
            main_area = main_area.child(drawer);
        }

        if !is_mobile && self.note_editor.as_ref().is_some_and(|n| n.docked) {
            main_area = main_area.child(self.note_editor_panel(true));
        }

        col()
            .w_full()
            .h_full()
            .grow(1.0)
            .min_h(0.0)
            .child(toolbar)
            .child(main_area)
    }

    fn archive_view(&self, listing: &crate::preview::archive::Listing, mobile: bool) -> El {
        use crate::preview::archive::{Branch, Entry};
        let p = palette();
        let pad = if mobile { 14.0 } else { 20.0 };
        let heading = row()
            .w_full()
            .items_center()
            .gap(12.0)
            .child(archive_summary(listing).grow(1.0).min_w(0.0))
            .child(
                button_icon("zip/all", "download", "Extract all")
                    .help("Extract into Downloads")
                    .h(30.0)
                    .px(10.0)
                    .justify_center()
                    .shrink_by(0.0)
                    .on_press(|s: &mut RustZone| s.extract_preview()),
            );
        let nothing = Default::default();
        let closed = self
            .doc_preview
            .as_ref()
            .map_or(&nothing, |doc| &doc.closed_folders);
        let lines = listing.tree(closed);
        let last = lines.len().saturating_sub(1);
        let key = |line: &Branch| match line {
            Branch::Folder { path, .. } => format!("zip/folder/{path}"),
            Branch::File { row, .. } => format!("zip/row/{row}"),
        };
        let list = self.windowed_rows(
            col().w_full(),
            "zip/list".into(),
            lines,
            ARCHIVE_ROW,
            move |_, _, line| key(line),
            move |s, ix, line| {
                let Some(listing) = s.doc_preview.as_ref().and_then(|doc| doc.zip.as_ref()) else {
                    return el();
                };
                let p = palette();
                let bottom = if ix == last { r_lg() } else { 0.0 };
                let save = match line {
                    Branch::File { row, .. } => match listing.rows.get(*row) {
                        Some(Entry::File { index, .. }) => {
                            let index = *index;
                            icon_button(
                                format!("zip/save/{index}"),
                                "download",
                                "Extract into Downloads",
                            )
                            .on_press(move |s: &mut RustZone| s.extract_entries(Some(index)))
                        }
                        _ => return el(),
                    },
                    Branch::Folder { .. } => el(),
                };
                let mut item = archive_line(listing, line, pad, !mobile, Some(save))
                    .key(key(line))
                    .role("button")
                    .focusable(true)
                    .h(ARCHIVE_ROW)
                    .corners([0.0, 0.0, bottom, bottom])
                    .continuous_corners()
                    .border_sides(
                        [if ix > 0 { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
                        divider_subtle(),
                    )
                    .hover_group()
                    .hover_fill(tint(p.foreground, 0x12))
                    .cursor(Cursor::Pointer);
                if crate::ui::striped(ix) {
                    item = item.fill(tint(p.foreground, 0x09));
                }
                let item = match line {
                    Branch::Folder { path, open, .. } => {
                        let (path, open) = (path.clone(), *open);
                        item.help(path.clone()).on_press(move |s: &mut RustZone| {
                            if let Some(doc) = &mut s.doc_preview {
                                if open {
                                    doc.closed_folders.insert(path.clone());
                                } else {
                                    doc.closed_folders.remove(&path);
                                }
                            }
                        })
                    }
                    Branch::File { row, .. } => {
                        let Some(Entry::File {
                            index, crc, name, ..
                        }) = listing.rows.get(*row)
                        else {
                            return el();
                        };
                        let (index, crc) = (*index, *crc);
                        let kind = member_kind(name);
                        let supported = crate::preview::is_previewable(&kind)
                            || crate::preview::archive::image_kind(&kind)
                            || office::is_native_office(&kind);
                        if supported {
                            let title = name.clone();
                            item.help(format!("Preview {name}")).on_press(
                                move |s: &mut RustZone| s.preview_member(index, crc, title.clone()),
                            )
                        } else {
                            item.help(format!("Extract {name} into Downloads"))
                                .on_press(move |s: &mut RustZone| s.extract_entries(Some(index)))
                        }
                    }
                };
                motion::interactive_row(item)
            },
        );
        col()
            .key("scroll/zip")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(rgb(p.background))
            .scroll(scroll_spec())
            .child(
                col()
                    .w_full()
                    .px(if mobile { 12.0 } else { 32.0 })
                    .py(if mobile { 12.0 } else { 20.0 })
                    .child(super::submission::banded_panel(pad, heading, list)),
            )
    }

    fn render_native_workbook(&self, sheets: &[office::Sheet], active_sheet: usize) -> El {
        let p = palette();
        let mut tab_pills = row().gap(6.0).flex_wrap().items_center();
        for (ix, sheet) in sheets.iter().enumerate() {
            let active = ix == active_sheet;
            tab_pills = tab_pills.child(motion::interactive(
                el().key(format!("sheet/{ix}"))
                    .px(11.0)
                    .py(5.0)
                    .radius(r_pill())
                    .continuous_corners()
                    .fill(if active { rgb(p.accent) } else { rgb(p.panel) })
                    .border(
                        1.0,
                        if active {
                            rgb(p.accent)
                        } else {
                            tint(p.foreground, 0x16)
                        },
                    )
                    .motion(motion::snappy())
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| {
                        s.select_sheet(ix);
                    })
                    .child(
                        text(sheet.name.as_str())
                            .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                            .color(if active {
                                contrast_text(p.accent)
                            } else {
                                rgb(p.muted)
                            }),
                    ),
            ));
        }

        let dims_label = sheets
            .get(active_sheet)
            .filter(|s| s.loaded)
            .map(|s| format!("{} rows, {} columns", s.rows.len(), s.col_count))
            .unwrap_or_default();

        let tabs = row()
            .w_full()
            .px(20.0)
            .py(10.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .border_sides([0.0, 0.0, 1.0, 0.0], divider_subtle())
            .child(tab_pills)
            .child(
                text(dims_label)
                    .font(font_mono(11.0, 500.0))
                    .color(rgb(p.muted))
                    .shrink_by(0.0),
            );

        if sheets.get(active_sheet).is_some_and(|s| !s.loaded) {
            return col()
                .w_full()
                .child(tabs)
                .child(el().px(20.0).py(16.0).child(caption("Loading worksheet…")));
        }

        let grid_line = tint(p.foreground, 0x12);
        let header_bg = rgb(p.raised);
        let gutter_w = 44.0;

        let mut grid = col()
            .key(format!("workbook/grid/{active_sheet}"))
            .radius(8.0)
            .continuous_corners()
            .border(1.0, tint(p.foreground, 0x1a))
            .fill(rgb(p.background));

        if let Some(sheet) = sheets.get(active_sheet) {
            let col_count = sheet.col_count;
            let widths = &sheet.col_widths;

            if col_count == 0 {
                grid = grid.child(el().px(16.0).py(14.0).child(caption("Empty worksheet")));
            } else {
                // Column header row (A, B, C, ...)
                let mut hdr = row()
                    .fill(header_bg)
                    .border_sides([0.0, 0.0, 1.0, 0.0], tint(p.foreground, 0x1a))
                    .child(
                        el().w(gutter_w)
                            .shrink_by(0.0)
                            .px(6.0)
                            .py(6.0)
                            .border_sides([0.0, 1.0, 0.0, 0.0], grid_line),
                    );
                for (c, &w) in widths.iter().enumerate().take(col_count) {
                    hdr = hdr.child(
                        el().w(w)
                            .shrink_by(0.0)
                            .px(10.0)
                            .py(6.0)
                            .items_center()
                            .justify_center()
                            .border_sides(
                                [0.0, if c + 1 < col_count { 1.0 } else { 0.0 }, 0.0, 0.0],
                                grid_line,
                            )
                            .child(
                                text(office::col_letter(c))
                                    .font(font_mono(11.0, 600.0))
                                    .color(rgb(p.muted)),
                            ),
                    );
                }
                grid = grid.child(hdr);

                // Data rows virtualized so large workbooks only mount visible rows.
                let row_indices: Vec<usize> = (0..sheet.rows.len()).collect();
                let data_rows = self.windowed_rows(
                    col(),
                    format!("sheet/{active_sheet}/rows"),
                    row_indices,
                    34.0,
                    move |_, _, &r_ix| format!("sheet/{active_sheet}/r/{r_ix}"),
                    move |s, _, &r_ix| {
                        let Some(office::NativeOfficeDoc::Workbook(sheets)) =
                            s.doc_preview.as_ref().and_then(|d| d.office.as_ref())
                        else {
                            return el();
                        };
                        let Some(sheet) = sheets.get(active_sheet) else {
                            return el();
                        };
                        let Some(srow) = sheet.rows.get(r_ix) else {
                            return el();
                        };
                        let p = palette();
                        let grid_line = tint(p.foreground, 0x12);
                        let col_count = sheet.col_count;
                        let widths = &sheet.col_widths;
                        let row_bg = if r_ix % 2 == 1 {
                            rgb(p.panel)
                        } else {
                            rgb(p.background)
                        };
                        let mut trow = row()
                            .key(format!("sheet/{active_sheet}/r/{r_ix}"))
                            .fill(row_bg)
                            .border_sides([0.0, 0.0, 1.0, 0.0], grid_line)
                            .child(
                                el().w(gutter_w)
                                    .shrink_by(0.0)
                                    .px(8.0)
                                    .py(7.0)
                                    .fill(rgb(p.panel))
                                    .justify_end()
                                    .border_sides([0.0, 1.0, 0.0, 0.0], grid_line)
                                    .child(
                                        text(srow.row_num.to_string())
                                            .font(font_mono(11.0, 500.0))
                                            .color(rgb(p.muted)),
                                    ),
                            );

                        let mut c = 0;
                        while c < col_count {
                            let cell = srow.cells.get(c);
                            let span = cell.map_or(1, |x| x.col_span as usize);
                            if span == 0 {
                                c += 1;
                                continue;
                            }
                            let end_c = (c + span).min(col_count);
                            let cell_w: f32 = widths[c..end_c].iter().sum();
                            let is_banner =
                                cell.is_some_and(|x| x.header_fill) || (r_ix == 0 && span > 1);
                            let is_bold = cell.is_some_and(|x| x.bold)
                                || (r_ix == 0 && cell.is_some_and(|x| !x.text.is_empty()));
                            let is_numeric = cell.is_some_and(|x| x.numeric);

                            let mut box_el =
                                el().w(cell_w).shrink_by(0.0).px(10.0).py(7.0).border_sides(
                                    [0.0, if end_c < col_count { 1.0 } else { 0.0 }, 0.0, 0.0],
                                    grid_line,
                                );
                            if is_banner {
                                box_el = box_el.fill(tint(p.accent, 0x1c));
                            } else if r_ix == 0 {
                                box_el = box_el.fill(rgb(p.raised));
                            }
                            if is_numeric {
                                box_el = box_el.justify_end();
                            }

                            if let Some(cell) = cell
                                && !cell.text.is_empty()
                            {
                                let weight = if is_bold { 600.0 } else { 400.0 };
                                let font = if is_numeric {
                                    font_mono(12.5, weight)
                                } else {
                                    font_ui(13.0, weight)
                                };
                                box_el = box_el.child(
                                    text(cell.text.as_str())
                                        .font(font)
                                        .color(rgb(p.foreground))
                                        .w_full()
                                        .wrap()
                                        .selectable(true),
                                );
                            }
                            trow = trow.child(box_el);
                            c = end_c;
                        }
                        trow
                    },
                );
                grid = grid.child(data_rows);
            }
        }

        col().w_full().grow(1.0).min_h(0.0).child(tabs).child(
            col()
                .key(format!("scroll/workbook/{active_sheet}"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll_xy()
                .child(el().px(20.0).py(14.0).child(grid)),
        )
    }
}

const ARCHIVE_ROW: f32 = 44.0;

fn member_kind(name: &str) -> String {
    name.rsplit_once('.')
        .map_or(String::new(), |(_, kind)| kind.to_ascii_uppercase())
}

/// How many files an archive has, and their size once extracted.
pub(super) fn archive_summary(listing: &crate::preview::archive::Listing) -> El {
    let files = if listing.files == 1 { "file" } else { "files" };
    row()
        .items_center()
        .gap(10.0)
        .child(super::submission::section_title(&format!(
            "{} {files}",
            listing.files
        )))
        .child(
            text(crate::cache::format_bytes(listing.bytes))
                .font(font_ui(12.5, 400.0))
                .color(tint(palette().foreground, 0x98))
                .help("Size once extracted"),
        )
}

/// A folder or file in an archive's tree, set in as deep as it is. `wide` sets deeper ones
/// further in. A file's `save` button takes the place of its size while it's pointed at, or
/// sits beside it on phones, so sizes and counts all end at the same edge.
pub(super) fn archive_line(
    listing: &crate::preview::archive::Listing,
    line: &crate::preview::archive::Branch,
    pad: f32,
    wide: bool,
    save: Option<El>,
) -> El {
    use crate::preview::archive::{Branch, Entry};
    const SAVE: f32 = 34.0;
    let p = palette();
    let quiet = tint(p.foreground, 0x98);
    let step = if wide { 26.0 } else { 18.0 };
    let base = |depth: usize| {
        row()
            .w_full()
            .pl(pad + step * depth.min(8) as f32)
            .pr(pad)
            .items_center()
            .gap(12.0)
    };
    let label = |name: &str, weight: f32| {
        text(name)
            .font(font_ui(13.0, weight))
            .color(rgb(p.foreground))
            .grow(1.0)
            .min_w(0.0)
            .truncate()
            .help_when_truncated(name.to_owned())
    };
    let note = |note: String| {
        text(note)
            .font(font_ui(12.0, 400.0))
            .color(quiet)
            .shrink_by(0.0)
    };
    let slot = |glyph: El| el().size(20.0, 20.0).shrink_by(0.0).center().child(glyph);
    match line {
        Branch::Folder {
            name,
            files,
            depth,
            open,
            ..
        } => base(*depth)
            .child(slot(icon(
                if *open { "folder_open" } else { "folder" },
                18.0,
                tint(p.foreground, 0xb0),
            )))
            .child(label(name, 600.0))
            .child(note(format!(
                "{files} {}",
                if *files == 1 { "file" } else { "files" }
            )))
            .children((!wide && save.is_some()).then(|| el().w(SAVE).shrink_by(0.0))),
        Branch::File { row: at, depth } => {
            let Some(Entry::File { name, size, .. }) = listing.rows.get(*at) else {
                return el();
            };
            let (glyph, color) = super::kind_icon_and_color(&member_kind(name));
            // Only types with an icon of their own get a colour.
            let color = if glyph == "file" { quiet } else { rgb(color) };
            let size = note(crate::cache::format_bytes(*size));
            let item = base(*depth)
                .child(slot(icon(glyph, 17.0, color)))
                .child(label(name, 450.0));
            match save {
                None => item.child(size),
                Some(save) if wide => item.child(
                    row()
                        .min_w(SAVE)
                        .h(SAVE)
                        .shrink_by(0.0)
                        .items_center()
                        .justify_end()
                        .child(size.group_opacity(1.0, 0.0))
                        .child(
                            // Past the edge by its own padding, so the arrow lines up.
                            save.size(SAVE, SAVE)
                                .pin(None, Some(0.0), Some(-9.0), None)
                                .group_opacity(0.0, 1.0),
                        ),
                ),
                Some(save) => item.child(size).child(save.size(SAVE, SAVE)),
            }
        }
    }
}

pub(super) fn source_view(
    source: &crate::preview::listing::Source,
    title: &str,
    kind: &str,
    is_mobile: bool,
) -> El {
    let p = palette();
    let size = if is_mobile { 12.5 } else { 14.0 };
    let lang = crate::preview::listing::source_lang(title, kind);
    let chunks = source.highlighted_chunks(lang, crate::preview::listing::source_colors());
    let wrap = source.wrap.unwrap_or(is_mobile);
    let count = chunks.len();
    let render = move |ix: usize| {
        let chunk = &chunks[ix];
        let p = palette();
        let code = text(chunk.text.as_str())
            .key(format!("preview/source-code/{ix}"))
            .font(font_mono(size, 400.))
            .color(rgb(p.foreground))
            .spans(chunk.spans.clone())
            .selectable(true)
            .selection_color(tint(p.accent, 0x42));
        if wrap {
            code.w_full().wrap_anywhere()
        } else {
            code
        }
    };

    let code = if count > 1 {
        col()
            .w_full()
            .key("preview/source-code")
            .growth(rune::GrowthSpec::default())
            .virtual_rows::<RustZone>(
                count,
                size * 65.,
                |_, ix| format!("preview/code-row/{ix}").into(),
                move |_, ix| render(ix),
            )
    } else if count == 1 {
        render(0).key("preview/source-code")
    } else {
        el()
    };
    el().w_full()
        .fill(rgb(p.background))
        .px(if is_mobile { 8.0 } else { 16.0 })
        .py(16.0)
        .child(code)
}
