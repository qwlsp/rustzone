use super::lecturer::{field_label, input_field, section_card, segmented_item, segmented_track};
use crate::{
    RustZone,
    author_quiz::{QuestionEditor, QuestionGroup, QuestionType, QuizPane},
    theme::palette,
    ui::{
        button_icon, button_icon_accent, caption, divider_color, font_ui, icon, icon_button, r_md,
        rgb, tint,
    },
};
use rune::{Cursor, El, TextEdit, col, el, row, text, text_input};

#[derive(Clone, Copy)]
enum Scope {
    Question,
    Settings,
    Preview,
}
fn field(
    app: &RustZone,
    scope: Scope,
    key: impl Into<String>,
    label: &str,
    placeholder: &str,
    lines: usize,
) -> El {
    let p = palette();
    let key = key.into();
    let empty = TextEdit::default();
    let value = match scope {
        Scope::Question => app
            .lecturer
            .quiz
            .editor
            .as_ref()
            .and_then(|e| e.fields.get(&key)),
        Scope::Settings => app.lecturer.quiz.fields.get(&key),
        Scope::Preview => app.lecturer.quiz.preview_fields.get(&key),
    }
    .unwrap_or(&empty);
    let edit_key = key.clone();
    let mut input = text_input(value, font_ui(14.0, 400.0).lh(21.0))
        .key(format!("quiz-builder/field/{key}"))
        .label(if label.is_empty() { placeholder } else { label })
        .w_full()
        .color(rgb(p.foreground))
        .placeholder(
            placeholder,
            match scope {
                Scope::Question => tint(p.foreground, 0xa0),
                _ => rgb(p.muted),
            },
        )
        .on_edit(move |s: &mut RustZone| match scope {
            Scope::Question => {
                if let Some(e) = &mut s.lecturer.quiz.editor {
                    e.fields.entry(edit_key.clone()).or_default()
                } else {
                    &mut s.lecturer.quiz.scratch
                }
            }
            Scope::Settings => s.lecturer.quiz.fields.entry(edit_key.clone()).or_default(),
            Scope::Preview => s
                .lecturer
                .quiz
                .preview_fields
                .entry(edit_key.clone())
                .or_default(),
        });
    if lines == 1 {
        input = input.single_line();
    } else {
        input = input.min_h(lines as f32 * 21.0);
    }
    let mut root = col()
        .key(format!("quiz-builder/field-wrap/{key}"))
        .w_full()
        .gap(6.0);
    if !label.is_empty() {
        root = root.child(match scope {
            Scope::Question if key == "text" => section(label),
            Scope::Question => question_label(label),
            _ => field_label(label),
        });
    }
    root.child(
        el().w_full()
            .px(12.0)
            .py(10.0)
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.raised))
            .border(1.0, divider_color())
            .child(input),
    )
}
fn setting_option(key: &'static str, value: &str, label: &str, active: bool) -> El {
    let p = palette();
    let value = value.to_owned();
    row()
        .key(format!("quiz-builder/option/{key}/{value}"))
        .role("button")
        .label(label)
        .w_full()
        .items_center()
        .justify_between()
        .padding(8.0)
        .radius(6.0)
        .cursor(Cursor::Pointer)
        .fill(if active {
            tint(p.accent, 0x20)
        } else {
            rgb(p.panel)
        })
        .hover_fill(rgb(p.raised))
        .child(
            text(label)
                .font(font_ui(13.0, 400.0))
                .color(rgb(p.foreground)),
        )
        .child(if active {
            icon("check", 14.0, rgb(p.accent))
        } else {
            el().size(14.0, 14.0)
        })
        .on_press(move |s: &mut RustZone| {
            s.lecturer
                .quiz
                .fields
                .insert(key.into(), TextEdit::new(&value));
            s.lecturer.quiz.settings_open = None;
        })
}

fn chip(key: impl Into<String>, label: &str, name: &str, active: bool) -> El {
    let p = palette();
    button_icon(key, name, label)
        .fill(if active {
            tint(p.accent, 0x26)
        } else {
            rgb(p.panel)
        })
        .border(
            1.0,
            if active {
                tint(p.accent, 0x88)
            } else {
                divider_color()
            },
        )
}
fn check(key: impl Into<String>, label: &str, checked: bool) -> El {
    let p = palette();
    row()
        .key(key)
        .role("checkbox")
        .items_center()
        .gap(8.0)
        .cursor(Cursor::Pointer)
        .child(
            el().size(19.0, 19.0)
                .radius(4.0)
                .border(
                    1.0,
                    if checked {
                        rgb(p.accent)
                    } else {
                        divider_color()
                    },
                )
                .fill(if checked {
                    tint(p.accent, 0x28)
                } else {
                    rgb(p.panel)
                })
                .center()
                .child(if checked {
                    icon("check", 13.0, rgb(p.accent))
                } else {
                    el()
                }),
        )
        .child(
            text(label)
                .font(font_ui(12.5, 400.0))
                .color(rgb(p.foreground)),
        )
}
fn question_check(app: &RustZone, key: &str, label: &str) -> El {
    let selected = app
        .lecturer
        .quiz
        .editor
        .as_ref()
        .is_some_and(|e| e.checked.contains(key));
    let flag = key.to_owned();
    check(format!("quiz-builder/check/{key}"), label, selected).on_press(move |s: &mut RustZone| {
        if let Some(e) = &mut s.lecturer.quiz.editor
            && !e.checked.remove(&flag)
        {
            e.checked.insert(flag.clone());
        }
    })
}
fn question_label(label: &str) -> El {
    text(label)
        .font(font_ui(13.0, 500.0))
        .color(tint(palette().foreground, 0xd8))
}
fn section(label: &str) -> El {
    text(label)
        .font(font_ui(15.0, 600.0))
        .color(rgb(palette().foreground))
}
fn editor_action(group: &str, label: &str) -> El {
    let group = group.to_owned();
    row().w_full().child(
        button_icon(format!("quiz-builder/add-row/{group}"), "plus", label).on_press(
            move |s: &mut RustZone| {
                if let Some(e) = &mut s.lecturer.quiz.editor {
                    e.add_row(&group);
                }
            },
        ),
    )
}

impl RustZone {
    pub fn author_quiz_view(&self, viewport_w: f32) -> El {
        let p = palette();
        let q = &self.lecturer.quiz;
        let pane_items: Vec<El> = [
            (QuizPane::Details, "Details", "file_text"),
            (QuizPane::Questions, "Questions", "clipboard-check"),
            (QuizPane::Settings, "Settings", "settings"),
            (QuizPane::Preview, "Preview", "open"),
        ]
        .into_iter()
        .map(|(pane, label, name)| {
            segmented_item(
                format!("quiz-builder/pane/{pane:?}"),
                name,
                label,
                q.pane == pane,
            )
            .on_press(move |s: &mut RustZone| {
                s.lecturer.quiz.pane = pane;
                s.lecturer.quiz.settings_open = None;
            })
        })
        .collect();
        let tabs = segmented_track("quiz-builder/panes", pane_items);
        let content = match q.pane {
            QuizPane::Details => section_card(
                "quiz-builder/details-card",
                "Quiz details",
                "clipboard-check",
                col()
                    .w_full()
                    .gap(16.0)
                    .child(input_field(
                        "lecturer/title",
                        "Quiz title",
                        &self.lecturer.title,
                        "Untitled quiz",
                        false,
                        |s| &mut s.lecturer.title,
                    ))
                    .child(input_field(
                        "lecturer/body",
                        "Instructions",
                        &self.lecturer.body,
                        "Optional instructions for students",
                        true,
                        |s| &mut s.lecturer.body,
                    ))
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .pt(4.0)
                            .child(caption(format!(
                                "{} questions",
                                self.lecturer.questions.len()
                            )))
                            .child(
                                button_icon_accent(
                                    "quiz-builder/go-questions",
                                    "plus",
                                    "Add questions",
                                )
                                .on_press(|s: &mut RustZone| {
                                    s.lecturer.quiz.pane = QuizPane::Questions;
                                    s.lecturer.quiz.picking = s.lecturer.quiz.editor.is_none();
                                }),
                            ),
                    ),
            ),
            QuizPane::Settings => self.quiz_settings_panel(viewport_w),
            QuizPane::Questions => self.quiz_questions_panel(viewport_w),
            QuizPane::Preview => {
                let mut list = col().w_full().gap(20.0);
                if self.lecturer.questions.is_empty() {
                    list = list.child(caption("Save a question to preview the quiz."));
                }
                self.windowed_rows(
                    list,
                    "quiz-builder/preview-list".into(),
                    (0..self.lecturer.questions.len()).collect(),
                    240.,
                    |_, i, _| format!("quiz-builder/preview-saved/{i}"),
                    |s, i, _| {
                        let Some(question) = s.lecturer.questions.get(i) else {
                            return el();
                        };
                        let prefix = format!("saved/{i}");
                        let preview = if let Some(snapshot) = &question.editor {
                            s.quiz_question_preview(snapshot, &prefix)
                        } else {
                            s.quiz_question_preview(
                                &QuestionEditor::from_question(question, i),
                                &prefix,
                            )
                        };
                        col()
                            .key(format!("quiz-builder/preview-saved/{i}"))
                            .w_full()
                            .padding(20.0)
                            .gap(14.0)
                            .radius(r_md())
                            .border(1.0, divider_color())
                            .child(section(&format!("Question {}", i + 1)))
                            .child(preview)
                    },
                )
            }
        };
        col()
            .key("quiz-builder")
            .w_full()
            .gap(20.0)
            .child(tabs)
            .child(content.key(format!("quiz-builder/body/{:?}", q.pane)))
            .child(el().h(1.0).fill(tint(p.foreground, 0x04)))
    }

    fn date_time_pair(
        &self,
        date_key: &'static str,
        time_key: &'static str,
        date_label_title: &str,
        date_value: &str,
        time_value: &str,
        has_date: bool,
    ) -> El {
        row()
            .w_full()
            .gap(10.0)
            .child(
                self.quiz_setting_trigger(date_key, date_label_title, "calendar", date_value, true)
                    .grow(1.4)
                    .min_w(0.0),
            )
            .child(
                self.quiz_setting_trigger(time_key, "Time (UTC)", "clock", time_value, has_date)
                    .grow(1.0)
                    .min_w(0.0),
            )
    }

    fn availability_date_controls(&self) -> El {
        let q = &self.lecturer.quiz;
        let due_date = q.get("due_date");
        let due_date_label = if due_date.is_empty() {
            "No due date"
        } else {
            due_date
        };
        let clock = q.due_clock().unwrap_or_else(|_| "Set time".into());
        let due_time_label = if due_date.is_empty() {
            "Unset"
        } else if clock.is_empty() {
            "17:00"
        } else {
            &clock
        };

        let start_iso = q.get("start");
        let start_date = start_iso.get(..10).filter(|s| s.len() == 10).unwrap_or("");
        let start_time = start_iso.get(11..16).filter(|s| s.len() == 5).unwrap_or("");
        let start_date_label = if start_date.is_empty() {
            "Always open"
        } else {
            start_date
        };
        let start_time_label = if start_date.is_empty() {
            "Unset"
        } else if start_time.is_empty() {
            "09:00"
        } else {
            start_time
        };

        let end_iso = q.get("end");
        let end_date = end_iso.get(..10).filter(|s| s.len() == 10).unwrap_or("");
        let end_time = end_iso.get(11..16).filter(|s| s.len() == 5).unwrap_or("");
        let end_date_label = if end_date.is_empty() {
            "No end date"
        } else {
            end_date
        };
        let end_time_label = if end_date.is_empty() {
            "Unset"
        } else if end_time.is_empty() {
            "17:00"
        } else {
            end_time
        };

        col()
            .w_full()
            .gap(14.0)
            .child(self.date_time_pair(
                "due_date",
                "due_time",
                "Due date",
                due_date_label,
                due_time_label,
                !due_date.is_empty(),
            ))
            .child(self.date_time_pair(
                "start_date",
                "start_time",
                "Available from",
                start_date_label,
                start_time_label,
                !start_date.is_empty(),
            ))
            .child(self.date_time_pair(
                "end_date",
                "end_time",
                "Available until",
                end_date_label,
                end_time_label,
                !end_date.is_empty(),
            ))
    }

    pub(super) fn author_due_controls(&self) -> El {
        col()
            .w_full()
            .gap(14.0)
            .child(self.availability_date_controls())
            .child(field(
                self,
                Scope::Settings,
                "grade_item",
                "Gradebook item ID",
                "Unlinked",
                1,
            ))
    }

    fn quiz_settings_panel(&self, viewport_w: f32) -> El {
        let q = &self.lecturer.quiz;
        let attempts = q.get("attempts");
        let attempts_label = match attempts {
            "" | "1" => "1 attempt".to_owned(),
            "unlimited" => "Unlimited".to_owned(),
            n => format!("{n} attempts"),
        };
        let limit = q.get("time_limit");
        let limit_label = if limit.is_empty() {
            "No limit".to_owned()
        } else {
            format!("{limit} minutes")
        };

        let availability_card = section_card(
            "quiz-builder/availability-card",
            "Availability",
            "calendar",
            self.availability_date_controls(),
        );
        let rules_card = section_card(
            "quiz-builder/rules-card",
            "Attempts & grading",
            "settings",
            col()
                .w_full()
                .gap(14.0)
                .child(self.quiz_setting_trigger(
                    "attempts",
                    "Attempts",
                    "clipboard-check",
                    &attempts_label,
                    true,
                ))
                .child(self.quiz_setting_trigger(
                    "time_limit",
                    "Time limit",
                    "clock",
                    &limit_label,
                    true,
                ))
                .child(field(
                    self,
                    Scope::Settings,
                    "grade_item",
                    "Gradebook item ID",
                    "Unlinked",
                    1,
                ))
                .child(
                    check("quiz-builder/shuffle", "Shuffle question order", q.shuffle).on_press(
                        |s: &mut RustZone| s.lecturer.quiz.shuffle = !s.lecturer.quiz.shuffle,
                    ),
                ),
        );

        if viewport_w >= 860.0 {
            row()
                .w_full()
                .gap(16.0)
                .items_start()
                .child(availability_card.grow(1.15).min_w(0.0))
                .child(rules_card.grow(1.0).min_w(0.0))
        } else {
            col()
                .w_full()
                .gap(16.0)
                .child(availability_card)
                .child(rules_card)
        }
    }

    pub(super) fn quiz_settings_popover(&self) -> Option<El> {
        let key = self.lecturer.quiz.settings_open?;
        let p = palette();
        let q = &self.lecturer.quiz;
        let (panel, width) = match key {
            "due_date" => (self.quiz_calendar_for("due_date"), 320.0),
            "start_date" => (self.quiz_calendar_for("start_date"), 320.0),
            "end_date" => (self.quiz_calendar_for("end_date"), 320.0),
            "due_time" => (self.quiz_time_picker(), 260.0),
            "start_time" => (self.iso_time_picker("start"), 200.0),
            "end_time" => (self.iso_time_picker("end"), 200.0),
            "attempts" => {
                let attempts = q.get("attempts");
                let mut attempts_panel = col()
                    .w_full()
                    .min_h(0.0)
                    .shrink()
                    .scroll(crate::ui::scroll_spec())
                    .gap(2.0);
                for value in (1..=10)
                    .map(|n| n.to_string())
                    .chain(std::iter::once("unlimited".into()))
                {
                    let label = if value == "unlimited" {
                        "Unlimited".into()
                    } else if value == "1" {
                        "1 attempt".into()
                    } else {
                        format!("{value} attempts")
                    };
                    let active = attempts == value || (attempts.is_empty() && value == "1");
                    attempts_panel =
                        attempts_panel.child(setting_option("attempts", &value, &label, active));
                }
                (attempts_panel, 240.0)
            }
            "time_limit" => {
                let limit = q.get("time_limit");
                let mut limits = col()
                    .w_full()
                    .min_h(0.0)
                    .shrink()
                    .scroll(crate::ui::scroll_spec())
                    .gap(2.0);
                for (value, label) in [
                    ("", "No limit"),
                    ("15", "15 minutes"),
                    ("30", "30 minutes"),
                    ("45", "45 minutes"),
                    ("60", "1 hour"),
                    ("90", "1 hour 30 minutes"),
                    ("120", "2 hours"),
                ] {
                    limits =
                        limits.child(setting_option("time_limit", value, label, limit == value));
                }
                limits = limits
                    .child(
                        el().w_full()
                            .h(1.0)
                            .my(4.0)
                            .fill(crate::ui::divider_subtle()),
                    )
                    .child(field(
                        self,
                        Scope::Settings,
                        "time_limit",
                        "Custom minutes",
                        "Minutes",
                        1,
                    ));
                (limits, 260.0)
            }
            _ => return None,
        };

        let menu = crate::ui::adaptive_backdrop_blur(
            col()
                .key(format!("quiz-builder/picker-panel/{key}"))
                .role("menu")
                .label(key)
                .w(width)
                .min_h(0.0)
                .max_h(380.0)
                .padding(12.0)
                .radius(crate::ui::r_lg())
                .continuous_corners(),
            22.0,
        )
        .fill(rgb(p.panel))
        .border(1.0, tint(p.foreground, 0x22))
        .box_shadow(crate::ui::modal_shadow())
        .anchored_fit(
            format!("quiz-builder/picker/{key}"),
            rune::Side::Bottom,
            rune::Align::Start,
            6.0,
        )
        .modal(true, |s: &mut RustZone| {
            s.lecturer.quiz.settings_open = None;
        })
        .child(panel);

        Some(
            el().key(format!("quiz-builder/picker-backdrop/{key}"))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .child(menu),
        )
    }

    fn iso_time_picker(&self, field_key: &'static str) -> El {
        let p = palette();
        let iso = self.lecturer.quiz.get(field_key);
        let current_time = iso.get(11..16).unwrap_or("");
        let mut list = col().w_full().gap(2.0);
        for preset in [
            "00:00", "08:00", "09:00", "12:00", "15:00", "17:00", "23:59",
        ] {
            let active = current_time == preset;
            list = list.child(
                row()
                    .key(format!("quiz-builder/iso-time/{field_key}/{preset}"))
                    .role("menuitem")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .px(10.0)
                    .py(8.0)
                    .radius(6.0)
                    .cursor(Cursor::Pointer)
                    .fill(if active {
                        tint(p.accent, 0x20)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(tint(p.foreground, 0x10))
                    .child(
                        text(preset)
                            .font(font_ui(13.0, if active { 600.0 } else { 400.0 }))
                            .color(if active {
                                rgb(p.accent)
                            } else {
                                rgb(p.foreground)
                            }),
                    )
                    .child(if active {
                        icon("check", 14.0, rgb(p.accent))
                    } else {
                        el().size(14.0, 14.0)
                    })
                    .on_press(move |s: &mut RustZone| {
                        let existing = s.lecturer.quiz.get(field_key).to_owned();
                        if let Some(date) = existing.get(..10).filter(|d| d.len() == 10) {
                            s.lecturer.quiz.fields.insert(
                                field_key.into(),
                                TextEdit::new(format!("{date}T{preset}:00Z")),
                            );
                        }
                        s.lecturer.quiz.settings_open = None;
                    }),
            );
        }
        list
    }

    fn quiz_setting_trigger(
        &self,
        key: &'static str,
        label: &str,
        name: &str,
        value: &str,
        enabled: bool,
    ) -> El {
        let p = palette();
        let open = self.lecturer.quiz.settings_open == Some(key);
        let trigger = row()
            .key(format!("quiz-builder/picker/{key}"))
            .role("button")
            .label(label)
            .w_full()
            .min_h(38.0)
            .items_center()
            .gap(10.0)
            .px(12.0)
            .py(8.0)
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.raised))
            .border(
                1.0,
                if open {
                    tint(p.accent, 0x88)
                } else {
                    divider_color()
                },
            )
            .hover_fill(if enabled {
                tint(p.foreground, 0x10)
            } else {
                rgb(p.raised)
            })
            .cursor(if enabled {
                Cursor::Pointer
            } else {
                Cursor::Default
            })
            .child(icon(
                name,
                14.5,
                rgb(if enabled { p.accent } else { p.muted }),
            ))
            .child(
                text(value)
                    .font(font_ui(13.0, 500.0))
                    .color(rgb(if enabled { p.foreground } else { p.muted }))
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(icon("chevron", 12.5, rgb(p.muted)).icon_rotation(if open {
                -std::f32::consts::FRAC_PI_2
            } else {
                std::f32::consts::FRAC_PI_2
            }))
            .on_press(move |s: &mut RustZone| {
                if enabled {
                    if key == "due_time" && !open {
                        s.lecturer.quiz.open_time_editor();
                    }
                    s.lecturer.quiz.calendar_month = None;
                    s.lecturer.quiz.settings_open = if open { None } else { Some(key) };
                }
            });
        col()
            .key(format!("quiz-builder/picker-wrap/{key}"))
            .w_full()
            .gap(6.0)
            .child(field_label(label))
            .child(trigger)
    }

    fn quiz_calendar_for(&self, target: &'static str) -> El {
        let p = palette();
        let q = &self.lecturer.quiz;
        let today = crate::api::utc_iso(crate::api::now_unix_secs());
        let current_date = match target {
            "start_date" => q.get("start").get(..10).unwrap_or(""),
            "end_date" => q.get("end").get(..10).unwrap_or(""),
            _ => q.get("due_date"),
        };
        let source = if current_date.is_empty() {
            &today
        } else {
            current_date
        };
        let (year, month) = q.calendar_month.unwrap_or_else(|| {
            (
                source.get(..4).and_then(|v| v.parse().ok()).unwrap_or(2026),
                source
                    .get(5..7)
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1)
                    .clamp(1, 12),
            )
        });
        let months = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let mut head = row().w_full().items_center().justify_between();
        head = head.child(
            icon_button(
                "quiz-builder/calendar/previous",
                "chevron-left",
                "Previous month",
            )
            .on_press(move |s: &mut RustZone| {
                s.lecturer.quiz.calendar_month = Some(if month == 1 {
                    (year - 1, 12)
                } else {
                    (year, month - 1)
                });
            }),
        );
        head = head.child(
            text(format!("{} {year}", months[(month - 1) as usize]))
                .font(font_ui(13.5, 600.0))
                .color(rgb(p.foreground)),
        );
        head = head.child(
            icon_button("quiz-builder/calendar/next", "chevron", "Next month").on_press(
                move |s: &mut RustZone| {
                    s.lecturer.quiz.calendar_month = Some(if month == 12 {
                        (year + 1, 1)
                    } else {
                        (year, month + 1)
                    });
                },
            ),
        );
        let apply_date = move |s: &mut RustZone, picked: &str| {
            match target {
                "start_date" => {
                    let time = s
                        .lecturer
                        .quiz
                        .get("start")
                        .get(11..16)
                        .filter(|t| t.len() == 5)
                        .unwrap_or("09:00")
                        .to_owned();
                    s.lecturer.quiz.fields.insert(
                        "start".into(),
                        TextEdit::new(format!("{picked}T{time}:00Z")),
                    );
                }
                "end_date" => {
                    let time = s
                        .lecturer
                        .quiz
                        .get("end")
                        .get(11..16)
                        .filter(|t| t.len() == 5)
                        .unwrap_or("17:00")
                        .to_owned();
                    s.lecturer
                        .quiz
                        .fields
                        .insert("end".into(), TextEdit::new(format!("{picked}T{time}:00Z")));
                }
                _ => {
                    s.lecturer
                        .quiz
                        .fields
                        .insert("due_date".into(), TextEdit::new(picked));
                }
            }
            s.lecturer.quiz.settings_open = None;
        };

        let mut calendar = col().w_full().gap(5.0).child(head);
        let mut weekdays = row().w_full().gap(3.0);
        for day in ["M", "T", "W", "T", "F", "S", "S"] {
            weekdays = weekdays.child(
                el().w(0.0)
                    .grow(1.0)
                    .h(26.0)
                    .items_center()
                    .justify_center()
                    .child(caption(day)),
            );
        }
        calendar = calendar.child(weekdays);
        for week in crate::author_quiz::calendar_days(year, month).chunks(7) {
            let mut days = row().w_full().gap(3.0);
            for day in week {
                let cell = if let Some(day) = day {
                    let date = format!("{year:04}-{month:02}-{day:02}");
                    let selected = current_date == date;
                    let day = *day;
                    el().key(format!("quiz-builder/calendar/{date}"))
                        .role("button")
                        .label(&date)
                        .w(0.0)
                        .grow(1.0)
                        .h(32.0)
                        .items_center()
                        .justify_center()
                        .radius(6.0)
                        .fill(if selected {
                            tint(p.accent, 0x30)
                        } else {
                            rgb(p.raised)
                        })
                        .cursor(Cursor::Pointer)
                        .hover_fill(tint(p.foreground, 0x14))
                        .child(
                            text(day.to_string())
                                .font(font_ui(12.5, if selected { 600.0 } else { 400.0 }))
                                .color(rgb(if selected { p.accent } else { p.foreground })),
                        )
                        .on_press(move |s: &mut RustZone| apply_date(s, &date))
                } else {
                    el().w(0.0).grow(1.0).h(32.0)
                };
                days = days.child(cell);
            }
            calendar = calendar.child(days);
        }
        calendar.child(
            row()
                .w_full()
                .pt(4.0)
                .justify_between()
                .child(
                    button_icon("quiz-builder/calendar/today", "calendar", "Today").on_press(
                        move |s: &mut RustZone| {
                            s.lecturer.quiz.calendar_month = None;
                            apply_date(s, &today[..10]);
                        },
                    ),
                )
                .child(
                    button_icon("quiz-builder/calendar/clear", "close", "Clear").on_press(
                        move |s: &mut RustZone| {
                            match target {
                                "start_date" => {
                                    s.lecturer.quiz.fields.remove("start");
                                }
                                "end_date" => {
                                    s.lecturer.quiz.fields.remove("end");
                                }
                                _ => {
                                    s.lecturer.quiz.fields.remove("due_date");
                                    s.lecturer.quiz.fields.remove("due_time");
                                    s.lecturer.quiz.fields.remove("due_hour");
                                    s.lecturer.quiz.fields.remove("due_minute");
                                }
                            }
                            s.lecturer.quiz.settings_open = None;
                        },
                    ),
                ),
        )
    }

    fn quiz_time_picker(&self) -> El {
        let p = palette();
        let q = &self.lecturer.quiz;
        let hour = self.quiz_time_part("due_hour", "Hour", "17");
        let minute = self.quiz_time_part("due_minute", "Minute", "00");
        let mut root = col()
            .w_full()
            .gap(14.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(caption("24-hour time"))
                    .child(caption("UTC")),
            )
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap(10.0)
                    .child(hour)
                    .child(text(":").font(font_ui(32.0, 500.0)).color(rgb(p.muted)))
                    .child(minute),
            );
        if let Err(error) = q.due_clock() {
            root = root.child(caption(error.to_string()));
        }
        root.child(
            button_icon("quiz-builder/time/done", "check", "Done")
                .fill(tint(p.accent, 0x26))
                .on_press(|s: &mut RustZone| {
                    if let Ok(value) = s.lecturer.quiz.due_clock() {
                        s.lecturer
                            .quiz
                            .fields
                            .insert("due_time".into(), TextEdit::new(&value));
                        s.lecturer.quiz.fields.remove("due_hour");
                        s.lecturer.quiz.fields.remove("due_minute");
                        s.lecturer.quiz.settings_open = None;
                    }
                }),
        )
    }

    fn quiz_time_part(&self, key: &'static str, label: &str, placeholder: &str) -> El {
        let p = palette();
        let empty = TextEdit::default();
        let value = self.lecturer.quiz.fields.get(key).unwrap_or(&empty);
        el().key(format!(
            "quiz-builder/time/{}",
            if key == "due_hour" { "hour" } else { "minute" }
        ))
        .w(90.0)
        .min_w(0.0)
        .padding(12.0)
        .radius(14.0)
        .fill(rgb(p.raised))
        .child(
            text_input(value, font_ui(32.0, 500.0).lh(40.0))
                .key(format!("quiz-builder/field/{key}"))
                .label(label)
                .single_line()
                .w_full()
                .color(rgb(p.foreground))
                .placeholder(placeholder, rgb(p.muted))
                .on_edit(move |s: &mut RustZone| {
                    s.lecturer.quiz.fields.entry(key.into()).or_default()
                }),
        )
    }

    fn quiz_questions_panel(&self, viewport_w: f32) -> El {
        let p = palette();
        let q = &self.lecturer.quiz;
        let mut list = col()
            .key("quiz-builder/question-list")
            .w_full()
            .padding(14.0)
            .gap(10.0)
            .radius(crate::ui::r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, crate::ui::divider_subtle())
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
                            .child(section("Questions"))
                            .child(crate::ui::pill(
                                format!("{}", self.lecturer.questions.len()),
                                p.muted,
                            )),
                    )
                    .child(
                        icon_button("quiz-builder/add", "plus", "Add question").on_press(
                            |s: &mut RustZone| {
                                if s.commit_quiz_question().is_ok() {
                                    s.lecturer.quiz.picking = true;
                                }
                            },
                        ),
                    ),
            );
        use crate::author_quiz::QUESTIONS_PER_PAGE;
        let count = self.lecturer.questions.len();
        let query = q.question_search.text.trim().to_lowercase();
        let matches: Vec<_> = self
            .lecturer
            .questions
            .iter()
            .enumerate()
            .filter(|(i, question)| {
                query.is_empty()
                    || (i + 1).to_string() == query
                    || question.text.to_lowercase().contains(&query)
                    || question.kind.label().to_lowercase().contains(&query)
            })
            .collect();
        let pages = matches.len().div_ceil(QUESTIONS_PER_PAGE);
        let page = q.question_page.min(pages.saturating_sub(1));
        if count > QUESTIONS_PER_PAGE || !q.question_search.text.is_empty() {
            let mut search = row()
                .w_full()
                .items_center()
                .gap(6.0)
                .px(8.0)
                .py(5.0)
                .radius(r_md())
                .fill(rgb(p.raised))
                .child(
                    text_input(&q.question_search, font_ui(13.0, 400.0))
                        .key("quiz-builder/search")
                        .single_line()
                        .label("Search questions")
                        .placeholder("Search questions", tint(p.foreground, 0xa0))
                        .color(rgb(p.foreground))
                        .w(0.0)
                        .grow(1.0)
                        .on_edit(|s: &mut RustZone| {
                            let q = &mut s.lecturer.quiz;
                            q.question_page = 0;
                            q.moving_question = None;
                            &mut q.question_search
                        }),
                );
            if !q.question_search.text.is_empty() {
                search = search.child(
                    icon_button("quiz-builder/clear-search", "close", "Clear search").on_press(
                        |s: &mut RustZone| {
                            s.lecturer.quiz.question_search = TextEdit::default();
                            s.lecturer.quiz.question_page = 0;
                            s.lecturer.quiz.moving_question = None;
                        },
                    ),
                );
            }
            list = list.child(search);
            if matches.is_empty() {
                list = list.child(question_label("No matching questions"));
            }
        }
        if pages > 1 {
            let mut nav = row().w_full().items_center().justify_between();
            for (label, target) in [
                ("Prev", page.checked_sub(1)),
                ("Next", (page + 1 < pages).then_some(page + 1)),
            ] {
                if label == "Next" {
                    nav = nav.child(question_label(&format!("{} / {}", page + 1, pages)));
                }
                nav = nav.child(if let Some(target) = target {
                    crate::ui::button(format!("quiz-builder/page/{label}"), label).on_press(
                        move |s: &mut RustZone| {
                            s.lecturer.quiz.question_page = target;
                            s.lecturer.quiz.moving_question = None;
                        },
                    )
                } else {
                    caption(label).px(10.0)
                });
            }
            list = list.child(nav);
        }
        struct QuestionDrag(usize);
        for (i, question) in matches
            .into_iter()
            .skip(page * QUESTIONS_PER_PAGE)
            .take(QUESTIONS_PER_PAGE)
        {
            let active = q.editor.as_ref().is_some_and(|e| e.editing == Some(i));
            let moving = q.moving_question == Some(i) && count > 1;
            let targeted = q.question_drop_target == Some(i);
            let mut card = col()
                .key(format!("quiz-builder/question-card/{i}"))
                .w_full()
                .padding(5.0)
                .gap(5.0)
                .radius(r_md())
                .fill(if targeted {
                    tint(p.accent, 0x38)
                } else if active || moving {
                    tint(p.accent, 0x14)
                } else {
                    rgb(p.panel)
                })
                .border(
                    1.0,
                    if targeted {
                        rgb(p.accent)
                    } else if active || moving {
                        tint(p.accent, 0x66)
                    } else {
                        divider_color()
                    },
                )
                .on_payload_hover(move |s: &mut RustZone, hover, _| {
                    let target = &mut s.lecturer.quiz.question_drop_target;
                    if hover.left() {
                        if *target == Some(i) {
                            *target = None;
                        }
                    } else if hover
                        .downcast_ref::<QuestionDrag>()
                        .is_some_and(|source| source.0 != i)
                    {
                        *target = Some(i);
                    }
                })
                .on_payload_drop_as::<RustZone, QuestionDrag>(move |s, source, _, _| {
                    s.lecturer.quiz.question_drop_target = None;
                    if source.0 != i {
                        s.move_quiz_question(source.0, i);
                    }
                });
            let title = question.text.trim().lines().next().unwrap_or_default();
            let draggable = |item: El| {
                if count < 2 {
                    return item;
                }
                item.drag_payload(QuestionDrag(i))
                    .drag_preview_label(format!(
                        "{}  {}",
                        i + 1,
                        title.chars().take(32).collect::<String>()
                    ))
                    .on_payload_drag_end(|s: &mut RustZone, _, _| {
                        s.lecturer.quiz.question_drop_target = None
                    })
            };
            let number = if count > 1 {
                draggable(
                    row()
                        .key(format!("quiz-builder/move/{i}"))
                        .role("button")
                        .label(format!("Reorder question {}", i + 1))
                        .cursor(Cursor::Grab)
                        .help("Drag to reorder or click to enter a position")
                        .items_center()
                        .gap(5.0)
                        .px(5.0)
                        .h(32.0)
                        .radius(r_md())
                        .hover_fill(tint(p.foreground, 0x18))
                        .child(
                            col()
                                .gap(3.0)
                                .child(el().size(12.0, 1.5).fill(rgb(p.foreground)))
                                .child(el().size(12.0, 1.5).fill(rgb(p.foreground)))
                                .child(el().size(12.0, 1.5).fill(rgb(p.foreground))),
                        )
                        .child(question_label(&(i + 1).to_string()))
                        .on_press(move |s: &mut RustZone| {
                            let q = &mut s.lecturer.quiz;
                            q.moving_question = (!moving).then_some(i);
                            q.destination = TextEdit::default();
                        }),
                )
            } else {
                question_label("1").px(8.0)
            };
            card = card.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(6.0)
                    .child(number)
                    .child(draggable(
                        row()
                            .key(format!("quiz-builder/edit/{i}"))
                            .role("button")
                            .label(&question.text)
                            .help(format!("{}\n{}", question.kind.label(), question.text))
                            .cursor(Cursor::Pointer)
                            .w(0.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .h(32.0)
                            .items_center()
                            .gap(7.0)
                            .child(icon(
                                question.kind.icon(),
                                15.0,
                                rgb(if active { p.accent } else { p.foreground }),
                            ))
                            .child(question_label(title).w(0.0).grow(1.0).min_w(0.0).truncate())
                            .child(
                                caption(format!(
                                    "{} {}",
                                    question.points,
                                    if question.points == 1.0 { "pt" } else { "pts" }
                                ))
                                .color(tint(p.foreground, 0xb0)),
                            )
                            .on_press(move |s: &mut RustZone| s.edit_quiz_question(i)),
                    ))
                    .child(
                        icon_button(
                            format!("quiz-builder/delete/{i}"),
                            "trash",
                            "Delete question",
                        )
                        .on_press(move |s: &mut RustZone| s.delete_quiz_question(i)),
                    ),
            );
            if moving {
                let target = q
                    .destination
                    .text
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=count).contains(n));
                let mut controls = row().w_full().items_center().gap(6.0).child(
                    el().w(0.0)
                        .grow(1.0)
                        .padding(8.0)
                        .radius(r_md())
                        .fill(rgb(p.raised))
                        .child(
                            text_input(&q.destination, font_ui(14.0, 400.0))
                                .key(format!("quiz-builder/destination/{i}"))
                                .label("New position")
                                .w_full()
                                .single_line()
                                .color(rgb(p.foreground))
                                .placeholder(&format!("1–{count}"), tint(p.foreground, 0xa0))
                                .on_edit(|s: &mut RustZone| &mut s.lecturer.quiz.destination),
                        ),
                );
                if let Some(n) = target {
                    controls = controls.child(
                        icon_button("quiz-builder/confirm-move", "check", "Move question")
                            .fill(tint(p.accent, 0x30))
                            .on_press(move |s: &mut RustZone| s.move_quiz_question(i, n - 1)),
                    );
                } else {
                    controls = controls.child(el().size(32.0, 32.0).center().child(icon(
                        "check",
                        16.0,
                        rgb(p.muted),
                    )));
                }
                card = card.child(
                    controls.child(
                        icon_button("quiz-builder/cancel-move", "close", "Cancel move")
                            .on_press(|s: &mut RustZone| s.lecturer.quiz.moving_question = None),
                    ),
                );
            }
            list = list.child(card);
        }
        if let Some(e) = q
            .editor
            .as_ref()
            .filter(|e| !q.picking && e.editing.is_none())
        {
            list = list.child(
                row()
                    .w_full()
                    .padding(10.0)
                    .items_center()
                    .gap(8.0)
                    .radius(r_md())
                    .fill(tint(p.accent, 0x12))
                    .border(1.0, tint(p.accent, 0x60))
                    .child(question_label(&(count + 1).to_string()))
                    .child(icon(e.kind.icon(), 15.0, rgb(p.accent)).help(e.kind.label()))
                    .child(
                        question_label(e.get("text").lines().next().unwrap_or_default())
                            .w(0.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(crate::ui::pill("Draft", p.accent)),
            );
        } else if self.lecturer.questions.is_empty() {
            list = list.child(
                col()
                    .w_full()
                    .py(28.0)
                    .center()
                    .gap(8.0)
                    .child(icon("clipboard-check", 24.0, tint(p.muted, 0x88)))
                    .child(caption("No questions yet")),
            );
        }
        let editor = if q.picking || q.editor.is_none() {
            self.quiz_question_type_picker(viewport_w)
        } else {
            self.quiz_question_editor(viewport_w)
        };
        if viewport_w < 900.0 {
            col().w_full().gap(16.0).child(list).child(editor)
        } else {
            let avail_w = (viewport_w - 64.0 - 20.0).max(600.0);
            let (left_w, _right_w, splitter) = crate::layout::two_pane_horizontal_splitter(
                "split/quiz-builder",
                crate::layout::SplitterStyle::Gap,
                avail_w,
                self.state.quiz_builder_split,
                0.28,
                220.0,
                360.0,
                |s| s.state.quiz_builder_split,
                |s, r| s.state.quiz_builder_split = r,
            );
            row()
                .w_full()
                .items_stretch()
                .gap(8.0)
                .child(list.w(left_w.round()).shrink_by(0.0))
                .child(splitter)
                .child(editor.w(0.0).grow(1.0).min_w(0.0))
        }
    }

    fn quiz_question_type_picker(&self, viewport_w: f32) -> El {
        let p = palette();
        let selected = self.lecturer.quiz.group;
        let mut groups = row().key("quiz-builder/groups").w_full().gap(6.0).wrap();
        for group in QuestionGroup::ALL {
            groups = groups.child(
                chip(
                    format!("quiz-builder/group/{group:?}"),
                    group.label(),
                    group.icon(),
                    group == selected,
                )
                .on_press(move |s: &mut RustZone| s.lecturer.quiz.group = group),
            );
        }
        let kinds: Vec<_> = QuestionType::ALL
            .into_iter()
            .filter(|k| k.group() == selected)
            .collect();
        let columns = if viewport_w < 650.0 {
            1
        } else if kinds.len() == 4 {
            2
        } else {
            kinds.len()
        };
        let mut root = col()
            .key("quiz-builder/types")
            .w_full()
            .padding(18.0)
            .gap(14.0)
            .radius(crate::ui::r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, crate::ui::divider_subtle())
            .child(groups);
        for chunk in kinds.chunks(columns) {
            let mut cards = row().w_full().gap(12.0);
            for kind in chunk {
                let kind = *kind;
                cards = cards.child(
                    col()
                        .key(format!("quiz-builder/type/{kind:?}"))
                        .role("button")
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .min_h(118.0)
                        .padding(16.0)
                        .center()
                        .gap(12.0)
                        .radius(r_md())
                        .fill(rgb(p.panel))
                        .border(1.0, divider_color())
                        .hover_fill(tint(p.accent, 0x16))
                        .cursor(Cursor::Pointer)
                        .help(kind.hint())
                        .on_press(move |s: &mut RustZone| s.start_quiz_question(kind))
                        .child(icon(kind.icon(), 30.0, rgb(p.accent)))
                        .child(
                            text(kind.label())
                                .font(font_ui(13.5, 500.0))
                                .color(rgb(p.foreground))
                                .wrap(),
                        ),
                );
            }
            root = root.child(cards);
        }
        let course = self.lecturer.course_id;
        root.child(
            row()
                .w_full()
                .items_center()
                .justify_end()
                .gap(6.0)
                .child(icon_button(
                    "quiz-builder/type-help",
                    "help",
                    "Likert is survey-only. Text and image blocks can be created in LearningZone.",
                ))
                .child(
                    icon_button(
                        "quiz-builder/info-blocks",
                        "external",
                        "Open LearningZone question tools",
                    )
                    .on_press(move |s: &mut RustZone| {
                        s.open_url(&format!(
                            "/d2l/lms/quizzing/admin/quizzes_manage.d2l?ou={course}"
                        ))
                    }),
                ),
        )
    }

    fn quiz_question_editor(&self, viewport_w: f32) -> El {
        let p = palette();
        let q = &self.lecturer.quiz;
        let e = q.editor.as_ref().unwrap();
        let mut root = col()
            .key(format!(
                "quiz-builder/editor/{:?}/{:?}/{}/{}",
                e.kind, e.editing, q.preview, q.show_options
            ))
            .w_full()
            .padding(18.0)
            .gap(16.0)
            .radius(crate::ui::r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, crate::ui::divider_subtle())
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .wrap()
                    .child({
                        let title = row()
                            .items_center()
                            .gap(8.0)
                            .child(icon(e.kind.icon(), 18.0, rgb(p.accent)))
                            .child(section(e.kind.label()));
                        if viewport_w < 550.0 {
                            title.w_full()
                        } else {
                            title.grow(1.0)
                        }
                    })
                    .child(
                        row()
                            .items_center()
                            .gap(6.0)
                            .shrink_by(0.0)
                            .child(question_label("Points"))
                            .child(field(self, Scope::Question, "points", "", "1", 1).w(64.0)),
                    )
                    .child(
                        chip(
                            "quiz-builder/preview-toggle",
                            if q.preview { "Edit" } else { "Preview" },
                            if q.preview { "file_text" } else { "open" },
                            q.preview,
                        )
                        .on_press(|s: &mut RustZone| {
                            s.lecturer.quiz.preview = !s.lecturer.quiz.preview
                        }),
                    ),
            );
        if q.preview {
            root = root.child(self.quiz_question_preview(e, "current"));
        } else {
            root = root.child(if e.kind == QuestionType::FillBlanks {
                field(
                    self,
                    Scope::Question,
                    "text",
                    "Question",
                    "Write the question and insert [blank] where students answer…",
                    3,
                )
            } else {
                self.quiz_rich_question_field()
            });
            root = root.child(el().w_full().h(1.0).fill(crate::ui::divider_subtle()));
            root = root.child(match e.kind {
                QuestionType::MultipleChoice | QuestionType::MultiSelect => {
                    self.quiz_choice_editor(e)
                }
                QuestionType::TrueFalse => self.quiz_true_false_editor(e),
                QuestionType::ShortAnswer | QuestionType::FillBlanks => self.quiz_blank_editor(e),
                QuestionType::MultiShortAnswer => self.quiz_multi_short_editor(e),
                QuestionType::Matching => self.quiz_matching_editor(e),
                QuestionType::Ordering => self.quiz_order_editor(e),
                QuestionType::WrittenResponse => self.quiz_written_editor(),
                QuestionType::Arithmetic | QuestionType::SignificantFigures => {
                    self.quiz_numeric_editor(e)
                }
            });
            root = root.child(el().w_full().h(1.0).fill(crate::ui::divider_subtle()));
            root = root.child(
                row()
                    .key("quiz-builder/options")
                    .role("button")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .px(10.0)
                    .py(8.0)
                    .radius(r_md())
                    .fill(if q.show_options {
                        tint(p.foreground, 0x0a)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(tint(p.foreground, 0x0e))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut RustZone| {
                        s.lecturer.quiz.show_options = !s.lecturer.quiz.show_options
                    })
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .child(icon("settings", 14.5, rgb(p.muted)))
                            .child(
                                text("Options")
                                    .font(font_ui(13.0, 600.0))
                                    .color(rgb(p.foreground)),
                            )
                            .child(question_label("Hint, feedback & scoring")),
                    )
                    .child(
                        icon("chevron", 12.5, rgb(p.muted)).icon_rotation(if q.show_options {
                            -std::f32::consts::FRAC_PI_2
                        } else {
                            std::f32::consts::FRAC_PI_2
                        }),
                    ),
            );
            if q.show_options {
                let extra_fields = if viewport_w >= 860.0 {
                    row()
                        .w_full()
                        .gap(12.0)
                        .child(
                            field(self, Scope::Question, "hint", "Hint", "Optional", 2)
                                .w(0.0)
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(
                            field(
                                self,
                                Scope::Question,
                                "feedback",
                                "General feedback",
                                "Optional",
                                2,
                            )
                            .w(0.0)
                            .grow(1.0)
                            .min_w(0.0),
                        )
                } else {
                    col()
                        .w_full()
                        .gap(12.0)
                        .child(field(self, Scope::Question, "hint", "Hint", "Optional", 2))
                        .child(field(
                            self,
                            Scope::Question,
                            "feedback",
                            "General feedback",
                            "Optional",
                            2,
                        ))
                };
                let mut options = col()
                    .w_full()
                    .gap(12.0)
                    .px(4.0)
                    .child(
                        row()
                            .gap(18.0)
                            .wrap()
                            .child(question_check(self, "bonus", "Bonus question"))
                            .child(question_check(self, "mandatory", "Mandatory")),
                    )
                    .child(extra_fields);
                match e.kind {
                    QuestionType::MultipleChoice | QuestionType::MultiSelect => {
                        options = options.child(section("Answer feedback"));
                        for (i, id) in e.ids("answers").iter().enumerate() {
                            options = options.child(field(
                                self,
                                Scope::Question,
                                format!("row/{id}/feedback"),
                                &format!("Answer {}", i + 1),
                                "Optional feedback for this answer",
                                1,
                            ));
                        }
                    }
                    QuestionType::TrueFalse => {
                        for (key, label) in [
                            ("true_feedback", "Feedback for True"),
                            ("false_feedback", "Feedback for False"),
                        ] {
                            options = options.child(field(
                                self,
                                Scope::Question,
                                key,
                                label,
                                "Optional",
                                2,
                            ));
                        }
                    }
                    _ => {}
                }
                root = root.child(options);
            }
        }
        root.child(
            row()
                .w_full()
                .pt(8.0)
                .gap(8.0)
                .justify_end()
                .border_sides([1.0, 0.0, 0.0, 0.0], crate::ui::divider_subtle())
                .child(
                    button_icon("quiz-builder/cancel", "close", "Cancel").on_press(
                        |s: &mut RustZone| {
                            s.lecturer.quiz.editor = None;
                            s.lecturer.error = None;
                        },
                    ),
                )
                .child(
                    button_icon_accent("quiz-builder/save-question", "check", "Save question")
                        .on_press(|s: &mut RustZone| {
                            let _ = s.commit_quiz_question();
                        }),
                ),
        )
    }

    fn quiz_choice_editor(&self, e: &QuestionEditor) -> El {
        let p = palette();
        let single = e.kind == QuestionType::MultipleChoice;
        let mut root = col()
            .w_full()
            .gap(10.0)
            .child(section("Answers"))
            .child(question_label(if single {
                "Select the correct answer."
            } else {
                "Select all correct answers."
            }));
        for (index, &id) in e.ids("answers").iter().enumerate() {
            let chosen = e.checked.contains(&format!("correct/{id}"));
            let label = format!("Answer {}", index + 1);
            let answer = row()
                .key(format!("quiz-builder/answer/{id}"))
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    row()
                        .key(format!("quiz-builder/correct/{id}"))
                        .role(if single { "radio" } else { "checkbox" })
                        .label(format!("Mark {label} as correct"))
                        .help("Mark as correct")
                        .cursor(Cursor::Pointer)
                        .items_center()
                        .gap(8.0)
                        .px(8.0)
                        .h(41.0)
                        .radius(r_md())
                        .hover_fill(tint(p.accent, 0x18))
                        .child(
                            el().size(19.0, 19.0)
                                .radius(if single { 10.0 } else { 4.0 })
                                .center()
                                .border(
                                    1.5,
                                    if chosen {
                                        rgb(p.accent)
                                    } else {
                                        tint(p.foreground, 0x88)
                                    },
                                )
                                .child(if !chosen {
                                    el()
                                } else if single {
                                    el().size(10.0, 10.0).radius(5.0).fill(rgb(p.accent))
                                } else {
                                    icon("check", 15.0, rgb(p.accent))
                                }),
                        )
                        .child(
                            text(format!("{}", index + 1))
                                .font(font_ui(14.0, 600.0))
                                .color(if chosen {
                                    rgb(p.accent)
                                } else {
                                    rgb(p.foreground)
                                }),
                        )
                        .on_press(move |s: &mut RustZone| {
                            if let Some(e) = &mut s.lecturer.quiz.editor {
                                let key = format!("correct/{id}");
                                if e.kind == QuestionType::MultipleChoice {
                                    e.checked.retain(|k| !k.starts_with("correct/"));
                                    e.checked.insert(key);
                                } else if !e.checked.remove(&key) {
                                    e.checked.insert(key);
                                }
                            }
                        }),
                )
                .child(
                    field(
                        self,
                        Scope::Question,
                        format!("row/{id}/text"),
                        "",
                        &label,
                        1,
                    )
                    .w(0.0)
                    .grow(1.0)
                    .min_w(0.0),
                )
                .child(
                    icon_button(
                        format!("quiz-builder/remove/answers/{id}"),
                        "trash",
                        "Remove answer",
                    )
                    .on_press(move |s: &mut RustZone| {
                        if let Some(e) = &mut s.lecturer.quiz.editor {
                            e.remove_row("answers", id);
                        }
                    }),
                );
            root = root.child(answer);
        }
        root = root.child(
            row()
                .w_full()
                .wrap()
                .gap(16.0)
                .items_center()
                .child(
                    button_icon("quiz-builder/add-row/answers", "plus", "Add answer").on_press(
                        |s: &mut RustZone| {
                            if let Some(e) = &mut s.lecturer.quiz.editor {
                                e.add_row("answers");
                            }
                        },
                    ),
                )
                .child(question_check(self, "shuffle", "Shuffle answers")),
        );
        if e.kind == QuestionType::MultiSelect {
            root = root.child(self.quiz_grading_rule(
                e,
                &[
                    "All or nothing",
                    "Right minus wrong",
                    "Correct answers",
                    "Limit selections",
                ],
            ));
        }
        root
    }
    fn quiz_true_false_editor(&self, e: &QuestionEditor) -> El {
        let mut root = row().w_full().gap(12.0);
        for truth in [true, false] {
            root = root.child(
                chip(
                    format!("quiz-builder/truth/{truth}"),
                    if truth { "True" } else { "False" },
                    "check",
                    e.checked.contains("true") == truth,
                )
                .on_press(move |s: &mut RustZone| {
                    if let Some(e) = &mut s.lecturer.quiz.editor {
                        if truth {
                            e.checked.insert("true".into());
                        } else {
                            e.checked.remove("true");
                        }
                    }
                }),
            );
        }
        col().gap(12.0).child(section("Correct answer")).child(root)
    }
    fn quiz_evaluation(&self) -> El {
        let e = self.lecturer.quiz.editor.as_ref().unwrap();
        let mut root = row().gap(6.0).wrap();
        for (n, label) in ["Ignore case", "Match case", "Regular expression"]
            .iter()
            .enumerate()
        {
            let value = n.to_string();
            let active = e.get("evaluation") == value;
            root = root.child(
                chip(
                    format!("quiz-builder/evaluation/{n}"),
                    label,
                    "check",
                    active,
                )
                .on_press(move |s: &mut RustZone| {
                    if let Some(e) = &mut s.lecturer.quiz.editor {
                        e.set("evaluation", &value);
                    }
                }),
            );
        }
        col().gap(8.0).child(section("Answer matching")).child(root)
    }
    fn quiz_grading_rule(&self, e: &QuestionEditor, labels: &[&str]) -> El {
        let mut root = row().gap(6.0).wrap();
        for (n, label) in labels.iter().enumerate() {
            let value = n.to_string();
            root = root.child(
                chip(
                    format!("quiz-builder/grading/{n}"),
                    label,
                    "award",
                    e.get("grading") == value,
                )
                .on_press(move |s: &mut RustZone| {
                    if let Some(e) = &mut s.lecturer.quiz.editor {
                        e.set("grading", &value);
                    }
                }),
            );
        }
        col().gap(7.0).child(question_label("Grading")).child(root)
    }
    fn quiz_accepted_rows(&self, e: &QuestionEditor, group: &str, credit: bool) -> El {
        let mut root = col().w_full().gap(8.0);
        for id in e.ids(group) {
            let id = *id;
            let group = group.to_owned();
            let mut line = row().w_full().items_center().gap(8.0).child(
                field(
                    self,
                    Scope::Question,
                    format!("row/{id}/text"),
                    if credit { "Answer" } else { "" },
                    "Accepted answer",
                    1,
                )
                .w(0.0)
                .grow(1.0)
                .min_w(0.0),
            );
            if credit {
                line = line.child(
                    field(
                        self,
                        Scope::Question,
                        format!("row/{id}/weight"),
                        "Credit %",
                        "100",
                        1,
                    )
                    .w(90.0),
                );
            }
            root = root.child(
                line.child(
                    icon_button(
                        format!("quiz-builder/remove/{group}/{id}"),
                        "trash",
                        "Remove answer",
                    )
                    .on_press(move |s: &mut RustZone| {
                        if let Some(e) = &mut s.lecturer.quiz.editor {
                            e.remove_row(&group, id);
                        }
                    }),
                ),
            );
        }
        root.child(editor_action(group, "Add accepted answer"))
    }
    fn quiz_blank_editor(&self, e: &QuestionEditor) -> El {
        let fill = e.kind == QuestionType::FillBlanks;
        let mut root = col().w_full().gap(16.0);
        if fill {
            root = root.child(
                button_icon("quiz-builder/insert-blank", "plus", "Insert blank").on_press(
                    |s: &mut RustZone| {
                        if let Some(e) = &mut s.lecturer.quiz.editor {
                            e.add_blank();
                        }
                    },
                ),
            );
        }
        root = root.child(self.quiz_evaluation());
        for (i, id) in e.ids("blanks").iter().enumerate() {
            let id = *id;
            root = root.child(
                col()
                    .key(format!("quiz-builder/blank/{id}"))
                    .w_full()
                    .padding(14.0)
                    .gap(10.0)
                    .radius(r_md())
                    .border(1.0, divider_color())
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(section(&format!(
                                "{} {}",
                                if fill { "Blank" } else { "Response box" },
                                i + 1
                            )))
                            .child(
                                icon_button(
                                    format!("quiz-builder/remove-blank/{id}"),
                                    "trash",
                                    "Remove blank",
                                )
                                .on_press(
                                    move |s: &mut RustZone| {
                                        if let Some(e) = &mut s.lecturer.quiz.editor {
                                            e.remove_blank(id);
                                        }
                                    },
                                ),
                            ),
                    )
                    .child(self.quiz_accepted_rows(e, &format!("accepted/{id}"), fill)),
            );
        }
        if !fill {
            root = root
                .child(
                    button_icon("quiz-builder/add-blank", "plus", "Add response box").on_press(
                        |s: &mut RustZone| {
                            if let Some(e) = &mut s.lecturer.quiz.editor {
                                e.add_blank();
                            }
                        },
                    ),
                )
                .child(self.quiz_grading_rule(e, &["Equal credit", "All or nothing"]));
        }
        root
    }
    fn quiz_multi_short_editor(&self, e: &QuestionEditor) -> El {
        col()
            .w_full()
            .gap(14.0)
            .child(field(self, Scope::Question, "boxes", "Response boxes", "2", 1).max_w(160.0))
            .child(self.quiz_evaluation())
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(section("Accepted answers"))
                    .child(
                        button_icon("quiz-builder/equal-credit", "sort", "Equal credit").on_press(
                            |s: &mut RustZone| {
                                if let Some(e) = &mut s.lecturer.quiz.editor {
                                    let boxes = e
                                        .get("boxes")
                                        .trim()
                                        .parse::<usize>()
                                        .unwrap_or(2)
                                        .clamp(1, 50);
                                    for id in e.ids("accepted").to_vec() {
                                        e.set(
                                            format!("row/{id}/weight"),
                                            (100.0 / boxes as f64).to_string(),
                                        );
                                    }
                                }
                            },
                        ),
                    ),
            )
            .child(self.quiz_accepted_rows(e, "accepted", true))
    }
    fn quiz_matching_editor(&self, e: &QuestionEditor) -> El {
        let mut root = col().w_full().gap(10.0).child(section("Matching pairs"));
        for id in e.ids("pairs") {
            let id = *id;
            root = root.child(
                row()
                    .key(format!("quiz-builder/pair/{id}"))
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(
                        field(
                            self,
                            Scope::Question,
                            format!("row/{id}/prompt"),
                            "",
                            "Prompt",
                            1,
                        )
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0),
                    )
                    .child(
                        el().key(format!("quiz-builder/pair-link/{id}")).child(
                            el().size(28.0, 28.0)
                                .radius(14.0)
                                .fill(tint(palette().accent, 0x12))
                                .items_center()
                                .justify_center()
                                .child(icon("link", 14.0, tint(palette().accent, 0xAA))),
                        ),
                    )
                    .child(
                        field(
                            self,
                            Scope::Question,
                            format!("row/{id}/answer"),
                            "",
                            "Correct match",
                            1,
                        )
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0),
                    )
                    .child(
                        icon_button(
                            format!("quiz-builder/remove/pairs/{id}"),
                            "trash",
                            "Remove pair",
                        )
                        .on_press(move |s: &mut RustZone| {
                            if let Some(e) = &mut s.lecturer.quiz.editor {
                                e.remove_row("pairs", id);
                            }
                        }),
                    ),
            );
        }
        root.child(editor_action("pairs", "Add pair")).child(
            self.quiz_grading_rule(e, &["Equal credit", "All or nothing", "Right minus wrong"]),
        )
    }
    fn quiz_order_editor(&self, e: &QuestionEditor) -> El {
        let mut root = col().w_full().gap(10.0).child(section("Correct order"));
        for (index, id) in e.ids("items").iter().enumerate() {
            let id = *id;
            root = root.child(
                row()
                    .key(format!("quiz-builder/order/{id}"))
                    .w_full()
                    .items_center()
                    .gap(6.0)
                    .child(question_label(&format!("{}", index + 1)))
                    .child(
                        field(
                            self,
                            Scope::Question,
                            format!("row/{id}/text"),
                            "",
                            "Item",
                            1,
                        )
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0),
                    )
                    .child(
                        icon_button(format!("quiz-builder/order-up/{id}"), "arrow", "Move up")
                            .on_press(move |s: &mut RustZone| {
                                if let Some(e) = &mut s.lecturer.quiz.editor
                                    && let Some(items) = e.groups.get_mut("items")
                                    && index > 0
                                {
                                    items.swap(index, index - 1);
                                }
                            }),
                    )
                    .child(
                        icon_button(
                            format!("quiz-builder/order-down/{id}"),
                            "download",
                            "Move down",
                        )
                        .on_press(move |s: &mut RustZone| {
                            if let Some(e) = &mut s.lecturer.quiz.editor
                                && let Some(items) = e.groups.get_mut("items")
                                && index + 1 < items.len()
                            {
                                items.swap(index, index + 1);
                            }
                        }),
                    )
                    .child(
                        icon_button(
                            format!("quiz-builder/remove/items/{id}"),
                            "trash",
                            "Remove item",
                        )
                        .on_press(move |s: &mut RustZone| {
                            if let Some(e) = &mut s.lecturer.quiz.editor {
                                e.remove_row("items", id);
                            }
                        }),
                    ),
            );
        }
        root.child(editor_action("items", "Add item")).child(
            self.quiz_grading_rule(e, &["Equal credit", "All or nothing", "Right minus wrong"]),
        )
    }
    fn quiz_written_editor(&self) -> El {
        col()
            .w_full()
            .gap(14.0)
            .child(section("Written response"))
            .child(question_label("Written responses require manual grading."))
            .child(field(
                self,
                Scope::Question,
                "answer_key",
                "Answer key",
                "Visible only to lecturers",
                4,
            ))
            .child(field(
                self,
                Scope::Question,
                "initial",
                "Starting text",
                "Optional text for students",
                2,
            ))
            .child(question_check(
                self,
                "student_editor",
                "Enable rich text answers",
            ))
            .child(question_check(self, "attachments", "Allow attachments"))
    }
    fn quiz_numeric_editor(&self, e: &QuestionEditor) -> El {
        let sig = e.kind == QuestionType::SignificantFigures;
        let mut root = col()
            .w_full()
            .gap(16.0)
            .child(section("Calculation"))
            .child(field(
                self,
                Scope::Question,
                "formula",
                "Answer formula",
                "e.g. {a} + {b}",
                1,
            ))
            .child(section("Variables"));
        for id in e.ids("variables") {
            let id = *id;
            let mut line = row().w_full().gap(8.0).wrap().items_center();
            for (key, label, width) in [
                ("name", "Name", 110.0),
                ("min", "Minimum", 100.0),
                ("max", "Maximum", 100.0),
                ("step", "Step", 80.0),
            ] {
                line = line.child(
                    field(
                        self,
                        Scope::Question,
                        format!("row/{id}/{key}"),
                        label,
                        "",
                        1,
                    )
                    .w(width),
                );
            }
            if !sig {
                line = line.child(
                    field(
                        self,
                        Scope::Question,
                        format!("row/{id}/decimals"),
                        "Decimals",
                        "0",
                        1,
                    )
                    .w(80.0),
                );
            }
            root = root.child(
                col()
                    .key(format!("quiz-builder/variable/{id}"))
                    .w_full()
                    .padding(12.0)
                    .gap(8.0)
                    .radius(r_md())
                    .border(1.0, divider_color())
                    .child(
                        line.child(
                            icon_button(
                                format!("quiz-builder/remove/variables/{id}"),
                                "trash",
                                "Remove variable",
                            )
                            .on_press(move |s: &mut RustZone| {
                                if let Some(e) = &mut s.lecturer.quiz.editor {
                                    e.remove_row("variables", id);
                                }
                            }),
                        ),
                    ),
            );
        }
        root = root
            .child(editor_action("variables", "Add variable"))
            .child(
                row()
                    .w_full()
                    .gap(14.0)
                    .child(
                        field(
                            self,
                            Scope::Question,
                            if sig { "sig_figs" } else { "precision" },
                            if sig {
                                "Significant figures"
                            } else {
                                "Decimal places"
                            },
                            if sig { "3" } else { "2" },
                            1,
                        )
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0),
                    )
                    .child(
                        field(self, Scope::Question, "tolerance", "Tolerance", "0", 1)
                            .w(0.0)
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
        let mut tolerance = row().gap(6.0).wrap();
        let labels = if sig {
            vec!["Absolute", "Percent", "Half least significant figure"]
        } else {
            vec!["Absolute", "Percent"]
        };
        for (n, label) in labels.iter().enumerate() {
            let value = n.to_string();
            tolerance = tolerance.child(
                chip(
                    format!("quiz-builder/tolerance/{n}"),
                    label,
                    "check",
                    e.get("tolerance_type") == value,
                )
                .on_press(move |s: &mut RustZone| {
                    if let Some(e) = &mut s.lecturer.quiz.editor {
                        e.set("tolerance_type", &value);
                    }
                }),
            );
        }
        root = root.child(tolerance);
        if sig {
            root = root.child(
                field(
                    self,
                    Scope::Question,
                    "sig_worth",
                    "Significant figures credit (%)",
                    "20",
                    1,
                )
                .max_w(220.0),
            );
        } else {
            root = root.child(question_check(
                self,
                "enforce_precision",
                "Require exact decimal places",
            ));
        }
        root = root
            .child(
                row()
                    .w_full()
                    .gap(14.0)
                    .child(
                        field(
                            self,
                            Scope::Question,
                            "units",
                            "Units",
                            "Optional, e.g. m/s",
                            1,
                        )
                        .w(0.0)
                        .grow(1.0)
                        .min_w(0.0),
                    )
                    .child(
                        field(
                            self,
                            Scope::Question,
                            "units_worth",
                            "Units credit (%)",
                            "0",
                            1,
                        )
                        .w(150.0),
                    ),
            )
            .child(question_check(
                self,
                "attachments",
                "Allow working attachments",
            ));
        root
    }

    fn quiz_rich_question_field(&self) -> El {
        let p = palette();
        let empty = TextEdit::default();
        let value = self
            .lecturer
            .quiz
            .editor
            .as_ref()
            .and_then(|e| e.fields.get("text"))
            .unwrap_or(&empty);

        let tool_btn = |key: &str, hint: &str, child: El| {
            crate::motion::interactive(
                row()
                    .key(key)
                    .role("button")
                    .label(hint)
                    .help(hint)
                    .h(28.0)
                    .px(8.0)
                    .items_center()
                    .gap(5.0)
                    .radius(crate::ui::r_sm())
                    .continuous_corners()
                    .hover_fill(tint(p.foreground, 0x14))
                    .press_fill(tint(p.foreground, 0x20))
                    .cursor(Cursor::Pointer)
                    .child(child),
            )
        };

        let toolbar = row()
            .key("quiz-builder/rich-toolbar")
            .w_full()
            .items_center()
            .justify_between()
            .gap(6.0)
            .px(8.0)
            .py(6.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], crate::ui::divider_subtle())
            .child(
                row()
                    .items_center()
                    .gap(2.0)
                    .flex_wrap()
                    .child(
                        tool_btn(
                            "quiz-builder/fmt/bold",
                            "Bold (**text**)",
                            text("B")
                                .font(font_ui(12.5, 700.0))
                                .color(rgb(p.foreground)),
                        )
                        .on_press(|s: &mut RustZone| {
                            s.insert_question_markup("**", "bold", "**", false);
                        }),
                    )
                    .child(
                        tool_btn(
                            "quiz-builder/fmt/italic",
                            "Italic (*text*)",
                            text("I")
                                .font(font_ui(12.5, 500.0))
                                .color(rgb(p.foreground)),
                        )
                        .on_press(|s: &mut RustZone| {
                            s.insert_question_markup("*", "italic", "*", false);
                        }),
                    )
                    .child(
                        tool_btn(
                            "quiz-builder/fmt/inline-code",
                            "Inline code (`code`)",
                            text("</>")
                                .font(crate::ui::font_mono(11.5, 600.0))
                                .color(rgb(p.accent)),
                        )
                        .on_press(|s: &mut RustZone| {
                            s.insert_question_markup("`", "code", "`", false);
                        }),
                    )
                    .child(
                        tool_btn(
                            "quiz-builder/fmt/code-block",
                            "Code block (```)",
                            row()
                                .items_center()
                                .gap(5.0)
                                .child(icon("file_text", 13.0, rgb(p.accent)))
                                .child(
                                    text("Code block")
                                        .font(font_ui(11.5, 500.0))
                                        .color(rgb(p.foreground)),
                                ),
                        )
                        .on_press(|s: &mut RustZone| {
                            s.insert_question_markup("```\n", "// code", "\n```", true);
                        }),
                    )
                    .child(
                        tool_btn(
                            "quiz-builder/fmt/list",
                            "Bullet list (- item)",
                            icon("list", 13.5, rgb(p.foreground)),
                        )
                        .on_press(|s: &mut RustZone| {
                            s.insert_question_markup("- ", "Item", "", true);
                        }),
                    )
                    .child(
                        tool_btn(
                            "quiz-builder/fmt/link",
                            "Insert link",
                            icon("external", 13.0, rgb(p.foreground)),
                        )
                        .on_press(|s: &mut RustZone| {
                            s.insert_question_markup("[", "link text", "](https://)", false);
                        }),
                    )
                    .child(
                        tool_btn(
                            "quiz-builder/fmt/image",
                            "Insert image",
                            row()
                                .items_center()
                                .gap(5.0)
                                .child(icon("paperclip", 13.0, rgb(p.accent)))
                                .child(
                                    text("Image")
                                        .font(font_ui(11.5, 500.0))
                                        .color(rgb(p.foreground)),
                                ),
                        )
                        .on_press_tx(
                            |s: &mut RustZone, tx: &mut rune::Tx| {
                                s.choose_quiz_question_image(tx);
                            },
                        ),
                    ),
            )
            .child(caption("Markdown").shrink_by(0.0));

        let input = text_input(value, font_ui(13.5, 400.0).lh(21.0))
            .key("quiz-builder/field/text")
            .label("Question")
            .w_full()
            .min_h(84.0)
            .color(rgb(p.foreground))
            .placeholder("Write your question here…", tint(p.foreground, 0xa0))
            .on_edit(|s: &mut RustZone| {
                if let Some(e) = &mut s.lecturer.quiz.editor {
                    e.fields.entry("text".into()).or_default()
                } else {
                    &mut s.lecturer.quiz.scratch
                }
            });

        col()
            .key("quiz-builder/field-wrap/text")
            .w_full()
            .gap(6.0)
            .child(section("Question"))
            .child(
                col()
                    .w_full()
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.raised))
                    .border(1.0, divider_color())
                    .child(toolbar)
                    .child(el().w_full().px(12.0).py(10.0).child(input)),
            )
    }

    fn render_rich_preview(&self, raw: &str, size: f32) -> El {
        if crate::author_quiz::has_rich_markup(raw) {
            let mut cache = self.rich_cache.borrow_mut();
            if cache.len() >= 256 && !cache.contains_key(raw) {
                cache.clear();
            }
            if !cache.contains_key(raw) {
                let html = crate::author_quiz::markdown_to_html(raw, false);
                let base = url::Url::parse("https://learningzone.dmu.ac.uk/").unwrap();
                cache.insert(
                    raw.to_owned(),
                    std::sync::Arc::new(crate::reader::Document::parse(&html, base)),
                );
            }
            let doc = cache[raw].clone();
            drop(cache);
            if !doc.blocks.is_empty() {
                return self.render_doc_blocks(&doc, size);
            }
        }
        text(raw)
            .font(font_ui(size, 500.0))
            .color(rgb(palette().foreground))
            .wrap()
    }

    fn quiz_question_preview(&self, e: &impl PreviewFields, prefix: &str) -> El {
        let p = palette();
        let prompt = if e.get("text").is_empty() {
            "Question text"
        } else {
            e.get("text")
        };
        let prompt_el = if e.kind() == QuestionType::FillBlanks {
            text(prompt.replace("[blank]", "________"))
                .font(font_ui(15.0, 500.0))
                .color(rgb(p.foreground))
                .wrap()
        } else {
            self.render_rich_preview(prompt, 14.5)
        };
        let mut root = col()
            .key(format!("quiz-builder/student-preview/{prefix}"))
            .w_full()
            .padding(20.0)
            .gap(14.0)
            .radius(r_md())
            .fill(rgb(p.panel))
            .border(1.0, divider_color())
            .child(prompt_el);
        match e.kind() {
            QuestionType::MultipleChoice | QuestionType::MultiSelect => {
                for id in e.ids("answers") {
                    let key = format!("{prefix}/choice/{id}");
                    let active = self.lecturer.quiz.preview_checked.contains(&key);
                    let kind = e.kind();
                    let answer_raw = if e.get(&format!("row/{id}/text")).is_empty() {
                        "Answer"
                    } else {
                        e.get(&format!("row/{id}/text"))
                    };
                    let choice_row = if crate::author_quiz::has_rich_markup(answer_raw) {
                        row()
                            .key(format!("quiz-builder/preview/{key}"))
                            .role("checkbox")
                            .w_full()
                            .items_start()
                            .gap(10.0)
                            .cursor(Cursor::Pointer)
                            .child(check(format!("quiz-builder/preview/{key}/box"), "", active))
                            .child(
                                el().grow(1.0)
                                    .min_w(0.0)
                                    .child(self.render_rich_preview(answer_raw, 13.0)),
                            )
                    } else {
                        check(format!("quiz-builder/preview/{key}"), answer_raw, active)
                    };
                    root = root.child(choice_row.on_press(move |s: &mut RustZone| {
                        if kind == QuestionType::MultipleChoice {
                            s.lecturer
                                .quiz
                                .preview_checked
                                .retain(|k| !k.starts_with(key.rsplit_once('/').unwrap().0));
                        }
                        if !s.lecturer.quiz.preview_checked.remove(&key) {
                            s.lecturer.quiz.preview_checked.insert(key.clone());
                        }
                    }));
                }
            }
            QuestionType::TrueFalse => {
                for truth in ["True", "False"] {
                    let key = format!("{prefix}/{truth}");
                    let active = self.lecturer.quiz.preview_checked.contains(&key);
                    root = root.child(
                        check(format!("quiz-builder/preview/{key}"), truth, active).on_press(
                            move |s: &mut RustZone| {
                                let prefix = key.rsplit_once('/').unwrap().0.to_owned();
                                s.lecturer
                                    .quiz
                                    .preview_checked
                                    .retain(|k| !k.starts_with(&prefix));
                                s.lecturer.quiz.preview_checked.insert(key.clone());
                            },
                        ),
                    );
                }
            }
            QuestionType::Matching => {
                for (i, id) in e.ids("pairs").iter().enumerate() {
                    root = root.child(
                        row()
                            .w_full()
                            .gap(12.0)
                            .items_center()
                            .child(
                                caption(e.get(&format!("row/{id}/prompt")))
                                    .w(0.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .wrap(),
                            )
                            .child(
                                field(
                                    self,
                                    Scope::Preview,
                                    format!("{prefix}/match/{i}"),
                                    "",
                                    "Choose a match",
                                    1,
                                )
                                .w(0.0)
                                .grow(1.0)
                                .min_w(0.0),
                            ),
                    );
                }
                for id in e.ids("pairs") {
                    root = root.child(caption(e.get(&format!("row/{id}/answer"))));
                }
            }
            QuestionType::Ordering => {
                for (i, id) in e.ids("items").iter().rev().enumerate() {
                    root = root.child(
                        row()
                            .w_full()
                            .gap(10.0)
                            .items_center()
                            .child(caption(e.get(&format!("row/{id}/text"))).grow(1.0).wrap())
                            .child(
                                field(
                                    self,
                                    Scope::Preview,
                                    format!("{prefix}/order/{i}"),
                                    "",
                                    "Position",
                                    1,
                                )
                                .w(90.0),
                            ),
                    );
                }
            }
            QuestionType::FillBlanks | QuestionType::ShortAnswer => {
                for (i, _) in e.ids("blanks").iter().enumerate() {
                    root = root.child(field(
                        self,
                        Scope::Preview,
                        format!("{prefix}/blank/{i}"),
                        &format!("Answer {}", i + 1),
                        "Your answer",
                        1,
                    ));
                }
            }
            QuestionType::MultiShortAnswer => {
                for i in 0..e.get("boxes").parse::<usize>().unwrap_or(2).clamp(1, 50) {
                    root = root.child(field(
                        self,
                        Scope::Preview,
                        format!("{prefix}/answer/{i}"),
                        "",
                        "Your answer",
                        1,
                    ));
                }
            }
            QuestionType::WrittenResponse => {
                root = root.child(field(
                    self,
                    Scope::Preview,
                    format!("{prefix}/written"),
                    "Response",
                    if e.get("initial").is_empty() {
                        "Write your answer…"
                    } else {
                        e.get("initial")
                    },
                    5,
                ));
            }
            QuestionType::Arithmetic | QuestionType::SignificantFigures => {
                root = root.child(field(
                    self,
                    Scope::Preview,
                    format!("{prefix}/number"),
                    "Answer",
                    "Numerical answer",
                    1,
                ));
                if !e.get("units").is_empty() {
                    root = root.child(field(
                        self,
                        Scope::Preview,
                        format!("{prefix}/units"),
                        "Units",
                        "Units",
                        1,
                    ));
                }
            }
        }
        root
    }
}

trait PreviewFields {
    fn get(&self, key: &str) -> &str;
    fn ids(&self, key: &str) -> &[u64];
    fn kind(&self) -> QuestionType;
}
impl PreviewFields for QuestionEditor {
    fn get(&self, key: &str) -> &str {
        self.get(key)
    }
    fn ids(&self, key: &str) -> &[u64] {
        self.ids(key)
    }
    fn kind(&self) -> QuestionType {
        self.kind
    }
}
impl PreviewFields for crate::author_quiz::EditorSnapshot {
    fn get(&self, key: &str) -> &str {
        self.fields.get(key).map(String::as_str).unwrap_or_default()
    }
    fn ids(&self, key: &str) -> &[u64] {
        self.groups.get(key).map(Vec::as_slice).unwrap_or_default()
    }
    fn kind(&self) -> QuestionType {
        self.kind
    }
}
