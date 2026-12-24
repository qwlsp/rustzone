use super::lecturer::{
    banner_error, banner_info, breadcrumb_link, compact_dropdown_trigger, dropdown_trigger,
    field_label, header_badge, input_field, kind_icon, list_row_card, section_card, surface_card,
    title_dropdown,
};
use crate::{
    CourseTab, RustZone,
    lecturer::Kind,
    lecturer_manage::ManageTab,
    theme::palette,
    ui::{
        button_icon, button_icon_accent, caption, divider_color, divider_subtle, font_ui, icon,
        icon_button, loading_state, pill, r_lg, r_md, r_sm, rgb, tint,
    },
};
use rune::{El, col, el, row, text, text_input};

fn category_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Module | Kind::Lesson => "Content",
        Kind::Assignment => "Assignments",
        Kind::Quiz => "Quizzes",
        Kind::Announcement => "News",
    }
}

impl RustZone {
    pub fn lecturer_management_page(&self, viewport_w: f32) -> El {
        let m = &self.lecturer.manage;
        let mut content = col().w_full().gap(16.0);
        if let Some(error) = &m.error {
            content = content.child(banner_error(error));
        }
        if let Some(message) = &m.message {
            content = content.child(banner_info(message));
        }
        let compact_actions = viewport_w < 720.0;
        let mut mobile_footer = None;

        let header = match m.tab {
            ManageTab::Items => self.manage_header(viewport_w, compact_actions, &mut mobile_footer),
            ManageTab::Marking => {
                if m.selected_entry.is_some() {
                    self.marking_student_toolbar(viewport_w, compact_actions, &mut mobile_footer)
                } else {
                    self.marking_list_toolbar(viewport_w)
                }
            }
            ManageTab::Classlist => self.classlist_header(viewport_w),
            ManageTab::AtRisk => self.at_risk_header(),
            ManageTab::Create => self.simple_header("Create", "plus", None, viewport_w),
        };

        if m.loading {
            content = content.child(loading_state(
                "lecturer/manage/loading",
                if m.pending_mutation {
                    "Saving changes…"
                } else {
                    "Loading…"
                },
            ));
        } else {
            content = content.child(match m.tab {
                ManageTab::Items => self.lecturer_items_panel(viewport_w),
                ManageTab::Marking => self.lecturer_marking_panel(viewport_w),
                ManageTab::Classlist => self.lecturer_classlist_panel(viewport_w),
                ManageTab::AtRisk => self.at_risk_panel(),
                ManageTab::Create => col(),
            });
        }

        self.lecturer_shell(header, content, mobile_footer, viewport_w)
    }

    fn manage_header(
        &self,
        _viewport_w: f32,
        compact_actions: bool,
        mobile_footer: &mut Option<El>,
    ) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        let in_content = self.course_tab == CourseTab::Content;

        if let Some(item) = &m.selected {
            let kind = item.kind;
            let id = item.id;
            let list_kind = m.list_kind;
            let mut left = row()
                .items_center()
                .gap(6.0)
                .grow(1.0)
                .min_w(0.0)
                .child(
                    breadcrumb_link(
                        "lecturer/manage/back",
                        if in_content { "Content" } else { "Manage" },
                    )
                    .on_press(move |s: &mut RustZone| {
                        if s.course_tab == CourseTab::Content {
                            s.return_to_content();
                        } else {
                            s.load_lecturer_items(list_kind);
                        }
                    }),
                )
                .child(icon("chevron", 12.0, rgb(p.muted)))
                .child(
                    text(&item.title)
                        .font(font_ui(17.0, 600.0))
                        .color(rgb(p.foreground))
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(pill(kind.label(), p.accent).shrink_by(0.0));

            let mut right = row().items_center().gap(8.0).shrink_by(0.0).child(
                icon_button("lecturer/manage/reload", "refresh", "Reload item").on_press(
                    move |s: &mut RustZone| {
                        s.discard_lecturer_changes();
                        s.load_lecturer_detail(kind, id);
                    },
                ),
            );

            if !m.loading {
                if compact_actions {
                    *mobile_footer = Some(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.0)
                            .child(
                                button_icon("lecturer/manage/discard", "close", "Discard")
                                    .grow(1.0)
                                    .center()
                                    .h(38.0)
                                    .on_press(|s: &mut RustZone| s.discard_lecturer_changes()),
                            )
                            .child(
                                button_icon_accent("lecturer/manage/save", "save", "Save changes")
                                    .grow(1.0)
                                    .center()
                                    .h(38.0)
                                    .on_press(|s: &mut RustZone| s.save_lecturer_changes()),
                            ),
                    );
                } else {
                    right = right
                        .child(
                            button_icon("lecturer/manage/discard", "close", "Discard")
                                .h(36.0)
                                .on_press(|s: &mut RustZone| s.discard_lecturer_changes()),
                        )
                        .child(
                            button_icon_accent("lecturer/manage/save", "save", "Save changes")
                                .h(36.0)
                                .on_press(|s: &mut RustZone| s.save_lecturer_changes()),
                        );
                }
            }
            left = left.min_w(0.0);
            return row()
                .key("lecturer/heading")
                .w_full()
                .items_center()
                .justify_between()
                .gap(10.0)
                .child(left)
                .child(right);
        }

        let mut left = row().items_center().gap(6.0).grow(1.0).min_w(0.0);
        if in_content {
            left = left
                .child(
                    breadcrumb_link("content/editor/back", "Content")
                        .on_press(|s: &mut RustZone| s.return_to_content()),
                )
                .child(icon("chevron", 12.0, rgb(p.muted)));
        }
        left = left.child(
            title_dropdown(
                "lecturer/manage/category",
                kind_icon(m.list_kind),
                category_label(m.list_kind),
                self.lecturer.active_dropdown == Some("manage/category"),
            )
            .on_press(|s: &mut RustZone| {
                s.lecturer.active_dropdown =
                    if s.lecturer.active_dropdown == Some("manage/category") {
                        None
                    } else {
                        Some("manage/category")
                    };
            }),
        );

        let list_kind = m.list_kind;
        row()
            .key("lecturer/heading")
            .w_full()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(left)
            .child(
                row()
                    .items_center()
                    .gap(8.0)
                    .shrink_by(0.0)
                    .child(pill(
                        format!(
                            "{} {}",
                            m.items.len(),
                            if m.items.len() == 1 { "item" } else { "items" }
                        ),
                        p.muted,
                    ))
                    .child(
                        icon_button("lecturer/manage/reload-list", "refresh", "Reload items")
                            .on_press(move |s: &mut RustZone| s.load_lecturer_items(list_kind)),
                    ),
            )
    }

    fn lecturer_items_panel(&self, viewport_w: f32) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        let wide = viewport_w >= 860.0;
        let mut root = col().w_full().gap(16.0);

        if let Some(item) = &m.selected {
            let kind = item.kind;
            let id = item.id;

            let main_card = surface_card(
                "lecturer/manage/details-card",
                col()
                    .w_full()
                    .gap(14.0)
                    .child(input_field(
                        "lecturer/manage/title",
                        "Title",
                        &m.title,
                        "Title",
                        false,
                        |s| &mut s.lecturer.manage.title,
                    ))
                    .child(input_field(
                        "lecturer/manage/body",
                        match kind {
                            Kind::Quiz | Kind::Assignment => "Instructions",
                            Kind::Announcement => "Announcement",
                            _ => "Description",
                        },
                        &m.body,
                        "Write here…",
                        true,
                        |s| &mut s.lecturer.manage.body,
                    )),
            );

            let mut main_col = col().grow(1.0).min_w(0.0).gap(16.0).child(main_card);

            if kind == Kind::Lesson
                && m.selected
                    .as_ref()
                    .is_some_and(|item| item.raw["TopicType"] == 1)
            {
                let file_body = if let Some(path) = &m.replacement {
                    col()
                        .w_full()
                        .gap(12.0)
                        .child(
                            caption(format!("Replace the lesson file with {}?", path.display()))
                                .wrap(),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .child(
                                    button_icon_accent(
                                        "manage/replace-confirm",
                                        "upload",
                                        "Replace file",
                                    )
                                    .grow(1.0)
                                    .center()
                                    .on_press(|s: &mut RustZone| s.replace_lesson()),
                                )
                                .child(
                                    button_icon("manage/replace-cancel", "close", "Cancel")
                                        .on_press(|s: &mut RustZone| {
                                            if let Some(path) = s.lecturer.manage.replacement.take()
                                            {
                                                crate::lecturer_files::discard(path);
                                            }
                                        }),
                                ),
                        )
                } else {
                    button_icon("manage/replace", "upload", "Choose replacement file")
                        .w_full()
                        .center()
                        .h(36.0)
                        .on_press_tx(|s: &mut RustZone, tx: &mut rune::Tx| s.choose_replacement(tx))
                };
                main_col = main_col.child(section_card(
                    "lecturer/manage/file-card",
                    "Lesson file",
                    "file",
                    file_body,
                ));
            }

            main_col = main_col.child(section_card(
                "lecturer/manage/conditions-card",
                "Release conditions",
                "lock",
                self.conditions_view(),
            ));

            let mut settings_fields = col()
                .w_full()
                .gap(12.0)
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(field_label("Visibility"))
                        .child(
                            dropdown_trigger(
                                "lecturer/manage/visibility",
                                if m.hidden { "eye-off" } else { "eye" },
                                if m.hidden {
                                    "Hidden from students"
                                } else {
                                    "Visible to students"
                                },
                                self.lecturer.active_dropdown == Some("manage/visibility"),
                                !m.hidden,
                            )
                            .on_press(|s: &mut RustZone| {
                                s.lecturer.active_dropdown =
                                    if s.lecturer.active_dropdown == Some("manage/visibility") {
                                        None
                                    } else {
                                        Some("manage/visibility")
                                    };
                            }),
                        ),
                )
                .child(input_field(
                    "lecturer/manage/start",
                    "Available from (UTC)",
                    &m.start,
                    "2026-12-01T09:00:00Z",
                    false,
                    |s| &mut s.lecturer.manage.start,
                ))
                .child(input_field(
                    "lecturer/manage/end",
                    "Available until (UTC)",
                    &m.end,
                    "2026-12-01T09:00:00Z",
                    false,
                    |s| &mut s.lecturer.manage.end,
                ));

            if kind != Kind::Announcement {
                settings_fields = settings_fields.child(input_field(
                    "lecturer/manage/due",
                    "Due date (UTC)",
                    &m.due,
                    "No due date",
                    false,
                    |s| &mut s.lecturer.manage.due,
                ));
            }
            if matches!(kind, Kind::Assignment | Kind::Quiz) {
                settings_fields = settings_fields.child(input_field(
                    "lecturer/manage/grade_item",
                    "Gradebook item ID",
                    &m.grade_item,
                    "Unlinked",
                    false,
                    |s| &mut s.lecturer.manage.grade_item,
                ));
            }

            let mut side_col = col().w_full().gap(16.0).child(section_card(
                "lecturer/manage/settings-card",
                "Availability & visibility",
                "calendar",
                settings_fields,
            ));

            if kind == Kind::Assignment {
                let name = item.title.clone();
                let actions_body = col()
                    .w_full()
                    .gap(8.0)
                    .child(
                        button_icon_accent(
                            "lecturer/manage/mark",
                            "clipboard-check",
                            "Review submissions",
                        )
                        .w_full()
                        .center()
                        .h(36.0)
                        .on_press(move |s: &mut RustZone| {
                            if s.lecturer.manage.dirty() {
                                s.lecturer.manage.error =
                                    Some("Save or discard your changes first.".into());
                                return;
                            }
                            s.course_tab = CourseTab::Teaching(ManageTab::Marking);
                            s.lecturer.manage.tab = ManageTab::Marking;
                            s.load_marking_submissions(id);
                        }),
                    )
                    .child(
                        button_icon(
                            "lecturer/manage/brief",
                            "paperclip",
                            "Attach brief in Brightspace",
                        )
                        .w_full()
                        .center()
                        .h(36.0)
                        .on_press(move |s: &mut RustZone| {
                            if s.lecturer.manage.dirty() {
                                s.lecturer.manage.error =
                                    Some("Save or discard your changes first.".into());
                            } else {
                                s.brief_window(id, &name);
                            }
                        }),
                    );
                side_col = side_col.child(section_card(
                    "lecturer/manage/actions-card",
                    "Quick actions",
                    "external",
                    actions_body,
                ));
            }

            if matches!(kind, Kind::Module | Kind::Lesson) {
                let order_body = row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        button_icon("manage/first", "sort", "Move to start")
                            .grow(1.0)
                            .center()
                            .h(36.0)
                            .on_press(|s: &mut RustZone| s.move_content(true)),
                    )
                    .child(
                        button_icon("manage/last", "sort", "Move to end")
                            .grow(1.0)
                            .center()
                            .h(36.0)
                            .on_press(|s: &mut RustZone| s.move_content(false)),
                    );
                side_col = side_col.child(section_card(
                    "lecturer/manage/order-card",
                    "Order in course",
                    "sort",
                    order_body,
                ));
            }

            let danger_body = if m.confirm_delete {
                col()
                    .w_full()
                    .gap(10.0)
                    .child(
                        caption(format!(
                            "Delete “{}”? {}",
                            item.title,
                            if kind == Kind::Module {
                                "This also removes its content structure."
                            } else if matches!(kind, Kind::Assignment | Kind::Quiz) {
                                "Submissions or attempts may be removed."
                            } else {
                                "This cannot be undone here."
                            }
                        ))
                        .wrap(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .child(
                                button_icon(
                                    "lecturer/manage/confirm-delete",
                                    "trash",
                                    "Confirm delete",
                                )
                                .grow(1.0)
                                .center()
                                .h(36.0)
                                .fill(tint(p.red, 0x24))
                                .border(1.0, tint(p.red, 0x66))
                                .on_press(|s: &mut RustZone| s.delete_lecturer_item()),
                            )
                            .child(
                                button_icon("lecturer/manage/cancel-delete", "close", "Cancel")
                                    .h(36.0)
                                    .on_press(|s: &mut RustZone| {
                                        s.lecturer.manage.confirm_delete = false
                                    }),
                            ),
                    )
            } else {
                button_icon("lecturer/manage/delete", "trash", "Delete item…")
                    .w_full()
                    .center()
                    .h(36.0)
                    .fill(tint(p.red, 0x14))
                    .border(1.0, tint(p.red, 0x44))
                    .on_press(|s: &mut RustZone| s.lecturer.manage.confirm_delete = true)
            };
            side_col = side_col.child(
                col()
                    .key("lecturer/manage/danger-card")
                    .w_full()
                    .padding(16.0)
                    .gap(10.0)
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(tint(p.red, 0x0a))
                    .border(1.0, tint(p.red, 0x33))
                    .child(
                        text("Danger zone")
                            .font(font_ui(13.0, 600.0))
                            .color(rgb(p.red)),
                    )
                    .child(danger_body),
            );

            if wide {
                let avail_w = (viewport_w - 64.0 - 20.0).max(560.0);
                let (left_w, _right_w, splitter) = crate::layout::two_pane_horizontal_splitter(
                    "split/lecturer-detail",
                    crate::layout::SplitterStyle::Gap,
                    avail_w,
                    self.state.lecturer_split,
                    0.68,
                    320.0,
                    240.0,
                    |s| s.state.lecturer_split,
                    |s, r| s.state.lecturer_split = r,
                );
                root = root.child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_stretch()
                        .child(main_col.w(left_w.round()).shrink_by(0.0).min_w(0.0))
                        .child(splitter)
                        .child(side_col.grow(1.0).min_w(0.0)),
                );
            } else {
                root = root.child(main_col).child(side_col);
            }
            return root;
        }

        if m.items.is_empty() {
            root = root.child(surface_card(
                "lecturer/manage/empty",
                col()
                    .w_full()
                    .items_center()
                    .py(28.0)
                    .gap(8.0)
                    .child(icon(kind_icon(m.list_kind), 24.0, rgb(p.muted)))
                    .child(caption("No items in this category")),
            ));
        } else {
            let mut list = col().w_full().gap(8.0);
            for item in &m.items {
                let kind = item.kind;
                let id = item.id;
                let hidden = item.hidden();
                let due = item.due();
                let subtitle = if !due.is_empty() {
                    Some(format!("Due {}", crate::api::format_iso_short(&due)))
                } else {
                    Some(kind.label().to_owned())
                };
                let status_pill = if hidden {
                    pill("Hidden", p.muted)
                } else {
                    pill("Visible", p.green)
                };
                list = list.child(
                    list_row_card(
                        format!("lecturer/manage/item/{kind:?}/{id}"),
                        kind_icon(kind),
                        if hidden { p.muted } else { p.accent },
                        &item.title,
                        subtitle,
                        Some(status_pill),
                    )
                    .on_press(move |s: &mut RustZone| s.load_lecturer_detail(kind, id)),
                );
            }
            root = root.child(list);
        }
        root
    }

    fn lecturer_marking_panel(&self, viewport_w: f32) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        let course_id = self.lecturer.course_id;
        let wide = viewport_w >= 860.0;
        let mut root = col().w_full().gap(14.0);
        let Some(folder) = &m.folder else {
            if m.folders.is_empty() {
                root = root.child(surface_card(
                    "lecturer/marking/empty-folders",
                    col()
                        .w_full()
                        .items_center()
                        .py(28.0)
                        .gap(8.0)
                        .child(icon("clipboard-check", 24.0, rgb(p.muted)))
                        .child(caption("No assignments available for marking")),
                ));
            } else {
                let mut list = col().w_full().gap(8.0);
                for folder in &m.folders {
                    let id = folder.id;
                    let due = folder.due();
                    let subtitle = if !due.is_empty() {
                        Some(format!("Due {}", crate::api::format_iso_short(&due)))
                    } else {
                        None
                    };
                    let pts_badge = folder.raw["Assessment"]["ScoreDenominator"]
                        .as_f64()
                        .map(|n| pill(format!("{n} pts"), p.muted));
                    list = list.child(
                        list_row_card(
                            format!("lecturer/marking/folder/{id}"),
                            "file_text",
                            p.accent,
                            &folder.title,
                            subtitle,
                            pts_badge,
                        )
                        .on_press(move |s: &mut RustZone| s.load_marking_submissions(id)),
                    );
                }
                root = root.child(list);
            }
            return root;
        };

        let folder_id = folder.id;
        let selected = m.selected_entry.and_then(|i| m.entries.get(i));
        if selected.is_some() {
            root = root.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(icon("file_text", 13.5, rgb(p.muted)))
                    .child(
                        caption(&folder.title)
                            .key("lecturer/marking/assignment-title")
                            .truncate(),
                    ),
            );
        }
        let Some(entry) = selected else {
            if m.entries.is_empty() {
                root = root.child(surface_card(
                    "lecturer/marking/empty-entries",
                    col()
                        .w_full()
                        .items_center()
                        .py(28.0)
                        .gap(8.0)
                        .child(icon("file", 24.0, rgb(p.muted)))
                        .child(caption("No submissions yet")),
                ));
                return root;
            }
            let list = self.windowed_rows(
                col().w_full().gap(8.),
                "marking/rows".into(),
                (0..m.entries.len()).collect(),
                72.,
                |_, i, _| format!("marking/{i}"),
                |s, index, _| {
                    let p = palette();
                    let Some(entry) = s.lecturer.manage.entries.get(index) else {
                        return el();
                    };
                    let published = entry.feedback["IsGraded"].as_bool() == Some(true);
                    let file_count: usize = entry.submissions.iter().map(|s| s.files.len()).sum();
                    let latest_date = entry
                        .submissions
                        .iter()
                        .filter_map(|s| s.submission_date.as_deref())
                        .next()
                        .map(crate::api::format_iso_short);
                    let mut badges = row().items_center().gap(6.0);
                    if file_count > 0 {
                        badges = badges.child(pill(
                            format!(
                                "{file_count} {}",
                                if file_count == 1 { "file" } else { "files" }
                            ),
                            p.muted,
                        ));
                    }
                    if published {
                        if let Some(score) = entry.feedback["Score"].as_f64() {
                            badges = badges.child(pill(format!("{score}"), p.accent));
                        }
                        badges = badges.child(pill("Marked", p.green));
                    } else {
                        badges = badges.child(pill("Needs review", p.muted));
                    }
                    list_row_card(
                        format!("lecturer/marking/entry/{index}"),
                        if published { "check" } else { "file" },
                        if published { p.green } else { p.accent },
                        &entry.name,
                        latest_date,
                        Some(badges),
                    )
                    .on_press(move |s: &mut RustZone| s.lecturer.manage.select_entry(index))
                },
            );
            return root.child(list);
        };

        let mut files = col().key("lecturer/marking/files").w_full().gap(12.0);
        if entry.submissions.is_empty() {
            files = files.child(caption("No files submitted"));
        }
        for submission in &entry.submissions {
            if let Some(date) = &submission.submission_date {
                files = files.child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .child(icon("clock", 13.0, rgb(p.muted)))
                        .child(caption(format!(
                            "Submitted {}",
                            crate::api::format_iso_short(date)
                        ))),
                );
            }
            if !submission.comment_text.is_empty() {
                files = files.child(
                    el().w_full()
                        .padding(12.0)
                        .radius(r_sm())
                        .fill(rgb(p.raised))
                        .border(1.0, divider_subtle())
                        .child(
                            text(&submission.comment_text)
                                .font(font_ui(13.0, 400.0))
                                .color(rgb(p.foreground))
                                .wrap(),
                        ),
                );
            }
            for file in &submission.files {
                let submission_id = submission.id;
                let file_id = file.file_id;
                let name = file.file_name.clone();
                let download_name = name.clone();
                files = files.child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.0)
                        .px(12.0)
                        .py(10.0)
                        .radius(r_md())
                        .continuous_corners()
                        .fill(rgb(p.raised))
                        .border(1.0, divider_color())
                        .child(icon("file", 16.0, rgb(p.accent)))
                        .child(
                            text(&name)
                                .font(font_ui(13.0, 500.0))
                                .color(rgb(p.foreground))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(
                            icon_button(
                                format!("lecturer/marking/open/{submission_id}/{file_id}"),
                                "open",
                                "Open submission file",
                            )
                            .on_press(move |s: &mut RustZone| {
                                s.open_submission_file(
                                    course_id,
                                    folder_id,
                                    submission_id,
                                    file_id,
                                    name.clone(),
                                    false,
                                )
                            }),
                        )
                        .child(
                            icon_button(
                                format!("lecturer/marking/download/{submission_id}/{file_id}"),
                                "download",
                                "Download",
                            )
                            .on_press(move |s: &mut RustZone| {
                                s.open_submission_file(
                                    course_id,
                                    folder_id,
                                    submission_id,
                                    file_id,
                                    download_name.clone(),
                                    true,
                                )
                            }),
                        ),
                );
            }
        }

        let denominator = folder.raw["Assessment"]["ScoreDenominator"]
            .as_f64()
            .map(|n| format!("/ {n}"))
            .unwrap_or_default();
        let score = col()
            .key("lecturer/marking/score-group")
            .w_full()
            .gap(8.0)
            .child(field_label(if entry.feedback["GradedSymbol"].is_string() {
                "Grade symbol"
            } else {
                "Score"
            }))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .child(
                        el().w(120.0)
                            .px(12.0)
                            .py(10.0)
                            .radius(r_md())
                            .continuous_corners()
                            .fill(rgb(p.raised))
                            .border(1.0, divider_color())
                            .child(
                                text_input(&m.score, font_ui(24.0, 600.0).lh(32.0))
                                    .key("lecturer/marking/score")
                                    .label("Score")
                                    .single_line()
                                    .w_full()
                                    .color(rgb(p.foreground))
                                    .placeholder("0", rgb(p.muted))
                                    .on_edit(|s: &mut RustZone| &mut s.lecturer.manage.score),
                            ),
                    )
                    .child(
                        text(denominator)
                            .font(font_ui(18.0, 500.0))
                            .color(rgb(p.muted)),
                    ),
            );
        let mut snippet_chips = row().w_full().gap(6.0).flex_wrap().items_center();
        for idx in self.matching_snippets() {
            let snip = &self.lecturer_snippets.items[idx];
            let preview = snip.body.clone();
            let label = snip.label.clone();
            snippet_chips = snippet_chips.child(
                row()
                    .key(format!("lecturer/snippet/{idx}"))
                    .items_center()
                    .gap(4.0)
                    .pl(9.0)
                    .pr(5.0)
                    .py(4.0)
                    .radius(crate::ui::r_pill())
                    .fill(rgb(p.raised))
                    .border(1.0, divider_subtle())
                    .child(
                        el().cursor(rune::Cursor::Pointer)
                            .help(preview)
                            .on_press(move |s: &mut RustZone| s.insert_snippet(idx))
                            .child(
                                text(label)
                                    .font(font_ui(11.5, 550.0))
                                    .color(rgb(p.foreground)),
                            ),
                    )
                    .child(
                        icon_button(
                            format!("lecturer/snippet-rm/{idx}"),
                            "close",
                            "Remove comment",
                        )
                        .size(18.0, 18.0)
                        .on_press(move |s: &mut RustZone| {
                            s.lecturer_snippets.remove(idx);
                        }),
                    ),
            );
        }
        snippet_chips = snippet_chips.child(
            el().key("lecturer/snippet-add-toggle")
                .px(9.0)
                .py(4.0)
                .radius(crate::ui::r_pill())
                .fill(tint(p.foreground, 0x0a))
                .border(1.0, divider_subtle())
                .cursor(rune::Cursor::Pointer)
                .on_press(|s: &mut RustZone| s.toggle_snippet_form())
                .child(
                    text(if self.snippet_form_open {
                        "Cancel"
                    } else {
                        "+ Comment"
                    })
                    .font(font_ui(11.5, 600.0))
                    .color(rgb(p.foreground)),
                ),
        );

        let mut feedback = col().w_full().gap(8.0).child(field_label("Feedback"));
        if !self.lecturer_snippets.items.is_empty() {
            feedback = feedback.child(
                row()
                    .w_full()
                    .h(34.0)
                    .px(10.0)
                    .items_center()
                    .gap(8.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(rgb(p.raised))
                    .border(1.0, divider_subtle())
                    .child(icon("search", 13.0, rgb(p.muted)))
                    .child(
                        text_input(&self.snippet_filter, font_ui(12.5, 400.0))
                            .key("lecturer/snippet-filter")
                            .label("Find a saved comment")
                            .single_line()
                            .grow(1.0)
                            .min_w(0.0)
                            .color(rgb(p.foreground))
                            .placeholder("Find a saved comment (C)", rgb(p.muted))
                            .on_edit(|s: &mut RustZone| &mut s.snippet_filter)
                            // Inserts the first match and returns to the feedback.
                            .on_submit(|s: &mut RustZone, tx| {
                                if let Some(&index) = s.matching_snippets().first() {
                                    s.insert_snippet(index);
                                    tx.focus("lecturer/marking/feedback", false);
                                }
                            }),
                    ),
            );
        }
        feedback = feedback.child(snippet_chips);

        if self.snippet_form_open {
            feedback = feedback.child(
                col()
                    .key("lecturer/snippet-form")
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .radius(r_sm())
                    .fill(rgb(p.raised))
                    .border(1.0, tint(p.accent, 0x45))
                    .child(
                        el().w_full()
                            .px(8.0)
                            .py(6.0)
                            .radius(r_sm())
                            .fill(rgb(p.panel))
                            .border(1.0, divider_color())
                            .child(
                                text_input(&self.snippet_label_edit, font_ui(12.5, 500.0))
                                    .key("lecturer/snippet-label")
                                    .label("Comment title")
                                    .single_line()
                                    .w_full()
                                    .color(rgb(p.foreground))
                                    .placeholder("Short label (e.g. Good citations)", rgb(p.muted))
                                    .on_edit(|s: &mut RustZone| &mut s.snippet_label_edit),
                            ),
                    )
                    .child(
                        el().w_full()
                            .px(8.0)
                            .py(6.0)
                            .radius(r_sm())
                            .fill(rgb(p.panel))
                            .border(1.0, divider_color())
                            .child(
                                text_input(&self.snippet_body_edit, font_ui(12.5, 400.0))
                                    .key("lecturer/snippet-body")
                                    .label("Comment text")
                                    .w_full()
                                    .color(rgb(p.foreground))
                                    .placeholder("Feedback text to insert...", rgb(p.muted))
                                    .on_edit(|s: &mut RustZone| &mut s.snippet_body_edit),
                            ),
                    )
                    .child(row().w_full().justify_end().child(
                        crate::ui::button_accent("lecturer/snippet-save", "Save comment").on_press(
                            |s: &mut RustZone| {
                                let label = s.snippet_label_edit.text.clone();
                                let body = s.snippet_body_edit.text.clone();
                                if s.lecturer_snippets.add(label, body) {
                                    s.snippet_label_edit.clear();
                                    s.snippet_body_edit.clear();
                                    s.snippet_form_open = false;
                                    s.push_toast("Saved to your comments");
                                } else {
                                    s.push_toast("Enter both a label and the comment");
                                }
                            },
                        ),
                    )),
            );
        }

        feedback = feedback.child(
            el().w_full()
                .px(12.0)
                .py(10.0)
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.raised))
                .border(1.0, divider_color())
                .child(
                    text_input(&m.feedback, font_ui(13.5, 400.0).lh(21.0))
                        .key("lecturer/marking/feedback")
                        .label("Feedback")
                        .w_full()
                        .min_h(120.0)
                        .color(rgb(p.foreground))
                        .placeholder("Write feedback for the student…", rgb(p.muted))
                        .on_edit(|s: &mut RustZone| &mut s.lecturer.manage.feedback),
                ),
        );
        let grading = col()
            .key("lecturer/marking/grading")
            .w_full()
            .gap(16.0)
            .child(score)
            .child(feedback);

        let mut attachments = col().w_full().gap(8.0).child(field_label("Feedback files"));
        attachments = attachments.child(self.attachment_drop_zone("lecturer/marking/attach"));
        if let Some(files) = entry.feedback["Files"].as_array() {
            for file in files {
                attachments = attachments.child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(8.0)
                        .px(10.0)
                        .py(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.raised))
                        .child(icon("paperclip", 14.0, rgb(p.green)))
                        .child(
                            caption(file["FileName"].as_str().unwrap_or("Attachment"))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        ),
                );
            }
        }
        for (index, file) in m.feedback_files.iter().enumerate() {
            attachments = attachments.child(
                row()
                    .key(format!("lecturer/marking/attachment/{index}"))
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(r_sm())
                    .fill(rgb(p.raised))
                    .border(1.0, divider_subtle())
                    .child(icon("upload", 14.0, rgb(p.accent)))
                    .child(
                        caption(file.file_name().unwrap_or_default().to_string_lossy())
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    )
                    .child(
                        icon_button(
                            format!("lecturer/marking/remove-attachment/{index}"),
                            "close",
                            "Remove pending attachment",
                        )
                        .size(28.0, 28.0)
                        .on_press(move |s: &mut RustZone| {
                            if !s.lecturer.manage.loading
                                && index < s.lecturer.manage.feedback_files.len()
                            {
                                crate::lecturer_files::discard(
                                    s.lecturer.manage.feedback_files.remove(index),
                                );
                            }
                        }),
                    ),
            );
        }

        let mut criteria = col().w_full().gap(10.0);
        if !m.criteria.is_empty() {
            let active_crit = self
                .lecturer_active_criterion
                .min(m.criteria.len().saturating_sub(1));
            criteria = criteria.child(field_label("Rubric overrides")).child(
                caption(
                    "Keys 1-9 score active criterion | [ and ] switch student | N next unmarked",
                )
                .wrap(),
            );
            for (i, c) in m.criteria.iter().enumerate() {
                let is_active = i == active_crit;
                criteria = criteria.child(
                    col()
                        .w_full()
                        .padding(12.0)
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.raised))
                        .border(
                            if is_active { 1.5 } else { 1.0 },
                            if is_active {
                                tint(p.accent, 0x80)
                            } else {
                                divider_subtle()
                            },
                        )
                        .on_press(move |s: &mut RustZone| s.lecturer_active_criterion = i)
                        .child(
                            text(&c.label)
                                .font(font_ui(12.5, 600.0))
                                .color(rgb(if is_active { p.accent } else { p.foreground })),
                        )
                        .child(
                            el().w_full()
                                .px(10.0)
                                .py(8.0)
                                .radius(r_sm())
                                .fill(rgb(p.panel))
                                .border(1.0, divider_color())
                                .child(
                                    text_input(&c.score, font_ui(13.5, 500.0))
                                        .key(format!("criterion/{i}/score"))
                                        .label("Criterion score")
                                        .single_line()
                                        .w_full()
                                        .color(rgb(p.foreground))
                                        .placeholder("Score", rgb(p.muted))
                                        .on_edit(move |s: &mut RustZone| {
                                            &mut s.lecturer.manage.criteria[i].score
                                        }),
                                ),
                        )
                        .child(
                            el().w_full()
                                .px(10.0)
                                .py(8.0)
                                .radius(r_sm())
                                .fill(rgb(p.panel))
                                .border(1.0, divider_color())
                                .child(
                                    text_input(&c.comment, font_ui(13.0, 400.0))
                                        .key(format!("criterion/{i}/comment"))
                                        .label("Criterion feedback")
                                        .w_full()
                                        .color(rgb(p.foreground))
                                        .placeholder("Criterion feedback", rgb(p.muted))
                                        .on_edit(move |s: &mut RustZone| {
                                            &mut s.lecturer.manage.criteria[i].comment
                                        }),
                                ),
                        ),
                );
            }
        }

        let submission_card = section_card(
            "lecturer/marking/submission-card",
            "Submission",
            "folder",
            files,
        );
        let grading_card = section_card(
            "lecturer/marking/grading-card",
            "Assessment & feedback",
            "award",
            col()
                .w_full()
                .gap(16.0)
                .child(grading)
                .child(criteria)
                .child(attachments),
        );

        let workspace = if wide {
            let avail_w = (viewport_w - 64.0 - 20.0).max(560.0);
            let (left_w, _right_w, splitter) = crate::layout::two_pane_horizontal_splitter(
                "split/lecturer-marking",
                crate::layout::SplitterStyle::Gap,
                avail_w,
                self.state.marking_split,
                0.46,
                280.0,
                320.0,
                |s| s.state.marking_split,
                |s, r| s.state.marking_split = r,
            );
            row()
                .key("lecturer/marking/workspace")
                .w_full()
                .gap(8.0)
                .items_stretch()
                .child(submission_card.w(left_w.round()).shrink_by(0.0).min_w(0.0))
                .child(splitter)
                .child(grading_card.grow(1.0).min_w(0.0))
        } else {
            col()
                .key("lecturer/marking/workspace")
                .w_full()
                .gap(16.0)
                .child(submission_card.min_w(0.0))
                .child(grading_card.min_w(0.0))
        };
        root.child(workspace)
    }

    pub(super) fn marking_list_toolbar(&self, viewport_w: f32) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        let mut header = row()
            .key("lecturer/heading")
            .w_full()
            .items_center()
            .gap(10.0);
        if let Some(folder) = &m.folder {
            let id = folder.id;
            let marked_count = m
                .entries
                .iter()
                .filter(|e| e.feedback["IsGraded"].as_bool() == Some(true))
                .count();
            header = header
                .child(
                    breadcrumb_link("lecturer/marking/back", "Marking").on_press(
                        |s: &mut RustZone| {
                            if s.lecturer.manage.loading {
                                return;
                            }
                            if s.lecturer.manage.marking_dirty() {
                                s.lecturer.manage.error =
                                    Some("Save or discard your feedback first.".into());
                                return;
                            }
                            s.lecturer.manage.folder = None;
                            s.lecturer.active_dropdown = None;
                        },
                    ),
                )
                .child(icon("chevron", 12.0, rgb(p.muted)));
            if m.folders.len() > 1 {
                header = header.child(
                    compact_dropdown_trigger(
                        "lecturer/marking/folder-picker",
                        "file_text",
                        &folder.title,
                        self.lecturer.active_dropdown == Some("marking/folder"),
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(|s: &mut RustZone| {
                        s.lecturer.active_dropdown =
                            if s.lecturer.active_dropdown == Some("marking/folder") {
                                None
                            } else {
                                Some("marking/folder")
                            };
                    }),
                );
            } else {
                header = header.child(
                    text(&folder.title)
                        .font(font_ui(16.0, 600.0))
                        .color(rgb(p.foreground))
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate()
                        .help(&folder.title),
                );
            }
            header = header.child(
                pill(
                    format!("{marked_count}/{} marked", m.entries.len()),
                    if !m.entries.is_empty() && marked_count == m.entries.len() {
                        p.green
                    } else {
                        p.muted
                    },
                )
                .shrink_by(0.0),
            );
            if m.next_unmarked().is_some() {
                let start = if viewport_w >= 640.0 {
                    button_icon("lecturer/marking/start", "edit", "Mark next")
                        .h(36.0)
                        .shrink_by(0.0)
                } else {
                    icon_button("lecturer/marking/start", "edit", "Mark next")
                };
                header = header.child(start.on_press(|s: &mut RustZone| s.mark_next()));
            }
            if !m.entries.is_empty() {
                if viewport_w >= 640.0 {
                    header = header.child(
                        button_icon("marking/download-all", "download", "Download all")
                            .h(36.0)
                            .shrink_by(0.0)
                            .on_press(|s: &mut RustZone| s.download_all_submissions()),
                    );
                } else {
                    header = header.child(
                        icon_button(
                            "marking/download-all",
                            "download",
                            "Download all submissions",
                        )
                        .on_press(|s: &mut RustZone| s.download_all_submissions()),
                    );
                }
            }
            header = header.child(
                icon_button("lecturer/marking/reload", "refresh", "Reload submissions")
                    .on_press(move |s: &mut RustZone| s.load_marking_submissions(id)),
            );
        } else {
            header = header
                .child(header_badge("clipboard-check"))
                .child(
                    text("Marking")
                        .font(font_ui(18.0, 600.0))
                        .color(rgb(p.foreground))
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    icon_button(
                        "lecturer/marking/reload-folders",
                        "refresh",
                        "Reload assignments",
                    )
                    .on_press(|s: &mut RustZone| s.lecturer_manage_tab(ManageTab::Marking)),
                );
        }
        header
    }

    pub(super) fn marking_student_toolbar(
        &self,
        viewport_w: f32,
        compact_actions: bool,
        mobile_footer: &mut Option<El>,
    ) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        let index = m.selected_entry.unwrap_or(0);
        let Some(entry) = m.entries.get(index) else {
            return el();
        };
        let marked = entry.feedback["IsGraded"].as_bool() == Some(true);
        let mut header = row()
            .key("lecturer/heading")
            .w_full()
            .items_center()
            .gap(8.0)
            .child(
                breadcrumb_link("lecturer/marking/back", "Submissions").on_press(
                    |s: &mut RustZone| {
                        if s.lecturer.manage.loading {
                            return;
                        }
                        if s.lecturer.manage.marking_dirty() {
                            s.lecturer.manage.error =
                                Some("Save or discard your feedback first.".into());
                        } else {
                            s.lecturer.manage.selected_entry = None;
                            s.lecturer.active_dropdown = None;
                        }
                    },
                ),
            )
            .child(icon("chevron", 12.0, rgb(p.muted)))
            .child(
                compact_dropdown_trigger(
                    "lecturer/marking/student-picker",
                    if marked { "check" } else { "file" },
                    &entry.name,
                    self.lecturer.active_dropdown == Some("marking/student"),
                )
                .grow(1.0)
                .min_w(0.0)
                .on_press(|s: &mut RustZone| {
                    s.lecturer.active_dropdown =
                        if s.lecturer.active_dropdown == Some("marking/student") {
                            None
                        } else {
                            Some("marking/student")
                        };
                }),
            )
            .child(
                row()
                    .items_center()
                    .gap(2.0)
                    .px(4.0)
                    .h(36.0)
                    .radius(r_md())
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .shrink_by(0.0)
                    .child(
                        icon_button(
                            "lecturer/marking/previous",
                            "chevron-left",
                            "Previous student",
                        )
                        .size(28.0, 28.0)
                        .on_press(move |s: &mut RustZone| {
                            if index > 0 {
                                s.lecturer.manage.select_entry(index - 1);
                            }
                        }),
                    )
                    .child(
                        text(format!("{}/{}", index + 1, m.entries.len()))
                            .font(font_ui(12.0, 500.0))
                            .color(rgb(p.muted))
                            .px(4.0),
                    )
                    .child(
                        icon_button("lecturer/marking/next", "chevron", "Next student")
                            .size(28.0, 28.0)
                            .on_press(move |s: &mut RustZone| {
                                if index + 1 < s.lecturer.manage.entries.len() {
                                    s.lecturer.manage.select_entry(index + 1);
                                }
                            }),
                    ),
            );
        if m.next_unmarked().is_some() {
            header = header.child(
                icon_button(
                    "lecturer/marking/next-unmarked",
                    "arrow",
                    "Next unmarked (N)",
                )
                .on_press(|s: &mut RustZone| s.mark_next()),
            );
        }

        if !m.loading {
            if compact_actions || viewport_w < 860.0 {
                let mut actions = row().w_full().items_center().gap(8.0).child(
                    icon_button("lecturer/marking/discard", "close", "Discard feedback")
                        .on_press(|s: &mut RustZone| s.discard_lecturer_changes()),
                );
                if !marked {
                    actions = actions.child(
                        button_icon("lecturer/marking/save-draft", "save", "Save draft")
                            .grow(1.0)
                            .center()
                            .h(38.0)
                            .on_press(|s: &mut RustZone| s.save_lecturer_feedback(false)),
                    );
                }
                actions = actions.child(
                    button_icon_accent(
                        "lecturer/marking/publish",
                        "check",
                        if marked { "Update" } else { "Publish" },
                    )
                    .grow(1.0)
                    .center()
                    .h(38.0)
                    .on_press(|s: &mut RustZone| s.save_lecturer_feedback(true)),
                );
                *mobile_footer = Some(actions);
            } else {
                header = header.child(
                    icon_button("lecturer/marking/discard", "close", "Discard feedback")
                        .on_press(|s: &mut RustZone| s.discard_lecturer_changes()),
                );
                if !marked {
                    header = header.child(
                        button_icon("lecturer/marking/save-draft", "save", "Save draft")
                            .h(36.0)
                            .shrink_by(0.0)
                            .on_press(|s: &mut RustZone| s.save_lecturer_feedback(false)),
                    );
                }
                header = header.child(
                    button_icon_accent(
                        "lecturer/marking/publish",
                        "check",
                        if marked { "Update" } else { "Publish" },
                    )
                    .h(36.0)
                    .shrink_by(0.0)
                    .on_press(|s: &mut RustZone| s.save_lecturer_feedback(true)),
                );
            }
        }

        if let Some(folder) = &m.folder {
            let id = folder.id;
            header = header.child(
                icon_button("lecturer/marking/reload", "refresh", "Reload submissions")
                    .on_press(move |s: &mut RustZone| s.load_marking_submissions(id)),
            );
        }
        header
    }

    fn classlist_header(&self, viewport_w: f32) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        let role_label = m.role_filter.as_deref().unwrap_or("All roles");

        let mut header = row()
            .key("lecturer/heading")
            .w_full()
            .items_center()
            .gap(10.0)
            .child(header_badge("cap"))
            .child(
                text("Classlist")
                    .font(font_ui(18.0, 600.0))
                    .color(rgb(p.foreground)),
            )
            .child(pill(format!("{}", m.members.len()), p.muted).shrink_by(0.0));

        if viewport_w >= 720.0 {
            header = header
                .child(el().grow(1.0).min_w(8.0))
                .child(self.classlist_search_input().w(240.0).shrink_by(0.0))
                .child(
                    compact_dropdown_trigger(
                        "lecturer/classlist/role-filter",
                        "cap",
                        role_label,
                        self.lecturer.active_dropdown == Some("classlist/role"),
                    )
                    .shrink_by(0.0)
                    .on_press(|s: &mut RustZone| {
                        s.lecturer.active_dropdown =
                            if s.lecturer.active_dropdown == Some("classlist/role") {
                                None
                            } else {
                                Some("classlist/role")
                            };
                    }),
                );
        } else {
            header = header.child(el().grow(1.0));
        }

        header.child(
            icon_button("lecturer/classlist/reload", "refresh", "Reload classlist")
                .on_press(|s: &mut RustZone| s.lecturer_manage_tab(ManageTab::Classlist)),
        )
    }

    fn classlist_search_input(&self) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        el().h(36.0)
            .px(12.0)
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_color())
            .child(
                row()
                    .w_full()
                    .h_full()
                    .items_center()
                    .gap(8.0)
                    .child(icon("search", 14.0, rgb(p.muted)))
                    .child(
                        text_input(&m.search, font_ui(13.0, 400.0))
                            .key("lecturer/classlist/search")
                            .label("Search classlist")
                            .single_line()
                            .w_full()
                            .color(rgb(p.foreground))
                            .placeholder("Search name, email or ID…", rgb(p.muted))
                            .on_edit(|s: &mut RustZone| &mut s.lecturer.manage.search),
                    ),
            )
    }

    fn lecturer_classlist_panel(&self, viewport_w: f32) -> El {
        let p = palette();
        let m = &self.lecturer.manage;
        let query = m.search.text.trim().to_lowercase();
        let role_label = m.role_filter.as_deref().unwrap_or("All roles");

        let mut root = col().w_full().gap(12.0);
        if viewport_w < 720.0 {
            root = root.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(self.classlist_search_input().grow(1.0).min_w(0.0))
                    .child(
                        compact_dropdown_trigger(
                            "lecturer/classlist/role-filter",
                            "cap",
                            role_label,
                            self.lecturer.active_dropdown == Some("classlist/role"),
                        )
                        .shrink_by(0.0)
                        .on_press(|s: &mut RustZone| {
                            s.lecturer.active_dropdown =
                                if s.lecturer.active_dropdown == Some("classlist/role") {
                                    None
                                } else {
                                    Some("classlist/role")
                                };
                        }),
                    ),
            );
        }

        let members: Vec<_> = m
            .members
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                let role_ok = m
                    .role_filter
                    .as_deref()
                    .is_none_or(|r| v.role.eq_ignore_ascii_case(r));
                let query_ok = query.is_empty()
                    || v.search
                        .get_or_init(|| {
                            format!("{}\n{}\n{}\n{}", v.name, v.role, v.email, v.student_id)
                                .to_lowercase()
                        })
                        .contains(&query);
                role_ok && query_ok
            })
            .map(|(i, _)| i)
            .collect();

        if members.is_empty() {
            root = root.child(surface_card(
                "lecturer/classlist/empty",
                col()
                    .w_full()
                    .items_center()
                    .py(28.0)
                    .gap(8.0)
                    .child(icon("cap", 24.0, rgb(p.muted)))
                    .child(caption("No matching members")),
            ));
        } else {
            let mut list = col()
                .key("lecturer/classlist/card")
                .w_full()
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle());
            list = self.windowed_rows(
                list,
                "lecturer/classlist/card".into(),
                members,
                60.,
                |_, _, idx| format!("classlist/{idx}"),
                |s, ix, &idx| {
                    let p = palette();
                    let Some(member) = s.lecturer.manage.members.get(idx) else {
                        return el();
                    };
                    let is_staff = crate::lecturer::is_teaching_role(&member.role);
                    let mut badges = row().items_center().gap(6.0).shrink_by(0.0);
                    if !member.student_id.is_empty() && !member.email.is_empty() {
                        badges = badges.child(pill(&member.student_id, p.muted));
                    }
                    badges = badges.child(pill(
                        &member.role,
                        if is_staff { p.accent } else { p.muted },
                    ));
                    let mut r = row()
                        .w_full()
                        .items_center()
                        .gap(12.0)
                        .px(16.0)
                        .py(12.0)
                        .child(
                            el().size(34.0, 34.0)
                                .center()
                                .radius(17.0)
                                .fill(tint(if is_staff { p.accent } else { p.foreground }, 0x16))
                                .shrink_by(0.0)
                                .child(icon(
                                    "cap",
                                    15.0,
                                    rgb(if is_staff { p.accent } else { p.muted }),
                                )),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(&member.name)
                                        .font(font_ui(13.5, 500.0))
                                        .color(rgb(p.foreground))
                                        .truncate(),
                                )
                                .child(
                                    caption(if member.email.is_empty() {
                                        &member.student_id
                                    } else {
                                        &member.email
                                    })
                                    .truncate(),
                                ),
                        )
                        .child(badges);
                    if ix > 0 {
                        r = r.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                    }
                    r.key(format!("lecturer/member/{idx}"))
                },
            );
            root = root.child(list);
        }
        root
    }
}
