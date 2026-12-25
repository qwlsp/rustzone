//! The Settings dialog: a few short pages of plain rows, each with its control on the right.
use super::modals::{font_label, modal_backdrop};
use crate::{
    RustZone, cache, motion,
    theme::{self, palette},
    ui::{
        button_accent, button_icon, contrast_text, divider_color, divider_subtle, font_ui, icon,
        icon_button, modal_shadow, r_lg, r_md, r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{Color, Cursor, El, col, el, row, text, text_input};

const PAGES: [(&str, &str); 4] = [
    ("star", "Looks"),
    ("key", "Account"),
    ("layers", "Storage"),
    ("bell", "Alerts"),
];

fn title(label: &str) -> El {
    text(label)
        .font(font_ui(13.0, 550.0))
        .color(rgb(palette().foreground))
}

fn quiet(label: impl Into<String>) -> El {
    text(label.into())
        .font(font_ui(12.5, 450.0))
        .color(tint(palette().foreground, 0x98))
}

fn heading(label: &str) -> El {
    text(label)
        .font(font_ui(12.0, 600.0))
        .color(tint(palette().foreground, 0x98))
        .px(4.0)
}

/// Rows that belong together, on one card.
fn group(rows: impl IntoIterator<Item = El>) -> El {
    let mut card = col()
        .w_full()
        .radius(r_lg())
        .continuous_corners()
        .clip_rounded(r_lg())
        .fill(rgb(palette().background))
        .border(1.0, divider_subtle());
    for (ix, row) in rows.into_iter().enumerate() {
        card = card.child(if ix > 0 {
            row.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle())
        } else {
            row
        });
    }
    card
}

fn line(glyph: &str) -> El {
    row()
        .w_full()
        .min_h(50.0)
        .px(14.0)
        .py(6.0)
        .items_center()
        .gap(12.0)
        .child(icon(glyph, 16.0, tint(palette().foreground, 0xa0)))
}

fn setting(glyph: &str, label: &str, control: El) -> El {
    line(glyph)
        .child(title(label).grow(1.0).min_w(0.0).truncate())
        .child(control.shrink_by(0.0))
}

/// A whole row that does one thing.
fn action(
    key: &str,
    glyph: &str,
    label: &str,
    color: u32,
    press: impl Fn(&mut RustZone) + 'static,
) -> El {
    motion::interactive(
        line(glyph)
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .hover_fill(rgb(palette().raised))
            .cursor(Cursor::Pointer)
            .on_press(press)
            .child(title(label).color(rgb(color)).grow(1.0).min_w(0.0))
            .child(icon("chevron", 13.0, tint(palette().foreground, 0x70))),
    )
}

fn switch(key: &str, label: &str, on: bool, toggle: impl Fn(&mut RustZone) + 'static) -> El {
    let p = palette();
    el().key(key)
        .role("switch")
        .label(label)
        .help(if on { "On" } else { "Off" })
        .focusable(true)
        .size(42.0, 24.0)
        .radius(12.0)
        .fill(if on {
            rgb(p.accent)
        } else {
            tint(p.foreground, 0x30)
        })
        .motion(motion::snappy())
        .cursor(Cursor::Pointer)
        .on_press(toggle)
        .child(
            el().key(format!("{key}/knob"))
                .absolute(if on { 21.0 } else { 3.0 }, 3.0)
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(if on {
                    contrast_text(p.accent)
                } else {
                    rgb(p.foreground)
                })
                .motion(motion::snappy()),
        )
}

/// A theme as a tiny window drawn in its own colors.
fn theme_card(
    key: String,
    name: &str,
    active: bool,
    colors: Option<&theme::ThemeEntry>,
    target: Option<String>,
) -> El {
    let p = palette();
    let bar = |w: f32, color: Color| el().w_frac(w).h(5.0).radius(2.5).fill(color);
    // Fills sit inside the 1px border, so their corners are 1px tighter.
    let inner = r_sm() - 1.0;
    let preview = row()
        .w_full()
        .h(62.0)
        .radius(r_sm())
        .continuous_corners()
        .clip_rounded(r_sm())
        .padding(1.0)
        .border(1.0, tint(p.foreground, 0x20));
    let preview = match colors {
        Some(t) => preview
            .fill(rgb(t.background))
            .child(
                el().w_frac(0.26)
                    .h_full()
                    .corners([inner, 0.0, 0.0, inner])
                    .continuous_corners()
                    .fill(rgb(t.panel)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .px(10.0)
                    .justify_center()
                    .gap(6.0)
                    .child(bar(0.45, rgb(t.accent)))
                    .child(bar(0.85, tint(t.foreground, 0xb0)))
                    .child(bar(0.6, tint(t.foreground, 0x60)))
                    .child(bar(0.3, rgb(t.green))),
            ),
        // It could be any theme, so show both kinds.
        None => preview
            .child(
                el().w_frac(0.5)
                    .h_full()
                    .corners([inner, 0.0, 0.0, inner])
                    .continuous_corners()
                    .fill(rgb(0x1b1b1d)),
            )
            .child(
                el().w_frac(0.5)
                    .h_full()
                    .corners([0.0, inner, inner, 0.0])
                    .continuous_corners()
                    .fill(rgb(0xf2f2f4)),
            ),
    };
    let mut label = row().w_full().h(18.0).items_center().gap(6.0).child(
        text(name)
            .font(font_ui(12.0, if active { 650.0 } else { 500.0 }))
            .color(rgb(if active { p.accent } else { p.foreground }))
            .grow(1.0)
            .min_w(0.0)
            .truncate(),
    );
    if active {
        label = label.child(icon("check", 14.0, rgb(p.accent)));
    }
    motion::interactive(
        col()
            .key(key)
            .role("button")
            .label(name)
            .focusable(true)
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .padding(7.0)
            .gap(7.0)
            .radius(r_md())
            .continuous_corners()
            .fill(if active {
                tint(p.accent, 0x18)
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.5,
                if active {
                    rgb(p.accent)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(tint(p.foreground, 0x10))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut RustZone| s.set_theme_override(target.clone()))
            .child(preview)
            .child(label),
    )
}

fn theme_grid(cards: Vec<El>, columns: usize) -> El {
    let mut grid = col().w_full().gap(6.0);
    let mut cards = cards.into_iter().peekable();
    while cards.peek().is_some() {
        let mut line = row().w_full().gap(6.0);
        for _ in 0..columns {
            line = line.child(
                cards
                    .next()
                    .unwrap_or_else(|| el().w(0.0).grow(1.0).min_w(0.0)),
            );
        }
        grid = grid.child(line);
    }
    grid
}

impl RustZone {
    pub fn settings_modal(&self, is_mobile: bool) -> El {
        let p = palette();
        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let mut card = col()
            .key("modal/settings-card")
            .w_full()
            .max_w(740.0)
            .h_full()
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy());
        if !is_mobile {
            // Keep the filled sidebar inside the border instead of painting over it.
            card = card.max_h(600.0).padding(1.0);
        }
        if self.font_dropdown_open {
            return modal_backdrop(
                "modal/settings",
                |s| s.close_font_picker(),
                card.child(self.font_picker(is_mobile)),
            );
        }

        let page = match self.settings_tab {
            0 => self.appearance_settings(is_mobile),
            1 => self.account_settings(is_mobile),
            2 => self.storage_settings(),
            _ => self.alert_settings(),
        };
        let close = icon_button("settings/close", "close", "Close (Esc)")
            .on_press(|s: &mut RustZone| s.settings_modal = false);
        let mut tabs = if is_mobile { row() } else { col() }.w_full().gap(4.0);
        for (ix, (glyph, label)) in PAGES.into_iter().enumerate() {
            let active = self.settings_tab.min(PAGES.len() - 1) == ix;
            let color = if active {
                contrast_text(p.accent)
            } else {
                tint(p.foreground, 0xb0)
            };
            let mut tab = row()
                .key(format!("settings/tab/{ix}"))
                .role("tab")
                .label(label)
                .focusable(true)
                .h(if is_mobile { 40.0 } else { 38.0 })
                .items_center()
                .gap(10.0)
                .radius(r_md())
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
                .motion(motion::snappy())
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut RustZone| s.settings_tab = ix);
            let name = text(label)
                .font(font_ui(13.0, if active { 650.0 } else { 500.0 }))
                .color(color)
                .min_w(0.0)
                .truncate();
            tab = if is_mobile {
                tab.w(0.0).grow(1.0).justify_center().child(name)
            } else {
                tab.w_full()
                    .px(12.0)
                    .child(icon(glyph, 15.0, color))
                    .child(name)
            };
            tabs = tabs.child(motion::interactive(tab));
        }
        let name = text("Settings")
            .font(font_ui(17.0, 700.0))
            .color(rgb(p.foreground));
        let content = |padding: f32| {
            col()
                .key(format!("scroll/settings/{}", self.settings_tab))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(16.0)
                .child(page.w_full().px(padding).pb(padding).gap(18.0))
        };
        let card = if is_mobile {
            card.child(
                col()
                    .w_full()
                    .padding(14.0)
                    .gap(12.0)
                    .child(
                        row()
                            .w_full()
                            .pl(4.0)
                            .items_center()
                            .justify_between()
                            .child(name)
                            .child(close),
                    )
                    .child(tabs),
            )
            .child(content(14.0))
        } else {
            card.child(
                row()
                    .w_full()
                    .h_full()
                    .child(
                        col()
                            .w(184.0)
                            .shrink_by(0.0)
                            .h_full()
                            .padding(14.0)
                            .gap(16.0)
                            .corners([r_lg() - 1.0, 0.0, 0.0, r_lg() - 1.0])
                            .continuous_corners()
                            .fill(rgb(p.background))
                            .child(name.px(12.0).pt(6.0))
                            .child(tabs),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .h_full()
                            .child(
                                row()
                                    .w_full()
                                    .pl(24.0)
                                    .pr(14.0)
                                    .py(12.0)
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        text(PAGES[self.settings_tab.min(PAGES.len() - 1)].1)
                                            .font(font_ui(15.0, 650.0))
                                            .color(rgb(p.foreground)),
                                    )
                                    .child(close),
                            )
                            .child(content(20.0)),
                    ),
            )
        };
        modal_backdrop("modal/settings", |s| s.settings_modal = false, card)
    }

    fn appearance_settings(&self, is_mobile: bool) -> El {
        let p = palette();
        let font = motion::interactive(
            line("type")
                .key("settings/font-dropdown-trigger")
                .role("button")
                .label("Choose interface font")
                .focusable(true)
                .hover_fill(rgb(p.raised))
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut RustZone, tx: &mut rune::Tx| {
                    s.font_dropdown_open = true;
                    s.font_cursor = None;
                    s.font_override_edit.clear();
                    if !is_mobile {
                        tx.focus_when_shown("settings/font-search", false);
                    }
                })
                .child(title("Font").grow(1.0))
                .child(
                    quiet(font_label(self.state.ui_font_override.as_deref()))
                        .min_w(0.0)
                        .truncate(),
                )
                .child(icon("chevron", 13.0, tint(p.foreground, 0x70))),
        );

        let step = |key: &str, sign: &str, label: &str, by: f32| {
            motion::interactive(
                el().key(key)
                    .role("button")
                    .label(label)
                    .help(label)
                    .focusable(true)
                    .size(32.0, 32.0)
                    .center()
                    .radius(r_sm())
                    .continuous_corners()
                    .hover_fill(tint(p.foreground, 0x18))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.adjust_ui_font_size(by))
                    .child(
                        text(sign)
                            .font(font_ui(16.0, 600.0))
                            .color(rgb(p.foreground)),
                    ),
            )
        };
        let mut size = row().items_center().gap(4.0);
        if self.state.ui_font_size.is_some() {
            size = size.child(
                icon_button("settings/font-reset", "refresh", "Reset text size")
                    .on_press(|s: &mut RustZone| s.reset_ui_font_size()),
            );
        }
        size = size.child(
            row()
                .items_center()
                .radius(r_md())
                .continuous_corners()
                .fill(tint(p.foreground, 0x10))
                .child(step("settings/font-minus", "−", "Smaller", -1.0))
                .child(
                    el().w(28.0)
                        .center()
                        .child(title(&format!("{:.0}", p.font_size))),
                )
                .child(step("settings/font-plus", "+", "Larger", 1.0)),
        );

        let animations = switch(
            "settings/motion",
            "Animations",
            !self.state.reduced_motion,
            |s| {
                s.state.reduced_motion = !s.state.reduced_motion;
                motion::set_reduced_motion(s.state.reduced_motion);
                s.state.save();
            },
        );

        let stripes = switch(
            "settings/alternating-rows",
            "Alternating row colors",
            self.state.alternating_rows,
            |s| {
                s.state.alternating_rows = !s.state.alternating_rows;
                s.state.save();
            },
        );

        let chosen = self.state.theme_override.as_deref();
        let fallback;
        let themes: &[theme::ThemeEntry] = if self.available_themes.is_empty() {
            fallback = theme::builtin_theme_entries();
            &fallback
        } else {
            &self.available_themes
        };
        let columns = if is_mobile { 2 } else { 3 };
        let cards = |builtin: bool| -> Vec<El> {
            let prefix = if builtin { "theme" } else { "theme/omarchy" };
            themes
                .iter()
                .filter(|t| t.builtin == builtin)
                .map(|t| {
                    theme_card(
                        format!("{prefix}/{}", t.name),
                        &t.name,
                        chosen == Some(t.name.as_str()),
                        Some(t),
                        Some(t.name.clone()),
                    )
                })
                .collect()
        };
        let mut builtin = vec![theme_card(
            "theme/auto".into(),
            "System",
            chosen.is_none(),
            None,
            None,
        )];
        builtin.extend(cards(true));
        let omarchy = cards(false);

        let mut page = col()
            .child(group([
                font,
                setting("type", "Text size", size),
                self.zoom_setting(is_mobile),
                setting("play", "Animations", animations),
                setting("list", "Alternating row colors", stripes),
            ]))
            .child(
                col()
                    .w_full()
                    .gap(8.0)
                    .child(heading("Theme"))
                    .child(theme_grid(builtin, columns)),
            );
        if !omarchy.is_empty() {
            page = page.child(
                col()
                    .w_full()
                    .gap(8.0)
                    .child(heading("Omarchy"))
                    .child(theme_grid(omarchy, columns)),
            );
        }
        page
    }

    fn zoom_setting(&self, is_mobile: bool) -> El {
        let p = palette();
        let percent = self
            .zoom_slider_draft
            .unwrap_or(self.ui_zoom.target() * 100.0);
        let slider = crate::syntax::slider(
            "settings/app-zoom",
            percent,
            crate::zoom::MIN * 100.0,
            crate::zoom::MAX * 100.0,
            1.0,
            rgb(p.foreground),
            false,
            |s: &mut RustZone, percent, done, tx| {
                // Keep the slider's layout stable until the pointer is released.
                if done {
                    s.set_settings_zoom(percent / 100.0, tx);
                } else {
                    s.zoom_slider_draft = Some(percent);
                }
            },
        );
        let mut value = row().shrink_by(0.0).items_center().gap(6.0);
        // This follows the applied zoom, so it can't appear in the middle of a drag.
        if (self.ui_zoom.target() - 1.0).abs() > 0.004 {
            value = value.child(
                icon_button("settings/zoom-reset", "refresh", "Reset zoom")
                    .on_press_tx(|s: &mut RustZone, tx| s.set_settings_zoom(1.0, tx)),
            );
        }
        value = value.child(
            row()
                .w(42.0)
                .shrink_by(0.0)
                .justify_end()
                .child(title(&format!("{percent:.0}%"))),
        );
        let zoom = line("search");
        if is_mobile {
            // The slider gets its own line, long enough for a finger.
            return col()
                .w_full()
                .child(zoom.child(title("Zoom").grow(1.0)).child(value))
                .child(el().w_full().px(16.0).pb(12.0).child(slider));
        }
        zoom.child(title("Zoom"))
            .child(el().grow(1.0).min_w(0.0).px(6.0).child(slider))
            .child(value)
    }

    fn set_settings_zoom(&mut self, scale: f32, tx: &mut rune::Tx) {
        self.zoom_slider_draft = None;
        self.ui_zoom = crate::zoom::UiZoom::new(scale);
        self.save_ui_zoom();
        tx.instant();
    }

    fn account_settings(&self, is_mobile: bool) -> El {
        let p = palette();
        let is_dmu = crate::instance::dmu();
        let field = |glyph: &str, input: El| {
            row()
                .w_full()
                .h(46.0)
                .px(14.0)
                .items_center()
                .gap(12.0)
                .child(icon(glyph, 16.0, tint(p.foreground, 0xa0)))
                .child(
                    input
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .color(rgb(p.foreground)),
                )
        };
        let mut sign_in = col().w_full().gap(10.0);
        if is_dmu {
            let mut top = row()
                .w_full()
                .items_center()
                .justify_between()
                .child(heading("Automatic sign-in"));
            if self.has_saved_credentials {
                top = top.child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .child(icon("check", 14.0, rgb(p.green)))
                        .child(quiet("Saved")),
                );
            }
            sign_in = sign_in.child(top).child(
                group([
                    field(
                        "people",
                        text_input(&self.cred_username_edit, font_ui(13.0, 400.0))
                            .key("settings/username")
                            .label("DMU username or email")
                            .placeholder("Username or email", rgb(p.muted))
                            .on_edit(|s: &mut RustZone| &mut s.cred_username_edit)
                            .on_submit(|s: &mut RustZone, tx| s.submit_credentials_form(false, tx)),
                    ),
                    field(
                        "lock",
                        text_input(&self.cred_password_edit, font_ui(13.0, 400.0))
                            .key("settings/password")
                            .label("DMU password")
                            .secure()
                            .placeholder("Password", rgb(p.muted))
                            .on_edit(|s: &mut RustZone| &mut s.cred_password_edit)
                            .on_submit(|s: &mut RustZone, tx| s.submit_credentials_form(false, tx)),
                    ),
                ])
                .border(1.0, divider_color()),
            );
            if !self.keyring_available && !self.has_saved_credentials {
                sign_in = sign_in.child(quiet("Install secret-tool to save your password").wrap());
            }
        } else {
            sign_in = sign_in.child(group([setting(
                "key",
                "Institution",
                quiet(crate::instance::host()),
            )]));
        }
        if let Some(err) = &self.settings_account_error {
            sign_in = sign_in.child(
                text(err.as_str())
                    .key("settings/account-error")
                    .w_full()
                    .px(4.0)
                    .font(font_ui(12.5, 500.0))
                    .color(rgb(p.red))
                    .wrap(),
            );
        }
        let primary = if self.auth_in_progress {
            button_icon("settings/cancel-login", "close", "Cancel sign-in")
                .on_press(|s: &mut RustZone| s.cancel_browser_login())
        } else if is_dmu {
            let label = if self.keyring_available {
                "Save & Sign in"
            } else {
                "Sign in"
            };
            button_accent("settings/save-creds", label)
                .on_press(|s: &mut RustZone| s.save_dmu_credentials())
        } else {
            button_accent("settings/browser-login", "Sign in")
                .on_press(|s: &mut RustZone| s.start_browser_login_fresh())
        };
        sign_in = sign_in.child(primary.w_full().justify_center().py(11.0));

        let mut actions = Vec::new();
        if is_dmu {
            let label = if cfg!(target_os = "android") {
                "Sign in with SSO"
            } else {
                "Sign in with browser"
            };
            actions.push(action(
                "settings/browser-login",
                "external",
                label,
                p.foreground,
                move |s| {
                    if is_mobile {
                        s.settings_modal = false;
                    }
                    s.start_browser_login_fresh();
                },
            ));
        }
        actions.push(action(
            "settings/onboarding",
            "star",
            "Setup guide",
            p.foreground,
            |s| s.open_onboarding(),
        ));
        if is_dmu && self.has_saved_credentials {
            actions.push(action(
                "settings/clear-creds",
                "trash",
                "Forget password",
                p.foreground,
                |s| s.clear_dmu_credentials(),
            ));
        }
        actions.push(action(
            "settings/sign-out",
            "lock",
            "Sign out",
            p.red,
            |s| s.sign_out(),
        ));
        col().child(sign_in).child(group(actions))
    }

    fn alert_settings(&self) -> El {
        let p = palette();
        let on = self.state.notifications_enabled;
        let mut times = row().w_full().gap(8.0).flex_wrap();
        for (hours, label) in crate::alerts::LEAD_CHOICES {
            let active = self.state.reminder_hours.contains(&hours);
            times = times.child(motion::interactive(
                row()
                    .key(format!("settings/reminder/{hours}"))
                    .role("checkbox")
                    .label(label)
                    .help(if active { "On" } else { "Off" })
                    .focusable(true)
                    .h(34.0)
                    .px(12.0)
                    .items_center()
                    .gap(6.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(if active {
                        tint(p.accent, 0x28)
                    } else {
                        tint(p.foreground, 0x10)
                    })
                    .border(
                        1.0,
                        if active {
                            rgb(p.accent)
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.toggle_reminder(hours))
                    .child(title(label)),
            ));
        }
        col()
            .child(group([
                setting(
                    "bell",
                    "Notifications",
                    switch("settings/notifications", "Notifications", on, |s| {
                        s.state.notifications_enabled = !s.state.notifications_enabled;
                        s.state.save();
                    }),
                ),
                setting(
                    "refresh",
                    "Background checks",
                    switch(
                        "settings/background-checks",
                        "Background checks",
                        self.state.background_checks,
                        |s| {
                            s.state.background_checks = !s.state.background_checks;
                            s.state.save();
                        },
                    ),
                ),
            ]))
            .child(
                col()
                    .w_full()
                    .gap(10.0)
                    .child(heading("Deadline reminders"))
                    .child(times),
            )
    }

    fn storage_settings(&self) -> El {
        let stats = &self.cache_stats;
        let cached = row()
            .items_center()
            .gap(12.0)
            .child(quiet(cache::format_bytes(
                stats.previews_bytes + stats.resources_bytes,
            )))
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
            );
        let downloads = row()
            .items_center()
            .gap(12.0)
            .child(quiet(cache::format_bytes(stats.downloads_bytes)))
            .child(
                button_icon("settings/open-downloads", "folder_open", "Open")
                    .help("Open Downloads folder")
                    .on_press(|_: &mut RustZone| {
                        let dir = cache::downloads_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = crate::platform::open_target(&dir);
                    }),
            );
        col()
            .child(group([
                setting("layers", "Cache", cached),
                setting("download", "Downloads", downloads),
            ]))
            .child(self.update_settings())
    }

    fn update_settings(&self) -> El {
        let version = format!("Version {}", crate::updater::CURRENT_VERSION);
        if crate::updater::updates_managed_by_package() {
            return group([
                setting("refresh", &version, el()).help(crate::updater::PACKAGE_UPDATE_MESSAGE)
            ]);
        }
        let button = if let Some(info) = &self.update_available {
            let label = if self.update_installing {
                "Updating…".to_owned()
            } else {
                format!("Update to {}", info.version)
            };
            button_accent("settings/install-update", label)
                .on_press(|s: &mut RustZone| s.install_available_update())
        } else {
            let label = if self.update_checking {
                "Checking…"
            } else {
                "Check"
            };
            button_icon("settings/check-updates", "refresh", label)
                .help("Check for updates")
                .on_press(|s: &mut RustZone| s.check_for_updates(true))
        };
        let auto = switch(
            "settings/auto-update-toggle",
            "Check for updates automatically",
            self.state.auto_update_check,
            |s| s.toggle_auto_update_check(),
        );
        let mut updates = col().w_full().gap(10.0).child(group([
            setting("star", &version, button),
            setting("refresh", "Automatic checks", auto),
        ]));
        if self.update_installing {
            let progress = self.update_progress.as_ref();
            let detail = progress.and_then(|pr| match pr.total {
                Some(total) if pr.downloaded > 0 => Some(format!(
                    "{} / {}",
                    cache::format_bytes(pr.downloaded),
                    cache::format_bytes(total)
                )),
                _ if pr.downloaded > 0 => Some(cache::format_bytes(pr.downloaded)),
                _ => None,
            });
            updates = updates.child(crate::ui::progress_card(
                "settings/update-progress",
                progress.map_or("Installing update…", |pr| pr.stage.as_str()),
                detail.as_deref(),
                progress.and_then(|pr| pr.fraction),
                None,
                true,
            ));
        } else if let Some(status) = &self.update_status {
            updates = updates.child(quiet(status.as_str()).px(4.0).w_full().wrap());
        }
        updates
    }
}

#[cfg(test)]
mod tests {
    use crate::RustZone;

    fn open(width: f32, height: f32, tab: usize) -> rune::Runtime<RustZone> {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, height), 1.0);
        rt.update(|s, tx| {
            s.assignment = None;
            s.settings_modal = true;
            s.settings_tab = tab;
            tx.instant();
        });
        rt.frame(0.0);
        rt.frame(1.0);
        rt
    }

    fn tap(rt: &mut rune::Runtime<RustZone>, x: f32, y: f32) {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0);
    }

    #[test]
    fn tapping_the_dimmed_area_closes_settings_but_the_dialog_stays() {
        for (w, h) in [(390.0, 840.0), (1280.0, 900.0)] {
            let mut rt = open(w, h, 0);
            let card = rt.presented("modal/settings-card").unwrap().0;
            tap(&mut rt, card[0] + 8.0, card[1] + card[3] - 8.0);
            assert!(rt.state.settings_modal, "{w}: a tap inside keeps it open");
            tap(&mut rt, 5.0, h / 2.0);
            assert!(!rt.state.settings_modal, "{w}: a tap outside closes it");
        }
    }

    #[test]
    fn every_page_fits_phone_and_desktop() {
        let pages: [&[&str]; 4] = [
            &[
                "settings/font-dropdown-trigger",
                "settings/font-plus",
                "settings/app-zoom",
                "settings/motion",
            ],
            &["settings/onboarding", "settings/sign-out"],
            &["settings/clear-cache", "settings/open-downloads"],
            &[
                "settings/notifications",
                "settings/background-checks",
                "settings/reminder/1",
                "settings/reminder/168",
            ],
        ];
        for (w, h) in [
            (320.0, 640.0),
            (390.0, 840.0),
            (780.0, 560.0),
            (1280.0, 900.0),
        ] {
            for (tab, keys) in pages.iter().enumerate() {
                let rt = open(w, h, tab);
                let card = rt.presented("modal/settings-card").unwrap().0;
                assert!(card[0] >= 0.0 && card[0] + card[2] <= w && card[3] <= h);
                for key in keys.iter().chain(&["settings/close", "settings/tab/3"]) {
                    let r = rt
                        .presented(key)
                        .unwrap_or_else(|| panic!("{w} missing {key}"))
                        .0;
                    assert!(
                        r[2] > 0.0 && r[0] >= card[0] && r[0] + r[2] <= card[0] + card[2] + 0.5,
                        "{w} {key} {r:?} leaves {card:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn alternating_rows_switch_turns_off_and_on() {
        let mut rt = open(1280.0, 900.0, 0);
        assert!(rt.state.state.alternating_rows);
        rt.click("settings/alternating-rows");
        assert!(!rt.state.state.alternating_rows);
        rt.click("settings/alternating-rows");
        assert!(rt.state.state.alternating_rows);
    }

    #[test]
    fn animations_switch_turns_off_and_on() {
        let mut rt = open(1280.0, 900.0, 0);
        assert!(!rt.state.state.reduced_motion);
        rt.click("settings/motion");
        assert!(rt.state.state.reduced_motion);
        rt.click("settings/motion");
        assert!(!rt.state.state.reduced_motion);
    }
}
