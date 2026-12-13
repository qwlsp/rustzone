//! Assignment detail, feedback, and submission view with native file picker and `TextEdit` comment box.
use crate::{
    RustZone,
    api::format_iso_short,
    cache, motion,
    theme::palette,
    ui::{
        assessment_loading_state, button_accent, caption, divider_color, divider_subtle, font_ui,
        glass_circle_button, h_divider, icon, icon_button, pill, r_lg, r_md, r_sm, rgb,
        scroll_spec, tint,
    },
    views::feeds::format_compact_due,
};
use rune::{Cursor, El, Tx, col, el, row, text, text_input};

impl RustZone {
    pub fn assignment_view(&self, is_mobile: bool, safe_area: [f32; 4], viewport_w: f32) -> El {
        let [safe_top, safe_right, _safe_bottom, safe_left] = safe_area;
        let p = palette();
        let Some(a) = &self.assignment else {
            return el();
        };

        let title = a
            .detail
            .as_ref()
            .map(|d| d.name.clone())
            .or_else(|| a.topic.as_ref().map(|t| t.title.clone()))
            .unwrap_or_else(|| "Assignment".into());

        let mobile_toolbar = if is_mobile {
            Some(
                row()
                    .key("assign/toolbar")
                    .w_full()
                    .pt(safe_top + 8.0)
                    .pb(8.0)
                    .pl(safe_left + 12.0)
                    .pr(safe_right + 12.0)
                    .items_center()
                    .gap(10.0)
                    .fill(rgb(p.background))
                    .child(
                        glass_circle_button("assign/back", "back", "Back")
                            .on_press(|s: &mut RustZone| s.navigate_back()),
                    )
                    .child(
                        text(title.as_str())
                            .font(font_ui(15.5, 600.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    ),
            )
        } else {
            None
        };

        let body = if a.loading {
            assessment_loading_state(
                "loading/assignment",
                "Loading assignment…",
                self.assessment_load_progress.as_ref(),
            )
        } else if let Some(err) = &a.error
            && a.detail.is_none()
        {
            col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(8.0)
                .child(icon("lock", 26.0, rgb(p.red)))
                .child(caption(err.clone()))
        } else if let Some(detail) = &a.detail {
            let width = (viewport_w - safe_left - safe_right - if is_mobile { 28. } else { 56. })
                .min(1540.);
            let has_reports = detail
                .submissions
                .iter()
                .flat_map(|s| &s.files)
                .any(|f| f.turnitin.is_some());
            let max_width = if !detail.rubrics.is_empty() {
                width.max(1.)
            } else if detail.submitted || has_reports {
                860.
            } else {
                580.
            };
            let mut inner = col().w_full().max_w(max_width).gap(16.0);

            let badge = |glyph: &str, value: &str, hint: &str, color: u32| {
                let mut chip = row()
                    .items_center()
                    .gap(5.)
                    .px(8.)
                    .py(4.)
                    .radius(r_sm())
                    .fill(tint(color, 0x20))
                    .label(hint)
                    .help(hint)
                    .child(icon(glyph, 13., rgb(color)));
                if !value.is_empty() {
                    chip = chip.child(
                        text(value.to_owned())
                            .font(font_ui(11.5, 600.))
                            .color(rgb(color)),
                    );
                }
                chip
            };
            let mut meta = row()
                .items_center()
                .gap(7.)
                .flex_wrap()
                .child(if detail.submitted {
                    badge("check", "", "Submitted", p.green)
                } else {
                    badge("upload", "Not submitted", "Not submitted", p.muted)
                });
            if let Some(date) = &detail.due_date {
                meta = meta.child(badge(
                    "calendar",
                    &format_compact_due(date),
                    &format!("Due {}", format_iso_short(date)),
                    p.yellow,
                ));
            }
            if let Some(score) = &detail.score {
                meta = meta.child(badge("award", score, &format!("Grade {score}"), p.accent));
            }
            if let Some(date) = &detail.feedback_date {
                let mut parts = date.split_whitespace();
                let short = match (parts.next(), parts.next()) {
                    (Some(day), Some(month)) if day.parse::<u8>().is_ok() => {
                        format!("{} {day}", month.chars().take(3).collect::<String>())
                    }
                    _ => String::new(),
                };
                meta = meta.child(badge(
                    "discussion",
                    &short,
                    &format!("Feedback {date}"),
                    p.blue,
                ));
            }
            if is_mobile {
                inner = inner.child(meta);
            } else {
                inner = inner.child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text(detail.name.as_str())
                                .font(font_ui(22.0, 700.0))
                                .color(rgb(p.foreground))
                                .wrap(),
                        )
                        .child(meta),
                );
            }

            // Feedback card if graded
            if detail.feedback_text.is_some() || !detail.feedback_attachments.is_empty() {
                let mut fb = col()
                    .w_full()
                    .padding(16.0)
                    .gap(10.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(tint(p.green, 0x16))
                    .border(1.0, tint(p.green, 0x44))
                    .child(
                        text("Feedback")
                            .font(font_ui(14.0, 700.0))
                            .color(rgb(p.green)),
                    );
                if let Some(txt) = &detail.feedback_text {
                    fb = fb.child(
                        text(txt.as_str())
                            .font(font_ui(13.0, 400.0))
                            .color(rgb(p.foreground))
                            .wrap()
                            .selectable(true),
                    );
                }
                if !detail.feedback_attachments.is_empty() {
                    let mut att_col = col().w_full().gap(6.0);
                    for (f_ix, att) in detail.feedback_attachments.iter().enumerate() {
                        let name_open = att.name.clone();
                        let url_open = att.url.clone();
                        let name_dl = att.name.clone();
                        let url_dl = att.url.clone();
                        let ext = att
                            .name
                            .rsplit('.')
                            .next()
                            .filter(|s| !s.is_empty() && s.len() <= 6 && *s != att.name)
                            .unwrap_or("")
                            .to_ascii_uppercase();
                        let ic = match ext.as_str() {
                            "PDF" => "file-pdf",
                            "PPTX" | "PPT" => "file-slides",
                            "XLSX" | "XLS" | "CSV" => "file-sheet",
                            "ZIP" | "TAR" | "GZ" => "file-zip",
                            _ => "file_text",
                        };
                        att_col = att_col.child(motion::interactive(
                            row()
                                .key(format!("assign/fb-att/{f_ix}"))
                                .on_secondary_press_local(crate::context_menu::attachment_handler(
                                    att.name.clone(),
                                    att.url.clone(),
                                ))
                                .has_popup(rune::HasPopup::Menu)
                                .w_full()
                                .px(12.0)
                                .py(8.0)
                                .items_center()
                                .justify_between()
                                .gap(10.0)
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(rgb(p.panel))
                                .border(1.0, tint(p.green, 0x44))
                                .hover_fill(rgb(p.raised))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    s.open_assignment_file(
                                        name_open.clone(),
                                        url_open.clone(),
                                        false,
                                    );
                                })
                                .child(
                                    row()
                                        .items_center()
                                        .gap(8.0)
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .child(icon(ic, 14.5, rgb(p.green)))
                                        .child(
                                            text(att.name.as_str())
                                                .font(font_ui(13.0, 500.0))
                                                .color(rgb(p.foreground))
                                                .grow(1.0)
                                                .min_w(0.0)
                                                .truncate(),
                                        ),
                                )
                                .child(
                                    row()
                                        .items_center()
                                        .gap(6.0)
                                        .child(if !ext.is_empty() {
                                            pill(&ext, p.green)
                                        } else {
                                            el()
                                        })
                                        .child(
                                            icon_button(
                                                format!("assign/fb-dl/{f_ix}"),
                                                "download",
                                                "Download to Downloads",
                                            )
                                            .on_press(
                                                move |s: &mut RustZone| {
                                                    s.open_assignment_file(
                                                        name_dl.clone(),
                                                        url_dl.clone(),
                                                        true,
                                                    );
                                                },
                                            ),
                                        ),
                                ),
                        ));
                    }
                    fb = fb.child(att_col);
                }
                inner = inner.child(fb);
            }

            for (i, report) in detail.rubrics.iter().enumerate() {
                inner = inner.child(crate::rubric::report_view(
                    report,
                    width,
                    i,
                    Some(&a.expanded_rubrics),
                ));
            }

            if detail.rubrics.iter().any(|report| report.incomplete) {
                let course = detail.course_id;
                inner = inner.child(
                    crate::ui::button_icon(
                        "assign/rubric-web",
                        "external",
                        "Assignments in Brightspace",
                    )
                    .on_press(move |s: &mut RustZone| {
                        s.open_url(&format!(
                            "/d2l/lms/dropbox/user/folders_list.d2l?ou={course}"
                        ))
                    }),
                );
            }

            // Instructions
            if let Some(doc) = &a.instructions_doc {
                inner = inner.child(
                    col()
                        .w_full()
                        .padding(18.0)
                        .gap(12.0)
                        .radius(r_md())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .child(
                            text("Instructions")
                                .font(font_ui(14.0, 700.0))
                                .color(rgb(p.foreground)),
                        )
                        .child(h_divider())
                        .child(self.render_doc_blocks(doc, 13.5)),
                );
            } else if !detail.instructions_text.trim().is_empty() {
                inner = inner.child(
                    col()
                        .w_full()
                        .padding(18.0)
                        .gap(10.0)
                        .radius(r_md())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .child(
                            text("Instructions")
                                .font(font_ui(14.0, 700.0))
                                .color(rgb(p.foreground)),
                        )
                        .child(
                            text(detail.instructions_text.as_str())
                                .font(font_ui(13.0, 400.0))
                                .color(rgb(p.foreground))
                                .wrap()
                                .selectable(true),
                        ),
                );
            }

            // Submission card
            let drop_zone = motion::interactive(
                col()
                    .key("assign/choose-files")
                    .w_full()
                    .py(18.0)
                    .px(14.0)
                    .center()
                    .gap(6.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(tint(p.foreground, 0x06))
                    .border(1.0, divider_color())
                    .hover_fill(tint(p.accent, 0x10))
                    .hover_border(tint(p.accent, 0x44))
                    .cursor(Cursor::Pointer)
                    .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                        s.pick_assignment_files(tx);
                    })
                    .child(icon("upload", 20.0, rgb(p.accent)))
                    .child(
                        text(if a.selected_files.is_empty() {
                            "Choose files"
                        } else {
                            "Add more files"
                        })
                        .font(font_ui(13.5, 600.0))
                        .color(rgb(p.foreground)),
                    )
                    .child(if is_mobile {
                        el()
                    } else {
                        caption(format!(
                            "or press {}V to paste",
                            crate::platform::MOD_PREFIX
                        ))
                    }),
            );

            let mut sub_card = col()
                .w_full()
                .padding(16.0)
                .gap(12.0)
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .child(drop_zone);

            if !a.selected_files.is_empty() {
                let mut files_col = col().w_full().gap(6.0);
                for (ix, path) in a.selected_files.iter().enumerate() {
                    let fname = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("file")
                        .to_owned();
                    files_col = files_col.child(
                        row()
                            .key(format!("assign/file/{ix}"))
                            .on_secondary_press_local(crate::context_menu::local_file_handler(
                                path.clone(),
                            ))
                            .has_popup(rune::HasPopup::Menu)
                            .w_full()
                            .px(12.0)
                            .py(8.0)
                            .items_center()
                            .justify_between()
                            .gap(8.0)
                            .radius(r_sm())
                            .fill(rgb(p.raised))
                            .child(
                                text(fname)
                                    .font(font_ui(12.5, 500.0))
                                    .color(rgb(p.foreground))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(
                                icon_button(format!("assign/rm/{ix}"), "trash", "Remove").on_press(
                                    move |s: &mut RustZone| {
                                        if let Some(av) = &mut s.assignment
                                            && ix < av.selected_files.len()
                                        {
                                            av.selected_files.remove(ix);
                                        }
                                    },
                                ),
                            ),
                    );
                }
                sub_card = sub_card.child(files_col);
            }

            sub_card = sub_card
                .child(
                    el().w_full()
                        .min_h(64.0)
                        .padding(12.0)
                        .radius(r_md())
                        .continuous_corners()
                        .fill(rgb(p.background))
                        .border(1.0, divider_subtle())
                        .child(
                            text_input(&self.assignment_comment_edit, font_ui(13.0, 400.0))
                                .key("assign/comment")
                                .label("Submission comment")
                                .w_full()
                                .color(rgb(p.foreground))
                                .placeholder("Optional comment…", rgb(p.muted))
                                .on_edit(|s: &mut RustZone| &mut s.assignment_comment_edit),
                        ),
                )
                .child(
                    button_accent(
                        "assign/submit",
                        if a.submitting {
                            "Submitting…"
                        } else {
                            "Submit"
                        },
                    )
                    .w_full()
                    .justify_center()
                    .py(10.0)
                    .on_press(|s: &mut RustZone| s.submit_assignment_work()),
                );
            if let Some(ok) = &a.success {
                sub_card = sub_card.child(pill(ok.clone(), p.green));
            } else if let Some(err) = &a.error {
                sub_card = sub_card.child(pill(err.clone(), p.red));
            }

            let collapsed = detail.submitted
                && !a.show_submission_form
                && a.selected_files.is_empty()
                && !a.submitting
                && a.success.is_none()
                && a.error.is_none()
                && self.assignment_comment_edit.text.is_empty();
            if !collapsed {
                inner = inner.child(sub_card);
            }

            if detail.submitted || !detail.submissions.is_empty() {
                let course_id = detail.course_id;
                let folder_id = detail.id;
                let mut heading = row()
                    .key("assign/history-heading")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(12.)
                    .child(
                        text("Previous submissions")
                            .font(font_ui(16., 650.))
                            .color(rgb(p.foreground)),
                    );
                if detail.submitted {
                    let (label, hint, url) = match &detail.feedback_page {
                        Some(path) => ("Feedback", "View feedback in Brightspace", path.clone()),
                        None => (
                            "History",
                            "View submission history in Brightspace",
                            format!(
                                "/d2l/lms/dropbox/user/folders_history.d2l?db={folder_id}&ou={course_id}"
                            ),
                        ),
                    };
                    let mut actions = row().items_center().flex_wrap().gap(9.).child(
                        crate::ui::button_icon("assign/history-web", "external", label)
                            .label(hint)
                            .help(hint)
                            .h(38.)
                            .px(14.)
                            .justify_center()
                            .fill(tint(p.blue, 0x18))
                            .border(1., tint(p.blue, 0x60))
                            .hover_fill(tint(p.blue, 0x32))
                            .on_press(move |s: &mut RustZone| s.open_url(&url)),
                    );
                    if collapsed {
                        actions = actions.child(
                            crate::ui::button_icon_accent(
                                "assign/show-form",
                                "upload",
                                "New submission",
                            )
                            .h(38.)
                            .justify_center()
                            .on_press(|s: &mut RustZone| {
                                if let Some(a) = &mut s.assignment {
                                    a.show_submission_form = true;
                                }
                            }),
                        );
                    }
                    heading = heading.child(actions);
                }
                let mut prev_col = col().w_full().gap(12.).child(heading);
                if detail.submissions.is_empty() {
                    prev_col=prev_col.child(caption("RustZone couldn’t load the submission details. Check Brightspace for your files and any Turnitin reports.").wrap());
                }
                for (s_ix, sub) in detail.submissions.iter().enumerate() {
                    let sub_id = sub.id;
                    let date = sub
                        .submission_date
                        .as_deref()
                        .map(format_iso_short)
                        .unwrap_or_default();
                    let mut sub_box = col()
                        .w_full()
                        .padding(12.0)
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .child(
                            row()
                                .w_full()
                                .flex_wrap()
                                .gap(8.)
                                .items_center()
                                .justify_between()
                                .child(
                                    text(format!("Submission #{sub_id}"))
                                        .font(font_ui(13., 600.))
                                        .color(rgb(p.foreground)),
                                )
                                .child(caption(date)),
                        );
                    if !sub.comment_text.trim().is_empty() {
                        sub_box = sub_box.child(
                            text(sub.comment_text.as_str())
                                .font(font_ui(12.5, 400.0))
                                .color(rgb(p.muted))
                                .wrap(),
                        );
                    }
                    for (fl_ix, fl) in sub.files.iter().enumerate() {
                        let fid = fl.file_id;
                        let name_open = fl.file_name.clone();
                        let name_dl = fl.file_name.clone();
                        let url_open = fl.download_url.clone();
                        let url_dl = fl.download_url.clone();
                        let size_str = cache::format_bytes(fl.size);
                        sub_box = sub_box.child(motion::interactive(
                            row()
                                .key(format!("assign/prev/{s_ix}/{fl_ix}"))
                                .on_secondary_press_local(crate::context_menu::submission_handler(
                                    fl.file_name.clone(),
                                    fl.download_url.clone(),
                                    [course_id, folder_id, sub_id, fid],
                                ))
                                .has_popup(rune::HasPopup::Menu)
                                .w_full()
                                .px(10.0)
                                .py(7.0)
                                .items_center()
                                .justify_between()
                                .gap(10.0)
                                .radius(r_sm())
                                .fill(rgb(p.raised))
                                .hover_fill(tint(p.accent, 0x16))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    if let Some(url) = &url_open {
                                        s.open_assignment_file(
                                            name_open.clone(),
                                            url.clone(),
                                            false,
                                        );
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
                                        .items_center()
                                        .gap(8.0)
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .child(icon("file_text", 13.5, rgb(p.accent)))
                                        .child(
                                            text(fl.file_name.as_str())
                                                .font(font_ui(12.5, 500.0))
                                                .color(rgb(p.foreground))
                                                .grow(1.0)
                                                .min_w(0.0)
                                                .truncate(),
                                        ),
                                )
                                .child(
                                    row()
                                        .items_center()
                                        .gap(6.0)
                                        .child(caption(size_str))
                                        .child(
                                            icon_button(
                                                format!("assign/prev-dl/{s_ix}/{fl_ix}"),
                                                "download",
                                                "Download to Downloads",
                                            )
                                            .on_press(
                                                move |s: &mut RustZone| {
                                                    if let Some(url) = &url_dl {
                                                        s.open_assignment_file(
                                                            name_dl.clone(),
                                                            url.clone(),
                                                            true,
                                                        );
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
                                                },
                                            ),
                                        ),
                                ),
                        ));
                        if let Some(info) = &fl.turnitin {
                            let mut reports =
                                row().w_full().items_center().flex_wrap().gap(10.).child(
                                    text("Turnitin")
                                        .font(font_ui(13., 600.))
                                        .color(rgb(p.foreground)),
                                );
                            if let Some(score) = info.similarity {
                                reports =
                                    reports.child(pill(format!("{score}% similarity"), p.blue));
                            } else if info.pending {
                                reports = reports.child(caption("Report pending"));
                            } else if info.report_url.is_none() {
                                reports = reports.child(caption("No similarity report"));
                            }
                            for (action, label, url) in [
                                ("report", "Similarity report", info.report_url.clone()),
                                ("grading", "Online grading", info.grading_url.clone()),
                            ] {
                                if let Some(url) = url {
                                    reports = reports.child(
                                        crate::ui::button_icon(
                                            format!("assign/turnitin/{s_ix}/{fl_ix}/{action}"),
                                            "external",
                                            label,
                                        )
                                        .on_press(move |s: &mut RustZone| s.open_url(&url)),
                                    );
                                }
                            }
                            sub_box = sub_box.child(reports);
                        }
                    }
                    prev_col = prev_col.child(sub_box);
                }
                inner = inner.child(prev_col);
            }

            col()
                .key("scroll/assignment")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .child(
                    col()
                        .w_full()
                        .items_center()
                        .px(if is_mobile { 14. } else { 28. })
                        .py(24.0)
                        .child(inner),
                )
        } else {
            col()
                .w_full()
                .grow(1.0)
                .center()
                .child(caption("No details"))
        };

        let mut root = col().w_full().grow(1.0).min_h(0.0);
        if let Some(tb) = mobile_toolbar {
            root = root.child(tb);
        }
        root.child(body)
    }
}
