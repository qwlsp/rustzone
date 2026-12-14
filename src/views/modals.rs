//! Animated frosted-backdrop modals: Command Palette, Settings, Sign-in/Cookie, Note Editor, Lightbox, and Help.
use crate::{
    NoteEditor, PaletteAction, PaletteItem, RustZone, View, cache, motion, platform,
    theme::palette,
    ui::{
        button, button_accent, button_icon, caption, contrast_text, divider_color, divider_subtle,
        font_mono, font_ui, h_divider, icon, icon_button, kbd, modal_shadow, pill, r_lg, r_md,
        r_pill, r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{Color, Cursor, El, SurfaceFit, col, el, row, text, text_input};

pub(super) fn modal_backdrop(key: &str, dismiss: impl Fn(&mut RustZone) + 'static, card: El) -> El {
    let dimmer = if cfg!(target_os = "android") {
        Color::BLACK.alpha(0.66)
    } else {
        Color::BLACK.alpha(0.52)
    };
    RustZone::with_ui_zoom(
        crate::ui::adaptive_backdrop_blur(
            el().key(key)
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .px(16.0)
                .py(16.0)
                .center()
                .fill(dimmer),
            10.0,
        )
        .transition(motion::backdrop_transition())
        .transition_motion(motion::SMOOTH, motion::SNAPPY)
        .modal(true, dismiss)
        .child(card),
    )
}

impl RustZone {
    pub fn palette_results(&self) -> std::sync::Arc<Vec<PaletteItem>> {
        let mut cache = self.palette_cache.borrow_mut();
        if cache.0 != self.data_rev || cache.1 != self.palette_query() {
            *cache = (
                self.data_rev,
                self.palette_query().to_owned(),
                std::sync::Arc::new(self.build_palette_results()),
            );
        }
        cache.2.clone()
    }
    fn build_palette_results(&self) -> Vec<PaletteItem> {
        let q = self.palette_query().trim().to_lowercase();
        let mut items = Vec::new();

        let builtins = [
            (
                "Courses",
                "View all enrolled modules",
                "View",
                PaletteAction::View(View::Courses),
            ),
            (
                "Deadlines",
                "Upcoming assignments & quizzes",
                "View",
                PaletteAction::View(View::Deadlines),
            ),
            (
                "Announcements",
                "Course news feed",
                "View",
                PaletteAction::View(View::Announcements),
            ),
            (
                "Grades",
                "All grades overview",
                "View",
                PaletteAction::View(View::Grades),
            ),
            (
                "Refresh data",
                "Sync courses & content now",
                "Action",
                PaletteAction::Refresh,
            ),
            (
                "Sign in with Browser",
                "Open DMU SSO sign-in popup",
                "Auth",
                PaletteAction::BrowserLogin,
            ),
            (
                "Paste Session Cookie",
                "Manually update session cookie",
                "Auth",
                PaletteAction::CookieModal,
            ),
            (
                "Settings",
                "Themes, font, keyring, cache",
                "App",
                PaletteAction::Settings,
            ),
            (
                "Setup & Onboarding",
                "Guided DMU sign-in, keyring & theme setup",
                "App",
                PaletteAction::Onboarding,
            ),
        ];
        for (title, sub, badge, action) in builtins {
            if q.is_empty() || title.to_lowercase().contains(&q) || sub.to_lowercase().contains(&q)
            {
                items.push(PaletteItem {
                    title: title.into(),
                    subtitle: sub.into(),
                    badge: badge.into(),
                    action,
                });
            }
        }

        for c in &self.courses {
            if q.is_empty()
                || c.title().to_lowercase().contains(&q)
                || c.label().to_lowercase().contains(&q)
            {
                items.push(PaletteItem {
                    title: c.title().to_owned(),
                    subtitle: c.label().to_owned(),
                    badge: "Course".into(),
                    action: PaletteAction::Course(c.id),
                });
            }
        }

        if !q.is_empty() {
            for (cid, toc) in &self.content_cache {
                let cname = self
                    .courses
                    .iter()
                    .find(|c| c.id == *cid)
                    .map(|c| c.title().to_owned())
                    .unwrap_or_default();
                for m in &toc.modules {
                    for t in &m.topics {
                        if t.title.to_lowercase().contains(&q) {
                            items.push(PaletteItem {
                                title: t.title.clone(),
                                subtitle: format!("{cname} / {}", m.title),
                                badge: t.kind(),
                                action: PaletteAction::Topic(*cid, t.topic_id),
                            });
                            if items.len() >= 40 {
                                return items;
                            }
                        }
                    }
                }
            }
        }
        items
    }

    pub fn palette_modal(&self) -> El {
        let p = palette();
        let results = self.palette_results();
        let selected = self.palette_selected.min(results.len().saturating_sub(1));

        let mut list = col().w_full().padding(8.0).gap(4.0);
        if results.is_empty() {
            list = list.child(
                col()
                    .w_full()
                    .py(32.0)
                    .center()
                    .child(caption("No matching commands or topics")),
            );
        } else {
            for (ix, item) in results.iter().enumerate() {
                let active = ix == selected;
                let act = item.action.clone();
                list = list.child(motion::interactive(
                    row()
                        .key(format!("pal/item/{ix}"))
                        .w_full()
                        .px(12.0)
                        .py(9.0)
                        .items_center()
                        .justify_between()
                        .gap(10.0)
                        .radius(r_sm())
                        .continuous_corners()
                        .fill(if active {
                            tint(p.accent, 0x26)
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover_fill(tint(p.foreground, 0x12))
                        .motion(motion::SNAPPY)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| s.run_palette_action(act.clone()))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(1.0)
                                .child(
                                    text(item.title.as_str())
                                        .font(font_ui(13.0, if active { 600.0 } else { 500.0 }))
                                        .color(rgb(p.foreground))
                                        .truncate(),
                                )
                                .child(caption(item.subtitle.clone())),
                        )
                        .child(pill(
                            item.badge.clone(),
                            if active { p.accent } else { p.muted },
                        )),
                ));
            }
        }

        let card = col()
            .key("modal/palette-card")
            .w_full()
            .max_w(580.0)
            .h(480.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x22))
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::POP, motion::SNAPPY)
            .child(
                row()
                    .w_full()
                    .px(16.0)
                    .py(13.0)
                    .items_center()
                    .gap(10.0)
                    .child(icon("search", 16.0, rgb(p.accent)))
                    .child(
                        text_input(&self.palette_edit, font_ui(14.5, 400.0))
                            .key("palette/input")
                            .label("Command palette search")
                            .single_line()
                            .grow(1.0)
                            .color(rgb(p.foreground))
                            .placeholder("Jump to course, topic, or command…", rgb(p.muted))
                            .on_edit(|s: &mut RustZone| &mut s.palette_edit),
                    )
                    .child(kbd("Esc")),
            )
            .child(h_divider())
            .child(
                col()
                    .key("scroll/palette")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(scroll_spec())
                    .child(list),
            );

        modal_backdrop("modal/palette", |s| s.palette_open = false, card)
    }

    fn zoom_setting(&self) -> El {
        let p = palette();
        let percent = self
            .zoom_slider_draft
            .unwrap_or(self.ui_zoom.target() * 100.0);
        let value_label = format!("{percent:.0}%");
        let mut kit = rune_kit::Kit::neutral(contrast_text(p.background) == rgb(0xf8f8fa));
        kit.c.bg_accent = rgb(p.accent);
        kit.c.layer_03 = rgb(p.border);
        kit.c.knob = rgb(p.foreground);

        col()
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        text("App zoom")
                            .font(font_ui(13.0, 600.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(6.0)
                            .child(
                                text(value_label.clone())
                                    .font(font_ui(12.5, 600.0))
                                    .color(rgb(p.foreground)),
                            )
                            .child(
                                icon_button(
                                    "settings/zoom-reset",
                                    "refresh",
                                    "Reset app zoom to 100%",
                                )
                                .on_press_tx(|s: &mut RustZone, tx| s.set_settings_zoom(1.0, tx)),
                            ),
                    ),
            )
            .child(
                rune_kit::Slider::new("settings/app-zoom", percent)
                    .range(crate::zoom::MIN * 100.0..=crate::zoom::MAX * 100.0)
                    .step(1.0)
                    .fill()
                    .label("App zoom")
                    .hide_label()
                    .value_text(value_label)
                    .on_change_tx(|s: &mut RustZone, percent, done, tx| {
                        // Keep the slider's layout stable until the pointer is released.
                        if done {
                            s.set_settings_zoom(percent / 100.0, tx);
                        } else {
                            s.zoom_slider_draft = Some(percent);
                        }
                    })
                    .on_cancel(|s: &mut RustZone| s.zoom_slider_draft = None)
                    .build(&kit),
            )
    }

    fn set_settings_zoom(&mut self, scale: f32, tx: &mut rune::Tx) {
        self.zoom_slider_draft = None;
        self.ui_zoom = crate::zoom::UiZoom::new(scale);
        self.save_ui_zoom();
        tx.instant();
    }

    pub fn settings_modal(&self, is_mobile: bool) -> El {
        let p = palette();
        let tab = self.settings_tab;

        let tab_btn = |ix: usize, ic: &str, label: &str| {
            let active = tab == ix;
            let fg = if active {
                contrast_text(p.accent)
            } else {
                rgb(p.muted)
            };
            motion::interactive(
                row()
                    .key(format!("settings/tab/{ix}"))
                    .px(10.0)
                    .py(5.0)
                    .items_center()
                    .gap(6.0)
                    .radius(r_pill())
                    .continuous_corners()
                    .fill(if active {
                        rgb(p.accent)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(if active {
                        rgb(p.accent)
                    } else {
                        tint(p.foreground, 0x12)
                    })
                    .motion(motion::SNAPPY)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.settings_tab = ix)
                    .child(icon(ic, 12.5, fg))
                    .child(
                        text(label)
                            .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                            .color(fg),
                    ),
            )
        };

        let body = match tab {
            0 => {
                // ── Appearance Tab ───────────────────────────────────────────
                let render_theme_tile =
                    |key: String,
                     label: String,
                     bg: u32,
                     acc: u32,
                     grn: u32,
                     active: bool,
                     target: Option<String>| {
                        motion::interactive(
                            row()
                                .key(key)
                                .grow(1.0)
                                .min_w(0.0)
                                .px(10.0)
                                .py(8.0)
                                .items_center()
                                .justify_between()
                                .gap(8.0)
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(if active {
                                    tint(p.accent, 0x22)
                                } else {
                                    rgb(p.background)
                                })
                                .border(
                                    1.0,
                                    if active {
                                        rgb(p.accent)
                                    } else {
                                        divider_subtle()
                                    },
                                )
                                .hover_fill(rgb(p.raised))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    s.set_theme_override(target.clone())
                                })
                                .child(
                                    text(label)
                                        .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(
                                    row()
                                        .items_center()
                                        .gap(3.0)
                                        .child(
                                            el().size(9.0, 9.0)
                                                .radius(5.0)
                                                .fill(rgb(bg))
                                                .border(1.0, tint(p.foreground, 0x30)),
                                        )
                                        .child(el().size(9.0, 9.0).radius(5.0).fill(rgb(acc)))
                                        .child(el().size(9.0, 9.0).radius(5.0).fill(rgb(grn))),
                                ),
                        )
                    };

                // Built-in themes (System + 8 curated built-in palettes) in a strict 3-col grid
                let mut builtin_tiles: Vec<El> = Vec::new();
                builtin_tiles.push(render_theme_tile(
                    "theme/auto".into(),
                    "System".into(),
                    p.background,
                    p.accent,
                    p.green,
                    self.state.theme_override.is_none(),
                    None,
                ));
                for entry in self.available_themes.iter().filter(|e| e.builtin) {
                    let active = self.state.theme_override.as_deref() == Some(entry.name.as_str());
                    builtin_tiles.push(render_theme_tile(
                        format!("theme/{}", entry.name),
                        entry.name.clone(),
                        entry.background,
                        entry.accent,
                        entry.green,
                        active,
                        Some(entry.name.clone()),
                    ));
                }

                let theme_cols = if is_mobile { 2 } else { 3 };
                let mut builtin_grid = col().w_full().gap(8.0);
                let mut iter = builtin_tiles.into_iter();
                loop {
                    let mut r = row().w_full().gap(8.0);
                    let mut count = 0;
                    for _ in 0..theme_cols {
                        if let Some(tile) = iter.next() {
                            r = r.child(tile);
                            count += 1;
                        }
                    }
                    if count == 0 {
                        break;
                    }
                    for _ in count..theme_cols {
                        r = r.child(el().grow(1.0).min_w(0.0));
                    }
                    builtin_grid = builtin_grid.child(r);
                }

                // Optional Omarchy themes on disk
                let omarchy_entries: Vec<_> = self
                    .available_themes
                    .iter()
                    .filter(|e| !e.builtin)
                    .collect();
                let omarchy_section = if !omarchy_entries.is_empty() {
                    let mut grid = col().w_full().gap(8.0);
                    for chunk in omarchy_entries.chunks(theme_cols) {
                        let mut r = row().w_full().gap(8.0);
                        for entry in chunk {
                            let active =
                                self.state.theme_override.as_deref() == Some(entry.name.as_str());
                            r = r.child(render_theme_tile(
                                format!("theme/omarchy/{}", entry.name),
                                entry.name.clone(),
                                entry.background,
                                entry.accent,
                                entry.green,
                                active,
                                Some(entry.name.clone()),
                            ));
                        }
                        for _ in chunk.len()..theme_cols {
                            r = r.child(el().grow(1.0).min_w(0.0));
                        }
                        grid = grid.child(r);
                    }
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(caption("Omarchy"))
                        .child(grid)
                } else {
                    el()
                };

                // Font dropdown selector (System / Sans / Mono + installed system fonts)
                let cur_font_label = match self.state.ui_font_override.as_deref() {
                    None => "System (Default)".to_owned(),
                    Some("sans-serif") => "System Sans".to_owned(),
                    Some("monospace") => "System Mono".to_owned(),
                    Some(name) => name.to_owned(),
                };
                let dd_open = self.font_dropdown_open;

                let mut font_section = col().w_full().gap(8.0).child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(12.0)
                        .child(
                            row()
                                .items_center()
                                .gap(7.0)
                                .child(icon("type", 14.0, rgb(p.muted)))
                                .child(
                                    text("Font")
                                        .font(font_ui(13.0, 600.0))
                                        .color(rgb(p.foreground)),
                                ),
                        )
                        .child(motion::interactive(
                            row()
                                .key("settings/font-dropdown-trigger")
                                .grow(1.0)
                                .min_w(0.0)
                                .max_w(260.0)
                                .px(11.0)
                                .py(7.0)
                                .items_center()
                                .justify_between()
                                .gap(8.0)
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(rgb(p.background))
                                .border(
                                    1.0,
                                    if dd_open {
                                        rgb(p.accent)
                                    } else {
                                        divider_color()
                                    },
                                )
                                .hover_fill(rgb(p.raised))
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut RustZone| {
                                    s.font_dropdown_open = !s.font_dropdown_open;
                                    if s.font_dropdown_open {
                                        s.font_override_edit.clear();
                                    }
                                })
                                .child(
                                    text(cur_font_label)
                                        .font(font_ui(12.5, 500.0))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(
                                    icon("chevron", 12.5, rgb(p.muted))
                                        .icon_rotation(if dd_open {
                                            std::f32::consts::FRAC_PI_2
                                        } else {
                                            0.0
                                        })
                                        .motion(motion::SNAPPY),
                                ),
                        )),
                );

                if dd_open {
                    let q = self.font_override_edit.text.trim().to_lowercase();
                    let cur = self.state.ui_font_override.as_deref();
                    let mut opts = col().w_full().gap(2.0);

                    let built_in_fonts: &[(&str, Option<&str>)] = &[
                        ("System (Default)", None),
                        ("System Sans", Some("sans-serif")),
                        ("System Mono", Some("monospace")),
                    ];
                    for (ix, (label, val)) in built_in_fonts.iter().enumerate() {
                        if !q.is_empty() && !label.to_lowercase().contains(&q) {
                            continue;
                        }
                        let active = cur == *val;
                        let target = val.map(str::to_owned);
                        opts = opts.child(motion::interactive(
                            row()
                                .key(format!("font-opt/builtin/{ix}"))
                                .w_full()
                                .px(10.0)
                                .py(6.5)
                                .items_center()
                                .justify_between()
                                .radius(r_sm())
                                .fill(if active {
                                    tint(p.accent, 0x22)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .hover_fill(rgb(p.raised))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    s.set_ui_font_override(target.clone());
                                })
                                .child(
                                    text(*label)
                                        .font(font_ui(12.5, if active { 600.0 } else { 400.0 }))
                                        .color(if active {
                                            rgb(p.accent)
                                        } else {
                                            rgb(p.foreground)
                                        }),
                                )
                                .child(if active {
                                    icon("check", 12.5, rgb(p.accent))
                                } else {
                                    el()
                                }),
                        ));
                    }

                    let matching_fonts: Vec<String> = self
                        .available_fonts
                        .iter()
                        .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
                        .take(80)
                        .cloned()
                        .collect();
                    opts = self.windowed_rows(
                        opts,
                        "font-opt/list".into(),
                        matching_fonts,
                        30.0,
                        |_, ix, _| format!("font-opt/sys/{ix}"),
                        move |s, ix, fname| {
                            let p = palette();
                            let active = s.state.ui_font_override.as_deref() == Some(fname.as_str());
                            let target = fname.clone();
                            motion::interactive(
                                row()
                                    .key(format!("font-opt/sys/{ix}"))
                                    .w_full()
                                    .px(10.0)
                                    .py(6.5)
                                    .items_center()
                                    .justify_between()
                                    .radius(r_sm())
                                    .fill(if active {
                                        tint(p.accent, 0x22)
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .hover_fill(rgb(p.raised))
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |s: &mut RustZone| {
                                        s.set_ui_font_override(Some(target.clone()));
                                    })
                                    .child(
                                        text(fname.as_str())
                                            .font(font_ui(12.5, if active { 600.0 } else { 400.0 }))
                                            .color(if active {
                                                rgb(p.accent)
                                            } else {
                                                rgb(p.foreground)
                                            })
                                            .truncate(),
                                    )
                                    .child(if active {
                                        icon("check", 12.5, rgb(p.accent))
                                    } else {
                                        el()
                                    }),
                            )
                        },
                    );

                    font_section = font_section.child(
                        col()
                            .key("settings/font-dropdown-panel")
                            .w_full()
                            .radius(r_md())
                            .continuous_corners()
                            .fill(rgb(p.background))
                            .border(1.0, divider_color())
                            .child(
                                row()
                                    .w_full()
                                    .px(10.0)
                                    .py(8.0)
                                    .items_center()
                                    .gap(8.0)
                                    .child(icon("search", 13.0, rgb(p.muted)))
                                    .child(
                                        text_input(&self.font_override_edit, font_ui(12.5, 400.0))
                                            .key("settings/font-search")
                                            .label("Filter fonts")
                                            .single_line()
                                            .grow(1.0)
                                            .color(rgb(p.foreground))
                                            .placeholder("Filter installed fonts…", rgb(p.muted))
                                            .on_edit(|s: &mut RustZone| &mut s.font_override_edit),
                                    ),
                            )
                            .child(h_divider())
                            .child(
                                col()
                                    .key("scroll/font-list")
                                    .w_full()
                                    .h(190.0)
                                    .padding(6.0)
                                    .scroll(scroll_spec())
                                    .child(opts),
                            ),
                    );
                }

                let font_row = font_section;

                let size_row = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .items_center()
                            .gap(7.0)
                            .child(icon("type", 14.0, rgb(p.muted)))
                            .child(
                                text("Size")
                                    .font(font_ui(13.0, 600.0))
                                    .color(rgb(p.foreground)),
                            ),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(6.0)
                            .child(
                                button("settings/font-minus", "−")
                                    .on_press(|s: &mut RustZone| s.adjust_ui_font_size(-1.0)),
                            )
                            .child(
                                el().w(48.0).center().child(
                                    text(format!("{:.0}px", palette().font_size))
                                        .font(font_ui(12.5, 600.0))
                                        .color(rgb(p.foreground)),
                                ),
                            )
                            .child(
                                button("settings/font-plus", "+")
                                    .on_press(|s: &mut RustZone| s.adjust_ui_font_size(1.0)),
                            )
                            .child(
                                icon_button("settings/font-reset", "refresh", "Reset font size")
                                    .on_press(|s: &mut RustZone| s.reset_ui_font_size()),
                            ),
                    );

                col()
                    .w_full()
                    .padding(20.0)
                    .gap(16.0)
                    .child(self.zoom_setting())
                    .child(h_divider())
                    .child(
                        col()
                            .w_full()
                            .gap(10.0)
                            .child(
                                row()
                                    .items_center()
                                    .gap(7.0)
                                    .child(icon("star", 14.0, rgb(p.accent)))
                                    .child(
                                        text("Theme")
                                            .font(font_ui(13.0, 600.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(builtin_grid)
                            .child(omarchy_section),
                    )
                    .child(h_divider())
                    .child(font_row)
                    .child(h_divider())
                    .child(size_row)
            }
            1 => {
                // ── Account Tab ──────────────────────────────────────────────
                let is_dmu = crate::instance::dmu();
                let sign_in_label = if cfg!(target_os = "android") {
                    if is_dmu {
                        "DMU SSO sign-in"
                    } else {
                        "SSO sign-in"
                    }
                } else {
                    "Browser sign-in"
                };

                let mut tab = col()
                    .w_full()
                    .padding(if is_mobile { 14.0 } else { 20.0 })
                    .gap(14.0);

                if is_dmu {
                    let username_box = row()
                        .w_full()
                        .grow(1.0)
                        .min_w(0.0)
                        .px(10.0)
                        .py(8.0)
                        .items_center()
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.background))
                        .border(1.0, divider_color())
                        .child(icon("people", 14.0, rgb(p.muted)))
                        .child(
                            text_input(&self.cred_username_edit, font_ui(13.0, 400.0))
                                .key("settings/username")
                                .label("DMU username or email")
                                .single_line()
                                .grow(1.0)
                                .min_w(0.0)
                                .color(rgb(p.foreground))
                                .placeholder("Username or email", rgb(p.muted))
                                .on_edit(|s: &mut RustZone| &mut s.cred_username_edit),
                        );
                    let password_box = row()
                        .w_full()
                        .grow(1.0)
                        .min_w(0.0)
                        .px(10.0)
                        .py(8.0)
                        .items_center()
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.background))
                        .border(1.0, divider_color())
                        .child(icon("lock", 14.0, rgb(p.muted)))
                        .child(
                            text_input(&self.cred_password_edit, font_ui(13.0, 400.0))
                                .key("settings/password")
                                .label("DMU password")
                                .single_line()
                                .secure()
                                .grow(1.0)
                                .min_w(0.0)
                                .color(rgb(p.foreground))
                                .placeholder("Password", rgb(p.muted))
                                .on_edit(|s: &mut RustZone| &mut s.cred_password_edit),
                        );
                    let inputs = if is_mobile {
                        col()
                            .w_full()
                            .gap(10.0)
                            .child(username_box)
                            .child(password_box)
                    } else {
                        row()
                            .w_full()
                            .gap(10.0)
                            .child(username_box)
                            .child(password_box)
                    };

                    let save_label = if self.auth_in_progress {
                        "Signing in…"
                    } else if self.keyring_available {
                        "Save & Sign in"
                    } else {
                        "Sign in"
                    };

                    let status_badge = if self.has_saved_credentials {
                        "Saved"
                    } else {
                        "Not saved"
                    };

                    let primary_action = if self.auth_in_progress {
                        let btn = button_icon("settings/cancel-login", "close", "Cancel")
                            .on_press(|s: &mut RustZone| s.cancel_browser_login());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    } else {
                        let btn = button_accent("settings/save-creds", save_label)
                            .on_press(|s: &mut RustZone| s.save_dmu_credentials());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    };

                    tab = tab.child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .items_center()
                                    .gap(7.0)
                                    .child(icon("key", 14.5, rgb(p.accent)))
                                    .child(
                                        text("DMU Auto Sign-in")
                                            .font(font_ui(13.5, 600.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(pill(
                                status_badge,
                                if self.has_saved_credentials {
                                    p.green
                                } else {
                                    p.muted
                                },
                            )),
                    );

                    if !self.keyring_available {
                        tab = tab.child(
                            text("Install secret-tool to save credentials")
                                .font(font_ui(12.0, 400.0))
                                .color(rgb(p.muted)),
                        );
                    }

                    tab = tab.child(inputs);

                    if let Some(err) = &self.settings_account_error {
                        tab = tab.child(
                            col()
                                .w_full()
                                .padding(10.0)
                                .radius(r_sm())
                                .fill(tint(p.red, 0x22))
                                .border(1.0, tint(p.red, 0x55))
                                .child(
                                    text(err.as_str())
                                        .w_full()
                                        .font(font_ui(12.0, 500.0))
                                        .color(rgb(p.red))
                                        .wrap(),
                                ),
                        );
                    }

                    tab = tab.child(primary_action);
                } else {
                    tab = tab.child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .items_center()
                                    .gap(7.0)
                                    .child(icon("key", 14.5, rgb(p.accent)))
                                    .child(
                                        text("Institution Sign-in")
                                            .font(font_ui(13.5, 600.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(pill(crate::instance::host(), p.muted)),
                    );

                    if let Some(err) = &self.settings_account_error {
                        tab = tab.child(
                            col()
                                .w_full()
                                .padding(10.0)
                                .radius(r_sm())
                                .fill(tint(p.red, 0x22))
                                .border(1.0, tint(p.red, 0x55))
                                .child(
                                    text(err.as_str())
                                        .w_full()
                                        .font(font_ui(12.0, 500.0))
                                        .color(rgb(p.red))
                                        .wrap(),
                                ),
                        );
                    }

                    let primary_action = if self.auth_in_progress {
                        let btn = button_icon("settings/cancel-login", "close", "Cancel")
                            .on_press(|s: &mut RustZone| s.cancel_browser_login());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    } else {
                        let btn = button_accent("settings/browser-login", sign_in_label)
                            .on_press(|s: &mut RustZone| s.start_browser_login_fresh());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    };
                    tab = tab.child(primary_action);
                }

                let browser_btn = button_icon(
                    "settings/browser-login",
                    "external",
                    if is_mobile { "Browser" } else { sign_in_label },
                )
                .on_press(move |s: &mut RustZone| {
                    if is_mobile {
                        s.settings_modal = false;
                    }
                    s.start_browser_login_fresh();
                });

                let setup_btn = button_icon("settings/onboarding", "star", "Setup")
                    .on_press(|s: &mut RustZone| s.open_onboarding());

                let clear_btn = button_icon("settings/clear-creds", "trash", "Clear")
                    .on_press(|s: &mut RustZone| s.clear_dmu_credentials());

                let sign_out_btn = button_icon("settings/sign-out", "lock", "Sign out")
                    .on_press(|s: &mut RustZone| s.sign_out());

                let footer_actions = if is_mobile {
                    let mut grid = col().w_full().gap(8.0);
                    if is_dmu {
                        grid = grid.child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .child(browser_btn.grow(1.0).min_w(0.0).justify_center())
                                .child(setup_btn.grow(1.0).min_w(0.0).justify_center()),
                        );
                        if self.has_saved_credentials {
                            grid = grid.child(
                                row()
                                    .w_full()
                                    .gap(8.0)
                                    .child(clear_btn.grow(1.0).min_w(0.0).justify_center())
                                    .child(sign_out_btn.grow(1.0).min_w(0.0).justify_center()),
                            );
                        } else {
                            grid = grid.child(sign_out_btn.w_full().justify_center());
                        }
                    } else {
                        grid = grid.child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .child(setup_btn.grow(1.0).min_w(0.0).justify_center())
                                .child(sign_out_btn.grow(1.0).min_w(0.0).justify_center()),
                        );
                    }
                    grid
                } else {
                    let mut left = row().gap(8.0);
                    if is_dmu {
                        left = left.child(browser_btn);
                    }
                    left = left.child(setup_btn);

                    let mut right = row().gap(8.0);
                    if is_dmu && self.has_saved_credentials {
                        right = right.child(clear_btn);
                    }
                    right = right.child(sign_out_btn);

                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(left)
                        .child(right)
                };

                tab.child(h_divider()).child(footer_actions)
            }
            _ => {
                // ── Storage Tab ──────────────────────────────────────────────
                col()
                    .w_full()
                    .padding(20.0)
                    .gap(14.0)
                    .child(
                        row()
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .items_center()
                            .justify_between()
                            .radius(r_md())
                            .fill(rgb(p.background))
                            .border(1.0, divider_subtle())
                            .child(
                                row()
                                    .items_center()
                                    .gap(10.0)
                                    .child(icon("layers", 16.0, rgb(p.accent)))
                                    .child(
                                        col()
                                            .gap(2.0)
                                            .child(
                                                text("Cached files & previews")
                                                    .font(font_ui(13.0, 600.0))
                                                    .color(rgb(p.foreground)),
                                            )
                                            .child(caption(cache::format_bytes(
                                                self.cache_stats.previews_bytes
                                                    + self.cache_stats.resources_bytes,
                                            ))),
                                    ),
                            )
                            .child(
                                button_icon(
                                    "settings/clear-cache",
                                    "trash",
                                    if self.clearing_file_cache {
                                        "Clearing…"
                                    } else {
                                        "Clear"
                                    },
                                )
                                .on_press(|s: &mut RustZone| s.clear_file_cache()),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .items_center()
                            .justify_between()
                            .radius(r_md())
                            .fill(rgb(p.background))
                            .border(1.0, divider_subtle())
                            .child(
                                row()
                                    .items_center()
                                    .gap(10.0)
                                    .child(icon("download", 16.0, rgb(p.green)))
                                    .child(
                                        col()
                                            .gap(2.0)
                                            .child(
                                                text("Downloads")
                                                    .font(font_ui(13.0, 600.0))
                                                    .color(rgb(p.foreground)),
                                            )
                                            .child(caption(cache::format_bytes(
                                                self.cache_stats.downloads_bytes,
                                            ))),
                                    ),
                            )
                            .child(
                                icon_button(
                                    "settings/open-downloads",
                                    "folder_open",
                                    "Open Downloads folder",
                                )
                                .on_press(|_: &mut RustZone| {
                                    let dir = cache::downloads_dir();
                                    let _ = std::fs::create_dir_all(&dir);
                                    let _ = crate::platform::open_target(&dir);
                                }),
                            ),
                    )
                    .child({
                        let card = col()
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .gap(10.0)
                            .radius(r_md())
                            .fill(rgb(p.background))
                            .border(1.0, divider_subtle());
                        if crate::updater::updates_managed_by_package() {
                            card.child(caption(crate::updater::PACKAGE_UPDATE_MESSAGE))
                        } else {
                            card.child({
                                let update_info = row()
                                    .items_center()
                                    .gap(10.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(icon("refresh", 16.0, rgb(p.accent)))
                                    .child(
                                        col()
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .gap(2.0)
                                            .child(
                                                text(format!(
                                                    "Updates (v{})",
                                                    crate::updater::CURRENT_VERSION
                                                ))
                                                .font(font_ui(13.0, 600.0))
                                                .color(rgb(p.foreground)),
                                            )
                                            .child(
                                                text(self.update_status.as_deref().unwrap_or(
                                                    "Check GitHub Releases for new versions",
                                                ))
                                                .w_full()
                                                .font(font_ui(12.0, 400.0))
                                                .color(rgb(p.muted))
                                                .wrap(),
                                            ),
                                    );
                                let update_btn = if let Some(info) = &self.update_available {
                                    let label = if self.update_installing {
                                        "Updating…".to_owned()
                                    } else {
                                        format!("Update to v{}", info.version)
                                    };
                                    button_accent("settings/install-update", label)
                                        .on_press(|s: &mut RustZone| s.install_available_update())
                                } else {
                                    let label = if self.update_checking {
                                        "Checking…"
                                    } else {
                                        "Check for Updates"
                                    };
                                    button_icon("settings/check-updates", "refresh", label)
                                        .on_press(|s: &mut RustZone| s.check_for_updates(true))
                                };
                                let header = if is_mobile {
                                    col()
                                        .w_full()
                                        .gap(10.0)
                                        .child(update_info.w_full())
                                        .child(update_btn.w_full().justify_center())
                                } else {
                                    row()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(10.0)
                                        .child(update_info)
                                        .child(update_btn)
                                };
                                if self.update_installing {
                                    let prog = self.update_progress.as_ref();
                                    let label = prog
                                        .map(|pr| pr.stage.as_str())
                                        .unwrap_or("Installing update…");
                                    let detail = prog.and_then(|pr| match pr.total {
                                        Some(t) if pr.downloaded > 0 => Some(format!(
                                            "{} / {}",
                                            cache::format_bytes(pr.downloaded),
                                            cache::format_bytes(t)
                                        )),
                                        _ if pr.downloaded > 0 => {
                                            Some(cache::format_bytes(pr.downloaded))
                                        }
                                        _ => None,
                                    });
                                    let frac = prog.and_then(|pr| pr.fraction);
                                    col().w_full().gap(10.0).child(header).child(
                                        crate::ui::progress_card(
                                            "settings/update-progress",
                                            label,
                                            detail.as_deref(),
                                            frac,
                                            true,
                                        ),
                                    )
                                } else {
                                    header
                                }
                            })
                            .child(
                                row()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .child(caption("Automatically check on startup"))
                                    .child(
                                        button(
                                            "settings/auto-update-toggle",
                                            if self.state.auto_update_check {
                                                "On"
                                            } else {
                                                "Off"
                                            },
                                        )
                                        .on_press(|s: &mut RustZone| s.toggle_auto_update_check()),
                                    ),
                            )
                        }
                    })
            }
        };

        let settings_header = if is_mobile {
            col()
                .w_full()
                .px(16.0)
                .py(12.0)
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .items_center()
                                .gap(8.0)
                                .child(icon("settings", 16.0, rgb(p.accent)))
                                .child(
                                    text("Settings")
                                        .font(font_ui(15.5, 700.0))
                                        .color(rgb(p.foreground)),
                                ),
                        )
                        .child(
                            icon_button("settings/close", "close", "Close (Esc)")
                                .on_press(|s: &mut RustZone| s.settings_modal = false),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(4.0)
                        .child(tab_btn(0, "star", "Appearance"))
                        .child(tab_btn(1, "key", "Account"))
                        .child(tab_btn(2, "layers", "Storage")),
                )
        } else {
            row()
                .w_full()
                .px(20.0)
                .py(13.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(icon("settings", 16.0, rgb(p.accent)))
                        .child(
                            text("Settings")
                                .font(font_ui(15.5, 700.0))
                                .color(rgb(p.foreground)),
                        ),
                )
                .child(
                    row()
                        .items_center()
                        .gap(4.0)
                        .child(tab_btn(0, "star", "Appearance"))
                        .child(tab_btn(1, "key", "Account"))
                        .child(tab_btn(2, "layers", "Storage")),
                )
                .child(
                    icon_button("settings/close", "close", "Close (Esc)")
                        .on_press(|s: &mut RustZone| s.settings_modal = false),
                )
        };

        let card = col()
            .key("modal/settings-card")
            .w_full()
            .max_w(660.0)
            .h_full()
            .max_h(540.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x22))
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::POP, motion::SNAPPY)
            .child(settings_header)
            .child(h_divider())
            .child(
                col()
                    .key("scroll/settings")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(scroll_spec())
                    .child(body),
            );

        modal_backdrop("modal/settings", |s| s.settings_modal = false, card)
    }

    pub fn cookie_modal(&self, is_mobile: bool) -> El {
        let p = palette();
        let is_dmu = crate::instance::dmu();
        let sign_in_label = if self.auth_in_progress {
            "Cancel sign-in"
        } else if cfg!(target_os = "android") {
            if is_dmu {
                "Sign in with DMU SSO"
            } else {
                "Sign in with SSO"
            }
        } else {
            "Sign in with Browser"
        };
        let browser_btn = if self.auth_in_progress {
            button("cookie/cancel", sign_in_label)
                .on_press(|s: &mut RustZone| s.cancel_browser_login())
        } else {
            button_accent("cookie/browser", sign_in_label)
                .on_press(|s: &mut RustZone| s.start_browser_login_fresh())
        };
        let actions = if is_mobile {
            col()
                .w_full()
                .gap(10.0)
                .child(browser_btn.w_full().justify_center())
                .child(
                    button_icon("cookie/paste", "clipboard", "Paste Cookie from Clipboard")
                        .w_full()
                        .justify_center()
                        .on_press(|s: &mut RustZone| s.paste_cookie_from_clipboard()),
                )
        } else {
            row().gap(10.0).child(browser_btn).child(
                button_icon("cookie/paste", "clipboard", "Paste Cookie from Clipboard")
                    .on_press(|s: &mut RustZone| s.paste_cookie_from_clipboard()),
            )
        };
        let prompt = if is_dmu {
            if cfg!(target_os = "android") {
                "Sign in to DMU LearningZone using the built-in SSO window, or paste a copied Cookie header from your clipboard."
            } else {
                "Sign in to DMU LearningZone with the browser popup, or paste a copied Cookie header from your clipboard."
            }
        } else if cfg!(target_os = "android") {
            "Sign in using the built-in SSO window, or paste a copied Cookie header from your clipboard."
        } else {
            "Sign in with the browser popup, or paste a copied Cookie header from your clipboard."
        };
        let mut content = col()
            .w_full()
            .padding(20.0)
            .gap(14.0)
            .child(
                text(prompt)
                    .font(font_ui(13.0, 400.0))
                    .color(rgb(p.muted))
                    .wrap(),
            )
            .child(actions);

        if let Some(err) = &self.cookie_modal_error {
            content = content.child(
                col()
                    .w_full()
                    .padding(10.0)
                    .radius(r_sm())
                    .fill(tint(p.red, 0x22))
                    .border(1.0, tint(p.red, 0x55))
                    .child(
                        text(err.as_str())
                            .w_full()
                            .font(font_ui(12.5, 500.0))
                            .color(rgb(p.red))
                            .wrap(),
                    ),
            );
        }

        let card = col()
            .key("modal/cookie-card")
            .w_full()
            .max_w(500.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x22))
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::POP, motion::SNAPPY)
            .child(
                row()
                    .w_full()
                    .px(20.0)
                    .py(14.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text("Sign in to LearningZone")
                            .font(font_ui(15.5, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        icon_button("cookie/close", "close", "Close (Esc)")
                            .on_press(|s: &mut RustZone| s.cookie_modal = false),
                    ),
            )
            .child(h_divider())
            .child(content);

        modal_backdrop("modal/cookie", |s| s.cookie_modal = false, card)
    }

    pub fn note_modal(&self) -> El {
        let p = palette();
        let Some(editor) = &self.note_editor else {
            return el();
        };
        let words = NoteEditor::word_count(&self.note_edit);
        let lines = NoteEditor::line_count(&self.note_edit);
        let dirty = editor.is_dirty(&self.note_edit);

        let card = col()
            .key("modal/note-card")
            .w_full()
            .max_w(680.0)
            .h(520.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x22))
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::POP, motion::SNAPPY)
            .child(
                row()
                    .w_full()
                    .px(20.0)
                    .py(14.0)
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(icon("file_text", 16.0, rgb(p.accent)))
                            .child(
                                text(editor.title.as_str())
                                    .font(font_ui(15.0, 700.0))
                                    .color(rgb(p.foreground))
                                    .truncate(),
                            )
                            .child(if dirty {
                                pill("Unsaved", p.yellow)
                            } else {
                                pill("Saved", p.green)
                            }),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .child(button_accent("note/save", "Save").on_press(
                                |s: &mut RustZone| {
                                    s.save_and_close_note_editor();
                                },
                            ))
                            .child(
                                icon_button("note/close", "close", "Save & Close (Esc)")
                                    .on_press(|s: &mut RustZone| s.save_and_close_note_editor()),
                            ),
                    ),
            )
            .child(h_divider())
            .child(
                col()
                    .key("scroll/note-editor")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .padding(18.0)
                    .fill(rgb(p.background))
                    .scroll(scroll_spec())
                    .child(
                        text_input(&self.note_edit, font_mono(13.5, 400.0).lh(21.0))
                            .key("note/input")
                            .label("Topic notes")
                            .w_full()
                            .grow(1.0)
                            .color(rgb(p.foreground))
                            .placeholder("Write study notes for this topic…", rgb(p.muted))
                            .on_edit(|s: &mut RustZone| &mut s.note_edit),
                    ),
            )
            .child(h_divider())
            .child(
                row()
                    .w_full()
                    .px(18.0)
                    .py(10.0)
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .items_center()
                            .gap(12.0)
                            .child(
                                row()
                                    .items_center()
                                    .gap(5.0)
                                    .child(icon("type", 12.0, rgb(p.muted)))
                                    .child(caption(format!("{words}w"))),
                            )
                            .child(
                                row()
                                    .items_center()
                                    .gap(5.0)
                                    .child(icon("list", 12.0, rgb(p.muted)))
                                    .child(caption(format!("{lines}L"))),
                            ),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .child(kbd(format!("{}S to save", platform::MOD_PREFIX)))
                            .child(button("note/clear", "Clear").on_press(|s: &mut RustZone| {
                                s.note_edit.clear();
                            })),
                    ),
            );

        modal_backdrop("modal/note", |s| s.save_and_close_note_editor(), card)
    }

    pub fn image_lightbox(&self) -> Option<El> {
        let p = palette();
        let (path, alt) = self.lightbox_image.as_ref()?;
        let img = self.cached_image(path).filter(|i| i.size().is_some())?;
        let card = col()
            .key("modal/lightbox-card")
            .max_w(960.0)
            .max_h(680.0)
            .padding(16.0)
            .gap(10.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x22))
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::POP, motion::SNAPPY)
            .child(
                el().size(880.0, 580.0)
                    .radius(r_md())
                    .clip_rounded(r_md())
                    .pixels_fit(img.pixels(), SurfaceFit::Fit),
            )
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(caption(alt.clone()))
                    .child(
                        button("lightbox/close", "Close")
                            .on_press(|s: &mut RustZone| s.lightbox_image = None),
                    ),
            );
        Some(modal_backdrop(
            "modal/lightbox",
            |s| s.lightbox_image = None,
            card,
        ))
    }

    pub fn help_modal(&self) -> El {
        let p = palette();
        let m = platform::MOD_PREFIX;
        let shortcuts = [
            (format!("{m}K"), "Open command palette"),
            ("/".into(), "Focus search filter"),
            ("1 – 4".into(), "Switch top-level view or course tab"),
            ("R".into(), "Refresh current data"),
            ("y".into(), "Yank selected file to clipboard"),
            (format!("{m},"), "Open Settings"),
            (
                format!("{m}+ / {m}- / {m}0"),
                "Zoom PDF or adjust UI font size",
            ),
            (
                "Ctrl + scroll wheel".into(),
                "Zoom UI (document zoom in PDF)",
            ),
            (
                "Right-click / press and hold".into(),
                "Context actions for files and courses",
            ),
            (format!("{m}S"), "Save topic note"),
            ("j / k".into(), "Next / previous quiz question"),
            ("1 – 9".into(), "Select quiz option"),
            ("f".into(), "Flag quiz question"),
            (
                "Esc / Backspace".into(),
                "Close a viewer or go back one step",
            ),
            ("?".into(), "Toggle this shortcuts panel"),
        ];

        let mut rows = col().w_full().padding(20.0).gap(10.0);
        for (keys, desc) in shortcuts {
            rows = rows.child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        text(desc)
                            .font(font_ui(13.0, 400.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(kbd(keys)),
            );
        }

        let card = col()
            .key("modal/help-card")
            .w_full()
            .max_w(460.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, tint(p.foreground, 0x22))
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::POP, motion::SNAPPY)
            .child(
                row()
                    .w_full()
                    .px(20.0)
                    .py(14.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text("Keyboard Shortcuts")
                            .font(font_ui(15.5, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        icon_button("help/close", "close", "Close (Esc)")
                            .on_press(|s: &mut RustZone| s.help_open = false),
                    ),
            )
            .child(h_divider())
            .child(rows);

        let _ = r_pill;
        modal_backdrop("modal/help", |s| s.help_open = false, card)
    }
}
