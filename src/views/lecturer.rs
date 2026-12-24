use crate::{
    CourseTab, RustZone,
    lecturer::Kind,
    lecturer_manage::ManageTab,
    motion,
    theme::palette,
    ui::{
        adaptive_backdrop_blur, button_icon, button_icon_accent, caption, divider_color,
        divider_subtle, font_ui, icon, icon_button, loading_state, modal_shadow, pill, r_lg, r_md,
        r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{
    Align, Color, Cursor, El, Key, KeyEvent, Side, TextEdit, Tx, col, el, row, text, text_input,
};

pub(super) fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Lesson => "book",
        Kind::Module => "folder",
        Kind::Quiz => "clipboard-check",
        Kind::Assignment => "file_text",
        Kind::Announcement => "bell",
    }
}

pub(super) fn kind_description(kind: Kind) -> &'static str {
    match kind {
        Kind::Lesson => "Lesson or reading with files",
        Kind::Module => "Organise topics into a unit",
        Kind::Quiz => "Questions, timing & attempts",
        Kind::Assignment => "Dropbox with due date & points",
        Kind::Announcement => "News post in Course Activity",
    }
}

pub(super) fn field_label(label: &str) -> El {
    text(label)
        .font(font_ui(12.0, 600.0))
        .color(rgb(palette().muted))
}

pub(super) fn input_field(
    key: &str,
    label: &str,
    edit: &TextEdit,
    placeholder: &str,
    multiline: bool,
    access: fn(&mut RustZone) -> &mut TextEdit,
) -> El {
    let p = palette();
    let mut input = text_input(edit, font_ui(13.5, 400.0).lh(22.0))
        .key(key)
        .label(if label.is_empty() { placeholder } else { label })
        .w_full()
        .color(rgb(p.foreground))
        .placeholder(placeholder, rgb(p.muted))
        .on_edit(access);
    if multiline {
        input = input.min_h(if matches!(label, "Instructions" | "Description") {
            160.0
        } else {
            260.0
        });
    } else {
        input = input.single_line();
    }
    let mut root = col().key(format!("{key}/field")).w_full().gap(6.0);
    if !label.is_empty() {
        root = root.child(field_label(label));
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

pub(super) fn section_card(key: impl Into<String>, title: &str, icon_name: &str, body: El) -> El {
    let p = palette();
    col()
        .key(key.into())
        .w_full()
        .padding(18.0)
        .gap(14.0)
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1.0, divider_subtle())
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(icon(icon_name, 14.5, rgb(p.accent)))
                .child(
                    text(title)
                        .font(font_ui(13.5, 600.0))
                        .color(rgb(p.foreground)),
                ),
        )
        .child(body)
}

pub(super) fn surface_card(key: impl Into<String>, body: El) -> El {
    let p = palette();
    el().key(key.into())
        .w_full()
        .padding(18.0)
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1.0, divider_subtle())
        .child(body)
}

pub(super) fn banner_error(message: &str) -> El {
    let p = palette();
    row()
        .w_full()
        .items_center()
        .gap(10.0)
        .px(14.0)
        .py(10.0)
        .radius(r_md())
        .continuous_corners()
        .fill(tint(p.red, 0x18))
        .border(1.0, tint(p.red, 0x55))
        .child(icon("help", 15.0, rgb(p.red)))
        .child(
            text(message)
                .font(font_ui(13.0, 500.0))
                .color(rgb(p.red))
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
}

pub(super) fn banner_info(message: &str) -> El {
    let p = palette();
    row()
        .w_full()
        .items_center()
        .gap(10.0)
        .px(14.0)
        .py(10.0)
        .radius(r_md())
        .continuous_corners()
        .fill(tint(p.green, 0x16))
        .border(1.0, tint(p.green, 0x48))
        .child(icon("check", 15.0, rgb(p.green)))
        .child(
            text(message)
                .font(font_ui(13.0, 500.0))
                .color(rgb(p.foreground))
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
}

pub(super) fn dropdown_trigger(
    key: impl Into<String>,
    icon_name: &str,
    value: impl Into<String>,
    open: bool,
    accent_icon: bool,
) -> El {
    let p = palette();
    motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .w_full()
            .min_h(38.0)
            .px(12.0)
            .py(8.0)
            .items_center()
            .gap(10.0)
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
            .hover_fill(tint(p.foreground, 0x10))
            .hover_border(if open {
                tint(p.accent, 0xaa)
            } else {
                tint(p.foreground, 0x2c)
            })
            .cursor(Cursor::Pointer)
            .child(icon(
                icon_name,
                14.5,
                rgb(if accent_icon || open {
                    p.accent
                } else {
                    p.muted
                }),
            ))
            .child(
                text(value.into())
                    .font(font_ui(13.0, 500.0))
                    .color(rgb(p.foreground))
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                icon("chevron", 12.5, rgb(p.muted))
                    .icon_rotation(if open {
                        -std::f32::consts::FRAC_PI_2
                    } else {
                        std::f32::consts::FRAC_PI_2
                    })
                    .motion(motion::snappy()),
            ),
    )
}

pub(super) fn compact_dropdown_trigger(
    key: impl Into<String>,
    icon_name: &str,
    label: impl Into<String>,
    open: bool,
) -> El {
    let p = palette();
    motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .h(36.0)
            .px(12.0)
            .items_center()
            .gap(8.0)
            .radius(r_md())
            .continuous_corners()
            .fill(if open {
                tint(p.accent, 0x1e)
            } else {
                rgb(p.raised)
            })
            .border(
                1.0,
                if open {
                    tint(p.accent, 0x77)
                } else {
                    divider_color()
                },
            )
            .hover_fill(tint(p.foreground, 0x14))
            .cursor(Cursor::Pointer)
            .child(icon(
                icon_name,
                14.5,
                rgb(if open { p.accent } else { p.foreground }),
            ))
            .child(
                text(label.into())
                    .font(font_ui(12.5, 500.0))
                    .color(rgb(p.foreground))
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                icon("chevron", 11.5, rgb(p.muted))
                    .icon_rotation(if open {
                        -std::f32::consts::FRAC_PI_2
                    } else {
                        std::f32::consts::FRAC_PI_2
                    })
                    .motion(motion::snappy()),
            ),
    )
}

pub(super) fn title_dropdown(
    key: impl Into<String>,
    icon_name: &str,
    label: impl Into<String>,
    open: bool,
) -> El {
    let p = palette();
    motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .h(38.0)
            .px(12.0)
            .items_center()
            .gap(10.0)
            .radius(r_md())
            .continuous_corners()
            .fill(if open {
                tint(p.accent, 0x1a)
            } else {
                rgb(p.panel)
            })
            .border(
                1.0,
                if open {
                    tint(p.accent, 0x88)
                } else {
                    divider_color()
                },
            )
            .hover_fill(if open {
                tint(p.accent, 0x24)
            } else {
                rgb(p.raised)
            })
            .hover_border(if open {
                tint(p.accent, 0xaa)
            } else {
                tint(p.foreground, 0x2c)
            })
            .press_fill(tint(p.foreground, 0x16))
            .cursor(Cursor::Pointer)
            .child(icon(icon_name, 16.5, rgb(p.accent)))
            .child(
                text(label.into())
                    .font(font_ui(15.5, 600.0))
                    .color(rgb(p.foreground))
                    .truncate(),
            )
            .child(
                icon(
                    "chevron",
                    13.0,
                    rgb(if open { p.accent } else { p.foreground }),
                )
                .icon_rotation(if open {
                    -std::f32::consts::FRAC_PI_2
                } else {
                    std::f32::consts::FRAC_PI_2
                })
                .motion(motion::snappy()),
            ),
    )
}

pub(super) fn header_badge(icon_name: &str) -> El {
    icon(icon_name, 18.0, rgb(palette().accent))
}

pub(super) fn breadcrumb_link(key: impl Into<String>, label: impl Into<String>) -> El {
    let p = palette();
    let label = label.into();
    motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .label(format!("Back to {label}"))
            .help(format!("Back to {label}"))
            .h(34.0)
            .px(8.0)
            .items_center()
            .radius(r_sm())
            .continuous_corners()
            .hover_fill(tint(p.foreground, 0x12))
            .press_fill(tint(p.foreground, 0x1c))
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .child(text(label).font(font_ui(13.5, 500.0)).color(rgb(p.muted))),
    )
}

pub(super) fn segmented_item(
    key: impl Into<String>,
    icon_name: &str,
    label: &str,
    active: bool,
) -> El {
    let p = palette();
    let fg = if active { rgb(p.accent) } else { rgb(p.muted) };
    motion::interactive(
        row()
            .key(key.into())
            .role("tab")
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center()
            .gap(7.0)
            .radius(r_sm())
            .continuous_corners()
            .fill(if active {
                tint(p.accent, 0x22)
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    tint(p.accent, 0x66)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active {
                tint(p.accent, 0x2a)
            } else {
                tint(p.foreground, 0x0c)
            })
            .motion(motion::snappy())
            .cursor(Cursor::Pointer)
            .child(icon(icon_name, 14.0, fg))
            .child(
                text(label)
                    .font(font_ui(12.5, if active { 600.0 } else { 500.0 }))
                    .color(fg)
                    .truncate(),
            ),
    )
}

pub(super) fn segmented_track(key: impl Into<String>, children: Vec<El>) -> El {
    let p = palette();
    let mut r = row()
        .key(key.into())
        .w_full()
        .padding(4.0)
        .gap(4.0)
        .items_center()
        .radius(r_md())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1.0, divider_subtle());
    for child in children {
        r = r.child(child);
    }
    r
}

pub(super) fn list_row_card(
    key: impl Into<String>,
    icon_name: &str,
    icon_color: u32,
    title: impl Into<String>,
    subtitle: Option<String>,
    badge: Option<El>,
) -> El {
    let p = palette();
    let mut info = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(title.into())
            .font(font_ui(13.5, 500.0))
            .color(rgb(p.foreground))
            .truncate(),
    );
    if let Some(sub) = subtitle
        && !sub.is_empty()
    {
        info = info.child(
            text(sub)
                .font(font_ui(11.5, 400.0))
                .color(rgb(p.muted))
                .truncate(),
        );
    }
    let mut r = motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .w_full()
            .px(14.0)
            .py(12.0)
            .items_center()
            .gap(12.0)
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .hover_fill(rgb(p.raised))
            .hover_border(tint(p.foreground, 0x26))
            .press_fill(tint(p.foreground, 0x16))
            .cursor(Cursor::Pointer)
            .child(
                el().size(34.0, 34.0)
                    .center()
                    .radius(r_sm())
                    .continuous_corners()
                    .fill(tint(icon_color, 0x1c))
                    .shrink_by(0.0)
                    .child(icon(icon_name, 16.0, rgb(icon_color))),
            )
            .child(info),
    );
    if let Some(b) = badge {
        r = r.child(b.shrink_by(0.0));
    }
    r.child(icon("chevron", 13.0, rgb(p.muted)))
}

fn popover_option(
    key: impl Into<String>,
    icon_name: &str,
    label: impl Into<String>,
    subtitle: Option<&str>,
    active: bool,
    indent: f32,
) -> El {
    let p = palette();
    let mut text_col = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(label.into())
            .font(font_ui(13.0, if active { 600.0 } else { 500.0 }))
            .color(if active {
                rgb(p.accent)
            } else {
                rgb(p.foreground)
            })
            .truncate(),
    );
    if let Some(sub) = subtitle
        && !sub.is_empty()
    {
        text_col = text_col.child(
            text(sub)
                .font(font_ui(11.0, 400.0))
                .color(rgb(p.muted))
                .truncate(),
        );
    }
    motion::interactive(
        row()
            .key(key.into())
            .role("menuitem")
            .focusable(true)
            .w_full()
            .pl(10.0 + indent)
            .pr(10.0)
            .py(if subtitle.is_some() { 9.0 } else { 8.0 })
            .items_center()
            .gap(10.0)
            .radius(r_sm())
            .continuous_corners()
            .fill(if active {
                tint(p.accent, 0x1c)
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(if active {
                tint(p.accent, 0x26)
            } else {
                tint(p.foreground, 0x10)
            })
            .focus_highlight(tint(p.accent, 0x28))
            .cursor(Cursor::Pointer)
            .child(icon(
                icon_name,
                15.0,
                rgb(if active { p.accent } else { p.muted }),
            ))
            .child(text_col)
            .child(if active {
                icon("check", 14.0, rgb(p.accent))
            } else {
                el().size(14.0, 14.0)
            }),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn anchored_popover(
    anchor_key: &str,
    menu_key: &str,
    label: &str,
    side: Side,
    align: Align,
    width: f32,
    items: El,
    on_close: fn(&mut RustZone),
) -> El {
    let p = palette();
    let menu = adaptive_backdrop_blur(
        col()
            .key(menu_key)
            .role("menu")
            .label(label)
            .w(width)
            .min_h(0.0)
            .max_h(440.0)
            .padding(6.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg()),
        22.0,
    )
    .fill(rgb(p.panel))
    .border(1.0, tint(p.foreground, 0x20))
    .box_shadow(modal_shadow())
    .anchored_fit(anchor_key, side, align, 8.0)
    .modal(true, on_close)
    .child(items);

    el().key(format!("{menu_key}/backdrop"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(menu)
}

fn close_all_lecturer_popovers(s: &mut RustZone) {
    s.lecturer.teach_menu_open = false;
    s.lecturer.show_drafts = false;
    s.lecturer.show_modules = false;
    s.lecturer.active_dropdown = None;
}

impl RustZone {
    pub fn lecturer_popover_layer(&self) -> Option<El> {
        if !self
            .course
            .as_ref()
            .is_some_and(|c| self.has_teaching_access(c.id))
            || self.palette_open
            || self.settings_modal
            || self.cookie_modal
            || self.help_open
        {
            return None;
        }
        if self.lecturer.teach_menu_open {
            return Some(self.teach_nav_popover());
        }
        if self.lecturer.show_drafts {
            return Some(self.drafts_popover());
        }
        if self.lecturer.show_modules {
            return Some(self.modules_popover());
        }
        if let Some(popover) = self.quiz_settings_popover() {
            return Some(popover);
        }
        match self.lecturer.active_dropdown {
            Some("create/kind") => Some(self.create_kind_popover()),
            Some("create/visibility") => Some(self.create_visibility_popover()),
            Some("manage/category") => Some(self.manage_category_popover()),
            Some("manage/visibility") => Some(self.manage_visibility_popover()),
            Some("marking/folder") => Some(self.marking_folder_popover()),
            Some("marking/student") => Some(self.marking_student_popover()),
            Some("classlist/role") => Some(self.classlist_role_popover()),
            _ => None,
        }
    }

    fn teach_nav_popover(&self) -> El {
        let p = palette();
        let active_tab = match self.course_tab {
            CourseTab::Teaching(t) => Some(t),
            _ => None,
        };
        let entries = [
            (
                "cmnav/create",
                ManageTab::Create,
                "plus",
                "Create",
                "New lesson, quiz or assignment",
            ),
            (
                "cmnav/manage",
                ManageTab::Items,
                "settings",
                "Manage",
                "Edit items, dates & visibility",
            ),
            (
                "cmnav/marking",
                ManageTab::Marking,
                "clipboard-check",
                "Marking",
                "Grade submissions & feedback",
            ),
            (
                "cmnav/classlist",
                ManageTab::Classlist,
                "cap",
                "Classlist",
                "Enrolled students & staff",
            ),
            (
                "cmnav/at-risk",
                ManageTab::AtRisk,
                "eye",
                "At risk",
                "Missing work & low marks",
            ),
        ];
        let mut items = col().key("cmnav/teach-menu/items").w_full().gap(2.0).child(
            el().px(10.0).pt(4.0).pb(6.0).child(
                text("TEACHING")
                    .font(font_ui(10.5, 700.0))
                    .color(rgb(p.muted)),
            ),
        );
        for (key, tab, ic, label, desc) in entries {
            let is_active = active_tab == Some(tab);
            items = items.child(
                popover_option(key, ic, label, Some(desc), is_active, 0.0).on_press(
                    move |s: &mut RustZone| {
                        s.lecturer.teach_menu_open = false;
                        s.set_course_tab(CourseTab::Teaching(tab));
                    },
                ),
            );
        }
        let menu = adaptive_backdrop_blur(
            col()
                .key("cmnav/teach-menu")
                .role("menu")
                .label("Teaching tools")
                .w(292.0)
                .min_h(0.0)
                .padding(6.0)
                .radius(r_lg())
                .continuous_corners(),
            24.0,
        )
        .fill(rgb(p.panel))
        .border(1.0, tint(p.foreground, 0x22))
        .box_shadow(modal_shadow())
        .anchored_fit("cmnav/teach", Side::Top, Align::End, 10.0)
        .modal(true, |s: &mut RustZone| s.lecturer.teach_menu_open = false)
        .key_layer(|s: &mut RustZone, ev, tx| s.teach_menu_key(ev, tx))
        .child(items);

        el().key("cmnav/teach-menu/backdrop")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(menu)
    }

    fn teach_menu_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.lecturer.teach_menu_open {
            return false;
        }
        let tabs = [
            ManageTab::Create,
            ManageTab::Items,
            ManageTab::Marking,
            ManageTab::Classlist,
            ManageTab::AtRisk,
        ];
        let keys = [
            "cmnav/create",
            "cmnav/manage",
            "cmnav/marking",
            "cmnav/classlist",
            "cmnav/at-risk",
        ];
        let count = tabs.len();
        let current = self.lecturer.teach_menu_selected.min(count - 1);
        let next = match event.key {
            Key::Escape => {
                self.lecturer.teach_menu_open = false;
                tx.focus("cmnav/teach", true);
                return true;
            }
            Key::Enter => {
                self.lecturer.teach_menu_open = false;
                self.set_course_tab(CourseTab::Teaching(tabs[current]));
                return true;
            }
            Key::Up => (current + count - 1) % count,
            Key::Down => (current + 1) % count,
            Key::Home => 0,
            Key::End => count - 1,
            Key::Tab => return false,
            _ => return true,
        };
        self.lecturer.teach_menu_selected = next;
        tx.focus(keys[next], true);
        true
    }

    fn drafts_popover(&self) -> El {
        let s = &self.lecturer;
        let mut items = col()
            .key("lecturer/drafts-list")
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(scroll_spec())
            .gap(2.0);
        if s.drafts.is_empty() {
            items = items.child(el().px(10.0).py(12.0).child(caption("No saved drafts yet")));
        } else {
            for (i, d) in s.drafts.iter().enumerate() {
                let title = if d.title.trim().is_empty() {
                    "Untitled draft"
                } else {
                    d.title.as_str()
                };
                items = items.child(
                    popover_option(
                        format!("lecturer/draft/{i}"),
                        kind_icon(d.kind),
                        title,
                        Some(d.kind.label()),
                        s.selected == Some(i),
                        0.0,
                    )
                    .on_press(move |s: &mut RustZone| {
                        s.lecturer.edit(i);
                        s.lecturer.show_drafts = false;
                    }),
                );
            }
        }
        items = items
            .child(el().w_full().h(1.0).my(4.0).fill(divider_subtle()))
            .child(
                popover_option("lecturer/new", "plus", "New blank draft", None, false, 0.0)
                    .on_press(|s: &mut RustZone| {
                        s.lecturer.new_draft();
                        s.lecturer.show_drafts = false;
                    }),
            );
        anchored_popover(
            "lecturer/drafts-toggle",
            "lecturer/drafts-menu",
            "Saved drafts",
            Side::Bottom,
            Align::End,
            280.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn modules_popover(&self) -> El {
        let s = &self.lecturer;
        let toc = self.content_cache.get(&s.course_id).or(self.toc.as_ref());
        let mut items = col()
            .key("lecturer/module-options")
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(scroll_spec())
            .gap(2.0);
        if s.kind == Kind::Module {
            items = items.child(
                popover_option(
                    "lecturer/module-root",
                    "layers",
                    "Course root",
                    Some("Top-level module"),
                    s.module_id.is_none(),
                    0.0,
                )
                .on_press(|s: &mut RustZone| {
                    s.lecturer.module_id = None;
                    s.lecturer.show_modules = false;
                }),
            );
        }
        if let Some(toc) = toc {
            append_module_options(&mut items, &toc.modules, s.module_id, 0);
        } else {
            items = items.child(el().px(10.0).py(12.0).child(caption("Loading modules…")));
        }
        anchored_popover(
            "lecturer/modules-toggle",
            "lecturer/modules-menu",
            "Choose module",
            Side::Bottom,
            Align::Start,
            300.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn create_kind_popover(&self) -> El {
        let s = &self.lecturer;
        let mut items = col().w_full().gap(2.0);
        for kind in Kind::ALL {
            items = items.child(
                popover_option(
                    format!("lecturer/kind/{}", kind.label()),
                    kind_icon(kind),
                    kind.label(),
                    Some(kind_description(kind)),
                    s.kind == kind,
                    0.0,
                )
                .on_press(move |s: &mut RustZone| {
                    s.lecturer.active_dropdown = None;
                    if !matches!(kind, Kind::Module | Kind::Lesson | Kind::Announcement)
                        && !s.lecturer.resources.is_empty()
                    {
                        s.lecturer.error =
                            Some("Remove the attachments before switching to this type.".into());
                        return;
                    }
                    s.lecturer.kind = kind;
                    if !matches!(kind, Kind::Lesson | Kind::Module) {
                        s.lecturer.hidden = false;
                    }
                }),
            );
        }
        anchored_popover(
            "lecturer/kind-dropdown",
            "lecturer/kind-menu",
            "Item type",
            Side::Bottom,
            Align::Start,
            290.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn manage_category_popover(&self) -> El {
        let m = &self.lecturer.manage;
        let mut items = col().w_full().gap(2.0);
        for (kind, label) in [
            (Kind::Module, "Content"),
            (Kind::Assignment, "Assignments"),
            (Kind::Quiz, "Quizzes"),
            (Kind::Announcement, "News"),
        ] {
            if self.course_tab == CourseTab::Content && kind == Kind::Module {
                continue;
            }
            items = items.child(
                popover_option(
                    format!("lecturer/manage/list/{kind:?}"),
                    kind_icon(kind),
                    label,
                    None,
                    m.list_kind == kind,
                    0.0,
                )
                .on_press(move |s: &mut RustZone| {
                    s.lecturer.active_dropdown = None;
                    s.load_lecturer_items(kind);
                }),
            );
        }
        anchored_popover(
            "lecturer/manage/category",
            "lecturer/manage/category-menu",
            "Category",
            Side::Bottom,
            Align::Start,
            220.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn create_visibility_popover(&self) -> El {
        let hidden = self.lecturer.hidden;
        let items = col()
            .w_full()
            .gap(2.0)
            .child(
                popover_option(
                    "lecturer/create-vis/visible",
                    "eye",
                    "Visible to students",
                    Some("Shown right after publishing"),
                    !hidden,
                    0.0,
                )
                .on_press(|s: &mut RustZone| {
                    s.lecturer.hidden = false;
                    s.lecturer.active_dropdown = None;
                }),
            )
            .child(
                popover_option(
                    "lecturer/create-vis/hidden",
                    "eye-off",
                    "Hidden from students",
                    Some("Only teaching staff can see it"),
                    hidden,
                    0.0,
                )
                .on_press(|s: &mut RustZone| {
                    s.lecturer.hidden = true;
                    s.lecturer.active_dropdown = None;
                }),
            );
        anchored_popover(
            "lecturer/create-visibility",
            "lecturer/create-vis-menu",
            "Visibility",
            Side::Bottom,
            Align::Start,
            280.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn manage_visibility_popover(&self) -> El {
        let hidden = self.lecturer.manage.hidden;
        let items = col()
            .w_full()
            .gap(2.0)
            .child(
                popover_option(
                    "lecturer/manage-vis/visible",
                    "eye",
                    "Visible to students",
                    Some("Shown in the course for students"),
                    !hidden,
                    0.0,
                )
                .on_press(|s: &mut RustZone| {
                    s.lecturer.manage.hidden = false;
                    s.lecturer.active_dropdown = None;
                }),
            )
            .child(
                popover_option(
                    "lecturer/manage-vis/hidden",
                    "eye-off",
                    "Hidden from students",
                    Some("Kept hidden from student views"),
                    hidden,
                    0.0,
                )
                .on_press(|s: &mut RustZone| {
                    s.lecturer.manage.hidden = true;
                    s.lecturer.active_dropdown = None;
                }),
            );
        anchored_popover(
            "lecturer/manage/visibility",
            "lecturer/manage-vis-menu",
            "Visibility",
            Side::Bottom,
            Align::Start,
            280.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn marking_folder_popover(&self) -> El {
        let m = &self.lecturer.manage;
        let current_id = m.folder.as_ref().map(|f| f.id);
        let mut items = col()
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(scroll_spec())
            .gap(2.0);
        for folder in &m.folders {
            let id = folder.id;
            items = items.child(
                popover_option(
                    format!("lecturer/marking/switch-folder/{id}"),
                    "file_text",
                    &folder.title,
                    None,
                    current_id == Some(id),
                    0.0,
                )
                .on_press(move |s: &mut RustZone| {
                    s.lecturer.active_dropdown = None;
                    if s.lecturer.manage.marking_dirty() {
                        s.lecturer.manage.error =
                            Some("Save or discard your feedback first.".into());
                        return;
                    }
                    s.load_marking_submissions(id);
                }),
            );
        }
        anchored_popover(
            "lecturer/marking/folder-picker",
            "lecturer/marking/folder-menu",
            "Switch assignment",
            Side::Bottom,
            Align::Start,
            300.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn marking_student_popover(&self) -> El {
        let m = &self.lecturer.manage;
        let current = m.selected_entry;
        let mut items = col()
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(scroll_spec())
            .gap(2.0);
        items = self.windowed_rows(
            items,
            "marking/students".into(),
            (0..m.entries.len()).collect(),
            40.,
            |_, i, _| format!("marking/student/{i}"),
            move |s, index, _| {
                let Some(entry) = s.lecturer.manage.entries.get(index) else {
                    return el();
                };
                let marked = entry.feedback["IsGraded"].as_bool() == Some(true);
                popover_option(
                    format!("lecturer/marking/switch-student/{index}"),
                    if marked { "check" } else { "file" },
                    &entry.name,
                    Some(if marked { "Marked" } else { "Needs review" }),
                    current == Some(index),
                    0.0,
                )
                .on_press(move |s: &mut RustZone| {
                    s.lecturer.active_dropdown = None;
                    s.lecturer.manage.select_entry(index);
                })
            },
        );
        anchored_popover(
            "lecturer/marking/student-picker",
            "lecturer/marking/student-menu",
            "Switch student",
            Side::Bottom,
            Align::Start,
            290.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    fn classlist_role_popover(&self) -> El {
        let m = &self.lecturer.manage;
        let mut roles: Vec<String> = Vec::new();
        for member in &m.members {
            if !member.role.is_empty() && !roles.iter().any(|r| r == &member.role) {
                roles.push(member.role.clone());
            }
        }
        roles.sort();
        let mut items = col()
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(scroll_spec())
            .gap(2.0)
            .child(
                popover_option(
                    "lecturer/classlist/role/all",
                    "cap",
                    "All roles",
                    None,
                    m.role_filter.is_none(),
                    0.0,
                )
                .on_press(|s: &mut RustZone| {
                    s.lecturer.manage.role_filter = None;
                    s.lecturer.active_dropdown = None;
                }),
            );
        for role in roles {
            let active = m.role_filter.as_deref() == Some(role.as_str());
            let r = role.clone();
            items = items.child(
                popover_option(
                    format!("lecturer/classlist/role/{role}"),
                    "cap",
                    &role,
                    None,
                    active,
                    0.0,
                )
                .on_press(move |s: &mut RustZone| {
                    s.lecturer.manage.role_filter = Some(r.clone());
                    s.lecturer.active_dropdown = None;
                }),
            );
        }
        anchored_popover(
            "lecturer/classlist/role-filter",
            "lecturer/classlist/role-menu",
            "Filter by role",
            Side::Bottom,
            Align::End,
            220.0,
            items,
            close_all_lecturer_popovers,
        )
    }

    pub fn lecturer_page(&self, viewport_w: f32) -> El {
        if self.lecturer.manage.tab != ManageTab::Create {
            return self.lecturer_management_page(viewport_w);
        }
        let p = palette();
        let s = &self.lecturer;
        let contextual = self.course_tab == CourseTab::Content;
        let wide = viewport_w >= 860.0;
        let compact_actions = viewport_w < 680.0;

        if s.publishing {
            let header = self.simple_header("Create", "plus", None, viewport_w);
            return self.lecturer_shell(
                header,
                loading_state("lecturer/publishing", "Publishing to LearningZone…"),
                None,
                viewport_w,
            );
        }

        if let Some(receipt) = &s.receipt {
            let url = receipt.url.clone();
            let mut receipt_card = col()
                .w_full()
                .items_center()
                .gap(14.0)
                .py(28.0)
                .px(20.0)
                .child(
                    el().size(52.0, 52.0)
                        .center()
                        .radius(26.0)
                        .fill(tint(
                            if receipt.complete { p.green } else { p.accent },
                            0x20,
                        ))
                        .border(
                            1.0,
                            tint(if receipt.complete { p.green } else { p.accent }, 0x55),
                        )
                        .child(icon(
                            if receipt.complete { "check" } else { "help" },
                            24.0,
                            rgb(if receipt.complete { p.green } else { p.accent }),
                        )),
                )
                .child(
                    text(if receipt.complete {
                        "Published successfully"
                    } else {
                        "Published with follow-up"
                    })
                    .font(font_ui(17.0, 600.0))
                    .color(rgb(p.foreground)),
                )
                .child(
                    text(&receipt.message)
                        .font(font_ui(13.0, 400.0))
                        .color(rgb(p.muted))
                        .align(Align::Center)
                        .wrap()
                        .max_w(460.0),
                );
            let mut actions = row().gap(8.0).flex_wrap().justify_center();
            if s.kind == Kind::Assignment {
                let id = receipt.id;
                let name = s.title.text.clone();
                actions = actions.child(
                    button_icon("lecturer/brief", "paperclip", "Attach brief in Brightspace")
                        .on_press(move |s: &mut RustZone| s.brief_window(id, &name)),
                );
            }
            actions = actions
                .child(
                    button_icon("lecturer/new", "plus", "Create another")
                        .on_press(|s: &mut RustZone| s.lecturer.new_draft()),
                )
                .child(
                    button_icon_accent(
                        "lecturer/open-published",
                        "external",
                        "Open in LearningZone",
                    )
                    .on_press(move |s: &mut RustZone| s.open_url(&url)),
                );
            receipt_card = receipt_card.child(actions);
            let header = self.simple_header("Create", "plus", None, viewport_w);
            return self.lecturer_shell(
                header,
                surface_card("lecturer/receipt-card", receipt_card),
                None,
                viewport_w,
            );
        }

        // Single unified header: Left = New [Type ⌄], Right = [Drafts ⌄] [Save draft] [Publish]
        let mut header_left = row().items_center().gap(10.0).grow(1.0).min_w(0.0);
        if contextual {
            header_left = header_left
                .child(
                    breadcrumb_link("content/editor/back", "Content")
                        .on_press(|s: &mut RustZone| s.return_to_content()),
                )
                .child(icon("chevron", 12.0, rgb(p.muted)))
                .child(
                    text(format!("New {}", s.kind.label().to_lowercase()))
                        .font(font_ui(17.0, 600.0))
                        .color(rgb(p.foreground))
                        .truncate(),
                );
        } else {
            header_left = header_left.child(
                title_dropdown(
                    "lecturer/kind-dropdown",
                    kind_icon(s.kind),
                    format!("New {}", s.kind.label().to_lowercase()),
                    s.active_dropdown == Some("create/kind"),
                )
                .on_press(|s: &mut RustZone| {
                    s.lecturer.show_drafts = false;
                    s.lecturer.show_modules = false;
                    s.lecturer.active_dropdown =
                        if s.lecturer.active_dropdown == Some("create/kind") {
                            None
                        } else {
                            Some("create/kind")
                        };
                }),
            );
        }
        if s.dirty() && viewport_w >= 760.0 {
            header_left = header_left.child(pill("Unsaved", p.accent));
        }

        let publish_label = if s.kind == Kind::Quiz {
            "Publish"
        } else if s.hidden {
            "Create hidden"
        } else {
            "Publish"
        };
        let publish_icon = if s.kind != Kind::Quiz && s.hidden {
            "eye-off"
        } else {
            "upload"
        };

        let mut header_right = row().items_center().gap(8.0).shrink_by(0.0).child(
            compact_dropdown_trigger(
                "lecturer/drafts-toggle",
                "folder",
                if compact_actions {
                    format!("{}", s.drafts.len())
                } else {
                    format!("Drafts ({})", s.drafts.len())
                },
                s.show_drafts,
            )
            .on_press(|s: &mut RustZone| {
                s.lecturer.show_modules = false;
                s.lecturer.active_dropdown = None;
                s.lecturer.show_drafts = !s.lecturer.show_drafts;
            }),
        );

        let mut mobile_footer = None;
        if s.loaded {
            if compact_actions {
                mobile_footer = Some(
                    row()
                        .w_full()
                        .items_center()
                        .gap(8.0)
                        .child(
                            button_icon("lecturer/save", "save", "Save draft")
                                .grow(1.0)
                                .center()
                                .h(38.0)
                                .on_press(|s: &mut RustZone| s.save_lecturer_draft()),
                        )
                        .child(
                            button_icon_accent("lecturer/publish", publish_icon, publish_label)
                                .grow(1.0)
                                .center()
                                .h(38.0)
                                .on_press(|s: &mut RustZone| s.publish_lecturer_item()),
                        ),
                );
            } else {
                header_right = header_right
                    .child(
                        button_icon("lecturer/save", "save", "Save draft")
                            .h(36.0)
                            .on_press(|s: &mut RustZone| s.save_lecturer_draft()),
                    )
                    .child(
                        button_icon_accent("lecturer/publish", publish_icon, publish_label)
                            .h(36.0)
                            .on_press(|s: &mut RustZone| s.publish_lecturer_item()),
                    );
            }
        }

        let header = row()
            .key("lecturer/heading")
            .w_full()
            .items_center()
            .justify_between()
            .gap(12.0)
            .child(header_left)
            .child(header_right);

        let mut content = col().w_full().gap(16.0);
        if let Some(error) = &s.error {
            content = content.child(banner_error(error));
        }

        if s.kind == Kind::Quiz {
            content = content.child(self.author_quiz_view(viewport_w));
            return self.lecturer_shell(header, content, mobile_footer, viewport_w);
        }

        let main_card = surface_card(
            "lecturer/create-details",
            col()
                .w_full()
                .gap(14.0)
                .child(input_field(
                    "lecturer/title",
                    "Title",
                    &s.title,
                    "Untitled",
                    false,
                    |s| &mut s.lecturer.title,
                ))
                .child(input_field(
                    "lecturer/body",
                    match s.kind {
                        Kind::Module => "Description",
                        Kind::Assignment | Kind::Quiz => "Instructions",
                        Kind::Announcement => "Message",
                        _ => "Content",
                    },
                    &s.body,
                    s.kind.prompt(),
                    true,
                    |s| &mut s.lecturer.body,
                )),
        );

        let mut side_fields = col().w_full().gap(14.0);
        if matches!(s.kind, Kind::Lesson | Kind::Module) {
            let toc = self.content_cache.get(&s.course_id).or(self.toc.as_ref());
            let selected = toc
                .and_then(|t| {
                    s.module_id
                        .and_then(|id| t.modules.iter().find_map(|m| m.find(id)))
                })
                .map(|m| m.title.as_str())
                .unwrap_or(if s.kind == Kind::Module {
                    "Course root"
                } else {
                    "Choose a module"
                });
            side_fields = side_fields
                .child(
                    col()
                        .key("lecturer/module-picker")
                        .w_full()
                        .gap(6.0)
                        .child(field_label(if s.kind == Kind::Module {
                            "Parent module"
                        } else {
                            "Module"
                        }))
                        .child(
                            dropdown_trigger(
                                "lecturer/modules-toggle",
                                "folder",
                                selected,
                                s.show_modules,
                                s.module_id.is_some(),
                            )
                            .on_press(|s: &mut RustZone| {
                                s.lecturer.show_drafts = false;
                                s.lecturer.active_dropdown = None;
                                s.lecturer.show_modules = !s.lecturer.show_modules;
                            }),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(field_label("Visibility"))
                        .child(
                            dropdown_trigger(
                                "lecturer/create-visibility",
                                if s.hidden { "eye-off" } else { "eye" },
                                if s.hidden {
                                    "Hidden from students"
                                } else {
                                    "Visible to students"
                                },
                                s.active_dropdown == Some("create/visibility"),
                                !s.hidden,
                            )
                            .on_press(|s: &mut RustZone| {
                                s.lecturer.show_drafts = false;
                                s.lecturer.show_modules = false;
                                s.lecturer.active_dropdown =
                                    if s.lecturer.active_dropdown == Some("create/visibility") {
                                        None
                                    } else {
                                        Some("create/visibility")
                                    };
                            }),
                        ),
                );
        }

        if s.kind == Kind::Assignment {
            side_fields = side_fields
                .child(input_field(
                    "lecturer/points",
                    "Points",
                    &s.points,
                    "100",
                    false,
                    |s| &mut s.lecturer.points,
                ))
                .child(self.author_due_controls());
        }

        if matches!(s.kind, Kind::Lesson | Kind::Module | Kind::Announcement) {
            if matches!(s.kind, Kind::Lesson | Kind::Module) {
                side_fields = side_fields.child(el().w_full().h(1.0).fill(divider_subtle()));
            }
            side_fields = side_fields
                .child(field_label("Attachments"))
                .child(self.composer_resource_panel());
        }

        let side_card = section_card(
            "lecturer/create-settings",
            match s.kind {
                Kind::Assignment => "Submission & dates",
                Kind::Announcement => "Attachments",
                _ => "Settings & files",
            },
            if s.kind == Kind::Announcement {
                "paperclip"
            } else {
                "settings"
            },
            side_fields,
        );

        if wide {
            let avail_w = (viewport_w - 64.0 - 20.0).max(560.0);
            let (left_w, _right_w, splitter) = crate::layout::two_pane_horizontal_splitter(
                "split/lecturer-composer",
                crate::layout::SplitterStyle::Gap,
                avail_w,
                self.state.lecturer_split,
                0.68,
                320.0,
                240.0,
                |s| s.state.lecturer_split,
                |s, r| s.state.lecturer_split = r,
            );
            content = content.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_stretch()
                    .child(main_card.w(left_w.round()).shrink_by(0.0).min_w(0.0))
                    .child(splitter)
                    .child(side_card.grow(1.0).min_w(0.0)),
            );
        } else {
            content = content.child(main_card).child(side_card);
        }

        self.lecturer_shell(header, content, mobile_footer, viewport_w)
    }

    pub(super) fn attachment_drop_zone(&self, key: &str) -> El {
        let p = palette();
        motion::interactive(
            row()
                .key(key)
                .role("button")
                .label("Add attachments")
                .w_full()
                .items_center()
                .gap(10.0)
                .px(12.0)
                .py(11.0)
                .radius(r_md())
                .continuous_corners()
                .cursor(Cursor::Pointer)
                .fill(tint(
                    p.accent,
                    if self.lecturer.attachment_hover {
                        0x24
                    } else {
                        0x0c
                    },
                ))
                .hover_fill(tint(p.accent, 0x1a))
                .border(
                    1.0,
                    tint(
                        p.accent,
                        if self.lecturer.attachment_hover {
                            0x88
                        } else {
                            0x3a
                        },
                    ),
                )
                .child(icon("paperclip", 16.0, rgb(p.accent)))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text("Add files")
                                .font(font_ui(13.0, 600.0))
                                .color(rgb(p.foreground)),
                        )
                        .child(
                            caption(format!("Drop here or {}V", crate::platform::MOD_PREFIX))
                                .truncate(),
                        ),
                )
                .child(icon("upload", 14.0, rgb(p.accent)))
                .on_press_tx(|s: &mut RustZone, tx: &mut Tx| s.choose_lecturer_attachments(tx)),
        )
    }

    fn composer_resource_panel(&self) -> El {
        let p = palette();
        let mut panel = col()
            .key("lecturer/resources")
            .w_full()
            .gap(8.0)
            .child(self.attachment_drop_zone("lecturer/resource-drop"));
        for (index, path) in self.lecturer.resources.iter().enumerate() {
            panel = panel.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(7.0)
                    .radius(r_sm())
                    .fill(rgb(p.raised))
                    .border(1.0, divider_subtle())
                    .child(icon("file", 14.5, rgb(p.accent)))
                    .child(
                        text(path.file_name().unwrap_or_default().to_string_lossy())
                            .font(font_ui(12.5, 400.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        icon_button(
                            format!("lecturer/resource-remove/{index}"),
                            "close",
                            "Remove attachment",
                        )
                        .size(28.0, 28.0)
                        .on_press(move |s: &mut RustZone| {
                            if !s.lecturer.publishing && index < s.lecturer.resources.len() {
                                let path = s.lecturer.resources.remove(index);
                                if !s
                                    .lecturer
                                    .drafts
                                    .iter()
                                    .any(|d| d.resources.contains(&path))
                                {
                                    crate::lecturer_files::discard(path);
                                }
                            }
                        }),
                    ),
            );
        }
        panel
    }

    pub(super) fn simple_header(
        &self,
        title: &str,
        icon_name: &str,
        right: Option<El>,
        _viewport_w: f32,
    ) -> El {
        let p = palette();
        let in_content = self.course_tab == CourseTab::Content;
        let mut heading = row()
            .key("lecturer/heading")
            .w_full()
            .items_center()
            .gap(10.0);
        if in_content {
            heading = heading
                .child(
                    breadcrumb_link("content/editor/back", "Content")
                        .on_press(|s: &mut RustZone| s.return_to_content()),
                )
                .child(icon("chevron", 12.0, rgb(p.muted)));
        } else {
            heading = heading.child(header_badge(icon_name));
        }
        heading = heading.child(
            text(title)
                .font(font_ui(18.0, 600.0))
                .color(rgb(p.foreground))
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
        if let Some(r) = right {
            heading = heading.child(r);
        }
        heading
    }

    pub(super) fn lecturer_shell(
        &self,
        header: El,
        content: El,
        footer: Option<El>,
        viewport_w: f32,
    ) -> El {
        let mut page = col()
            .key(format!("lecturer/page/{:?}", self.lecturer.manage.tab))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .px(if viewport_w < 720.0 { 14.0 } else { 28.0 })
            .pt(18.0)
            .pb(88.0)
            .child(col().w_full().pb(14.0).child(header))
            .child(
                col()
                    .key("scroll/lecturer")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(scroll_spec())
                    .child(content),
            );
        if let Some(footer) = footer {
            page = page.child(
                col()
                    .key("lecturer/footer")
                    .w_full()
                    .pt(10.0)
                    .mt(8.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], divider_color())
                    .child(footer),
            );
        }
        page
    }

    pub(super) fn lecturer_page_frame(
        &self,
        title: &str,
        name: &str,
        content: El,
        footer: Option<El>,
        viewport_w: f32,
    ) -> El {
        let header = self.simple_header(title, name, None, viewport_w);
        self.lecturer_shell(header, content, footer, viewport_w)
    }
}

fn append_module_options(
    out: &mut El,
    modules: &[crate::api::Module],
    selected: Option<u64>,
    depth: usize,
) {
    let indent = (depth.min(4) as f32) * 14.0;
    for module in modules {
        let id = module.module_id;
        let item = popover_option(
            format!("lecturer/module/{id}"),
            if selected == Some(id) {
                "check"
            } else {
                "folder"
            },
            &module.title,
            None,
            selected == Some(id),
            indent,
        )
        .on_press(move |s: &mut RustZone| {
            s.lecturer.module_id = Some(id);
            s.lecturer.show_modules = false;
        });
        *out = std::mem::replace(out, col()).child(item);
        append_module_options(out, &module.modules, selected, depth + 1);
    }
}
