//! Assignment page: title, feedback, rubrics and instructions beside the submission panel.
use super::submission::{file_list, openable, panel, section_title};
use crate::{
    RustZone,
    api::format_iso_short,
    theme::palette,
    ui::{
        assessment_loading_state, caption, font_prose, font_ui, glass_circle_button, icon,
        icon_button, r_md, rgb, scroll_spec, tint,
    },
    views::courses::month_name,
};
use rune::{El, col, el, row, text};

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

pub(super) fn submission_timestamp(label: &str) -> (&str, Option<String>) {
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

/// Width of the submission panel, and of the summary lined up above it.
const WORK_WIDTH: f32 = 390.;

pub(super) fn duration_label(secs: i64) -> String {
    let (count, unit) = match secs {
        172_800.. => (secs / 86_400, "day"),
        3_600.. => (secs / 3_600, "hour"),
        _ => ((secs / 60).max(1), "minute"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// Time left, or how late unsubmitted work is. A deadline met in the past needs no figure.
fn deadline_figure(due: Option<&str>, submitted: bool, now: i64) -> Option<String> {
    let left = due.and_then(crate::api::parse_iso_unix)? - now;
    if left > 0 {
        Some(format!("{} left", duration_label(left)))
    } else {
        (!submitted).then(|| format!("{} late", duration_label(-left)))
    }
}

/// The figures worth a glance, as tiles above the submission panel.
fn summary(detail: &crate::api::AssignmentDetail, now: i64) -> El {
    let p = palette();
    let mut line = row()
        .key("assign/summary")
        .w(WORK_WIDTH)
        .shrink_by(0.)
        .items_stretch()
        .gap(10.);
    let tile = |glyph: &str, label: &str, value: String, color: u32| {
        row()
            .grow(1.)
            .w(0.)
            .min_w(0.)
            .items_center()
            .gap(10.)
            .px(14.)
            .py(12.)
            .radius(r_md())
            .continuous_corners()
            .fill(tint(color, 0x16))
            .border(1., tint(color, 0x38))
            .label(format!("{label}: {value}"))
            .child(icon(glyph, 18., rgb(color)))
            .child(
                text(value)
                    .font(font_ui(15., 700.))
                    .color(rgb(p.foreground))
                    .min_w(0.)
                    .truncate(),
            )
    };
    if let Some(value) = deadline_figure(detail.due_date.as_deref(), detail.submitted, now) {
        // The colour only gets urgent while there is still something to hand in.
        let left = detail
            .due_date
            .as_deref()
            .and_then(crate::api::parse_iso_unix)
            .map_or(0, |due| due - now);
        let color = if detail.submitted || left >= 3 * 86_400 {
            p.green
        } else if left >= 86_400 {
            p.yellow
        } else {
            p.red
        };
        line = line.child(tile("clock", "Deadline", value, color));
    }
    if let Some(score) = &detail.score {
        line = line.child(tile("award", "Grade", score.clone(), p.accent));
    }
    line
}

#[test]
fn deadlines_count_down_then_only_flag_missing_work() {
    let due = "2027-01-01T12:00:00Z";
    let at = crate::api::parse_iso_unix(due).unwrap();
    let figure = |submitted, now| deadline_figure(Some(due), submitted, now);
    assert_eq!(figure(true, at - 8 * 86_400), Some("8 days left".into()));
    assert_eq!(figure(false, at - 3_600), Some("1 hour left".into()));
    assert_eq!(figure(false, at + 30), Some("1 minute late".into()));
    assert_eq!(figure(true, at + 86_400), None);
    assert_eq!(deadline_figure(None, false, at), None);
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
            self.request_file_icons(a, detail);
            let has_details = has_feedback || has_instructions || !detail.rubrics.is_empty();
            // Rubric tables need the full width, so they keep the work panel below them.
            let side_by_side = has_details && detail.rubrics.is_empty() && width >= 900.;
            let max_width = if !detail.rubrics.is_empty() {
                width.max(1.)
            } else if side_by_side {
                1160.
            } else if has_details {
                780.
            } else {
                560.
            };
            let padding = if is_mobile { 14. } else { 20. };
            let page = col()
                .w_full()
                .max_w(max_width)
                .gap(if is_mobile { 18. } else { 26. });

            let fact = |glyph: &str, value: String| {
                row()
                    .items_center()
                    .gap(7.)
                    .child(icon(glyph, 14., tint(p.foreground, 0x90)))
                    .child(
                        text(value)
                            .font(font_ui(12.5, 500.))
                            .color(tint(p.foreground, 0xc0)),
                    )
            };
            let (status_icon, status, status_color) = if detail.submitted {
                ("check", "Submitted", p.green)
            } else {
                ("upload", "Not submitted", p.yellow)
            };
            let mut meta = row()
                .key("assign/meta")
                .items_center()
                .gap(18.)
                .flex_wrap()
                .child(
                    row()
                        .items_center()
                        .gap(7.)
                        .child(icon(status_icon, 14., rgb(status_color)))
                        .child(
                            text(status)
                                .font(font_ui(12.5, 600.))
                                .color(rgb(status_color)),
                        ),
                );
            if let Some(date) = &detail.due_date {
                meta = meta.child(fact("calendar", format!("Due {}", assignment_date(date))));
            }
            if let Some(score) = &detail.score
                && !side_by_side
            {
                meta = meta.child(fact("award", format!("Grade {score}")));
            }
            if let Some(date) = &detail.feedback_date
                && !has_feedback
            {
                meta = meta.child(fact(
                    "discussion",
                    format!("Feedback {}", assignment_date(date)),
                ));
            }
            let heading = col()
                .grow(1.)
                .min_w(0.)
                .gap(14.)
                .child(
                    text(title.as_str())
                        .key("assign/title")
                        .w_full()
                        .font(font_ui(if is_mobile { 20. } else { 27. }, 700.))
                        .color(rgb(p.foreground))
                        .wrap(),
                )
                .child(meta);
            let mut header = row().w_full().items_end().gap(20.).child(heading);
            if side_by_side {
                header = header.child(summary(detail, crate::api::now_unix_secs()));
            }
            let page = page.child(header);
            let mut inner = col().key("assign/details").w_full().min_w(0.).gap(16.);

            if has_feedback {
                let mut heading = row()
                    .w_full()
                    .items_center()
                    .flex_wrap()
                    .gap(9.)
                    .child(icon("discussion", 16., rgb(p.green)))
                    .child(section_title("Feedback").grow(1.));
                if let Some(date) = &detail.feedback_date {
                    heading = heading.child(
                        text(assignment_date(date))
                            .font(font_ui(11.5, 400.))
                            .color(tint(p.foreground, 0x9c)),
                    );
                }
                let mut fb = panel(padding).key("assign/feedback").child(heading);
                if let Some(txt) = &detail.feedback_text {
                    fb = fb.child(
                        text(txt.as_str())
                            .font(font_prose(14.0, 400.0))
                            .color(rgb(p.foreground))
                            .wrap()
                            .selectable(true),
                    );
                }
                if !detail.feedback_attachments.is_empty() {
                    let mut files = file_list();
                    for (f_ix, att) in detail.feedback_attachments.iter().enumerate() {
                        let open = |download: bool| {
                            let (name, url) = (att.name.clone(), att.url.clone());
                            move |s: &mut RustZone| {
                                s.open_assignment_file(name.clone(), url.clone(), download);
                            }
                        };
                        files = files.child(openable(
                            self.file_row(
                                format!("assign/fb-att/{f_ix}"),
                                &att.name,
                                None,
                                icon_button(
                                    format!("assign/fb-dl/{f_ix}"),
                                    "download",
                                    "Download to Downloads",
                                )
                                .on_press(open(true)),
                            )
                            .on_secondary_press_local(crate::context_menu::attachment_handler(
                                att.name.clone(),
                                att.url.clone(),
                            ))
                            .on_press(open(false)),
                        ));
                    }
                    fb = fb.child(files);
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

            if has_instructions {
                let body = match &a.instructions_doc {
                    Some(doc) => self.render_doc_blocks(doc, 13.5),
                    None => text(detail.instructions_text.as_str())
                        .font(font_prose(14.0, 400.0))
                        .color(rgb(p.foreground))
                        .wrap()
                        .selectable(true),
                };
                inner = inner.child(
                    panel(padding)
                        .key("assign/instructions")
                        .child(section_title("Instructions"))
                        .child(body),
                );
            }

            let work = col()
                .key("assign/work")
                .min_w(0.)
                .child(self.work_panel(a, detail, is_mobile, padding));
            let inner = if side_by_side {
                page.child(
                    row()
                        .w_full()
                        .items_start()
                        .gap(20.)
                        .child(inner.w(0.).grow(1.))
                        .child(work.w(WORK_WIDTH).shrink_by(0.)),
                )
            } else if has_details {
                page.child(inner).child(work.w_full())
            } else {
                page.child(work.w_full())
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
        if width >= 960. {
            assert!(details[0] + details[2] < work[0]);
            assert_eq!(details[1], work[1]);
        } else {
            assert!(details[1] + details[3] < work[1]);
            assert_eq!(details[0], work[0]);
            assert_eq!(details[2], work[2]);
        }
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
