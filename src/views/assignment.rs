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
    views::courses::month_name,
};
use rune::{Cursor, El, Tx, col, el, row, text, text_input};

pub(super) fn assignment_date(raw: &str) -> String {
    let local = format_iso_short(raw);
    let (date, time) = local.split_once(' ').unwrap_or((&local, ""));
    let mut parts = date.split('-');
    if let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
        && year.len() == 4
        && let Ok(month @ 1..=12) = month.parse::<u32>()
        && let Ok(day @ 1..=31) = day.parse::<u32>()
    {
        let mut label = format!("{day} {} {year}", month_name(month));
        if !time.is_empty() {
            label.push_str(", ");
            label.push_str(time);
        }
        return label;
    }
    local
}

fn submission_timestamp(label: &str) -> (&str, Option<String>) {
    let Some((date, time)) = label.rsplit_once(", ") else {
        // Brightspace also sends already formatted dates with a 12-hour time.
        for suffix in [" AM", " PM"] {
            if let Some((date, clock)) = label.strip_suffix(suffix).and_then(|v| v.rsplit_once(' '))
                && clock.contains(':')
            {
                return (date, Some(format!("at {clock}{suffix}")));
            }
        }
        return (label, None);
    };
    if let Some((hour, minute)) = time.split_once(':')
        && let Ok(hour @ 0..=23) = hour.parse::<u8>()
        && let Ok(minute @ 0..=59) = minute.parse::<u8>()
    {
        let period = if hour < 12 { "AM" } else { "PM" };
        let hour = (hour + 11) % 12 + 1;
        return (date, Some(format!("at {hour}:{minute:02} {period}")));
    }
    (label, None)
}

#[test]
fn submission_times_read_naturally() {
    for (input, expected) in [
        ("9 December 2026, 19:50", "at 7:50 PM"),
        ("9 December 2026, 00:05", "at 12:05 AM"),
        ("9 December 2026, 12:00", "at 12:00 PM"),
        ("9 December 2026 10:16 AM", "at 10:16 AM"),
    ] {
        let (date, time) = submission_timestamp(input);
        assert_eq!(date, "9 December 2026");
        assert_eq!(time.as_deref(), Some(expected));
    }
    assert_eq!(
        submission_timestamp("9 December 2026"),
        ("9 December 2026", None)
    );
}

#[test]
fn assignment_dates_use_full_months_and_preserve_brightspace_text() {
    assert_eq!(assignment_date("2026-12-10"), "10 December 2026");
    assert_eq!(assignment_date("2026-01-05"), "5 January 2026");
    let human = "10 December 2026 11:23 AM";
    assert_eq!(assignment_date(human), human);
}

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
                        text("Assignment")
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
                if a.pending_nav.is_some() {
                    "Connecting to LearningZone…"
                } else {
                    "Loading assignment…"
                },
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
            let has_feedback =
                detail.feedback_text.is_some() || !detail.feedback_attachments.is_empty();
            let has_instructions =
                a.instructions_doc.is_some() || !detail.instructions_text.trim().is_empty();
            let max_width = if detail.rubrics.is_empty() {
                840.
            } else {
                width.max(1.)
            };
            let padding = if is_mobile { 12. } else { 18. };
            let page = col()
                .w_full()
                .max_w(max_width)
                .gap(if is_mobile { 16. } else { 24. });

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
                    badge("check", "Submitted", "Submitted", p.green)
                } else {
                    badge("upload", "Not submitted", "Not submitted", p.foreground)
                });
            if let Some(date) = &detail.due_date {
                meta = meta.child(badge(
                    "calendar",
                    &format!("Due {}", assignment_date(date)),
                    &format!("Due {}", assignment_date(date)),
                    p.yellow,
                ));
            }
            if let Some(score) = &detail.score {
                meta = meta.child(badge(
                    "award",
                    &format!("Grade {score}"),
                    &format!("Grade {score}"),
                    p.accent,
                ));
            }
            if let Some(date) = &detail.feedback_date
                && !has_feedback
            {
                meta = meta.child(badge(
                    "discussion",
                    &format!("Feedback {}", assignment_date(date)),
                    date,
                    p.blue,
                ));
            }
            let page = page.child(
                col()
                    .w_full()
                    .gap(12.)
                    .child(
                        text(title.as_str())
                            .key("assign/title")
                            .w_full()
                            .font(font_ui(if is_mobile { 19. } else { 24. }, 700.))
                            .color(rgb(p.foreground))
                            .wrap(),
                    )
                    .child(meta),
            );
            let mut inner = col().key("assign/details").w_full().min_w(0.).gap(16.);

            if has_feedback {
                let mut fb = col()
                    .w_full()
                    .padding(padding)
                    .gap(10.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(tint(p.green, 0x0c))
                    .border(1.0, tint(p.green, 0x32))
                    .child({
                        let heading = row()
                            .w_full()
                            .items_center()
                            .gap(8.)
                            .flex_wrap()
                            .child(icon("discussion", 16., rgb(p.green)))
                            .child(
                                text("Feedback")
                                    .font(font_ui(15., 650.))
                                    .color(rgb(p.foreground)),
                            );
                        if let Some(date) = &detail.feedback_date {
                            heading.child(caption(assignment_date(date)))
                        } else {
                            heading
                        }
                    });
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
                                .border(1.0, tint(p.green, 0x32))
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
                                            text(crate::ui::breakable_name(&att.name))
                                                .font(font_ui(13.0, 500.0))
                                                .color(rgb(p.foreground))
                                                .grow(1.0)
                                                .min_w(0.0)
                                                .wrap(),
                                        ),
                                )
                                .child(
                                    row()
                                        .items_center()
                                        .gap(6.0)
                                        .child(if !is_mobile && !ext.is_empty() {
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
                        .padding(padding)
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
                        .padding(padding)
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

            let details = inner;
            let mut inner = col().key("assign/work").w_full().min_w(0.).gap(16.);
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
                    .fill(if a.drop_hover {
                        tint(p.accent, 0x20)
                    } else {
                        tint(p.foreground, 0x06)
                    })
                    .border(
                        1.0,
                        if a.drop_hover {
                            rgb(p.accent)
                        } else {
                            divider_color()
                        },
                    )
                    .hover_fill(tint(p.accent, 0x10))
                    .hover_border(tint(p.accent, 0x44))
                    .cursor(Cursor::Pointer)
                    .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                        s.pick_assignment_files(tx);
                    })
                    .child(icon("upload", 20.0, rgb(p.accent)))
                    .child(
                        text(if a.drop_hover {
                            "Drop files to attach"
                        } else if a.selected_files.is_empty() {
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
                        caption(if cfg!(target_os = "macos") {
                            "Drag files here or press Command+V to paste"
                        } else {
                            "Drag files here or press Ctrl+V to paste"
                        })
                        .wrap()
                    }),
            );

            let mut sub_card = col()
                .w_full()
                .padding(padding)
                .gap(12.0)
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
                    .font(font_ui(15., 650.))
                    .color(rgb(p.foreground)),
                )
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
                                text(crate::ui::breakable_name(&fname))
                                    .font(font_ui(12.5, 500.0))
                                    .color(rgb(p.foreground))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .wrap(),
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
            if !collapsed || a.drop_hover {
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
                        text("Submission history")
                            .font(font_ui(16., 650.))
                            .color(rgb(p.foreground)),
                    );
                if detail.submitted {
                    let (label, hint, url) = match &detail.feedback_page {
                        Some(path) => ("Brightspace", "View feedback in Brightspace", path.clone()),
                        None => (
                            "Brightspace",
                            "View submission history in Brightspace",
                            format!(
                                "/d2l/lms/dropbox/user/folders_history.d2l?db={folder_id}&ou={course_id}"
                            ),
                        ),
                    };
                    let mut actions = row().items_center().flex_wrap().gap(8.).child(
                        crate::ui::button_icon("assign/history-web", "external", label)
                            .label(hint)
                            .help(hint)
                            .h(if is_mobile { 44. } else { 38. })
                            .px(if is_mobile { 9. } else { 14. })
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
                            .h(if is_mobile { 44. } else { 38. })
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
                // API and HTML history can arrive in opposite orders. Keep original
                // indices for the file actions and use IDs for non-ISO dates.
                let mut history: Vec<_> = detail.submissions.iter().enumerate().collect();
                let dated = history.iter().all(|(_, sub)| {
                    sub.submission_date
                        .as_deref()
                        .and_then(crate::api::parse_iso_unix)
                        .is_some()
                });
                history.sort_by_cached_key(|(_, sub)| {
                    let timestamp = if dated {
                        sub.submission_date
                            .as_deref()
                            .and_then(crate::api::parse_iso_unix)
                    } else {
                        None
                    };
                    std::cmp::Reverse((timestamp, sub.id))
                });
                for (position, (s_ix, sub)) in history.into_iter().enumerate() {
                    let sub_id = sub.id;
                    let date = sub
                        .submission_date
                        .as_deref()
                        .map(assignment_date)
                        .unwrap_or_default();
                    let latest = position == 0;
                    let (day, time) = submission_timestamp(&date);
                    let mut heading = row().w_full().items_center().flex_wrap().gap(7.);
                    if !day.is_empty() {
                        heading = heading.child(
                            text(day)
                                .key(format!("assign/day/{sub_id}"))
                                .font(font_ui(13.5, 600.))
                                .color(rgb(p.foreground)),
                        );
                    }
                    if let Some(time) = time {
                        heading = heading.child(
                            text(time)
                                .font(font_ui(12.5, 400.))
                                .color(tint(p.foreground, 0xbf)),
                        );
                    }
                    if latest {
                        heading = heading.child(pill("Latest", p.accent));
                    }
                    let mut sub_box = col()
                        .key(format!("assign/record/{sub_id}"))
                        .w_full()
                        .padding(padding)
                        .gap(12.)
                        .radius(r_md())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(
                            1.,
                            if latest {
                                tint(p.accent, 0x54)
                            } else {
                                divider_subtle()
                            },
                        )
                        .child(
                            heading.child(el().grow(1.)).child(
                                text(format!("#{sub_id}"))
                                    .font(font_ui(12., 400.))
                                    .color(tint(p.foreground, 0xb0))
                                    .help(format!("Submission #{sub_id}"))
                                    .selectable(true),
                            ),
                        );
                    if !sub.comment_text.trim().is_empty() {
                        sub_box = sub_box.child(
                            text(sub.comment_text.trim())
                                .font(font_ui(13., 400.))
                                .color(tint(p.foreground, 0xd8))
                                .wrap()
                                .selectable(true),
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
                                .help(format!("{} ({size_str})", fl.file_name))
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
                                            col()
                                                .grow(1.)
                                                .min_w(0.)
                                                .gap(3.)
                                                .child(
                                                    text(crate::ui::breakable_name(&fl.file_name))
                                                        .w_full()
                                                        .font(font_ui(13., 500.))
                                                        .color(rgb(p.foreground))
                                                        .wrap(),
                                                )
                                                .child(caption(size_str)),
                                        ),
                                )
                                .child(
                                    row().items_center().gap(6.0).child(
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

            let inner = if has_feedback || has_instructions || !detail.rubrics.is_empty() {
                page.child(details).child(inner)
            } else {
                page.child(inner)
            };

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
                        .pt(if is_mobile { 12. } else { 28. })
                        .pb(safe_area[2] + 32.)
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
        let root = root.key("assign/drop").child(body);
        if a.detail.is_some()
            && !a.loading
            && !a.submitting
            && !self.palette_open
            && !self.settings_modal
            && !self.cookie_modal
            && !self.help_open
            && self.note_editor.is_none()
            && self.context_menu.is_none()
        {
            root.on_drop_file_handles(|s: &mut RustZone, handles, _| {
                s.add_assignment_files(handles.to_vec());
            })
            .on_drop_hover_within(|s: &mut RustZone, active, _| {
                if let Some(a) = &mut s.assignment {
                    a.drop_hover = active;
                }
            })
        } else {
            root
        }
    }
}

#[test]
fn assignment_layout_keeps_actions_visible_and_newest_first() {
    for width in [320., 390., 720., 1056., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 1800.), 1.);
        rt.update(|s, tx| {
            let a = s.assignment.as_mut().unwrap();
            a.submitting = false;
            a.selected_files.clear();
            a.show_submission_form = false;
            let d = a.detail.as_mut().unwrap();
            d.submitted = true;
            d.name = "Data Structures and Algorithms Lab: Negative Testing in Java | Step by step"
                .into();
            d.score = Some("99 / 100".into());
            d.due_date = Some("2026-12-15T23:59:00Z".into());
            d.feedback_text = Some("Thanks for the updated submission.".into());
            d.instructions_text = "Provide your project files.".into();
            d.feedback_attachments.push(crate::api::FeedbackAttachment {
                name: "Detailed written feedback on the final project submission.docx".into(),
                ..Default::default()
            });
            for id in [1, 2] {
                d.submissions.push(crate::api::SubmissionRecord {
                    id,
                    submission_date: Some(format!("2026-12-0{id}T12:00:00Z")),
                    comment_text: "A revised version with additional tests.".into(),
                    files: vec![crate::api::SubmissionFile {
                        file_name: "Data_Structures_and_Algorithms_Project_Final_Submission.zip"
                            .into(),
                        ..Default::default()
                    }],
                });
            }
            tx.instant();
        });
        rt.frame(0.);
        let bounds = |key| {
            let (r, _) = rt
                .presented(key)
                .unwrap_or_else(|| panic!("{width} missing {key}"));
            assert!(
                r[0] >= 0. && r[0] + r[2] <= width + 1. && r[2] > 0.,
                "{width} {key} {r:?}"
            );
            r
        };
        let details = bounds("assign/details");
        let work = bounds("assign/work");
        assert!(details[1] + details[3] < work[1]);
        assert_eq!(details[0], work[0]);
        assert_eq!(details[2], work[2]);
        for key in [
            "assign/title",
            "assign/fb-dl/0",
            "assign/history-web",
            "assign/show-form",
            "assign/prev-dl/1/0",
        ] {
            bounds(key);
        }
        assert_eq!(bounds("assign/day/2")[0], bounds("assign/day/1")[0]);
        assert!(bounds("assign/record/2")[1] < bounds("assign/record/1")[1]);
    }
}
