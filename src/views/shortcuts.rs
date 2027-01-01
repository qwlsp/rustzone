//! Searchable keyboard shortcuts panel. Leads with whatever works on the current screen.
use super::modals::modal_backdrop;
use crate::{
    CourseTab, RustZone, View, motion,
    theme::palette,
    ui::{
        self, caption, divider_subtle, font_mono, font_ui, h_divider, icon, icon_button,
        modal_shadow, r_lg, r_md, r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{Cursor, El, Tx, col, el, row, text, text_input};

type Run = fn(&mut RustZone, &mut Tx);

/// `keys` separates alternatives with `|` and the keys of one chord with spaces.
/// `mod` and `alt` become the platform's own names.
struct Shortcut {
    keys: &'static str,
    label: &'static str,
    run: Option<Run>,
}

struct Section {
    title: &'static str,
    icon: &'static str,
    here: bool,
    items: Vec<Shortcut>,
}

fn key(keys: &'static str, label: &'static str) -> Shortcut {
    Shortcut {
        keys,
        label,
        run: None,
    }
}

fn act(keys: &'static str, label: &'static str, run: Run) -> Shortcut {
    Shortcut {
        keys,
        label,
        run: Some(run),
    }
}

fn chords(keys: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    keys.split('|').map(|chord| {
        chord
            .split(' ')
            .map(|k| match k {
                "mod" => ui::cmd_key(),
                "alt" => ui::alt_key(),
                k => k,
            })
            .collect()
    })
}

/// Every word of `query` has to appear in the label, the section title or the keys.
fn matches(section: &Section, item: &Shortcut, query: &str) -> bool {
    let mut haystack = format!("{} {}", section.title, item.label).to_lowercase();
    for chord in chords(item.keys) {
        haystack.push(' ');
        haystack.push_str(&chord.join("+").to_lowercase());
    }
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

fn keycap(label: &str) -> El {
    let p = palette();
    el().h(21.0)
        .min_w(21.0)
        .px(6.0)
        .center()
        .shrink_by(0.0)
        .radius(5.0)
        .fill(rgb(p.raised))
        .border(1.0, tint(p.foreground, 0x24))
        .shadow(1.0, 0.0, tint(p.foreground, 0x24))
        .child(
            text(label)
                .font(font_mono(11.0, 500.0))
                .color(tint(p.foreground, 0xd8)),
        )
}

fn keycaps(keys: &'static str) -> El {
    let p = palette();
    let mut caps = row().items_center().gap(3.0).shrink_by(0.0);
    for (i, chord) in chords(keys).enumerate() {
        if i > 0 {
            caps = caps.child(
                text("/")
                    .font(font_ui(11.0, 400.0))
                    .color(tint(p.foreground, 0x50)),
            );
        }
        for k in chord {
            caps = caps.child(keycap(k));
        }
    }
    caps
}

fn shortcut_row(item: &Shortcut) -> El {
    let p = palette();
    let mut line = row()
        .key(format!("help/item/{}", item.label))
        .w_full()
        .min_h(32.0)
        .px(10.0)
        .py(4.0)
        .gap(12.0)
        .items_center()
        .radius(r_sm())
        .continuous_corners()
        .child(
            text(item.label)
                .font(font_ui(12.5, 400.0))
                .color(tint(p.foreground, 0xe0))
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(keycaps(item.keys));
    if let Some(run) = item.run {
        line = motion::interactive_row(
            line.role("button")
                .cursor(Cursor::Pointer)
                .hover_fill(tint(p.accent, 0x18))
                .press_fill(tint(p.accent, 0x28))
                .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                    s.help_open = false;
                    tx.blur();
                    run(s, tx);
                }),
        );
    }
    line
}

fn section_card(section: &Section, items: &[&Shortcut]) -> El {
    let p = palette();
    let mut head = row()
        .w_full()
        .px(10.0)
        .pt(4.0)
        .pb(6.0)
        .gap(8.0)
        .items_center()
        .child(icon(
            section.icon,
            14.0,
            rgb(if section.here { p.accent } else { p.muted }),
        ))
        .child(
            text(section.title)
                .font(font_ui(12.5, 600.0))
                .color(rgb(if section.here { p.accent } else { p.foreground }))
                .grow(1.0)
                .min_w(0.0),
        );
    if section.here {
        head = head.child(
            text("On this screen")
                .font(font_ui(11.0, 500.0))
                .color(tint(p.accent, 0xb0)),
        );
    }
    let mut card = col()
        .key(format!("help/section/{}", section.title))
        .w_full()
        .padding(6.0)
        .radius(r_md())
        .continuous_corners()
        .fill(if section.here {
            tint(p.accent, 0x0c)
        } else {
            tint(p.foreground, 0x06)
        })
        .border(
            1.0,
            if section.here {
                tint(p.accent, 0x40)
            } else {
                divider_subtle()
            },
        )
        .child(head);
    for item in items {
        card = card.child(shortcut_row(item));
    }
    card
}

impl RustZone {
    pub fn toggle_help(&mut self, tx: &mut Tx) {
        self.help_open = !self.help_open;
        self.help_edit.clear();
        if self.help_open {
            tx.focus("help/search", false);
        } else {
            tx.blur();
        }
    }

    fn shortcut_sections(&self) -> Vec<Section> {
        let media = self
            .doc_preview
            .as_ref()
            .is_some_and(|p| p.player.is_some());
        let document = self.doc_preview.is_some() && !media;
        let quiz = self.doc_preview.is_none() && self.quiz.is_some();
        let covered = self.doc_preview.is_some()
            || self.reader.is_some()
            || self.quiz.is_some()
            || self.assignment.is_some();
        let course = !covered && self.view == View::Course;
        let content = course && self.course_tab == CourseTab::Content;
        let marking = course
            && self.course_tab == CourseTab::Teaching(crate::lecturer_manage::ManageTab::Marking);
        let teaches = self.courses.iter().any(|c| self.has_teaching_access(c.id));

        let mut sections = vec![
            Section {
                title: "Essentials",
                icon: "key",
                here: false,
                items: vec![
                    act("mod K", "Search or run anything", |s, tx| {
                        s.open_palette(tx)
                    }),
                    key("Ctrl Tab", "Switch between recent pages"),
                    act("R|mod R", "Refresh", |s, _| s.refresh()),
                    act("mod ,", "Settings", |s, _| s.open_settings()),
                    key("mod +|mod -|mod 0", "Text size or zoom"),
                    key("Esc", "Close or step back"),
                    key("?", "Show or hide this panel"),
                ],
            },
            Section {
                title: "Getting around",
                icon: "home",
                here: !covered && !course,
                items: vec![
                    act("1", "Courses", |s, _| s.set_view(View::Courses)),
                    act("2", "Deadlines", |s, _| s.set_view(View::Deadlines)),
                    act("3", "News", |s, _| s.set_view(View::Announcements)),
                    act("4", "Grades", |s, _| s.set_view(View::Grades)),
                    act("5", "Calendar", |s, _| s.set_view(View::Calendar)),
                    key("←|→", "Earlier or later in the calendar"),
                    act("alt ←|Backspace", "Back", |s, _| {
                        if s.can_navigate_back() {
                            s.navigate_back();
                        }
                    }),
                    act("alt →", "Forward", |s, _| {
                        if s.can_navigate_forward() {
                            s.navigate_forward();
                        }
                    }),
                    key("/", "Filter this page"),
                    key("J|K|↓|↑", "Scroll"),
                    key("Space|PgDn|PgUp", "Scroll a page"),
                    key("G|Shift G", "Top or bottom"),
                ],
            },
            Section {
                title: "In a course",
                icon: "book",
                here: course && !content && !marking,
                items: vec![
                    key("1|2|3", "Activity, Content, Files"),
                    key("4|5|6", "Quizzes, Grades, Tools"),
                    key("/", "Search the course"),
                    act("Y", "Copy the selected file", |s, _| {
                        s.yank_selected_file();
                    }),
                ],
            },
            Section {
                title: "Course content",
                icon: "layers",
                here: content,
                items: vec![
                    key("J|K|↓|↑", "Move through the list"),
                    key("Enter|L|→", "Open"),
                    key("H|←", "Up a level"),
                    act("mod \\", "Show or hide modules", |s, _| {
                        s.state.sidebar_open = !s.state.sidebar_open;
                        s.state.save();
                    }),
                ],
            },
            Section {
                title: "Documents",
                icon: "file",
                here: document,
                items: vec![
                    key("J|K|↓|↑", "Scroll"),
                    key("Space|PgDn|PgUp", "Scroll a page"),
                    key("+|-|0", "Zoom in, out, reset"),
                    key("mod B", "Bookmark this page"),
                    key("mod A|mod C", "Select all, copy text"),
                    key("Y", "Copy the file"),
                ],
            },
            Section {
                title: "Video and audio",
                icon: "play",
                here: media,
                items: vec![
                    key("Space", "Play or pause"),
                    key("←|→", "Skip 10 seconds"),
                    key(",|.", "Slower or faster"),
                ],
            },
            Section {
                title: "Quizzes",
                icon: "clipboard-check",
                here: quiz,
                items: vec![
                    key("J|K|↓|↑", "Next or previous question"),
                    key("1 – 9", "Pick an answer"),
                    key("F", "Flag the question"),
                ],
            },
            Section {
                title: "Notes and flashcards",
                icon: "edit",
                here: false,
                items: vec![
                    key("mod S", "Save the note"),
                    key("Space|Enter", "Flip the card"),
                    key("→|G", "Got it"),
                    key("←|R", "Review again"),
                ],
            },
            Section {
                title: "Mouse",
                icon: "open",
                here: false,
                items: vec![
                    key("Right-click", "Actions for almost anything"),
                    key("Middle-click", "Open in the browser"),
                ],
            },
        ];
        if teaches || marking {
            sections.push(Section {
                title: "Marking",
                icon: "grade",
                here: marking,
                items: vec![
                    key("N", "Next unmarked submission"),
                    key("[|]", "Previous or next student"),
                    key("1 – 9", "Score the current criterion"),
                    key("C", "Find a saved comment"),
                    key("mod S", "Save feedback"),
                ],
            });
        }
        // Stable, so the rest keep their order.
        sections.sort_by_key(|s| !s.here);
        sections
    }

    pub fn help_modal(&self, viewport_w: f32) -> El {
        let p = palette();
        let query = self.help_edit.text.trim();
        let sections = self.shortcut_sections();
        let shown: Vec<(&Section, Vec<&Shortcut>)> = sections
            .iter()
            .map(|s| (s, s.items.iter().filter(|i| matches(s, i, query)).collect()))
            .filter(|(_, items): &(_, Vec<_>)| !items.is_empty())
            .collect();

        let body = if shown.is_empty() {
            col()
                .w_full()
                .py(56.0)
                .center()
                .child(caption(format!("No shortcuts match “{query}”")))
        } else {
            // Each card goes to the shorter column, counting its heading as a row and a half.
            let count = if viewport_w >= 760.0 { 2 } else { 1 };
            let mut columns: Vec<(f32, El)> = (0..count)
                .map(|_| (0.0, col().grow(1.0).w(0.0).min_w(0.0).gap(12.0)))
                .collect();
            for (section, items) in &shown {
                let target = (0..count)
                    .min_by(|&a, &b| columns[a].0.total_cmp(&columns[b].0))
                    .unwrap_or(0);
                let (height, column) = &mut columns[target];
                *height += items.len() as f32 + 1.5;
                *column = std::mem::replace(column, el()).child(section_card(section, items));
            }
            let mut body = row().w_full().gap(12.0).items_start();
            for (_, column) in columns {
                body = body.child(column);
            }
            body
        };

        let (rim_top, rim_bot) = ui::rim_colors();
        let card = col()
            .key("modal/help-card")
            .w_full()
            .max_w(860.0)
            // The height stays put while you type, so nothing jumps.
            .h_full()
            .max_h(700.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(
                row()
                    .w_full()
                    .h(54.0)
                    .pl(18.0)
                    .pr(10.0)
                    .gap(12.0)
                    .items_center()
                    .shrink_by(0.0)
                    .child(icon("search", 17.0, rgb(p.accent)).shrink_by(0.0))
                    .child(
                        text_input(&self.help_edit, font_ui(15.0, 400.0))
                            .key("help/search")
                            .label("Search keyboard shortcuts")
                            .single_line()
                            .grow(1.0)
                            .color(rgb(p.foreground))
                            .placeholder("Search keyboard shortcuts…", tint(p.foreground, 0x66))
                            .on_edit(|s: &mut RustZone| &mut s.help_edit),
                    )
                    .child(
                        icon_button("help/close", "close", "Close (Esc)")
                            .on_press_tx(|s: &mut RustZone, tx: &mut Tx| s.toggle_help(tx)),
                    ),
            )
            .child(h_divider())
            .child(
                col()
                    .key("scroll/help")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .padding(14.0)
                    .scroll(scroll_spec())
                    .scroll_edge_fade(16.0)
                    .child(body),
            );
        modal_backdrop("modal/help", |s| s.help_open = false, card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Key, KeyEvent};

    fn press(rt: &mut rune::Runtime<RustZone>, key: Key, at: f64) {
        let event = KeyEvent {
            key,
            mods: Default::default(),
        };
        rt.update(|s, tx| {
            let _ = s.on_key_preview(&event, tx) || s.on_key(&event, tx);
        });
        rt.frame(at);
    }

    fn home() -> rune::Runtime<RustZone> {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 900.), 1.);
        rt.update(|s, tx| {
            s.assignment = None;
            s.home();
            tx.instant();
        });
        rt.frame(0.);
        rt
    }

    #[test]
    fn question_mark_opens_and_closes_the_panel() {
        let mut rt = home();
        press(&mut rt, Key::Text("?".into()), 1.);
        assert!(rt.state.help_open);
        press(&mut rt, Key::Text("?".into()), 2.);
        assert!(!rt.state.help_open);
        press(&mut rt, Key::Text("?".into()), 3.);
        press(&mut rt, Key::Escape, 4.);
        assert!(!rt.state.help_open);
    }

    #[test]
    fn panel_keeps_page_shortcuts_from_acting_behind_it() {
        let mut rt = home();
        press(&mut rt, Key::Text("?".into()), 1.);
        rt.update(|_, tx| tx.blur());
        rt.frame(2.);
        press(&mut rt, Key::Text("2".into()), 3.);
        assert_eq!(rt.state.view, View::Courses);
        assert!(rt.state.help_open);
    }

    #[test]
    fn clicking_a_row_runs_it() {
        let mut rt = home();
        press(&mut rt, Key::Text("?".into()), 1.);
        rt.frame(2.);
        rt.click("help/item/Deadlines");
        assert_eq!(rt.state.view, View::Deadlines);
        assert!(!rt.state.help_open);
    }

    #[test]
    fn current_screen_leads_and_search_matches_keys_and_words() {
        let mut rt = home();
        assert_eq!(rt.state.shortcut_sections()[0].title, "Getting around");
        rt.update(|s, _| s.open_course_at(s.courses[0].clone(), CourseTab::Content));
        let sections = rt.state.shortcut_sections();
        assert_eq!(sections[0].title, "Course content");
        let found = |query: &str| {
            sections
                .iter()
                .flat_map(|s| s.items.iter().filter(move |i| matches(s, i, query)))
                .map(|i| i.label)
                .collect::<Vec<_>>()
        };
        let chord = format!("{}+k", ui::cmd_key());
        assert_eq!(found(&chord), ["Search or run anything"]);
        assert_eq!(found("flag QUIZ"), ["Flag the question"]);
        assert!(found("zzz").is_empty());
    }
}
