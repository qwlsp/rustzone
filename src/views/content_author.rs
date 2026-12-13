//! Lecturer actions live beside the content they affect.
use crate::{
    CourseTab, RustZone,
    lecturer::{ContentMode, Kind},
    lecturer_manage::ManageTab,
    theme::palette,
    ui::{
        button_icon, button_icon_accent, caption, divider_color, font_ui, icon, icon_button,
        modal_shadow, rgb, scroll_spec, tint,
    },
};
use rune::{Align, Cursor, El, Key, KeyEvent, Side, Tx, col, el, row, text};

impl RustZone {
    pub fn content_author_toolbar(&self) -> El {
        let p = palette();
        let mut root = col()
            .key("content/author-tools")
            .w_full()
            .gap(10.0)
            .pb(10.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(
                        button_icon_accent("content/add", "plus", "Add")
                            .child(
                                icon("chevron", 11.5, crate::ui::contrast_text(p.accent))
                                    .icon_rotation(if self.lecturer.content_add_open {
                                        -std::f32::consts::FRAC_PI_2
                                    } else {
                                        std::f32::consts::FRAC_PI_2
                                    }),
                            )
                            .on_press(|s: &mut RustZone| {
                                s.lecturer.content_add_open = !s.lecturer.content_add_open;
                                s.lecturer.content_add_selected = 0;
                            }),
                    )
                    .child(
                        icon_button(
                            "content/other-items",
                            "settings",
                            "Assignments, quizzes and announcements",
                        )
                        .on_press(|s: &mut RustZone| s.open_content_management(None)),
                    ),
            );
        if let Some(module) = self.module.and_then(|id| {
            self.toc
                .as_ref()
                .and_then(|toc| toc.modules.iter().find_map(|m| m.find(id)))
        }) {
            root = root.child(self.content_author_actions(
                Kind::Module,
                module.module_id,
                module.is_hidden,
            ));
        }
        if let Some(error) = &self.lecturer.manage.error {
            root = root.child(caption(error).color(rgb(p.red)).wrap());
        }
        if self.lecturer.manage.loading {
            root = root.child(caption(if self.lecturer.manage.pending_mutation {
                "Saving visibility…"
            } else {
                "Loading…"
            }));
        }
        root
    }

    fn content_add_choices(&self) -> Vec<Option<Kind>> {
        let mut items = Kind::ALL
            .into_iter()
            .filter(|kind| *kind != Kind::Lesson || self.module.is_some())
            .map(Some)
            .collect::<Vec<_>>();
        if self.module.is_some() {
            items.push(None);
        }
        items
    }

    pub fn content_add_menu(&self) -> Option<El> {
        if !self.lecturer.content_add_open
            || self.course_tab != CourseTab::Content
            || self.lecturer.content_mode != ContentMode::Browse
            || !self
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
        let p = palette();
        let mut items = col()
            .key("content/add-menu/items")
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(scroll_spec())
            .gap(2.0);
        for (index, kind) in self.content_add_choices().into_iter().enumerate() {
            let (key, name, label) = match kind {
                Some(kind) => (
                    format!("content/add/{kind:?}"),
                    super::lecturer::kind_icon(kind),
                    kind.label(),
                ),
                None => ("content/add/files".into(), "paperclip", "Files"),
            };
            items = items.child(
                row()
                    .key(key)
                    .role("menuitem")
                    .label(label)
                    .focusable(true)
                    .w_full()
                    .h(36.0)
                    .px(10.0)
                    .items_center()
                    .gap(10.0)
                    .radius(6.0)
                    .fill(if index == self.lecturer.content_add_selected {
                        tint(p.accent, 0x16)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(tint(p.accent, 0x20))
                    .focus_highlight(tint(p.accent, 0x28))
                    .cursor(Cursor::Pointer)
                    .child(icon(name, 16.0, rgb(p.accent)))
                    .child(
                        text(label)
                            .font(font_ui(13.0, 500.0))
                            .color(rgb(p.foreground)),
                    )
                    .on_press_tx(move |s: &mut RustZone, tx: &mut Tx| {
                        s.choose_content_add(index, tx)
                    }),
            );
        }
        let menu = col()
            .key("content/add-menu")
            .role("menu")
            .label("Add to course")
            .w(224.0)
            .min_h(0.0)
            .padding(6.0)
            .fill(rgb(p.panel))
            .border(1.0, divider_color())
            .radius(10.0)
            .box_shadow(modal_shadow())
            .anchored_fit("content/add", Side::Bottom, Align::Start, 6.0)
            .modal(true, |s: &mut RustZone| s.lecturer.content_add_open = false)
            .key_layer(|s: &mut RustZone, ev, tx| s.content_add_key(ev, tx))
            .child(items);
        Some(
            el().key("content/add-menu/backdrop")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .child(menu),
        )
    }

    fn choose_content_add(&mut self, index: usize, tx: &mut Tx) {
        let Some(choice) = self.content_add_choices().get(index).copied() else {
            return;
        };
        self.lecturer.content_add_open = false;
        if let Some(kind) = choice {
            self.create_from_content(kind);
        } else {
            self.pick_content_files(tx);
        }
    }

    pub fn content_add_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.lecturer.content_add_open {
            return false;
        }
        if self.course_tab != CourseTab::Content
            || self.lecturer.content_mode != ContentMode::Browse
        {
            self.lecturer.content_add_open = false;
            return false;
        }
        let choices = self.content_add_choices();
        let count = choices.len();
        let current = tx
            .focused()
            .and_then(|key| {
                choices.iter().position(|kind| {
                    key == match kind {
                        Some(kind) => format!("content/add/{kind:?}"),
                        None => "content/add/files".into(),
                    }
                })
            })
            .unwrap_or(self.lecturer.content_add_selected)
            .min(count - 1);
        let next = match event.key {
            Key::Escape => {
                self.lecturer.content_add_open = false;
                tx.focus("content/add", true);
                return true;
            }
            Key::Enter => {
                self.choose_content_add(current, tx);
                return true;
            }
            Key::Up => (current + count - 1) % count,
            Key::Down => (current + 1) % count,
            Key::Home => 0,
            Key::End => count - 1,
            Key::Tab => return false,
            _ => return true,
        };
        self.lecturer.content_add_selected = next;
        let key = match choices[next] {
            Some(kind) => format!("content/add/{kind:?}"),
            None => "content/add/files".into(),
        };
        tx.focus(&key, true);
        tx.scroll_into_view(key);
        true
    }

    pub fn content_author_actions(&self, kind: Kind, id: u64, hidden: bool) -> El {
        let p = palette();
        if !self
            .course
            .as_ref()
            .is_some_and(|c| self.has_teaching_access(c.id))
        {
            return el();
        }
        row()
            .key(format!("content/actions/{kind:?}/{id}"))
            .items_center()
            .gap(4.0)
            .child(if hidden {
                crate::ui::pill("Hidden", p.muted)
            } else {
                el()
            })
            .child(
                icon_button(
                    format!("content/visibility/{kind:?}/{id}"),
                    if hidden { "eye-off" } else { "eye" },
                    if hidden {
                        "Show to students"
                    } else {
                        "Hide from students"
                    },
                )
                .fill(if hidden {
                    tint(p.foreground, 0x08)
                } else {
                    tint(p.green, 0x12)
                })
                .on_press(move |s: &mut RustZone| s.set_content_visibility(kind, id, !hidden)),
            )
            .child(
                icon_button(format!("content/edit/{kind:?}/{id}"), "edit", "Edit item")
                    .on_press(move |s: &mut RustZone| s.open_content_management(Some((kind, id)))),
            )
    }

    pub fn content_upload_page(&self, viewport_w: f32) -> El {
        let p = palette();
        let mut list = col().w_full().gap(12.0);
        if let Some(module) = self.lecturer.content_upload_module.and_then(|id| {
            self.toc
                .as_ref()
                .and_then(|toc| toc.modules.iter().find_map(|m| m.find(id)))
        }) {
            list = list.child(caption(&module.title));
        }
        if let Some(error) = &self.lecturer.manage.error {
            list = list.child(caption(error).color(rgb(p.red)).wrap());
        }
        for (index, file) in self.lecturer.content_files.iter().enumerate() {
            let name = file.path.file_name().unwrap_or_default().to_string_lossy();
            let mut item = col()
                .key(format!("content/upload/file/{index}"))
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(6.0)
                .radius(crate::ui::r_md())
                .fill(rgb(p.panel))
                .border(1.0, divider_color())
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.0)
                        .child(crate::ui::icon(
                            if file.published.is_some() {
                                "check"
                            } else if file.error.is_some() {
                                "help"
                            } else {
                                "file"
                            },
                            17.0,
                            rgb(if file.published.is_some() {
                                p.green
                            } else {
                                p.accent
                            }),
                        ))
                        .child(
                            text(name)
                                .font(font_ui(13.0, 500.0))
                                .color(rgb(p.foreground))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(
                            icon_button(
                                format!("content/upload/remove/{index}"),
                                "close",
                                "Remove from list",
                            )
                            .on_press(move |s: &mut RustZone| {
                                if !s.lecturer.manage.loading
                                    && index < s.lecturer.content_files.len()
                                {
                                    crate::lecturer_files::discard(
                                        s.lecturer.content_files.remove(index).path,
                                    );
                                }
                            }),
                        ),
                );
            if let Some(error) = &file.error {
                item = item.child(caption(error).color(rgb(p.red)).wrap());
            }
            list = list.child(item);
        }
        list = list.child(self.attachment_drop_zone("content/upload/add"));
        let footer = row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(
                button_icon(
                    "content/upload/visibility",
                    if self.lecturer.content_upload_hidden {
                        "eye-off"
                    } else {
                        "eye"
                    },
                    if self.lecturer.content_upload_hidden {
                        "Hidden"
                    } else {
                        "Visible"
                    },
                )
                .on_press(|s: &mut RustZone| {
                    if !s.lecturer.manage.loading {
                        s.lecturer.content_upload_hidden = !s.lecturer.content_upload_hidden;
                    }
                }),
            )
            .child(
                button_icon_accent(
                    "content/upload/publish",
                    "upload",
                    if self.lecturer.manage.loading {
                        "Uploading…"
                    } else {
                        "Upload"
                    },
                )
                .on_press(|s: &mut RustZone| s.upload_content_files()),
            );
        self.lecturer_page_frame("Course files", "paperclip", list, Some(footer), viewport_w)
    }

    pub fn return_to_content(&mut self) {
        if self.lecturer.manage.loading || self.lecturer.publishing {
            return;
        }
        if self.lecturer.content_mode == ContentMode::Manage && self.lecturer.manage.dirty() {
            self.lecturer.manage.error = Some("Save or discard your changes first.".into());
            return;
        }
        let previous = self.lecturer.content_mode;
        self.lecturer.content_mode = if previous == ContentMode::Upload {
            self.lecturer.content_upload_back
        } else {
            ContentMode::Browse
        };
        if self.lecturer.content_mode == ContentMode::Create {
            self.lecturer.manage.tab = ManageTab::Create;
        }
        self.lecturer.manage.selected = None;
        self.lecturer.manage.error = None;
        self.lecturer.content_add_open = false;
        self.course_tab = CourseTab::Content;
    }

    pub fn open_content_management(&mut self, target: Option<(Kind, u64)>) {
        let Some(id) = self.course.as_ref().map(|c| c.id) else {
            return;
        };
        if !self.has_teaching_access(id) || self.lecturer.manage.loading || self.lecturer.publishing
        {
            return;
        }
        if self.lecturer.manage.dirty() {
            self.lecturer.manage.error = Some("Save or discard your changes first.".into());
            return;
        }
        if self.lecturer.course_id != id || !self.lecturer.loaded {
            self.open_lecturer_studio(id);
        }
        if self.lecturer.course_id != id {
            return;
        }
        self.lecturer.content_mode = ContentMode::Manage;
        self.lecturer.manage.tab = ManageTab::Items;
        self.lecturer.manage.selected = None;
        self.course_tab = CourseTab::Content;
        if let Some((kind, item_id)) = target {
            self.load_lecturer_detail(kind, item_id);
        } else {
            self.load_lecturer_items(Kind::Assignment);
        }
    }

    pub fn create_from_content(&mut self, kind: Kind) {
        let Some(id) = self.course.as_ref().map(|c| c.id) else {
            return;
        };
        if !self.has_teaching_access(id) || self.lecturer.manage.loading || self.lecturer.publishing
        {
            return;
        }
        if self.lecturer.course_id != id || !self.lecturer.loaded {
            self.open_lecturer_studio(id);
        }
        if self.lecturer.course_id != id {
            return;
        }
        if self.lecturer.dirty() {
            self.lecturer.manage.error =
                Some("Save the open draft in Create before starting another.".into());
            self.course_tab = CourseTab::Content;
            return;
        }
        self.lecturer.new_draft();
        self.lecturer.kind = kind;
        self.lecturer.hidden = matches!(kind, Kind::Module | Kind::Lesson);
        self.lecturer.module_id = self.module;
        self.lecturer.manage.tab = ManageTab::Create;
        self.lecturer.content_mode = ContentMode::Create;
        self.lecturer.content_add_open = false;
        self.course_tab = CourseTab::Content;
    }
}
