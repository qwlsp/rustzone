//! High-craft, keyboard-first native Quiz / Test taking view powered by Rune springs.
use crate::{
    RustZone, motion,
    quiz::{
        PromptSegment, QuestionKind, QuizAttemptResult, QuizAvailability, QuizNavSlot,
        QuizPageData, QuizSummary,
    },
    theme::palette,
    ui::{
        assessment_loading_state, button, button_accent, button_icon, caption, card_shadow,
        contrast_text, divider_color, divider_subtle, font_mono, font_ui, glass_circle_button,
        h_divider, icon, icon_button, modal_shadow, pill, r_lg, r_md, r_pill, r_sm, rgb,
        scroll_spec, tint,
    },
    views::assignment::assignment_date,
};
use rune::{Color, Cursor, El, Tx, col, el, row, text, text_input};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct QuizTimer {
    pub attempt_id: u64,
    pub synced_remaining_secs: i64,
    pub synced_at: Instant,
    pub total_limit_secs: Option<i64>,
}

impl QuizTimer {
    pub fn remaining_secs(&self, now: Instant) -> i64 {
        self.synced_remaining_secs - now.saturating_duration_since(self.synced_at).as_secs() as i64
    }

    pub fn next_tick_delay(&self, now: Instant) -> Option<Duration> {
        if self.remaining_secs(now) <= 0 {
            return None;
        }
        let elapsed_ms = now.saturating_duration_since(self.synced_at).as_millis() as u64;
        let until_next = 1000 - (elapsed_ms % 1000);
        Some(Duration::from_millis(until_next.saturating_add(5)))
    }
}

pub fn format_quiz_countdown(remaining_secs: i64) -> String {
    let secs = remaining_secs.max(0) as u64;
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem_secs = secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{rem_secs:02}")
    } else {
        format!("{mins:02}:{rem_secs:02}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QuizOrderDrag {
    q_ix: usize,
    pos: usize,
}

fn ordering_looks_like_code(items: &[crate::quiz::AnswerField]) -> bool {
    let hits = items
        .iter()
        .filter(|f| {
            let s = f.label.trim();
            s == "{"
                || s == "}"
                || s.ends_with(';')
                || s.ends_with('{')
                || s.ends_with('}')
                || s.contains("==")
                || s.contains("!=")
                || s.contains("->")
                || s.contains("=>")
                || s.contains("()")
                || s.starts_with("return ")
                || s.starts_with("if ")
                || s.starts_with("if(")
                || s.starts_with("for ")
                || s.starts_with("for(")
                || s.starts_with("while ")
                || s.starts_with("while(")
                || s.starts_with("public ")
                || s.starts_with("private ")
                || s.starts_with("def ")
                || s.starts_with("fn ")
                || s.starts_with("int ")
                || s.starts_with("void ")
        })
        .count();
    hits * 2 >= items.len().max(1)
}

pub struct QuizSession {
    pub course_id: u64,
    pub quiz_id: u64,
    pub summary: Option<QuizSummary>,
    pub page_data: Option<QuizPageData>,
    pub attempt_result: Option<QuizAttemptResult>,
    pub loading: bool,
    pub saving: bool,
    pub submitting: bool,
    pub submitted: bool,
    pub confirm_submit: bool,
    pub focused_question: usize,
    pub started_at: Option<Instant>,
    pub timer: Option<QuizTimer>,
    pub last_timer_display_secs: Option<i64>,
    pub order_dragging: Option<(usize, usize)>,
    pub order_drop_target: Option<(usize, usize)>,
    pub error: Option<String>,
}

fn quiz_timer_badge(timer: QuizTimer, compact: bool) -> El {
    let p = palette();
    let remaining = timer.remaining_secs(Instant::now());
    let label = format_quiz_countdown(remaining);
    let warn_threshold = timer
        .total_limit_secs
        .map(|limit| (limit / 5).clamp(60, 300))
        .unwrap_or(300);

    let (fill, border, icon_color, text_color) = if remaining <= 60 {
        (
            tint(p.red, 0x24),
            tint(p.red, 0x60),
            rgb(p.red),
            rgb(p.red),
        )
    } else if remaining <= warn_threshold {
        (
            tint(p.yellow, 0x20),
            tint(p.yellow, 0x55),
            rgb(p.yellow),
            rgb(p.yellow),
        )
    } else {
        (
            tint(p.foreground, 0x10),
            divider_subtle(),
            rgb(p.muted),
            rgb(p.foreground),
        )
    };

    let tooltip = match (remaining <= 0, timer.total_limit_secs) {
        (true, Some(limit)) => format!("Time limit reached ({} min limit)", limit / 60),
        (true, None) => "Time limit reached".into(),
        (false, Some(limit)) => format!("Time remaining ({} min limit)", limit / 60),
        (false, None) => "Time remaining".into(),
    };

    row()
        .key("quiz/timer")
        .items_center()
        .gap(if compact { 5.0 } else { 6.0 })
        .px(if compact { 8.0 } else { 10.0 })
        .py(if compact { 3.0 } else { 4.0 })
        .radius(r_pill())
        .continuous_corners()
        .fill(fill)
        .border(1.0, border)
        .help(tooltip)
        .child(icon("clock", if compact { 11.5 } else { 12.5 }, icon_color))
        .child(
            text(label)
                .font(font_mono(if compact { 11.5 } else { 12.0 }, 600.0))
                .color(text_color),
        )
}

impl RustZone {
    pub fn quiz_view(
        &self,
        is_mobile: bool,
        safe_area: [f32; 4],
        chrome_insets: rune::ChromeInsets,
    ) -> El {
        let [safe_top, safe_right, _safe_bottom, safe_left] = safe_area;
        let p = palette();
        let Some(qs) = &self.quiz else {
            return el();
        };

        let course_id = qs.course_id;
        let quiz_id = qs.quiz_id;
        let title = qs
            .summary
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Quiz".into());
        let web_url =
            format!("/d2l/lms/quizzing/user/quiz_summary.d2l?qi={quiz_id}&ou={course_id}");

        let is_retake_mode = qs
            .page_data
            .as_ref()
            .is_some_and(|d| d.retake_incorrect_only)
            || qs.summary.as_ref().is_some_and(|s| s.retake_incorrect_only);

        let (answered, total) = qs
            .page_data
            .as_ref()
            .map(|d| {
                (
                    d.questions.iter().filter(|q| q.is_answered()).count(),
                    d.questions.len(),
                )
            })
            .unwrap_or((0, 0));

        // Top toolbar
        let mut right_bar = row().items_center().gap(10.0);
        if qs.page_data.is_some() && !qs.submitted {
            if let Some(timer) = qs.timer {
                right_bar = right_bar.child(quiz_timer_badge(timer, false));
            }
            let pct = if total > 0 {
                (answered as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            right_bar = right_bar
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(icon("check", 13.5, rgb(p.accent)))
                        .child(caption(format!("{answered}/{total}")))
                        .child(
                            el().w(84.0)
                                .h(5.0)
                                .radius(3.0)
                                .fill(tint(p.foreground, 0x18))
                                .child(
                                    el().h(5.0)
                                        .w_frac(pct)
                                        .radius(3.0)
                                        .fill(rgb(p.accent))
                                        .motion(motion::SMOOTH),
                                ),
                        ),
                )
                .child(if qs.saving {
                    pill("Saving…", p.yellow)
                } else {
                    pill("Saved", p.green)
                })
                .child(button_accent("quiz/open-submit", "Submit Quiz").on_press(
                    |s: &mut RustZone| {
                        if let Some(q) = &mut s.quiz {
                            q.confirm_submit = true;
                        }
                    },
                ));
        }
        let web_url_btn = web_url.clone();
        right_bar = right_bar.child(
            icon_button("quiz/open-web", "external", "Open in Browser")
                .on_press(move |s: &mut RustZone| s.open_url(&web_url_btn)),
        );

        let toolbar = if is_mobile {
            let mut bar = col()
                .key("quiz/toolbar")
                .w_full()
                .pt(safe_top + 8.0)
                .pb(8.0)
                .pl(safe_left + 12.0)
                .pr(safe_right + 12.0)
                .gap(8.0)
                .fill(rgb(p.background))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(10.0)
                        .child(
                            glass_circle_button("quiz/back", "back", "Back")
                                .on_press(|s: &mut RustZone| s.navigate_back()),
                        )
                        .child(
                            text(title.as_str())
                                .font(font_ui(15.0, 600.0))
                                .color(rgb(p.foreground))
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            glass_circle_button("quiz/open-web", "external", "Open in Browser")
                                .on_press({
                                    let url = web_url.clone();
                                    move |s: &mut RustZone| s.open_url(&url)
                                }),
                        ),
                );
            if qs.page_data.is_some() && !qs.submitted {
                let pct = if total > 0 {
                    (answered as f32 / total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let mut status_group = row()
                    .items_center()
                    .gap(6.0)
                    .child(icon("check", 13.0, rgb(p.accent)))
                    .child(caption(format!("{answered}/{total}")))
                    .child(
                        el().w(48.0)
                            .h(5.0)
                            .radius(3.0)
                            .fill(tint(p.foreground, 0x18))
                            .child(
                                el().h(5.0)
                                    .w_frac(pct)
                                    .radius(3.0)
                                    .fill(rgb(p.accent))
                                    .motion(motion::SMOOTH),
                            ),
                    )
                    .child(if qs.saving {
                        pill("Saving…", p.yellow)
                    } else {
                        pill("Saved", p.green)
                    });
                if let Some(timer) = qs.timer {
                    status_group = status_group.child(quiz_timer_badge(timer, true));
                }
                bar = bar.child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(status_group)
                        .child(button_accent("quiz/open-submit", "Submit").on_press(
                            |s: &mut RustZone| {
                                if let Some(q) = &mut s.quiz {
                                    q.confirm_submit = true;
                                }
                            },
                        )),
                );
            }
            bar
        } else {
            let course_sub = self
                .courses
                .iter()
                .find(|c| c.id == course_id)
                .map(|c| c.title().to_owned());
            let mut title_block = col().grow(1.0).min_w(0.0).gap(1.0).child(
                row()
                    .items_center()
                    .gap(8.0)
                    .min_w(0.0)
                    .child(
                        text(title.as_str())
                            .font(font_ui(13.5, 700.0))
                            .color(rgb(p.foreground))
                            .truncate(),
                    )
                    .child(pill("QUIZ", p.accent))
                    .child(if is_retake_mode {
                        pill("RETAKE", p.yellow)
                    } else {
                        el()
                    }),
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
                .key("quiz/toolbar")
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
                .motion(motion::SNAPPY)
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            icon_button("quiz/back", "back", "Back (Esc)")
                                .on_press(|s: &mut RustZone| s.navigate_back()),
                        )
                        .child(title_block),
                )
                .child(right_bar)
        };

        let body = if qs.loading {
            assessment_loading_state(
                "loading/quiz",
                "Loading quiz…",
                self.assessment_load_progress.as_ref(),
            )
        } else if qs.submitted {
            self.quiz_submitted_screen(&title, &web_url)
        } else if let Some(res) = &qs.attempt_result {
            self.quiz_attempt_result_screen(&title, res, &web_url, is_mobile)
        } else if let Some(data) = &qs.page_data {
            self.quiz_taking_screen(qs, data, is_mobile)
        } else if let Some(summary) = &qs.summary {
            self.quiz_summary_screen(summary, qs.error.as_deref(), &web_url, is_mobile)
        } else {
            let err = qs
                .error
                .clone()
                .unwrap_or_else(|| "Could not load quiz.".into());
            col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(12.0)
                .child(icon("lock", 26.0, rgb(p.red)))
                .child(
                    text(err)
                        .font(font_ui(13.0, 400.0))
                        .color(rgb(p.muted))
                        .wrap(),
                )
                .child(
                    button("quiz/retry", "Retry")
                        .on_press(move |s: &mut RustZone| s.open_quiz(course_id, quiz_id)),
                )
                .child(
                    button_icon("quiz/fallback-web", "external", "Open in Browser")
                        .on_press(move |s: &mut RustZone| s.open_url(&web_url)),
                )
        };

        let mut root = el()
            .key("quiz/shell")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(col().w_full().h_full().child(toolbar).child(body));

        if qs.confirm_submit {
            let unanswered = total.saturating_sub(answered);
            let card = col()
                .key("quiz/submit-card")
                .w(460.0)
                .padding(22.0)
                .gap(14.0)
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, tint(p.foreground, 0x22))
                .box_shadow(modal_shadow())
                .transition(motion::modal_transition())
                .transition_motion(motion::POP, motion::SNAPPY)
                .child(
                    text("Submit Quiz?")
                        .font(font_ui(17.0, 700.0))
                        .color(rgb(p.foreground)),
                )
                .child(
                    text(if unanswered > 0 {
                        let q_word = if is_retake_mode {
                            "retake questions"
                        } else {
                            "questions"
                        };
                        format!(
                            "You have answered {answered} of {total} {q_word} ({unanswered} unanswered). Once submitted, you cannot change your answers for this attempt."
                        )
                    } else if is_retake_mode {
                        let q_word = if total == 1 {
                            "retake question"
                        } else {
                            "retake questions"
                        };
                        format!(
                            "All {total} {q_word} answered and saved. Ready to submit your attempt?"
                        )
                    } else {
                        format!(
                            "All {total} questions answered and saved. Ready to submit your attempt?"
                        )
                    })
                    .w_full()
                    .font(font_ui(13.0, 400.0).lh(20.0))
                    .color(rgb(p.muted))
                    .wrap(),
                )
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(10.0)
                        .child(button("quiz/cancel-submit", "Keep reviewing").on_press(
                            |s: &mut RustZone| {
                                if let Some(q) = &mut s.quiz {
                                    q.confirm_submit = false;
                                }
                            },
                        ))
                        .child(
                            button_accent(
                                "quiz/confirm-submit",
                                if qs.submitting {
                                    "Submitting…"
                                } else {
                                    "Submit Quiz"
                                },
                            )
                            .on_press(|s: &mut RustZone| s.submit_active_quiz()),
                        ),
                );

            root = root.child(
                el().key("quiz/submit-backdrop")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .center()
                    .fill(Color::BLACK.alpha(if cfg!(target_os = "android") {
                        0.68
                    } else {
                        0.58
                    }))
                    .transition(motion::backdrop_transition())
                    .transition_motion(motion::snappy(), motion::snappy())
                    .modal(true, |s: &mut RustZone| {
                        if let Some(q) = &mut s.quiz {
                            q.confirm_submit = false;
                        }
                    })
                    .child(card),
            );
        }

        root
    }

    fn quiz_summary_screen(
        &self,
        s: &QuizSummary,
        error: Option<&str>,
        web_url: &str,
        is_mobile: bool,
    ) -> El {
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

        let mut badges = row().items_center().gap(8.0).flex_wrap().child(status_pill);
        if s.retake_incorrect_only {
            badges = badges.child(pill("Retake incorrect only", p.yellow));
        }
        if s.requires_password {
            badges = badges.child(pill("Password required", p.red));
        }

        let mut inner = col().key("quiz/summary-body").w_full().gap(16.0);
        if is_mobile {
            inner = inner.child(badges);
        } else {
            inner = inner.child(
                col()
                    .w_full()
                    .gap(8.0)
                    .child(
                        text(s.name.as_str())
                            .w_full()
                            .font(font_ui(22.0, 700.0))
                            .color(rgb(p.foreground))
                            .wrap(),
                    )
                    .child(badges),
            );
        }

        let info_row = |label: &str, value: String, top_border: bool| {
            let mut r = row()
                .w_full()
                .flex_wrap()
                .px(16.0)
                .py(12.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(text(label).font(font_ui(13.0, 400.0)).color(rgb(p.muted)))
                .child(
                    text(value)
                        .wrap()
                        .font(font_ui(13.0, 600.0))
                        .color(rgb(p.foreground)),
                );
            if top_border {
                r = r.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
            }
            r
        };

        let mut meta_card = col()
            .w_full()
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .clip_rounded(r_lg())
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
        inner = inner.child(meta_card);

        if s.retake_incorrect_only {
            let mut retake_hdr = row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(icon("refresh", 14.0, rgb(p.yellow)))
                        .child(
                            text("Retake Incorrect Questions Only")
                                .font(font_ui(13.5, 600.0))
                                .color(rgb(p.foreground)),
                        ),
                );
            if let Some(n) = s.retake_questions_count {
                let lbl = if n == 1 {
                    "1 question".to_owned()
                } else {
                    format!("{n} questions")
                };
                retake_hdr = retake_hdr.child(pill(lbl, p.yellow));
            }
            inner = inner.child(
                col()
                    .w_full()
                    .padding(16.0)
                    .gap(6.0)
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(tint(p.yellow, 0x14))
                    .border(1.0, tint(p.yellow, 0x44))
                    .child(retake_hdr)
                    .child(
                        text("You can only answer questions that were answered incorrectly on previous attempts. Previously correct questions are locked.")
                            .w_full()
                            .font(font_ui(12.5, 400.0).lh(19.0))
                            .color(rgb(p.muted))
                            .wrap(),
                    ),
            );
        }

        let body_note = if !s.instructions.trim().is_empty() {
            Some(s.instructions.trim())
        } else if !s.description.trim().is_empty() {
            Some(s.description.trim())
        } else {
            None
        };
        if let Some(note) = body_note {
            inner = inner.child(
                col()
                    .w_full()
                    .padding(16.0)
                    .gap(6.0)
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(caption("Instructions"))
                    .child(
                        text(note)
                            .w_full()
                            .font(font_ui(13.0, 400.0).lh(20.0))
                            .color(rgb(p.foreground))
                            .wrap(),
                    ),
            );
        }

        if let Some(err) = error {
            inner = inner.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .radius(r_md())
                    .fill(tint(p.red, 0x20))
                    .border(1.0, tint(p.red, 0x55))
                    .child(
                        text(err)
                            .w_full()
                            .font(font_ui(12.5, 500.0))
                            .color(rgb(p.red))
                            .wrap(),
                    ),
            );
        }

        let primary_label = if s.in_progress_attempt_id.is_some() {
            "Continue Quiz"
        } else {
            "Start Quiz"
        };
        if s.can_take && !s.requires_password {
            inner = inner.child(
                button_accent("quiz/start", primary_label)
                    .w_full()
                    .justify_center()
                    .py(11.0)
                    .on_press(|s: &mut RustZone| s.start_or_continue_quiz(1)),
            );
        } else if !is_mobile {
            let web_clone = web_url.to_owned();
            inner = inner.child(
                button_icon("quiz/summary-web", "external", "Open in Browser")
                    .w_full()
                    .justify_center()
                    .on_press(move |s: &mut RustZone| s.open_url(&web_clone)),
            );
        }

        if !s.attempts.is_empty() {
            let mut att_hdr = row()
                .w_full()
                .px(4.0)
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
                        .font(font_ui(12.0, 700.0))
                        .color(rgb(p.accent)),
                );
            }
            let mut att_card = col()
                .w_full()
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .clip_rounded(r_lg());
            for (ix, att) in s.attempts.iter().enumerate() {
                let ai = att.attempt_id;
                let in_prog = att.in_progress;
                let mut att_row = row()
                    .key(format!("quiz/attempt/{ai}"))
                    .w_full()
                    .px(16.0)
                    .py(12.0)
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| {
                        if in_prog {
                            s.start_or_continue_quiz(1);
                        } else {
                            s.open_quiz_attempt_result(ai);
                        }
                    })
                    .child(
                        text(att.label.as_str())
                            .font(font_ui(13.5, 500.0))
                            .color(rgb(p.foreground)),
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
                att_card = att_card.child(motion::interactive(att_row));
            }
            inner = inner.child(col().w_full().gap(6.0).child(att_hdr).child(att_card));
        }

        col()
            .key("scroll/quiz-summary")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(scroll_spec())
            .child(
                col()
                    .w_full()
                    .items_center()
                    .px(if is_mobile { 14.0 } else { 28.0 })
                    .py(if is_mobile { 14.0 } else { 32.0 })
                    .child(inner),
            )
    }

    fn quiz_taking_screen(&self, qs: &QuizSession, data: &QuizPageData, is_mobile: bool) -> El {
        let p = palette();

        // Build full question slot list (falling back to editable questions if nav_slots is empty)
        let fallback_slots: Vec<QuizNavSlot> = if data.nav_slots.is_empty() {
            data.questions
                .iter()
                .enumerate()
                .map(|(ix, q)| QuizNavSlot {
                    number: q.number,
                    question_ix: Some(ix),
                })
                .collect()
        } else {
            Vec::new()
        };
        let slots: &[QuizNavSlot] = if data.nav_slots.is_empty() {
            &fallback_slots
        } else {
            &data.nav_slots
        };
        let locked_count = slots.iter().filter(|s| s.question_ix.is_none()).count();
        let editable_count = data.questions.len();

        let make_editable_tile = |ix: usize, num: usize| {
            let q = &data.questions[ix];
            let active = ix == qs.focused_question;
            let answered = q.is_answered();
            let flagged = q.flagged;
            let fill = if active {
                rgb(p.accent)
            } else if answered {
                tint(p.green, 0x26)
            } else {
                rgb(p.panel)
            };
            let border = if flagged {
                rgb(p.yellow)
            } else if active {
                rgb(p.accent)
            } else if answered {
                tint(p.green, 0x66)
            } else {
                divider_subtle()
            };
            let fg = if active {
                contrast_text(p.accent)
            } else if answered {
                rgb(p.green)
            } else {
                rgb(p.foreground)
            };

            motion::interactive(
                el().key(format!("quiz/nav/{ix}"))
                    .size(38.0, 38.0)
                    .center()
                    .radius(r_sm())
                    .continuous_corners()
                    .fill(fill)
                    .border(if active || flagged { 1.5 } else { 1.0 }, border)
                    .motion(motion::SNAPPY)
                    .cursor(Cursor::Pointer)
                    .help(if q.is_retake || data.retake_incorrect_only {
                        format!("Question {num} — retake question")
                    } else {
                        format!("Question {num}")
                    })
                    .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                        if let Some(q) = &mut s.quiz {
                            q.focused_question = ix;
                        }
                        tx.scroll_center_in("scroll/quiz-questions", format!("quiz/q/{ix}"));
                    })
                    .child(
                        col()
                            .center()
                            .gap(1.0)
                            .child(text(format!("{num}")).font(font_ui(12.5, 600.0)).color(fg))
                            .child(if flagged {
                                el().size(4.0, 4.0)
                                    .radius(2.0)
                                    .fill(if active {
                                        contrast_text(p.accent)
                                    } else {
                                        rgb(p.yellow)
                                    })
                            } else {
                                el()
                            }),
                    ),
            )
        };

        // Left Question Navigator rail (full grid on desktop; compact on mobile if many locked)
        let compact_mobile_nav = is_mobile && locked_count > 0 && slots.len() > 12;
        let mut nav_grid = row().w_full().gap(6.0).flex_wrap();
        for slot in slots {
            if let Some(ix) = slot.question_ix {
                nav_grid = nav_grid.child(make_editable_tile(ix, slot.number));
            } else if !compact_mobile_nav {
                nav_grid = nav_grid.child(
                    col()
                        .key(format!("quiz/nav-locked/{}", slot.number))
                        .size(38.0, 38.0)
                        .center()
                        .gap(1.0)
                        .radius(r_sm())
                        .continuous_corners()
                        .fill(tint(p.foreground, 0x06))
                        .border(1.0, divider_subtle())
                        .help(format!(
                            "Question {} — locked (answered correctly)",
                            slot.number
                        ))
                        .child(
                            text(format!("{}", slot.number))
                                .font(font_ui(10.5, 500.0))
                                .color(tint(p.muted, 0xaa)),
                        )
                        .child(icon("lock", 9.5, tint(p.muted, 0x88))),
                );
            }
        }

        let flagged_count = data.questions.iter().filter(|q| q.flagged).count();
        let unanswered_count = data.questions.iter().filter(|q| !q.is_answered()).count();

        // Main Questions (comfortable reading width, always mounted so left-rail jumps never miss)
        let mut cards = col().w_full().max_w(840.0).gap(6.0);
        if data.questions.is_empty() && locked_count > 0 {
            cards = cards.child(
                col()
                    .w_full()
                    .padding(24.0)
                    .center()
                    .gap(10.0)
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(
                        el().size(40.0, 40.0)
                            .radius(20.0)
                            .fill(tint(p.green, 0x20))
                            .border(1.0, tint(p.green, 0x44))
                            .center()
                            .child(icon("lock", 18.0, rgb(p.green))),
                    )
                    .child(
                        text("All questions on this page are locked")
                            .font(font_ui(15.0, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        text(
                            "You already answered these questions correctly in a previous attempt.",
                        )
                        .font(font_ui(13.0, 400.0))
                        .color(rgb(p.muted))
                        .wrap(),
                    ),
            );
        }
        for q_ix in 0..data.questions.len() {
            let s = self;
            let card_row = {
                let p = palette();
                let Some(qs) = s.quiz.as_ref() else {
                    continue;
                };
                let Some(data) = qs.page_data.as_ref() else {
                    continue;
                };
                let Some(q) = data.questions.get(q_ix) else {
                    continue;
                };
                let is_focused = q_ix == qs.focused_question;
                let flagged = q.flagged;
                let show_retake_badge = q.is_retake || data.retake_incorrect_only;
                let is_inline_fib = q.kind == QuestionKind::TextInput && !q.segments.is_empty();
                let text_dirty = q.kind == QuestionKind::TextInput
                    && q.inputs.iter().enumerate().any(|(i, f)| {
                        s.quiz_text_edit
                            .get(q_ix)
                            .and_then(|v| v.get(i))
                            .is_some_and(|edit| edit.text != f.value)
                    });

                let mut card = col()
                    .key(format!("quiz/q/{q_ix}"))
                    .w_full()
                    .py(18.0)
                    .px(16.0)
                    .gap(14.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(if is_focused {
                        tint(p.accent, 0x0c)
                    } else {
                        Color::TRANSPARENT
                    })
                    .motion(motion::SNAPPY)
                    .on_press(move |s: &mut RustZone| {
                        if let Some(quiz) = &mut s.quiz {
                            quiz.focused_question = q_ix;
                        }
                    })
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(10.0)
                            .child(
                                row()
                                    .items_center()
                                    .gap(8.0)
                                    .flex_wrap()
                                    .child(
                                        el().min_w(24.0)
                                            .h(24.0)
                                            .px(6.0)
                                            .center()
                                            .radius(r_sm())
                                            .continuous_corners()
                                            .fill(if is_focused {
                                                rgb(p.accent)
                                            } else {
                                                rgb(p.raised)
                                            })
                                            .motion(motion::SNAPPY)
                                            .child(
                                                text(format!("{}", q.number))
                                                    .font(font_ui(12.0, 700.0))
                                                    .color(if is_focused {
                                                        contrast_text(p.accent)
                                                    } else {
                                                        rgb(p.muted)
                                                    }),
                                            ),
                                    )
                                    .child(
                                        text(format!("Question {}", q.number))
                                            .font(font_ui(14.0, 700.0))
                                            .color(if is_focused {
                                                rgb(p.accent)
                                            } else {
                                                rgb(p.foreground)
                                            }),
                                    )
                                    .child(if !q.points.is_empty() {
                                        caption(format!("({})", q.points))
                                    } else {
                                        el()
                                    })
                                    .child(if show_retake_badge {
                                        row()
                                            .items_center()
                                            .gap(4.0)
                                            .px(8.0)
                                            .py(2.0)
                                            .radius(r_pill())
                                            .fill(tint(p.yellow, 0x20))
                                            .border(1.0, tint(p.yellow, 0x55))
                                            .child(icon("refresh", 10.5, rgb(p.yellow)))
                                            .child(
                                                text("Retake question")
                                                    .font(font_ui(11.0, 600.0))
                                                    .color(rgb(p.yellow)),
                                            )
                                    } else {
                                        el()
                                    })
                                    .child(if text_dirty {
                                        pill("Unsaved", p.yellow)
                                    } else if q.saved {
                                        pill("Saved", p.green)
                                    } else if q.is_answered() {
                                        pill("Saving…", p.yellow)
                                    } else {
                                        el()
                                    }),
                            )
                            .child(motion::interactive(
                                el().key(format!("quiz/flag/{q_ix}"))
                                    .size(28.0, 28.0)
                                    .center()
                                    .radius(r_sm())
                                    .fill(if flagged {
                                        tint(p.yellow, 0x26)
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .hover_fill(tint(p.foreground, 0x12))
                                    .cursor(Cursor::Pointer)
                                    .help(if flagged { "Unflag (f)" } else { "Flag (f)" })
                                    .on_press(move |s: &mut RustZone| s.toggle_quiz_flag(q_ix))
                                    .child(icon(
                                        if flagged { "star_filled" } else { "star" },
                                        14.0,
                                        if flagged { rgb(p.yellow) } else { rgb(p.muted) },
                                    )),
                            )),
                    );

                if !is_inline_fib {
                    if let Some(doc) = &q.prompt_doc {
                        card = card.child(s.render_scoped_doc_blocks(
                            doc,
                            14.,
                            &format!("quiz/prompt/{q_ix}"),
                        ));
                    } else if !q.prompt.is_empty() {
                        card = card.child(
                            text(q.prompt.as_str())
                                .w_full()
                                .font(font_ui(14.5, 500.0).lh(22.0))
                                .color(rgb(p.foreground))
                                .wrap()
                                .selectable(true),
                        );
                    }
                }

                match q.kind {
                    QuestionKind::SingleChoice | QuestionKind::MultiChoice => {
                        let is_multi = q.kind == QuestionKind::MultiChoice;
                        let mut opts_col = col().w_full().gap(8.0);
                        for (o_ix, opt) in q.options.iter().enumerate() {
                            let selected = q.selected_values.contains(&opt.value);
                            let eliminated = q.eliminated.contains(&opt.value);
                            let val_sel = opt.value.clone();
                            let val_elim = opt.value.clone();

                            let indicator = el()
                                .size(18.0, 18.0)
                                .radius(if is_multi { 4.0 } else { 9.0 })
                                .border(
                                    1.5,
                                    if selected {
                                        rgb(p.accent)
                                    } else {
                                        tint(p.foreground, 0x44)
                                    },
                                )
                                .fill(if selected {
                                    rgb(p.accent)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .center()
                                .motion(motion::SNAPPY)
                                .child(if selected {
                                    icon("check", 11.0, contrast_text(p.accent))
                                } else {
                                    el()
                                });

                            opts_col = opts_col.child(motion::interactive(
                                row()
                                    .key(format!("quiz/opt/{q_ix}/{o_ix}"))
                                    .w_full()
                                    .px(14.0)
                                    .py(11.0)
                                    .items_center()
                                    .gap(12.0)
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
                                            tint(p.accent, 0x99)
                                        } else {
                                            divider_subtle()
                                        },
                                    )
                                    .hover_fill(if selected {
                                        tint(p.accent, 0x26)
                                    } else {
                                        rgb(p.raised)
                                    })
                                    .motion(motion::SNAPPY)
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |s: &mut RustZone| {
                                        s.select_quiz_option(q_ix, val_sel.clone());
                                    })
                                    .child(indicator)
                                    .child(if let Some(doc) = &opt.label_doc {
                                        col().grow(1.).min_w(0.).child(s.render_scoped_doc_blocks(
                                            doc,
                                            13.5,
                                            &format!("quiz/option/{q_ix}/{o_ix}"),
                                        ))
                                    } else {
                                        text(opt.label.as_str())
                                            .font(font_ui(
                                                13.5,
                                                if selected { 600.0 } else { 400.0 },
                                            ))
                                            .color(if eliminated {
                                                tint(p.muted, 0x70)
                                            } else {
                                                rgb(p.foreground)
                                            })
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .wrap()
                                    })
                                    .child(
                                        el().key(format!("quiz/elim/{q_ix}/{o_ix}"))
                                            .size(24.0, 24.0)
                                            .center()
                                            .radius(4.0)
                                            .hover_fill(tint(p.foreground, 0x16))
                                            .help(if eliminated {
                                                "Restore choice"
                                            } else {
                                                "Eliminate choice"
                                            })
                                            .cursor(Cursor::Pointer)
                                            .on_press(move |s: &mut RustZone| {
                                                s.toggle_quiz_eliminate(q_ix, val_elim.clone());
                                            })
                                            .child(icon(
                                                "minus",
                                                12.0,
                                                if eliminated { rgb(p.red) } else { rgb(p.muted) },
                                            )),
                                    ),
                            ));
                        }
                        card = card.child(opts_col);
                    }
                    QuestionKind::Ordering => {
                        let item_count = q.order.len();
                        let committed = q.is_ordering_committed();
                        let code_mode = ordering_looks_like_code(&q.inputs);
                        let drag_from = qs
                            .order_dragging
                            .filter(|&(dq, _)| dq == q_ix)
                            .map(|(_, pos)| pos);

                        let mut order_hdr = row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(10.0)
                            .flex_wrap()
                            .child(
                                row()
                                    .items_center()
                                    .gap(6.0)
                                    .child(icon("question-ordering", 13.0, rgb(p.muted)))
                                    .child(caption(if is_mobile {
                                        format!("Drag or tap arrows to order 1–{item_count}")
                                    } else {
                                        format!("Drag items or use arrows to arrange from 1 to {item_count}")
                                    })),
                            );
                        if !committed {
                            order_hdr = order_hdr.child(
                                button(format!("quiz/order-confirm/{q_ix}"), "Confirm order")
                                    .on_press(move |s: &mut RustZone| s.confirm_quiz_order(q_ix)),
                            );
                        } else {
                            order_hdr = order_hdr.child(caption(format!("1–{item_count} arranged")));
                        }

                        let mut order_col = col().w_full().gap(6.0).child(order_hdr);

                        for (pos, &item_ix) in q.order.iter().enumerate() {
                            let Some(field) = q.inputs.get(item_ix) else {
                                continue;
                            };
                            let is_dragging = drag_from == Some(pos);
                            let is_drop_target = qs.order_drop_target == Some((q_ix, pos));
                            let insert_above =
                                is_drop_target && drag_from.is_some_and(|from| from > pos);
                            let insert_below =
                                is_drop_target && drag_from.is_some_and(|from| from < pos);
                            let can_up = pos > 0;
                            let can_down = pos + 1 < item_count;
                            let snippet: String = field
                                .label
                                .lines()
                                .next()
                                .unwrap_or_default()
                                .trim()
                                .chars()
                                .take(40)
                                .collect();

                            let grip = col()
                                .gap(2.5)
                                .px(2.0)
                                .shrink_by(0.0)
                                .child(el().size(11.0, 1.5).radius(1.0).fill(tint(p.muted, 0x99)))
                                .child(el().size(11.0, 1.5).radius(1.0).fill(tint(p.muted, 0x99)))
                                .child(el().size(11.0, 1.5).radius(1.0).fill(tint(p.muted, 0x99)));

                            let rank_badge = el()
                                .size(26.0, 26.0)
                                .shrink_by(0.0)
                                .center()
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(if is_drop_target {
                                    rgb(p.accent)
                                } else if committed {
                                    tint(p.accent, 0x22)
                                } else {
                                    rgb(p.raised)
                                })
                                .border(
                                    1.0,
                                    if is_drop_target || committed {
                                        tint(p.accent, 0x66)
                                    } else {
                                        divider_subtle()
                                    },
                                )
                                .motion(motion::SNAPPY)
                                .child(
                                    text(format!("{}", pos + 1))
                                        .font(font_mono(12.0, 700.0))
                                        .color(if is_drop_target {
                                            contrast_text(p.accent)
                                        } else if committed {
                                            rgb(p.accent)
                                        } else {
                                            rgb(p.muted)
                                        }),
                                );

                            let statement = if let Some(doc) = &field.label_doc {
                                col().grow(1.0).min_w(0.0).child(s.render_scoped_doc_blocks(
                                    doc,
                                    13.5,
                                    &format!("quiz/order/{q_ix}/{item_ix}"),
                                ))
                            } else {
                                text(field.label.as_str())
                                    .font(if code_mode {
                                        font_mono(13.0, 500.0).lh(20.0)
                                    } else {
                                        font_ui(13.5, 500.0).lh(20.0)
                                    })
                                    .color(if is_dragging {
                                        tint(p.foreground, 0x88)
                                    } else {
                                        rgb(p.foreground)
                                    })
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .wrap()
                            };

                            let drag_region = row()
                                .grow(1.0)
                                .min_w(0.0)
                                .items_center()
                                .gap(10.0)
                                .cursor(Cursor::Grab)
                                .drag_payload(QuizOrderDrag { q_ix, pos })
                                .drag_preview_label(format!("{}.  {snippet}", pos + 1))
                                .on_payload_drag_start(move |s: &mut RustZone, _, _| {
                                    if let Some(q) = &mut s.quiz {
                                        q.focused_question = q_ix;
                                        q.order_dragging = Some((q_ix, pos));
                                        q.order_drop_target = None;
                                    }
                                })
                                .on_payload_drag_end(|s: &mut RustZone, _, _| {
                                    if let Some(q) = &mut s.quiz {
                                        q.order_dragging = None;
                                        q.order_drop_target = None;
                                    }
                                })
                                .child(grip)
                                .child(rank_badge)
                                .child(statement);

                            let mut up_btn = el()
                                .key(format!("quiz/order-up/{q_ix}/{pos}"))
                                .role("button")
                                .label(format!("Move item {} up", pos + 1))
                                .size(28.0, 28.0)
                                .center()
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(if can_up {
                                    tint(p.foreground, 0x08)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .border(
                                    1.0,
                                    if can_up {
                                        divider_subtle()
                                    } else {
                                        Color::TRANSPARENT
                                    },
                                )
                                .child(
                                    icon(
                                        "chevron",
                                        13.0,
                                        if can_up {
                                            rgb(p.foreground)
                                        } else {
                                            tint(p.muted, 0x44)
                                        },
                                    )
                                    .icon_rotation(-std::f32::consts::FRAC_PI_2),
                                );
                            if can_up {
                                up_btn = motion::interactive(
                                    up_btn
                                        .hover_fill(tint(p.accent, 0x22))
                                        .cursor(Cursor::Pointer)
                                        .help("Move up")
                                        .on_press(move |s: &mut RustZone| {
                                            s.reorder_quiz_item(q_ix, pos, pos - 1);
                                        }),
                                );
                            }

                            let mut down_btn = el()
                                .key(format!("quiz/order-down/{q_ix}/{pos}"))
                                .role("button")
                                .label(format!("Move item {} down", pos + 1))
                                .size(28.0, 28.0)
                                .center()
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(if can_down {
                                    tint(p.foreground, 0x08)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .border(
                                    1.0,
                                    if can_down {
                                        divider_subtle()
                                    } else {
                                        Color::TRANSPARENT
                                    },
                                )
                                .child(
                                    icon(
                                        "chevron",
                                        13.0,
                                        if can_down {
                                            rgb(p.foreground)
                                        } else {
                                            tint(p.muted, 0x44)
                                        },
                                    )
                                    .icon_rotation(std::f32::consts::FRAC_PI_2),
                                );
                            if can_down {
                                down_btn = motion::interactive(
                                    down_btn
                                        .hover_fill(tint(p.accent, 0x22))
                                        .cursor(Cursor::Pointer)
                                        .help("Move down")
                                        .on_press(move |s: &mut RustZone| {
                                            s.reorder_quiz_item(q_ix, pos, pos + 1);
                                        }),
                                );
                            }

                            let item_card = row()
                                .key(format!("quiz/order-item/{q_ix}/{item_ix}"))
                                .w_full()
                                .px(12.0)
                                .py(10.0)
                                .items_center()
                                .gap(10.0)
                                .radius(r_md())
                                .continuous_corners()
                                .fill(if is_drop_target {
                                    tint(p.accent, 0x1a)
                                } else if is_dragging {
                                    tint(p.foreground, 0x08)
                                } else {
                                    rgb(p.panel)
                                })
                                .border(
                                    if is_drop_target { 1.5 } else { 1.0 },
                                    if is_drop_target {
                                        rgb(p.accent)
                                    } else if is_dragging {
                                        tint(p.accent, 0x55)
                                    } else {
                                        divider_subtle()
                                    },
                                )
                                .hover_fill(if is_drop_target {
                                    tint(p.accent, 0x20)
                                } else {
                                    rgb(p.raised)
                                })
                                .motion(motion::SNAPPY)
                                .on_payload_hover(move |s: &mut RustZone, hover, _| {
                                    let Some(quiz) = &mut s.quiz else {
                                        return;
                                    };
                                    if hover.left() {
                                        if quiz.order_drop_target == Some((q_ix, pos)) {
                                            quiz.order_drop_target = None;
                                        }
                                    } else if hover
                                        .downcast_ref::<QuizOrderDrag>()
                                        .is_some_and(|src| src.q_ix == q_ix && src.pos != pos)
                                    {
                                        quiz.order_drop_target = Some((q_ix, pos));
                                    }
                                })
                                .on_payload_drop_as::<RustZone, QuizOrderDrag>(
                                    move |s, src, _, _| {
                                        if src.q_ix == q_ix && src.pos != pos {
                                            s.reorder_quiz_item(q_ix, src.pos, pos);
                                        } else if let Some(q) = &mut s.quiz {
                                            q.order_dragging = None;
                                            q.order_drop_target = None;
                                        }
                                    },
                                )
                                .child(drag_region)
                                .child(
                                    row()
                                        .items_center()
                                        .gap(4.0)
                                        .shrink_by(0.0)
                                        .child(up_btn)
                                        .child(down_btn),
                                );

                            let mut slot_col = col().w_full().gap(4.0);
                            if insert_above {
                                slot_col = slot_col.child(
                                    el().w_full().h(2.5).radius(2.0).fill(rgb(p.accent)),
                                );
                            }
                            slot_col = slot_col.child(item_card);
                            if insert_below {
                                slot_col = slot_col.child(
                                    el().w_full().h(2.5).radius(2.0).fill(rgb(p.accent)),
                                );
                            }
                            order_col = order_col.child(slot_col);
                        }
                        card = card.child(order_col);
                    }
                    QuestionKind::TextInput if is_inline_fib => {
                        let blank_count = q.inputs.len();
                        let filled_count = q
                            .inputs
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| {
                                s.quiz_text_edit
                                    .get(q_ix)
                                    .and_then(|v| v.get(*i))
                                    .is_some_and(|e| !e.text.trim().is_empty())
                            })
                            .count();
                        let mut fib_col = col().key(format!("quiz/fib/{q_ix}")).w_full().gap(10.0);
                        for (seg_ix, seg) in q.segments.iter().enumerate() {
                            match seg {
                                PromptSegment::Html {
                                    text: seg_text,
                                    doc,
                                } => {
                                    if let Some(doc) = doc {
                                        fib_col = fib_col.child(s.render_scoped_doc_blocks(
                                            doc,
                                            14.0,
                                            &format!("quiz/fib/{q_ix}/{seg_ix}"),
                                        ));
                                    } else if !seg_text.is_empty() {
                                        fib_col = fib_col.child(
                                            text(seg_text.as_str())
                                                .w_full()
                                                .font(font_ui(14.5, 450.0).lh(22.0))
                                                .color(rgb(p.foreground))
                                                .wrap()
                                                .selectable(true),
                                        );
                                    }
                                }
                                PromptSegment::Blank { index: i, suffix } => {
                                    let i = *i;
                                    let Some(edit) =
                                        s.quiz_text_edit.get(q_ix).and_then(|v| v.get(i))
                                    else {
                                        continue;
                                    };
                                    let is_filled = !edit.text.trim().is_empty();
                                    let field_dirty = q
                                        .inputs
                                        .get(i)
                                        .is_some_and(|f| f.value != edit.text);
                                    let next_key = (i + 1 < blank_count)
                                        .then(|| format!("quiz/input/{q_ix}/{}", i + 1));

                                    let badge = el()
                                        .size(24.0, 24.0)
                                        .shrink_by(0.0)
                                        .center()
                                        .radius(r_sm())
                                        .continuous_corners()
                                        .fill(if is_filled {
                                            tint(p.green, 0x24)
                                        } else {
                                            rgb(p.raised)
                                        })
                                        .border(
                                            1.0,
                                            if is_filled {
                                                tint(p.green, 0x55)
                                            } else {
                                                divider_subtle()
                                            },
                                        )
                                        .child(
                                            text(format!("{}", i + 1))
                                                .font(font_mono(11.5, 700.0))
                                                .color(if is_filled {
                                                    rgb(p.green)
                                                } else {
                                                    rgb(p.muted)
                                                }),
                                        );

                                    let mut input_box = el()
                                        .grow(1.0)
                                        .min_w(140.0)
                                        .px(12.0)
                                        .py(9.0)
                                        .radius(r_sm())
                                        .continuous_corners()
                                        .fill(rgb(p.background))
                                        .border(
                                            1.0,
                                            if field_dirty {
                                                tint(p.accent, 0x99)
                                            } else if is_filled {
                                                tint(p.green, 0x55)
                                            } else {
                                                divider_subtle()
                                            },
                                        )
                                        .child(
                                            text_input(edit, font_ui(13.5, 450.0))
                                                .key(format!("quiz/input/{q_ix}/{i}"))
                                                .label(format!("Blank {}", i + 1))
                                                .single_line()
                                                .w_full()
                                                .color(rgb(p.foreground))
                                                .placeholder(
                                                    &format!("Blank {}…", i + 1),
                                                    rgb(p.muted),
                                                )
                                                .on_edit(move |s: &mut RustZone| {
                                                    &mut s.quiz_text_edit[q_ix][i]
                                                })
                                                .on_submit(move |s: &mut RustZone, tx| {
                                                    s.save_active_quiz_page(Some(q_ix));
                                                    if let Some(next) = &next_key {
                                                        tx.focus(next, false);
                                                    }
                                                }),
                                        );
                                    if !is_mobile {
                                        input_box = input_box.max_w(360.0);
                                    }

                                    let mut blank_row = row()
                                        .key(format!("quiz/fib-blank/{q_ix}/{i}"))
                                        .w_full()
                                        .items_center()
                                        .gap(8.0)
                                        .child(badge)
                                        .child(input_box);
                                    if !suffix.is_empty() {
                                        blank_row = blank_row.child(
                                            text(suffix.as_str())
                                                .font(font_ui(15.0, 600.0))
                                                .color(rgb(p.foreground)),
                                        );
                                    }
                                    fib_col = fib_col.child(blank_row);
                                }
                            }
                        }

                        let status_text = if text_dirty {
                            format!("{filled_count} of {blank_count} blanks filled — press Enter or save")
                        } else if filled_count == blank_count && blank_count > 0 {
                            format!("All {blank_count} blanks filled")
                        } else {
                            format!("{filled_count} of {blank_count} blanks filled")
                        };
                        let save_btn = if text_dirty {
                            button_accent(format!("quiz/save-text/{q_ix}"), "Save answer")
                        } else {
                            button(format!("quiz/save-text/{q_ix}"), "Save answer")
                        }
                        .on_press(move |s: &mut RustZone| s.save_active_quiz_page(Some(q_ix)));

                        fib_col = fib_col.child(
                            row()
                                .w_full()
                                .pt(4.0)
                                .items_center()
                                .justify_between()
                                .gap(10.0)
                                .flex_wrap()
                                .child(caption(status_text))
                                .child(save_btn),
                        );
                        card = card.child(fib_col);
                    }
                    QuestionKind::TextInput => {
                        let input_count = q.inputs.len();
                        for (i, field) in q.inputs.iter().enumerate() {
                            let Some(edit) = s.quiz_text_edit.get(q_ix).and_then(|v| v.get(i))
                            else {
                                continue;
                            };
                            if let Some(doc) = &field.label_doc {
                                card = card.child(s.render_scoped_doc_blocks(
                                    doc,
                                    13.5,
                                    &format!("quiz/field-label/{q_ix}/{i}"),
                                ));
                            } else {
                                card = card.child(
                                    text(field.label.as_str())
                                        .w_full()
                                        .wrap()
                                        .font(font_ui(13.5, 550.))
                                        .color(rgb(p.foreground)),
                                );
                            }
                            if field.choices.is_empty() {
                                let field_dirty = field.value != edit.text;
                                let next_key = (!field.multiline && i + 1 < input_count)
                                    .then(|| format!("quiz/input/{q_ix}/{}", i + 1));
                                let mut ti = text_input(edit, font_ui(13.5, 400.0))
                                    .key(format!("quiz/input/{q_ix}/{i}"))
                                    .label(field.label.as_str())
                                    .w_full()
                                    .color(rgb(p.foreground))
                                    .placeholder("Type your answer…", rgb(p.muted))
                                    .on_edit(move |s: &mut RustZone| {
                                        &mut s.quiz_text_edit[q_ix][i]
                                    });
                                if field.multiline {
                                    ti = ti.min_h(110.0);
                                } else {
                                    ti = ti.single_line().on_submit(move |s: &mut RustZone, tx| {
                                        s.save_active_quiz_page(Some(q_ix));
                                        if let Some(next) = &next_key {
                                            tx.focus(next, false);
                                        }
                                    });
                                }
                                card = card.child(
                                    el().w_full()
                                        .padding(10.0)
                                        .radius(r_sm())
                                        .continuous_corners()
                                        .fill(rgb(p.background))
                                        .border(
                                            1.0,
                                            if field_dirty {
                                                tint(p.accent, 0x99)
                                            } else {
                                                divider_subtle()
                                            },
                                        )
                                        .child(ti),
                                );
                            } else {
                                let open = s.quiz_picker == Some((q_ix, i));
                                let selected = field
                                    .choices
                                    .iter()
                                    .find(|(value, _)| *value == edit.text)
                                    .map(|(_, label)| label.as_str())
                                    .filter(|label| !label.is_empty())
                                    .unwrap_or("Choose an answer");
                                card = card.child(
                                    row()
                                        .key(format!("quiz/picker/{q_ix}/{i}"))
                                        .w_full()
                                        .role("button")
                                        .cursor(Cursor::Pointer)
                                        .items_center()
                                        .padding(12.)
                                        .gap(10.)
                                        .radius(r_sm())
                                        .fill(rgb(p.background))
                                        .border(1., tint(p.accent, if open { 0x99 } else { 0x44 }))
                                        .child(
                                            text(selected.to_owned())
                                                .font(font_ui(14., 500.))
                                                .color(rgb(p.foreground))
                                                .grow(1.)
                                                .min_w(0.)
                                                .wrap(),
                                        )
                                        .child(icon(
                                            if open { "minus" } else { "chevron" },
                                            14.,
                                            rgb(p.muted),
                                        ))
                                        .on_press(move |s: &mut RustZone| {
                                            s.quiz_picker = (!open).then_some((q_ix, i));
                                        }),
                                );
                                if !open {
                                    continue;
                                }
                                for (j, (value, label)) in field.choices.iter().enumerate() {
                                    let value = value.clone();
                                    let title = if edit.text == value {
                                        format!("✓ {label}")
                                    } else {
                                        label.clone()
                                    };
                                    card = card.child(
                                        row()
                                            .key(format!("quiz/select/{q_ix}/{i}/{j}"))
                                            .role("button")
                                            .focusable(true)
                                            .label(title.clone())
                                            .cursor(Cursor::Pointer)
                                            .w_full()
                                            .padding(12.)
                                            .radius(r_sm())
                                            .fill(rgb(p.panel))
                                            .hover_fill(rgb(p.raised))
                                            .child(
                                                text(title)
                                                    .font(font_ui(13., 500.))
                                                    .color(rgb(p.foreground))
                                                    .min_w(0.)
                                                    .grow(1.)
                                                    .wrap(),
                                            )
                                            .on_press(move |s: &mut RustZone| {
                                                s.quiz_picker = None;
                                                s.quiz_text_edit[q_ix][i] =
                                                    rune::TextEdit::new(&value);
                                                s.save_active_quiz_page(Some(q_ix));
                                            }),
                                    );
                                }
                            }
                        }
                        if q.inputs.iter().any(|input| input.choices.is_empty()) {
                            let save_btn = if text_dirty {
                                button_accent(format!("quiz/save-text/{q_ix}"), "Save answer")
                            } else {
                                button(format!("quiz/save-text/{q_ix}"), "Save answer")
                            }
                            .on_press(move |s: &mut RustZone| s.save_active_quiz_page(Some(q_ix)));
                            card = card.child(row().justify_end().child(save_btn));
                        }
                    }
                }

                if q_ix > 0 {
                    col().w_full().gap(6.0).child(h_divider()).child(card)
                } else {
                    card
                }
            };
            cards = cards.child(card_row);
        }

        // Bottom page nav & submit bar
        let mut footer = row()
            .w_full()
            .max_w(840.0)
            .pt(8.0)
            .pb(32.0)
            .items_center()
            .justify_between();
        let mut page_btns = row().items_center().gap(8.0);
        if data.page > 1 {
            let prev_pg = data.page - 1;
            page_btns = page_btns.child(
                button("quiz/prev-page", "← Previous Page")
                    .on_press(move |s: &mut RustZone| s.start_or_continue_quiz(prev_pg)),
            );
        }
        if data.page < data.total_pages {
            let next_pg = data.page + 1;
            page_btns = page_btns.child(
                button_accent("quiz/next-page", "Next Page →")
                    .on_press(move |s: &mut RustZone| s.start_or_continue_quiz(next_pg)),
            );
        } else {
            page_btns = page_btns.child(
                button_accent("quiz/footer-submit", "Submit Quiz").on_press(|s: &mut RustZone| {
                    if let Some(q) = &mut s.quiz {
                        q.confirm_submit = true;
                    }
                }),
            );
        }
        footer = footer
            .child(caption(format!(
                "Page {} of {}",
                data.page, data.total_pages
            )))
            .child(page_btns);

        let main_scroll = col()
            .key("scroll/quiz-questions")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .min_h(0.0)
            .scroll(scroll_spec())
            .child(
                col()
                    .w_full()
                    .items_center()
                    .px(if is_mobile { 14.0 } else { 28.0 })
                    .py(if is_mobile { 14.0 } else { 24.0 })
                    .gap(if is_mobile { 14.0 } else { 18.0 })
                    .child(cards)
                    .child(footer),
            );

        if is_mobile {
            let mut stacked = col().w_full().grow(1.0).min_h(0.0);
            if slots.len() > 1 || flagged_count > 0 || locked_count > 0 {
                let mut strip = col()
                    .key("quiz/nav-strip")
                    .w_full()
                    .px(14.0)
                    .py(10.0)
                    .gap(8.0)
                    .fill(rgb(p.sidebar))
                    .border_sides([0.0, 0.0, 1.0, 0.0], divider_color())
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
                                    .child(
                                        text(format!("Page {}", data.page))
                                            .font(font_ui(12.5, 700.0))
                                            .color(rgb(p.foreground)),
                                    )
                                    .child(if locked_count > 0 {
                                        row()
                                            .items_center()
                                            .gap(10.0)
                                            .child(
                                                row()
                                                    .items_center()
                                                    .gap(4.0)
                                                    .child(icon("refresh", 11.0, rgb(p.yellow)))
                                                    .child(caption(format!(
                                                        "{editable_count} retake"
                                                    ))),
                                            )
                                            .child(
                                                row()
                                                    .items_center()
                                                    .gap(4.0)
                                                    .child(icon("lock", 11.0, rgb(p.muted)))
                                                    .child(caption(format!(
                                                        "{locked_count} locked"
                                                    ))),
                                            )
                                    } else {
                                        el()
                                    }),
                            )
                            .child(if flagged_count > 0 {
                                pill(format!("{flagged_count} flagged"), p.yellow)
                            } else {
                                el()
                            }),
                    );
                if !data.questions.is_empty() || !compact_mobile_nav {
                    strip = strip.child(nav_grid);
                }
                stacked = stacked.child(strip);
            }
            stacked.child(main_scroll)
        } else {
            let mut left_hdr = col().w_full().gap(4.0).child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        text(format!("Page {}", data.page))
                            .font(font_ui(13.0, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(if flagged_count > 0 {
                        pill(format!("{flagged_count} flagged"), p.yellow)
                    } else {
                        el()
                    }),
            );
            if locked_count > 0 {
                left_hdr = left_hdr.child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.0)
                        .flex_wrap()
                        .child(
                            row()
                                .items_center()
                                .gap(4.0)
                                .child(icon("refresh", 11.0, rgb(p.yellow)))
                                .child(caption(format!("{editable_count} retake"))),
                        )
                        .child(
                            row()
                                .items_center()
                                .gap(4.0)
                                .child(icon("lock", 11.0, rgb(p.muted)))
                                .child(caption(format!("{locked_count} locked"))),
                        ),
                );
            }

            let viewport_w = self
                .preview_display
                .lock()
                .map(|d| d.0)
                .unwrap_or(1080.0);
            let (nav_w, _main_w, splitter) = crate::layout::two_pane_horizontal_splitter(
                "split/quiz-nav",
                crate::layout::SplitterStyle::Flush,
                viewport_w,
                self.state.quiz_nav_ratio,
                0.18,
                160.0,
                320.0,
                |s| s.state.quiz_nav_ratio,
                |s, r| s.state.quiz_nav_ratio = r,
            );
            let mut left_rail = col()
                .key("quiz/nav-rail")
                .w(nav_w.round())
                .shrink_by(0.0)
                .h_full()
                .min_h(0.0)
                .padding(16.0)
                .gap(12.0)
                .fill(rgb(p.sidebar))
                .child(left_hdr)
                .child(
                    col()
                        .key("scroll/quiz-nav")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(scroll_spec())
                        .child(nav_grid),
                );
            if unanswered_count > 0 {
                left_rail = left_rail.child(
                    button(
                        "quiz/next-unanswered",
                        format!("Next unanswered ({unanswered_count})"),
                    )
                    .w_full()
                    .on_press_tx(|s: &mut RustZone, tx: &mut Tx| {
                        let Some(qs) = &mut s.quiz else {
                            return;
                        };
                        let Some(data) = qs.page_data.as_ref() else {
                            return;
                        };
                        let len = data.questions.len();
                        if len == 0 {
                            return;
                        }
                        let start = (qs.focused_question + 1) % len;
                        let target = (0..len)
                            .map(|off| (start + off) % len)
                            .find(|&i| !data.questions[i].is_answered());
                        if let Some(ix) = target {
                            qs.focused_question = ix;
                            tx.scroll_center_in("scroll/quiz-questions", format!("quiz/q/{ix}"));
                            tx.scroll_into_view_in("scroll/quiz-nav", format!("quiz/nav/{ix}"));
                        }
                    }),
                );
            }

            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(left_rail)
                .child(splitter)
                .child(main_scroll)
        }
    }

    fn quiz_submitted_screen(&self, title: &str, web_url: &str) -> El {
        let p = palette();
        let web_clone = web_url.to_owned();
        col().w_full().grow(1.0).center().padding(28.0).child(
            col()
                .w(480.0)
                .padding(28.0)
                .items_center()
                .gap(14.0)
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, tint(p.green, 0x55))
                .box_shadow(card_shadow())
                .child(
                    el().size(48.0, 48.0)
                        .radius(24.0)
                        .fill(tint(p.green, 0x26))
                        .center()
                        .child(icon("check", 24.0, rgb(p.green))),
                )
                .child(
                    text("Quiz Submitted!")
                        .font(font_ui(19.0, 700.0))
                        .color(rgb(p.foreground)),
                )
                .child(caption(title.to_owned()))
                .child(
                    row()
                        .gap(10.0)
                        .child(
                            button_accent("quiz/done-back", "Back to RustZone")
                                .on_press(|s: &mut RustZone| s.close_quiz()),
                        )
                        .child(
                            button_icon("quiz/done-web", "external", "View Results in Browser")
                                .on_press(move |s: &mut RustZone| s.open_url(&web_clone)),
                        ),
                ),
        )
    }

    fn quiz_attempt_result_screen(
        &self,
        title: &str,
        res: &QuizAttemptResult,
        web_url: &str,
        is_mobile: bool,
    ) -> El {
        let p = palette();

        // Parse percentage and raw score cleanly from e.g. "57/59   96.61%"
        let score_src = if !res.attempt_score.trim().is_empty() {
            res.attempt_score.trim()
        } else {
            res.overall_grade.trim()
        };
        let mut pct_val: Option<f32> = None;
        let mut pct_label: Option<String> = None;
        let mut raw_parts: Vec<&str> = Vec::new();
        for tok in score_src.split_whitespace() {
            if let Some(num) = tok.strip_suffix('%')
                && let Ok(v) = num.parse::<f32>()
            {
                pct_val = Some(v);
                pct_label = Some(tok.to_owned());
            } else {
                raw_parts.push(tok);
            }
        }
        let hero_score = pct_label.clone().unwrap_or_else(|| score_src.to_owned());
        let raw_score = raw_parts.join(" ");
        let score_color = match pct_val {
            Some(v) if v >= 70.0 => p.green,
            Some(v) if v >= 60.0 => p.blue,
            Some(v) if v >= 50.0 => p.yellow,
            Some(_) => p.red,
            None => p.accent,
        };

        // Parse "Written 07 December 2026 8:35 AM - 07 December 2026 8:40 AM" into compact (date, time)
        let (written_date, written_time) = {
            let trimmed = res
                .written
                .trim()
                .strip_prefix("Written")
                .unwrap_or(res.written.trim())
                .trim();
            if let Some((lhs, rhs)) = trimmed.split_once(" - ") {
                let ltoks: Vec<&str> = lhs.split_whitespace().collect();
                let rtoks: Vec<&str> = rhs.split_whitespace().collect();
                if ltoks.len() >= 4 && rtoks.len() >= 4 {
                    let day = ltoks[0].trim_start_matches('0');
                    let date_s = format!("{day} {} {}", ltoks[1], ltoks[2]);
                    let t_start = ltoks[3..].join(" ");
                    let t_end = rtoks[3..].join(" ");
                    (Some(date_s), Some(format!("{t_start} – {t_end}")))
                } else {
                    (Some(trimmed.to_owned()), None)
                }
            } else if !trimmed.is_empty() {
                (Some(trimmed.to_owned()), None)
            } else {
                (None, None)
            }
        };

        let mut content = col().key("quiz/result-body").w_full().gap(16.0);

        if !is_mobile {
            content = content.child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .child(
                        text(title)
                            .font(font_ui(22.0, 700.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    )
                    .child(
                        button("quiz/res-back", "Attempts")
                            .on_press(|s: &mut RustZone| s.close_quiz_attempt_result()),
                    ),
            );
        }

        // Iconic centered hero score card
        let mut hero = col()
            .w_full()
            .padding(20.0)
            .items_center()
            .gap(12.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .child(
                el().size(48.0, 48.0)
                    .radius(24.0)
                    .continuous_corners()
                    .fill(tint(score_color, 0x20))
                    .border(1.0, tint(score_color, 0x44))
                    .center()
                    .child(icon("award", 22.0, rgb(score_color))),
            );

        if !hero_score.is_empty() {
            hero = hero.child(
                text(hero_score)
                    .font(font_ui(34.0, 700.0))
                    .color(rgb(score_color)),
            );
        }
        if !raw_score.is_empty() && pct_label.is_some() {
            hero = hero.child(
                text(raw_score)
                    .font(font_ui(13.5, 600.0))
                    .color(rgb(p.muted)),
            );
        }

        if let Some(v) = pct_val {
            hero = hero.child(
                el().w_full()
                    .h(5.0)
                    .radius(2.5)
                    .fill(tint(p.foreground, 0x12))
                    .child(
                        el().h(5.0)
                            .w_frac((v / 100.0).clamp(0.0, 1.0))
                            .radius(2.5)
                            .fill(rgb(score_color)),
                    ),
            );
        }

        if written_date.is_some() || written_time.is_some() {
            let mut meta_row = row().items_center().gap(16.0).flex_wrap().justify_center();
            if let Some(d) = written_date {
                meta_row = meta_row.child(
                    row()
                        .items_center()
                        .gap(5.0)
                        .child(icon("calendar", 13.0, rgb(p.muted)))
                        .child(caption(d)),
                );
            }
            if let Some(t) = written_time {
                meta_row = meta_row.child(
                    row()
                        .items_center()
                        .gap(5.0)
                        .child(icon("clock", 13.0, rgb(p.muted)))
                        .child(caption(t)),
                );
            }
            hero = hero.child(meta_row);
        }

        if !res.overall_grade.trim().is_empty()
            && res.overall_grade.trim() != res.attempt_score.trim()
        {
            hero = hero.child(
                row()
                    .w_full()
                    .pt(10.0)
                    .items_center()
                    .justify_between()
                    .border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle())
                    .child(
                        row()
                            .items_center()
                            .gap(6.0)
                            .child(icon("layers", 13.0, rgb(p.muted)))
                            .child(caption("Overall")),
                    )
                    .child(
                        text(res.overall_grade.trim())
                            .font(font_ui(13.0, 600.0))
                            .color(rgb(p.foreground)),
                    ),
            );
        }

        content = content.child(hero);

        if res.questions.is_empty() {
            let web_clone = web_url.to_owned();
            let mut empty = col()
                .w_full()
                .py(20.0)
                .center()
                .gap(8.0)
                .child(icon("lock", 20.0, rgb(p.muted)))
                .child(caption("Breakdown hidden"));
            if !is_mobile {
                empty = empty.child(
                    button_icon("quiz/res-web", "external", "Browser")
                        .on_press(move |s: &mut RustZone| s.open_url(&web_clone)),
                );
            }
            content = content.child(empty);
        } else {
            let q_list = self.windowed_rows(
                col().w_full().gap(4.),
                format!("quiz/result/{}", self.navigation),
                (0..res.questions.len()).collect(),
                210.,
                |_, ix, _| format!("quiz/result-row/{ix}"),
                move |s, ix, _| {
                    let p = palette();
                    let Some(q) = s
                        .quiz
                        .as_ref()
                        .and_then(|q| q.attempt_result.as_ref())
                        .and_then(|r| r.questions.get(ix))
                    else {
                        return el();
                    };
                    let partial = q.correct == Some(false)
                        && q.score
                            .split_once('/')
                            .and_then(|(n, _)| n.trim().parse::<f32>().ok())
                            .is_some_and(|n| n > 0.);
                    let status_color = match q.correct {
                        _ if partial => p.yellow,
                        Some(true) => p.green,
                        Some(false) => p.red,
                        None => p.muted,
                    };
                    let mut q_block = col().w_full().py(14.0).gap(8.0).child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(10.0)
                            .child(
                                row()
                                    .items_center()
                                    .gap(8.0)
                                    .child(icon(
                                        match q.correct {
                                            _ if partial => "minus",
                                            Some(true) => "check",
                                            Some(false) => "close",
                                            None => "clipboard-check",
                                        },
                                        14.0,
                                        rgb(status_color),
                                    ))
                                    .child(
                                        text(format!("Question {}", q.number))
                                            .font(font_ui(13.5, 700.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(if !q.score.is_empty() {
                                pill(q.score.as_str(), status_color)
                            } else {
                                el()
                            }),
                    );
                    if let Some(doc) = &q.prompt_doc {
                        q_block = q_block.child(s.render_scoped_doc_blocks(
                            doc,
                            13.5,
                            &format!("quiz/review/{ix}"),
                        ));
                    } else if !q.prompt.is_empty() {
                        q_block = q_block.child(
                            text(q.prompt.as_str())
                                .w_full()
                                .font(font_ui(13.5, 400.0).lh(20.0))
                                .color(rgb(p.foreground))
                                .wrap()
                                .selectable(true),
                        );
                    }

                    // Multiple-choice / Multi-select options with user selection + expected answer markers
                    if !q.options.is_empty() {
                        let mut opts_col = col().w_full().gap(6.0);
                        for (o_ix, opt) in q.options.iter().enumerate() {
                            let (row_fill, row_border) =
                                match (opt.selected, opt.correct_mark, opt.is_expected) {
                                    (true, Some(false), _) => {
                                        (tint(p.red, 0x18), tint(p.red, 0x66))
                                    }
                                    (true, Some(true), _) | (true, None, true) => {
                                        (tint(p.green, 0x18), tint(p.green, 0x66))
                                    }
                                    (false, _, true) => (tint(p.blue, 0x14), tint(p.blue, 0x55)),
                                    (true, None, false) => {
                                        (tint(p.accent, 0x16), tint(p.accent, 0x55))
                                    }
                                    _ => (rgb(p.panel), divider_subtle()),
                                };
                            let box_color = if opt.selected {
                                match opt.correct_mark {
                                    Some(false) => rgb(p.red),
                                    Some(true) => rgb(p.green),
                                    None => rgb(p.accent),
                                }
                            } else if opt.is_expected {
                                rgb(p.blue)
                            } else {
                                tint(p.foreground, 0x40)
                            };
                            let indicator = el()
                                .size(18.0, 18.0)
                                .radius(if opt.is_multi { 4.0 } else { 9.0 })
                                .border(1.5, box_color)
                                .fill(if opt.selected {
                                    box_color
                                } else {
                                    Color::TRANSPARENT
                                })
                                .center()
                                .child(if opt.selected {
                                    icon(
                                        "check",
                                        11.0,
                                        contrast_text(match opt.correct_mark {
                                            Some(false) => p.red,
                                            Some(true) => p.green,
                                            None => p.accent,
                                        }),
                                    )
                                } else {
                                    el()
                                });

                            let mut opt_row = row()
                                .w_full()
                                .px(12.0)
                                .py(9.0)
                                .items_start()
                                .gap(10.0)
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(row_fill)
                                .border(1.0, row_border)
                                .child(indicator)
                                .child(if let Some(doc) = &opt.label_doc {
                                    col().grow(1.).min_w(0.).child(s.render_scoped_doc_blocks(
                                        doc,
                                        13.0,
                                        &format!("quiz/option/{ix}/{o_ix}"),
                                    ))
                                } else {
                                    text(opt.label.as_str())
                                        .font(font_ui(
                                            13.0,
                                            if opt.selected || opt.is_expected {
                                                600.0
                                            } else {
                                                400.0
                                            },
                                        ))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .wrap()
                                        .selectable(true)
                                });

                            if opt.selected
                                && let Some(is_ok) = opt.correct_mark
                            {
                                opt_row = opt_row.child(icon(
                                    if is_ok { "check" } else { "close" },
                                    13.0,
                                    if is_ok { rgb(p.green) } else { rgb(p.red) },
                                ));
                            }
                            if opt.is_expected && !opt.selected {
                                opt_row = opt_row.child(pill("Correct answer", p.blue));
                            }
                            opts_col = opts_col.child(opt_row);
                        }
                        q_block = q_block.child(opts_col);
                    }

                    if !q.matches.is_empty() {
                        q_block = q_block.child(caption("Your matches"));
                        for (pair, m) in q.matches.iter().enumerate() {
                            let (glyph, color) = match m.correct {
                                Some(true) => ("check", p.green),
                                Some(false) => ("close", p.red),
                                None => ("minus", p.muted),
                            };
                            let prompt = text(m.prompt.as_str())
                                .font(font_ui(13., 550.).lh(19.))
                                .color(rgb(p.foreground))
                                .min_w(0.)
                                .wrap()
                                .selectable(true);
                            let answer = row()
                                .items_center()
                                .min_w(0.)
                                .gap(8.)
                                .child(pill(m.choice_num.clone(), color))
                                .child(
                                    text(m.choice_label.as_str())
                                        .font(font_ui(13., 400.).lh(19.))
                                        .color(rgb(p.foreground))
                                        .min_w(0.)
                                        .grow(1.)
                                        .wrap()
                                        .selectable(true),
                                )
                                .child(icon(glyph, 15., rgb(color)).shrink_by(0.));
                            let pair_row = if is_mobile {
                                col().gap(8.).child(prompt.w_full()).child(answer.w_full())
                            } else {
                                row()
                                    .items_center()
                                    .gap(16.)
                                    .child(prompt.w(0.).grow(1.))
                                    .child(icon("chevron", 14., rgb(p.muted)))
                                    .child(answer.w(0.).grow(1.))
                            };
                            q_block = q_block.child(
                                pair_row
                                    .key(format!("quiz/match/{ix}/{pair}"))
                                    .w_full()
                                    .padding(14.)
                                    .radius(r_md())
                                    .fill(tint(color, 0x0c))
                                    .border(1., tint(color, 0x38)),
                            );
                        }
                    }

                    for (i, ans) in q.answers.iter().enumerate() {
                        let label = if q.answers.len() == 1 {
                            "Your answer".to_owned()
                        } else {
                            format!("Answer {}", i + 1)
                        };
                        q_block = q_block.child(
                            col()
                                .w_full()
                                .padding(12.)
                                .gap(5.)
                                .radius(r_sm())
                                .fill(rgb(p.raised))
                                .child(caption(label))
                                .child(
                                    text(ans.as_str())
                                        .font(font_ui(13., 500.))
                                        .color(rgb(p.foreground))
                                        .w_full()
                                        .wrap()
                                        .selectable(true),
                                ),
                        );
                    }

                    // Question feedback callout
                    if let Some(fb) = &q.feedback {
                        q_block = q_block.child(
                            col()
                                .w_full()
                                .padding(12.0)
                                .gap(4.0)
                                .radius(r_sm())
                                .fill(tint(p.accent, 0x10))
                                .border(1.0, tint(p.accent, 0x33))
                                .child(caption("Feedback"))
                                .child(
                                    text(fb.as_str())
                                        .w_full()
                                        .font(font_ui(12.5, 400.0).lh(19.0))
                                        .color(rgb(p.foreground))
                                        .wrap(),
                                ),
                        );
                    }
                    let mut row = col().key(format!("quiz/result-card/{ix}")).w_full();
                    if ix > 0 {
                        row = row.child(h_divider());
                    }
                    row.child(q_block)
                },
            );
            content = content.child(h_divider()).child(q_list);
        }

        col()
            .key("scroll/quiz-result")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(scroll_spec())
            .child(
                col()
                    .w_full()
                    .items_center()
                    .px(if is_mobile { 14.0 } else { 28.0 })
                    .py(if is_mobile { 14.0 } else { 28.0 })
                    .child(content),
            )
    }
}

#[test]
fn quiz_review_fits_the_viewport_and_gives_descriptions_more_space() {
    for width in [320., 390., 1280., 1800.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 1500.), 1.);
        rt.update(|s, tx| {
            s.open_quiz(101, 22);
            let quiz = s.quiz.as_mut().unwrap();
            quiz.loading = false;
            quiz.error = None;
            quiz.summary = Some(QuizSummary {
                course_id: 101,
                quiz_id: 22,
                name: "Phase Test".into(),
                description: String::new(),
                instructions: "Read all questions carefully.".into(),
                start_date: None,
                end_date: Some("2026-12-08T16:59:00Z".into()),
                due_date: Some("2026-12-08T16:59:00Z".into()),
                time_limit_minutes: Some(60),
                attempts_allowed: Some(1),
                unlimited_attempts: false,
                in_progress_attempt_id: None,
                completed_attempts: 1,
                attempts: vec![],
                overall_grade: None,
                requires_password: false,
                availability: QuizAvailability::Closed,
                can_take: false,
                retake_incorrect_only: false,
                retake_questions_count: None,
            });
            tx.instant();
        });
        rt.frame(0.);
        let summary = rt.presented("quiz/summary-body").unwrap().0;
        assert!(
            summary[2] >= width - 58. && summary[0] + summary[2] <= width,
            "{width} {summary:?}"
        );
        rt.update(|s, tx| {
            let quiz = s.quiz.as_mut().unwrap();
            quiz.attempt_result = Some(crate::quiz::parse_attempt_result_html(r#"
                <div class="updated-submission-question-header">Question 1
                <d2l-html-block html="&lt;table&gt;&lt;tr&gt;&lt;th&gt;filmId&lt;/th&gt;&lt;th&gt;firstAppearance&lt;/th&gt;&lt;th&gt;description&lt;/th&gt;&lt;/tr&gt;&lt;tr&gt;&lt;td&gt;4&lt;/td&gt;&lt;td&gt;55&lt;/td&gt;&lt;td&gt;This is a longer description to test column sizes in the quiz reader.&lt;/td&gt;&lt;/tr&gt;&lt;/table&gt;"></d2l-html-block>
                <tr><td><span class="ds_d">1</span><d2l-html-block html="Sample prompt"></d2l-html-block></td></tr>
                <tr><td><label><strong>1</strong>.</label><d2l-html-block html="A matching answer that wraps onto multiple lines on a phone"></d2l-html-block></td></tr></div>"#,101,22,1));
            tx.instant();
        });
        rt.frame(0.5);
        let bounds = |key| {
            rt.presented(key)
                .unwrap_or_else(|| panic!("missing {key} at {width}"))
                .0
        };
        let body = bounds("quiz/result-body");
        assert!(
            body[2] >= width - 58. && body[0] + body[2] <= width,
            "{width} {body:?}"
        );
        let pair = bounds("quiz/match/0/0");
        assert!(pair[0] + pair[2] <= width, "{width} {pair:?}");
        let id = bounds("quiz/review/0/cell/0/0/0");
        let first = bounds("quiz/review/0/cell/0/0/1");
        let description = bounds("quiz/review/0/cell/0/0/2");
        assert!(first[0] + first[2] < description[0] && description[2] > id[2]);
        assert_eq!(description[0], bounds("quiz/review/0/cell/0/1/2")[0]);
    }
}

#[test]
fn quiz_taking_shows_countdown_timer_and_formats_remaining_time() {
    assert_eq!(format_quiz_countdown(3665), "1:01:05");
    assert_eq!(format_quiz_countdown(599), "09:59");
    assert_eq!(format_quiz_countdown(0), "00:00");
    assert_eq!(format_quiz_countdown(-42), "00:00");

    let base = Instant::now();
    let timer = QuizTimer {
        attempt_id: 7,
        synced_remaining_secs: 600,
        synced_at: base,
        total_limit_secs: Some(3600),
    };
    assert_eq!(timer.remaining_secs(base + Duration::from_secs(12)), 588);
    assert!(timer.next_tick_delay(base + Duration::from_millis(250)).is_some());
    assert!(timer.next_tick_delay(base + Duration::from_secs(600)).is_none());

    for width in [390., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 900.), 1.);
        rt.update(|s, tx| {
            s.open_quiz(101, 22);
            let quiz = s.quiz.as_mut().unwrap();
            quiz.loading = false;
            quiz.error = None;
            quiz.summary = Some(QuizSummary {
                course_id: 101,
                quiz_id: 22,
                name: "Mock Phase Test 1".into(),
                description: String::new(),
                instructions: String::new(),
                start_date: None,
                end_date: None,
                due_date: None,
                time_limit_minutes: Some(60),
                attempts_allowed: Some(3),
                unlimited_attempts: false,
                in_progress_attempt_id: Some(7),
                completed_attempts: 2,
                attempts: vec![],
                overall_grade: None,
                requires_password: false,
                availability: QuizAvailability::Open,
                can_take: true,
                retake_incorrect_only: false,
                retake_questions_count: None,
            });
            quiz.page_data = Some(crate::quiz::parse_quiz_page_html(
                r#"<div class="d2l-quiz-question-header-row"><h2>Question 1</h2>
                <d2l-html-block html="&lt;p&gt;Test prompt&lt;/p&gt;"></d2l-html-block>
                <fieldset><input type="radio" name="tAtom1_1" value="a" />
                <d2l-html-block html="&lt;p&gt;Option A&lt;/p&gt;"></d2l-html-block></fieldset></div>"#,
                101,
                22,
                7,
                1,
            ));
            quiz.timer = Some(QuizTimer {
                attempt_id: 7,
                synced_remaining_secs: 42 * 60 + 15,
                synced_at: Instant::now(),
                total_limit_secs: Some(60 * 60),
            });
            tx.instant();
        });
        rt.frame(0.);
        let badge = rt
            .presented("quiz/timer")
            .unwrap_or_else(|| panic!("missing quiz/timer at {width}"))
            .0;
        assert!(
            badge[2] > 0. && badge[0] + badge[2] <= width,
            "{width} {badge:?}"
        );
    }
}

#[test]
fn quiz_fib_and_ordering_render_and_reorder_cleanly() {
    let page_html = r#"
        <div class="d2l-quiz-question-header-row">
            <h2><strong>Question 1</strong> <span>(8 points)</span></h2>
            <fieldset>
                <d2l-html-block inline html="&lt;p&gt;Fill in the following blanks: (For O(n&lt;sup&gt;2&lt;/sup&gt;) write n2).&lt;/p&gt;&lt;p&gt;The insertTail complexity is &lt;/p&gt;"></d2l-html-block>
                <input type="text" name="tAtom1_1" value="" />
                <d2l-html-block inline html=".&lt;br/&gt;The deleteBefore complexity is "></d2l-html-block>
                <input type="text" name="tAtom1_2" value="" />
                <d2l-html-block inline html="."></d2l-html-block>
            </fieldset>
        </div>
        <div class="d2l-quiz-question-header-row">
            <h2><strong>Question 2</strong> <span>(12 points)</span></h2>
            <d2l-html-block html="&lt;p&gt;Rearrange the statements in the factorial recursive program.&lt;/p&gt;"></d2l-html-block>
            <fieldset>
                <table>
                    <tr><td><select name="tAtom2_1"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option></select></td><td><d2l-html-block html="if (num == 0){"></d2l-html-block></td></tr>
                    <tr><td><select name="tAtom2_2"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option></select></td><td><d2l-html-block html="return 1;"></d2l-html-block></td></tr>
                    <tr><td><select name="tAtom2_3"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option></select></td><td><d2l-html-block html="public int factorial(int num){"></d2l-html-block></td></tr>
                </table>
            </fieldset>
        </div>
    "#;

    for width in [390., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 1400.), 1.);
        rt.update(|s, tx| {
            s.open_quiz(101, 22);
            let data = crate::quiz::parse_quiz_page_html(page_html, 101, 22, 7, 1);
            s.quiz_text_edit = data
                .questions
                .iter()
                .map(|q| {
                    q.inputs
                        .iter()
                        .map(|f| rune::TextEdit::new(&f.value))
                        .collect()
                })
                .collect();
            let quiz = s.quiz.as_mut().unwrap();
            quiz.loading = false;
            quiz.error = None;
            quiz.page_data = Some(data);
            tx.instant();
        });
        rt.frame(0.);

        for key in [
            "quiz/fib/0",
            "quiz/fib-blank/0/0",
            "quiz/fib-blank/0/1",
            "quiz/order-item/1/0",
            "quiz/order-item/1/1",
            "quiz/order-item/1/2",
            "quiz/order-up/1/2",
            "quiz/order-down/1/0",
        ] {
            let b = rt
                .presented(key)
                .unwrap_or_else(|| panic!("missing {key} at {width}"))
                .0;
            assert!(
                b[2] > 0. && b[3] > 0. && b[0] + b[2] <= width + 1.0,
                "overflow for {key} at {width}: {b:?}"
            );
        }

        // Verify moving item 2 ("public int factorial(int num){") to top updates visual Y position and inputs.
        let y_item2_before = rt.presented("quiz/order-item/1/2").unwrap().0[1];
        let y_item0_before = rt.presented("quiz/order-item/1/0").unwrap().0[1];
        assert!(y_item2_before > y_item0_before);

        rt.update(|s, tx| {
            s.reorder_quiz_item(1, 2, 0);
            tx.instant();
        });
        rt.frame(0.5);

        let y_item2_after = rt.presented("quiz/order-item/1/2").unwrap().0[1];
        let y_item0_after = rt.presented("quiz/order-item/1/0").unwrap().0[1];
        assert!(
            y_item2_after < y_item0_after,
            "expected moved item above item 0 at {width}: {y_item2_after} vs {y_item0_after}"
        );
    }
}
