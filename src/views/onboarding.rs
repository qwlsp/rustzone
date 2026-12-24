//! Animated, minimal 3-step onboarding experience:
//! 0. Welcome (choreographed staggered entrance + levitating R²L squircle with sheen)
//! 1. Single-entry DMU SSO + Microsoft MFA sign-in with optional OS keyring persistence
//! 2. Live theme picker & launch (staggered floating live palette chips)
use crate::{
    RustZone, instance, motion,
    theme::palette,
    ui::{
        contrast_text, divider_color, divider_subtle, font_ui, icon, icon_button, modal_shadow,
        r_lg, r_md, r_pill, r_sm, rgb, tint,
    },
};
use rune::{
    Beat, Color, Cursor, Easing, El, LoopSpec, Sequence, Transition, col, el, row, text, text_input,
};

// ── Reusable keyframe choreography ───────────────────────────────────────────

const HERO_ENTER: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).scale(0.82).translate(0.0, 14.0),
    Beat::new(0.26)
        .opacity(1.0)
        .scale(1.04)
        .translate(0.0, -2.0)
        .easing(Easing::EASE_OUT),
    Beat::new(0.42)
        .opacity(1.0)
        .scale(1.0)
        .translate(0.0, 0.0)
        .easing(Easing::EASE_IN_OUT),
];

const RISE_ENTER: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 10.0),
    Beat::new(0.28)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .easing(Easing::EASE_OUT),
];

const LOGO_ALIVE: &[Beat] = &[
    Beat::new(0.0).scale(1.0).rotate(-0.04),
    Beat::new(1.4)
        .scale(1.06)
        .rotate(0.04)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(2.8)
        .scale(1.0)
        .rotate(-0.04)
        .easing(Easing::EASE_IN_OUT),
];

const SIGNAL_WAVE: &[Beat] = &[
    Beat::new(0.0).opacity(0.22).scale(0.78),
    Beat::new(0.40)
        .opacity(1.0)
        .scale(1.08)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(0.80)
        .opacity(0.22)
        .scale(0.78)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(1.40).opacity(0.22).scale(0.78),
];

const CHIP_BREATHE: &[Beat] = &[
    Beat::new(0.0).scale(1.0).opacity(0.82),
    Beat::new(0.6)
        .scale(1.10)
        .opacity(1.0)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(1.2)
        .scale(1.0)
        .opacity(0.82)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(2.2).scale(1.0).opacity(0.82),
];

const CHECK_POP: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).scale(0.45).rotate(-0.22),
    Beat::new(0.26)
        .opacity(1.0)
        .scale(1.16)
        .rotate(0.05)
        .easing(Easing::EASE_OUT),
    Beat::new(0.42)
        .opacity(1.0)
        .scale(1.0)
        .rotate(0.0)
        .easing(Easing::EASE_IN_OUT),
];

fn step_transition() -> Transition {
    Transition::opacity().combined(Transition::scale(0.98))
}

fn stagger_rise(key: impl Into<String>, delay: f64, child: El) -> El {
    col()
        .key(key.into())
        .w_full()
        .items_center()
        .animate_if_enabled(LoopSpec::sequence(Sequence::new(RISE_ENTER).delay(delay)))
        .child(child)
}

fn primary_cta(key: &str, label: &str, trailing_icon: Option<&str>) -> El {
    let p = palette();
    let fg = contrast_text(p.accent);
    let mut btn = row()
        .key(key)
        .px(24.0)
        .py(11.0)
        .items_center()
        .justify_center()
        .gap(8.0)
        .radius(r_pill())
        .continuous_corners()
        .fill(rgb(p.accent))
        .hover_fill(tint(p.accent, 0xe8))
        .motion(motion::snappy())
        .cursor(Cursor::Pointer)
        .child(text(label).font(font_ui(13.5, 600.0)).color(fg));
    if let Some(ic) = trailing_icon {
        btn = btn.child(icon(ic, 14.0, fg));
    }
    motion::interactive(btn)
}

fn quiet_link(key: &str, label: &str) -> El {
    let p = palette();
    motion::interactive(
        el().key(key)
            .px(12.0)
            .py(6.0)
            .radius(r_pill())
            .hover_fill(tint(p.foreground, 0x0e))
            .motion(motion::snappy())
            .cursor(Cursor::Pointer)
            .child(text(label).font(font_ui(12.0, 500.0)).color(rgb(p.muted))),
    )
}

fn quiet_icon_link(key: &str, icon_name: &str, label: &str) -> El {
    let p = palette();
    motion::interactive(
        row()
            .key(key)
            .px(10.0)
            .py(6.0)
            .items_center()
            .gap(5.0)
            .radius(r_pill())
            .hover_fill(tint(p.foreground, 0x0e))
            .motion(motion::snappy())
            .cursor(Cursor::Pointer)
            .child(icon(icon_name, 12.5, rgb(p.muted)))
            .child(text(label).font(font_ui(12.0, 500.0)).color(rgb(p.muted))),
    )
}

/// Reusable pure-black R²L squircle tile with vivid green D2L underline bar.
fn r2l_tile(size: f32, radius: f32, shimmer: bool) -> El {
    let brand_green: u32 = 0x34e82a;
    let mark = (size * 0.86).round();
    let mut tile = el()
        .size(size, size)
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius)
        .fill(Color::BLACK)
        .border(1.0, tint(0xffffff, 0x22))
        .center()
        .child(
            el().size(mark, mark)
                .child(el().absolute(0.0, 0.0).size(mark, mark).child(icon(
                    "brand",
                    mark,
                    Color::WHITE,
                )))
                .child(
                    el().key("onboard/r2l-bar")
                        .absolute(0.0, 0.0)
                        .size(mark, mark)
                        .child(icon("brand-bar", mark, rgb(brand_green))),
                ),
        );
    if shimmer {
        tile = tile.child(
            el().key("onboard/r2l-shimmer")
                .absolute(0.0, -size * 0.25)
                .w(size * 0.34)
                .h(size * 1.5)
                .rotate(0.32)
                .fill(tint(0xffffff, 0x34))
                .animate_if_enabled(
                    LoopSpec::slide(2.2, [-1.8, 0.0], [4.5, 0.0]).easing(Easing::LINEAR),
                ),
        );
    }
    tile
}

impl RustZone {
    pub fn onboarding_modal(&self) -> El {
        let p = palette();
        let step = self.onboarding_step.min(2);

        // Slim animated segmented progress bars
        let mut progress_bars = row().items_center().gap(6.0);
        for ix in 0..3 {
            let is_cur = ix == step;
            let is_done = ix < step;
            let bar_w = if is_cur { 28.0 } else { 14.0 };
            let bar_fill = if is_cur {
                rgb(p.accent)
            } else if is_done {
                tint(p.accent, 0x80)
            } else {
                tint(p.foreground, 0x1e)
            };
            progress_bars = progress_bars.child(
                el().key(format!("onboard/seg/{ix}"))
                    .w(bar_w)
                    .h(4.0)
                    .radius(2.0)
                    .fill(bar_fill)
                    .motion(motion::smooth())
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.onboarding_step = ix),
            );
        }

        let top_bar = row()
            .w_full()
            .px(18.0)
            .pt(16.0)
            .pb(4.0)
            .items_center()
            .justify_between()
            .child(if step > 0 {
                icon_button("onboard/back", "back", "Back").on_press(|s: &mut RustZone| {
                    s.onboarding_step = s.onboarding_step.saturating_sub(1);
                })
            } else {
                el().size(28.0, 28.0)
            })
            .child(progress_bars)
            .child(
                icon_button("onboard/close", "close", "Close")
                    .on_press(|s: &mut RustZone| s.finish_onboarding()),
            );

        // Step content — clean, spacious, custom kinetic visual per step
        let step_body = match step {
            0 => {
                // ── Step 0: Minimal Welcome — Silky Tilting R²L + Gloss Sheen
                let hero = el()
                    .key("onboard/s0-hero-enter")
                    .animate_if_enabled(LoopSpec::sequence(Sequence::new(HERO_ENTER)))
                    .child(
                        el().key("onboard/r2l-alive")
                            .animate_if_enabled(LoopSpec::sequence(Sequence::new(LOGO_ALIVE)))
                            .child(r2l_tile(88.0, 22.0, false)),
                    );

                col()
                    .w_full()
                    .items_center()
                    .gap(22.0)
                    .child(hero)
                    .child(
                        col()
                            .items_center()
                            .gap(8.0)
                            .child(stagger_rise(
                                "onboard/s0-title",
                                0.08,
                                text("Welcome to RustZone")
                                    .font(font_ui(25.0, 700.0))
                                    .color(rgb(p.foreground)),
                            ))
                            .child(stagger_rise(
                                "onboard/s0-sub",
                                0.14,
                                text("Let's get you set up.")
                                    .font(font_ui(13.5, 400.0))
                                    .color(rgb(p.muted)),
                            )),
                    )
                    .child(stagger_rise(
                        "onboard/s0-cta",
                        0.20,
                        col()
                            .items_center()
                            .gap(8.0)
                            .pt(6.0)
                            .child(
                                primary_cta("onboard/start", "Get Started", Some("arrow"))
                                    .on_press(|s: &mut RustZone| s.onboarding_step = 1),
                            )
                            .child(
                                quiet_link("onboard/skip-all", "Skip setup")
                                    .on_press(|s: &mut RustZone| s.finish_onboarding()),
                            ),
                    ))
            }
            1 => {
                // ── Step 1: Unified Sign-in (Credentials + SSO + MFA) ────────
                let is_dmu = instance::dmu();
                let signed_in =
                    self.onboarding_signed_in || (!self.offline && self.client.is_some());

                let wave_color = if signed_in {
                    0x34e82a
                } else if self.auth_in_progress {
                    p.accent
                } else {
                    p.muted
                };

                // 5 staggered kinetic signal bars streaming between R²L and Brightspace
                let mut bridge_bars = row().items_center().gap(7.0);
                let bar_heights = [10.0, 16.0, 22.0, 16.0, 10.0];
                for (ix, &h) in bar_heights.iter().enumerate() {
                    let delay = ix as f64 * 0.14;
                    bridge_bars = bridge_bars.child(
                        el().key(format!("onboard/wave/{ix}"))
                            .w(4.0)
                            .h(h)
                            .radius(2.0)
                            .fill(rgb(wave_color))
                            .animate_if_enabled(LoopSpec::sequence(
                                Sequence::new(SIGNAL_WAVE).delay(delay),
                            )),
                    );
                }

                // Right endpoint node (SSO / connecting / verified)
                let right_node = {
                    let node_ic = if self.auth_in_progress {
                        icon("refresh", 20.0, rgb(p.accent))
                            .key("onboard/node-spin")
                            .animate_if_enabled(LoopSpec::rotation(0.9))
                    } else if signed_in {
                        el().key("onboard/node-check-pop")
                            .animate_if_enabled(LoopSpec::sequence(
                                Sequence::new(CHECK_POP).delay(0.10),
                            ))
                            .child(icon("check", 22.0, Color::WHITE))
                    } else {
                        icon("lock", 20.0, rgb(p.foreground)).key("onboard/node-lock")
                    };

                    let mut box_el = el()
                        .size(56.0, 56.0)
                        .radius(15.0)
                        .continuous_corners()
                        .clip_rounded(15.0)
                        .fill(if signed_in {
                            rgb(0x16a34a)
                        } else {
                            rgb(p.background)
                        })
                        .border(
                            1.0,
                            if signed_in {
                                tint(0x34e82a, 0x88)
                            } else if self.auth_in_progress {
                                tint(p.accent, 0x88)
                            } else {
                                divider_color()
                            },
                        )
                        .center()
                        .child(node_ic);

                    if signed_in && self.auth_in_progress && !motion::reduced_motion() {
                        box_el = box_el.child(
                            el().key("onboard/verified-sheen")
                                .absolute(0.0, -14.0)
                                .w(20.0)
                                .h(84.0)
                                .rotate(0.32)
                                .fill(tint(0xffffff, 0x38))
                                .animate_if_enabled(
                                    LoopSpec::slide(2.2, [-1.8, 0.0], [4.5, 0.0])
                                        .easing(Easing::LINEAR),
                                ),
                        );
                    }
                    box_el
                };

                let connection_stage = el()
                    .key("onboard/s1-hero-enter")
                    .animate_if_enabled(LoopSpec::sequence(Sequence::new(HERO_ENTER)))
                    .child(
                        row()
                            .items_center()
                            .justify_center()
                            .gap(18.0)
                            .py(4.0)
                            .child(r2l_tile(52.0, 14.0, false))
                            .child(bridge_bars)
                            .child(right_node),
                    );

                let heading = if signed_in {
                    "You're signed in".to_owned()
                } else if is_dmu {
                    "Sign in with DMU".to_owned()
                } else {
                    format!("Sign in to {}", instance::host())
                };

                let subtitle = if self.auth_in_progress {
                    self.status_message
                        .as_deref()
                        .unwrap_or("Finish sign-in in the browser window")
                } else if signed_in {
                    if self.has_saved_credentials {
                        "Auto sign-in enabled"
                    } else {
                        "Connected to LearningZone"
                    }
                } else if is_dmu {
                    "DMU credentials"
                } else {
                    "Browser SSO"
                };

                let mut body = col()
                    .w_full()
                    .items_center()
                    .gap(16.0)
                    .child(connection_stage)
                    .child(
                        col()
                            .w_full()
                            .items_center()
                            .gap(6.0)
                            .child(stagger_rise(
                                "onboard/s1-title",
                                0.08,
                                text(heading)
                                    .font(font_ui(22.0, 700.0))
                                    .color(rgb(p.foreground)),
                            ))
                            .child(stagger_rise(
                                "onboard/s1-sub",
                                0.14,
                                text(subtitle)
                                    .w_full()
                                    .align(rune::Align::Center)
                                    .font(font_ui(13.0, 400.0))
                                    .color(rgb(p.muted))
                                    .wrap(),
                            )),
                    );

                if !signed_in && is_dmu {
                    let remember = self.onboarding_remember_creds && self.keyring_available;
                    let remember_row = if self.keyring_available {
                        let check_box = el()
                            .size(16.0, 16.0)
                            .radius(4.0)
                            .fill(if remember {
                                rgb(p.accent)
                            } else {
                                rgb(p.background)
                            })
                            .border(
                                1.0,
                                if remember {
                                    rgb(p.accent)
                                } else {
                                    divider_color()
                                },
                            )
                            .center()
                            .child(if remember {
                                icon("check", 11.0, contrast_text(p.accent))
                            } else {
                                el()
                            });
                        row()
                            .key("onboard/remember-toggle")
                            .w_full()
                            .px(2.0)
                            .py(2.0)
                            .items_center()
                            .gap(7.0)
                            .cursor(Cursor::Pointer)
                            .on_press(|s: &mut RustZone| {
                                s.onboarding_remember_creds = !s.onboarding_remember_creds;
                            })
                            .child(check_box)
                            .child(icon(
                                "key",
                                12.5,
                                if remember {
                                    rgb(p.accent)
                                } else {
                                    rgb(p.muted)
                                },
                            ))
                            .child(
                                text("Stay signed in")
                                    .font(font_ui(12.0, 500.0))
                                    .color(rgb(p.muted)),
                            )
                    } else {
                        row()
                            .w_full()
                            .px(2.0)
                            .items_center()
                            .gap(6.0)
                            .child(icon("key", 12.5, rgb(p.muted)))
                            .child(
                                text("Install secret-tool for auto sign-in")
                                    .font(font_ui(11.5, 400.0))
                                    .color(rgb(p.muted))
                                    .wrap(),
                            )
                    };

                    body = body.child(stagger_rise(
                        "onboard/s1-form",
                        0.16,
                        col()
                            .w_full()
                            .max_w(350.0)
                            .gap(9.0)
                            .child(
                                row()
                                    .w_full()
                                    .px(12.0)
                                    .py(9.0)
                                    .items_center()
                                    .gap(9.0)
                                    .radius(r_md())
                                    .fill(rgb(p.background))
                                    .border(1.0, divider_color())
                                    .child(icon("people", 14.0, rgb(p.muted)))
                                    .child(
                                        text_input(&self.cred_username_edit, font_ui(13.0, 400.0))
                                            .key("onboard/username")
                                            .label("DMU username or email")
                                            .single_line()
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .color(rgb(p.foreground))
                                            .placeholder("Username or email", rgb(p.muted))
                                            .on_edit(|s: &mut RustZone| &mut s.cred_username_edit)
                                            .on_submit(|s: &mut RustZone, tx| {
                                                s.submit_credentials_form(true, tx)
                                            }),
                                    ),
                            )
                            .child(
                                row()
                                    .w_full()
                                    .px(12.0)
                                    .py(9.0)
                                    .items_center()
                                    .gap(9.0)
                                    .radius(r_md())
                                    .fill(rgb(p.background))
                                    .border(1.0, divider_color())
                                    .child(icon("lock", 14.0, rgb(p.muted)))
                                    .child(
                                        text_input(&self.cred_password_edit, font_ui(13.0, 400.0))
                                            .key("onboard/password")
                                            .label("DMU password")
                                            .single_line()
                                            .secure()
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .color(rgb(p.foreground))
                                            .placeholder("Password", rgb(p.muted))
                                            .on_edit(|s: &mut RustZone| &mut s.cred_password_edit)
                                            .on_submit(|s: &mut RustZone, tx| {
                                                s.submit_credentials_form(true, tx)
                                            }),
                                    ),
                            )
                            .child(remember_row),
                    ));
                }

                if let Some(err) = &self.onboarding_error {
                    body = body.child(
                        el().w_full()
                            .max_w(350.0)
                            .px(12.0)
                            .py(8.0)
                            .radius(r_sm())
                            .fill(tint(p.red, 0x20))
                            .border(1.0, tint(p.red, 0x55))
                            .child(
                                text(err.as_str())
                                    .w_full()
                                    .align(rune::Align::Center)
                                    .font(font_ui(12.0, 500.0))
                                    .color(rgb(p.red))
                                    .wrap(),
                            ),
                    );
                }

                let cta = if signed_in {
                    col()
                        .items_center()
                        .gap(8.0)
                        .pt(2.0)
                        .child(
                            primary_cta("onboard/next-1", "Continue", Some("arrow"))
                                .on_press(|s: &mut RustZone| s.onboarding_step = 2),
                        )
                        .child(
                            quiet_icon_link("onboard/reauth", "refresh", "Sign in again")
                                .on_press(|s: &mut RustZone| s.start_browser_login_fresh()),
                        )
                } else if self.auth_in_progress {
                    col()
                        .items_center()
                        .gap(8.0)
                        .child(primary_cta(
                            "onboard/signing-in",
                            "Waiting for browser…",
                            None,
                        ))
                        .child(
                            quiet_icon_link("onboard/cancel-login", "close", "Cancel")
                                .on_press(|s: &mut RustZone| s.cancel_browser_login()),
                        )
                } else if is_dmu {
                    col()
                        .items_center()
                        .gap(8.0)
                        .child(
                            primary_cta("onboard/sign-in-submit", "Sign in", Some("arrow"))
                                .on_press(|s: &mut RustZone| s.submit_onboarding_login()),
                        )
                        .child(
                            row()
                                .items_center()
                                .gap(6.0)
                                .child(
                                    quiet_icon_link("onboard/browser-only", "external", "Browser")
                                        .on_press(|s: &mut RustZone| s.start_browser_login_fresh()),
                                )
                                .child(
                                    quiet_icon_link("onboard/paste-cookie", "clipboard", "Cookie")
                                        .on_press(|s: &mut RustZone| s.cookie_modal = true),
                                )
                                .child(
                                    quiet_icon_link("onboard/skip-1", "arrow", "Skip")
                                        .on_press(|s: &mut RustZone| s.onboarding_step = 2),
                                ),
                        )
                } else {
                    col()
                        .items_center()
                        .gap(8.0)
                        .child(
                            primary_cta(
                                "onboard/browser-login",
                                "Sign in with Browser",
                                Some("external"),
                            )
                            .on_press(|s: &mut RustZone| s.start_browser_login_fresh()),
                        )
                        .child(
                            row()
                                .items_center()
                                .gap(8.0)
                                .child(
                                    quiet_icon_link("onboard/paste-cookie", "clipboard", "Cookie")
                                        .on_press(|s: &mut RustZone| s.cookie_modal = true),
                                )
                                .child(
                                    quiet_icon_link("onboard/skip-1", "arrow", "Skip")
                                        .on_press(|s: &mut RustZone| s.onboarding_step = 2),
                                ),
                        )
                };

                body.child(stagger_rise("onboard/s1-cta", 0.20, cta))
            }
            _ => {
                // ── Step 3: Live Theme Picker — Pulsing Live Palette Chips ───
                let palette_chip = |key: &str, color: u32, delay: f64| {
                    el().key(key)
                        .size(34.0, 34.0)
                        .radius(10.0)
                        .continuous_corners()
                        .fill(rgb(color))
                        .border(1.0, tint(p.foreground, 0x26))
                        .motion(motion::smooth())
                        .animate_if_enabled(LoopSpec::sequence(
                            Sequence::new(CHIP_BREATHE).delay(delay),
                        ))
                };

                let floating_palette = el()
                    .key("onboard/s3-hero-enter")
                    .animate_if_enabled(LoopSpec::sequence(Sequence::new(HERO_ENTER)))
                    .child(
                        row()
                            .items_center()
                            .justify_center()
                            .gap(10.0)
                            .py(6.0)
                            .child(palette_chip("ob/chip-bg", p.background, 0.0))
                            .child(palette_chip("ob/chip-acc", p.accent, 0.22))
                            .child(palette_chip("ob/chip-grn", p.green, 0.44))
                            .child(palette_chip("ob/chip-blu", p.blue, 0.66)),
                    );

                let render_swatch = |key: String,
                                     label: String,
                                     bg: u32,
                                     acc: u32,
                                     grn: u32,
                                     active: bool,
                                     target: Option<String>| {
                    motion::interactive_card(
                        row()
                            .key(key)
                            .grow(1.0)
                            .min_w(0.0)
                            .px(10.0)
                            .py(9.0)
                            .items_center()
                            .justify_between()
                            .gap(6.0)
                            .radius(r_md())
                            .continuous_corners()
                            .fill(if active {
                                tint(p.accent, 0x24)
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
                            .on_press(move |s: &mut RustZone| s.set_theme_override(target.clone()))
                            .child(
                                text(label)
                                    .font(font_ui(11.5, if active { 600.0 } else { 500.0 }))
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
                                        el().size(8.0, 8.0)
                                            .radius(4.0)
                                            .fill(rgb(bg))
                                            .border(1.0, tint(p.foreground, 0x30)),
                                    )
                                    .child(el().size(8.0, 8.0).radius(4.0).fill(rgb(acc)))
                                    .child(el().size(8.0, 8.0).radius(4.0).fill(rgb(grn))),
                            ),
                    )
                };

                let mut tiles: Vec<El> = Vec::new();
                tiles.push(render_swatch(
                    "ob-theme/auto".into(),
                    "System".into(),
                    p.background,
                    p.accent,
                    p.green,
                    self.state.theme_override.is_none(),
                    None,
                ));
                let fallback_themes;
                let theme_entries: &[crate::theme::ThemeEntry] = if self.available_themes.is_empty()
                {
                    fallback_themes = crate::theme::builtin_theme_entries();
                    &fallback_themes
                } else {
                    &self.available_themes
                };
                for entry in theme_entries.iter().filter(|e| e.builtin).take(8) {
                    let active = self.state.theme_override.as_deref() == Some(entry.name.as_str());
                    tiles.push(render_swatch(
                        format!("ob-theme/{}", entry.name),
                        entry.name.clone(),
                        entry.background,
                        entry.accent,
                        entry.green,
                        active,
                        Some(entry.name.clone()),
                    ));
                }

                let mut theme_grid = col().w_full().gap(8.0);
                let mut iter = tiles.into_iter();
                loop {
                    let mut r = row().w_full().gap(8.0);
                    let mut count = 0;
                    for _ in 0..3 {
                        if let Some(tile) = iter.next() {
                            r = r.child(tile);
                            count += 1;
                        }
                    }
                    if count == 0 {
                        break;
                    }
                    for _ in count..3 {
                        r = r.child(el().grow(1.0).min_w(0.0));
                    }
                    theme_grid = theme_grid.child(r);
                }

                col()
                    .w_full()
                    .items_center()
                    .gap(18.0)
                    .child(floating_palette)
                    .child(
                        col()
                            .w_full()
                            .items_center()
                            .gap(6.0)
                            .child(stagger_rise(
                                "onboard/s3-title",
                                0.08,
                                text("Make it yours")
                                    .font(font_ui(22.0, 700.0))
                                    .color(rgb(p.foreground)),
                            ))
                            .child(stagger_rise(
                                "onboard/s3-sub",
                                0.14,
                                text("Tap any theme to preview it live")
                                    .w_full()
                                    .align(rune::Align::Center)
                                    .font(font_ui(13.0, 400.0))
                                    .color(rgb(p.muted))
                                    .wrap(),
                            )),
                    )
                    .child(stagger_rise("onboard/s3-grid", 0.18, theme_grid))
                    .child(stagger_rise(
                        "onboard/s3-cta",
                        0.24,
                        el().pt(4.0).child(
                            primary_cta("onboard/finish", "Launch RustZone", Some("arrow"))
                                .on_press(|s: &mut RustZone| s.finish_onboarding()),
                        ),
                    ))
            }
        };

        let animated_step = col()
            .key(format!("onboard/step/{step}"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(crate::ui::scroll_spec())
            .transition(step_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .justify_center()
                    .px(24.0)
                    .pb(24.0)
                    .pt(8.0)
                    .child(step_body),
            );

        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("modal/onboarding-card")
            .w_full()
            .max_w(540.0)
            .max_h(520.0)
            .min_h(400.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(top_bar)
            .child(animated_step);

        el().key("modal/onboarding")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .px(16.0)
            .py(16.0)
            .fill(Color::BLACK.alpha(if cfg!(target_os = "android") {
                0.70
            } else {
                0.60
            }))
            .center()
            .transition(motion::backdrop_transition())
            .transition_motion(motion::snappy(), motion::snappy())
            .modal(true, |_: &mut RustZone| {})
            .child(card)
    }
}

use crate::motion::MotionExt as _;
