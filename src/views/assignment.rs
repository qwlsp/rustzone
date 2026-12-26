//! Assignment page: title, feedback, rubrics and instructions beside the submission panel.
use super::submission::{fact_strip, fact_value, file_list, openable, section_title, titled_panel};
use crate::{
    RustZone,
    api::format_iso_short,
    theme::palette,
    ui::{
        assessment_loading_state, caption, font_prose, font_ui, glass_circle_button, icon,
        icon_button, rgb, scroll_spec, tint,
    },
    views::courses::month_name,
};
use rune::{El, col, el, row, text};

pub(crate) fn assignment_date(raw: &str) -> String {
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

/// The least width of the submission panel.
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

/// Where the work stands, in one strip under the title: whether it's in, when it's due and
/// what it got. Narrow pages list the same facts down instead of across.
pub(super) fn summary(
    detail: &crate::api::AssignmentDetail,
    feedback_date: Option<&str>,
    now: i64,
    padding: f32,
    width: f32,
) -> El {
    let p = palette();
    let mut facts = Vec::new();
    let (status, color) = if detail.submitted {
        ("Submitted", p.green)
    } else {
        ("Not submitted", p.yellow)
    };
    facts.push(("Status", fact_value(status, rgb(color)), None));
    if let Some(due) = detail.due_date.as_deref() {
        // The colour only gets urgent while there is still something to hand in.
        let left = crate::api::parse_iso_unix(due).map_or(0, |due| due - now);
        let color = if detail.submitted || left >= 3 * 86_400 {
            tint(p.foreground, 0x90)
        } else if left >= 86_400 {
            rgb(p.yellow)
        } else {
            rgb(p.red)
        };
        let figure = deadline_figure(Some(due), detail.submitted, now)
            .map(|label| text(label).font(font_ui(12., 500.)).color(color));
        facts.push((
            "Due",
            fact_value(assignment_date(due), rgb(p.foreground)),
            figure,
        ));
    }
    if let Some(score) = &detail.score {
        let mark = super::courses::grade_mark("assign", score, p.green);
        facts.push(("Grade", mark, None));
    }
    // The latest hand-in is the one that counts.
    let latest = detail.submissions.iter().max_by_key(|sub| sub.id);
    let similarity = latest
        .into_iter()
        .flat_map(|sub| &sub.files)
        .filter_map(|file| file.turnitin.as_ref()?.similarity)
        .max();
    if let Some(score) = similarity {
        let color = rgb(super::submission::similarity_color(score));
        facts.push(("Similarity", fact_value(format!("{score}%"), color), None));
    }
    if let Some(date) = feedback_date {
        facts.push((
            "Feedback",
            fact_value(assignment_date(date), rgb(p.foreground)),
            None,
        ));
    }

    fact_strip(facts, padding, width).key("assign/summary")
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
    /// Files that open in a preview, each with a download button. Links open in the browser.
    pub(crate) fn attachment_list(
        &self,
        scope: &str,
        attachments: &[crate::api::FeedbackAttachment],
    ) -> El {
        let mut files = file_list();
        for (ix, att) in attachments.iter().enumerate() {
            let link = !crate::api::is_assignment_file_url(&att.url)
                && (att.url.starts_with("https://") || att.url.starts_with("http://"));
            if link {
                let url = att.url.clone();
                files = files.child(
                    self.file_row(
                        format!("assign/{scope}-att/{ix}"),
                        &att.name,
                        None,
                        icon("external", 14., rgb(palette().muted)),
                    )
                    .hover_fill(tint(palette().foreground, 0x0e))
                    .cursor(rune::Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.open_url(&url)),
                );
                continue;
            }
            let open = |download: bool| {
                let (name, url) = (att.name.clone(), att.url.clone());
                move |s: &mut RustZone| {
                    s.open_assignment_file(name.clone(), url.clone(), download);
                }
            };
            files = files.child(openable(
                self.file_row(
                    format!("assign/{scope}-att/{ix}"),
                    &att.name,
                    None,
                    icon_button(
                        format!("assign/{scope}-dl/{ix}"),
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
        files
    }

    /// What the marker wrote, and any files they sent back.
    pub(super) fn feedback_panel(&self, detail: &crate::api::AssignmentDetail, padding: f32) -> El {
        let p = palette();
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
        let mut fb = col().gap(14.);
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
            fb = fb.child(self.attachment_list("fb", &detail.feedback_attachments));
        }
        titled_panel(padding, heading, fb).key("assign/feedback")
    }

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
            let width = viewport_w - safe_left - safe_right - if is_mobile { 28. } else { 64. };
            let has_feedback =
                detail.feedback_text.is_some() || !detail.feedback_attachments.is_empty();
            let has_instructions =
                a.instructions_doc.is_some() || !detail.instructions_text.trim().is_empty();
            let has_brief = has_instructions || !detail.brief_attachments.is_empty();
            self.request_file_icons(&a.selected_files, detail);
            let has_details = has_feedback || has_brief || !detail.rubrics.is_empty();
            let table = (detail.rubrics.iter().map(crate::rubric::table_width)).fold(0., f32::max);
            // The work panel takes its share of a wide window, so long file names fit, but a
            // rubric's table comes first. Without room for both, the work goes under it.
            let share = if table > 0. { 0.28 } else { 0.34 };
            let work_width = (width * share).clamp(WORK_WIDTH, 720.);
            let side_by_side = has_details && width >= 900. && width - work_width - 20. >= table;
            let details_width = if side_by_side {
                width - work_width - 20.
            } else {
                width
            };
            let padding = if is_mobile { 14. } else { 20. };
            let page = col().w_full().gap(16.);

            let page = page
                .child(
                    text(title.as_str())
                        .key("assign/title")
                        .w_full()
                        .font(font_ui(if is_mobile { 20. } else { 27. }, 700.))
                        .color(rgb(p.foreground))
                        .wrap(),
                )
                .child(summary(
                    detail,
                    detail.feedback_date.as_deref().filter(|_| !has_feedback),
                    crate::api::now_unix_secs(),
                    padding,
                    width,
                ));
            let mut inner = col().key("assign/details").w_full().min_w(0.).gap(16.);

            if has_feedback {
                inner = inner.child(self.feedback_panel(detail, padding));
            }

            for (i, report) in detail.rubrics.iter().enumerate() {
                inner = inner.child(crate::rubric::report_view(
                    report,
                    details_width,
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

            if has_brief {
                let mut brief = col().gap(14.);
                if has_instructions {
                    brief = brief.child(match &a.instructions_doc {
                        Some(doc) => self.render_doc_blocks(doc, 13.5),
                        None => text(detail.instructions_text.as_str())
                            .font(font_prose(14.0, 400.0))
                            .color(rgb(p.foreground))
                            .wrap()
                            .selectable(true),
                    });
                }
                if !detail.brief_attachments.is_empty() {
                    brief = brief.child(self.attachment_list("brief", &detail.brief_attachments));
                }
                inner = inner.child(
                    titled_panel(padding, section_title("Instructions"), brief)
                        .key("assign/instructions"),
                );
            }

            let work = col().key("assign/work").min_w(0.).child(self.work_panel(
                a,
                detail,
                is_mobile,
                padding,
                !side_by_side && width >= 900.,
            ));
            let inner = if side_by_side {
                page.child(
                    row()
                        .w_full()
                        .items_start()
                        .gap(20.)
                        .child(inner.w(0.).grow(1.))
                        .child(work.w(work_width).shrink_by(0.)),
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
                        .px(if is_mobile { 14. } else { 32. })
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
    for width in [320., 390., 720., 1056., 1280., 2200.] {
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
                        turnitin: Some(crate::api::Turnitin {
                            similarity: Some(21),
                            report_url: Some("/d2l/report".into()),
                            grading_url: Some("/d2l/grading".into()),
                            ..Default::default()
                        }),
                        file_name: "Data_Structures_and_Algorithms_Project_Final_Submission.zip"
                            .into(),
                        ..Default::default()
                    }],
                });
            }
            tx.instant();
        });
        rt.frame(0.);
        let bounds = |key: &str| {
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
        assert!(work[0] + work[2] >= width - 48., "{width} {work:?}");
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
            "assign/summary",
            "assign/score",
            "assign/fb-dl/0",
            "assign/history-web",
            "assign/show-form",
            "assign/prev-dl/1/0",
            "assign/turnitin/1/0/report",
            "assign/turnitin/1/0/grading",
        ] {
            bounds(key);
        }
        if width >= 1056. {
            for fact in ["Status", "Due", "Grade", "Similarity"] {
                let cell = bounds(&format!("fact/{fact}/cell"));
                let value = bounds(&format!("fact/{fact}/value"));
                assert!(
                    value[0] + value[2] <= cell[0] + cell[2],
                    "{width} {fact} {value:?} {cell:?}"
                );
            }
        }
        assert_eq!(bounds("assign/day/2")[0], bounds("assign/day/1")[0]);
        assert!(bounds("assign/record/2")[1] < bounds("assign/record/1")[1]);
    }
}
