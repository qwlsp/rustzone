//! Shared Rune UI primitives, theme color conversions, typography helpers, and controls.
use crate::assets::icon_by_name;
use crate::motion;
use crate::theme::{Theme, palette};
use rune::{
    Color, Cursor, El, Family, ScrollSpec, Shadow, TextStyle, el, icon as rune_icon, row, text,
};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

fn intern_font_name(name: &str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&existing) = guard.get(name) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    guard.insert(leaked);
    leaked
}

pub(crate) fn resolve_ui_family(font: &str) -> Family {
    let t = font.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("monospace") || t.eq_ignore_ascii_case("mono") {
        Family::SystemMono
    } else if t.eq_ignore_ascii_case("sans-serif")
        || t.eq_ignore_ascii_case("sans")
        || t.eq_ignore_ascii_case("system")
        || t == ".AppleSystemUIFont"
    {
        Family::Sans
    } else {
        Family::Named(intern_font_name(t))
    }
}

fn resolve_prose_family(font: &str) -> Family {
    let t = font.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("sans-serif") || t == ".AppleSystemUIFont" {
        Family::Sans
    } else {
        Family::Named(intern_font_name(t))
    }
}

fn cached_families() -> (Family, Family) {
    thread_local! {
        static FAMILIES: RefCell<Option<(Rc<Theme>, Family, Family)>> = const { RefCell::new(None) };
    }
    let active = palette();
    FAMILIES.with(|slot| {
        if let Some((ref prev, ui, prose)) = *slot.borrow()
            && Rc::ptr_eq(prev, &active)
        {
            return (ui, prose);
        }
        let ui = resolve_ui_family(&active.font);
        let prose = resolve_prose_family(&active.prose_font);
        *slot.borrow_mut() = Some((active, ui, prose));
        (ui, prose)
    })
}

fn ui_family() -> Family {
    cached_families().0
}

fn prose_family() -> Family {
    cached_families().1
}

fn srgb_decode(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts a 24-bit sRGB hex color (`0xRRGGBB`) to Rune's linear sRGB `Color`.
pub fn rgb(hex: u32) -> Color {
    static LINEAR: std::sync::LazyLock<[f32; 256]> =
        std::sync::LazyLock::new(|| std::array::from_fn(|i| srgb_decode(i as f32 / 255.)));
    let channel = |shift: u32| LINEAR[((hex >> shift) & 255) as usize];
    Color {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: 1.,
    }
}

/// Returns a soft translucent tint of a 24-bit RGB theme color (`alpha` in `0x00..=0xff`).
pub fn tint(hex: u32, alpha: u8) -> Color {
    rgb(hex).alpha(f32::from(alpha) / 255.0)
}

/// Scales a design-time pixel font size proportionally to the active base font size.
pub fn fs(base_px: f32) -> f32 {
    let scale = (palette().font_size / 14.0).clamp(0.85, 1.65);
    (base_px * scale).round()
}

pub fn r_sm() -> f32 {
    palette().radius.max(5.0)
}

pub fn r_md() -> f32 {
    palette().radius.max(8.0)
}

pub fn r_lg() -> f32 {
    palette().radius.max(12.0)
}

pub fn r_pill() -> f32 {
    palette().radius.max(6.0)
}

pub fn font_ui(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(fs(size), weight).family(ui_family())
}

pub fn font_mono(size: f32, weight: f32) -> TextStyle {
    #[cfg(target_os = "windows")]
    let family = Family::Named(if crate::theme::has_cascadia() {
        "Cascadia Mono"
    } else {
        "Consolas"
    });
    #[cfg(target_os = "macos")]
    let family = {
        static NAME: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(crate::theme::macos_monospace_font);
        Family::Named(NAME.as_str())
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let family = ui_family();
    TextStyle::new(fs(size), weight).family(family)
}

pub fn font_prose(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(fs(size), weight)
        .family(prose_family())
        .lh(fs(size) * 1.6)
}

pub fn divider_color() -> Color {
    tint(palette().foreground, 0x1c)
}

pub fn divider_subtle() -> Color {
    tint(palette().foreground, 0x14)
}

pub fn h_divider() -> El {
    el().w_full().h(1.0).fill(divider_color())
}

pub fn v_divider(height: f32) -> El {
    el().w(1.0).h(height).fill(divider_color())
}

/// Draggable vertical pane splitter: 5px hit target with a centered 1px hairline
/// that lights up with the theme accent on hover.
pub fn v_splitter(key: &'static str, tooltip: &'static str) -> El {
    let p = palette();
    motion::interactive_row(
        el().key(key)
            .w(5.0)
            .h_full()
            .shrink_by(0.0)
            .center()
            .help(tooltip)
            .cursor(Cursor::ResizeColumn)
            .fill(Color::TRANSPARENT)
            .hover_fill(tint(p.accent, 0x38))
            .press_fill(tint(p.accent, 0x60))
            .child(el().w(1.0).h_full().fill(divider_color())),
    )
}

pub fn card_shadow() -> Shadow {
    Shadow {
        x: 0.0,
        y: 3.0,
        blur: 10.0,
        spread: 0.0,
        color: Color::BLACK.alpha(0.30),
        inset: false,
    }
}

pub fn modal_shadow() -> Shadow {
    Shadow {
        x: 0.0,
        y: 10.0,
        blur: 28.0,
        spread: 0.0,
        color: Color::BLACK.alpha(0.48),
        inset: false,
    }
}

/// Themed hover tooltip appearance matching the active RustZone palette, font, and corner radius.
pub fn tooltip_look() -> rune::HelpLook {
    let p = palette();
    let is_dark = {
        let r = ((p.background >> 16) & 0xff) as f32;
        let g = ((p.background >> 8) & 0xff) as f32;
        let b = (p.background & 0xff) as f32;
        (0.299 * r + 0.587 * g + 0.114 * b) < 128.0
    };
    rune::HelpLook::system(is_dark)
        .fill(rgb(p.raised))
        .ink(rgb(p.foreground))
        .ring(1.0, tint(p.foreground, 0x22))
        .radius(r_sm())
        .padding(9.0, 5.0)
        .font(font_ui(11.5, 500.0).lh(15.0))
        .gap(6.0)
        .delay(0.18)
        .skip_delay(0.18)
        .fade(0.06, 0.05, 0.98)
        .shadows([card_shadow()])
        .keycaps(
            tint(p.foreground, 0x14),
            rgb(p.muted),
            font_ui(10.5, 600.0).lh(11.0),
            false,
        )
}

pub fn cmd_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    }
}

pub fn alt_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌥"
    } else {
        "Alt"
    }
}

pub fn icon(name: &str, size: f32, color: Color) -> El {
    rune_icon(icon_by_name(name), size).color(color)
}

pub fn icon_fg(name: &str) -> El {
    icon(name, 16.0, rgb(palette().foreground))
}

pub fn icon_button(key: impl Into<String>, name: &str, hint: &str) -> El {
    icon_control(key, hint, icon_fg(name))
}

/// Calm-at-rest secondary icon button for dense list rows (muted until hovered).
pub fn quiet_icon_button(key: impl Into<String>, name: &str, hint: &str) -> El {
    let p = palette();
    icon_control(key, hint, icon(name, 15.0, tint(p.foreground, 0x88)))
        .size(30.0, 30.0)
        .radius(r_sm())
        .hover_brightness(1.35)
}

pub fn mono_caption(label: impl Into<String>) -> El {
    text(label.into())
        .font(font_mono(11.5, 500.0))
        .color(rgb(palette().muted))
}

/// Compact pill badge for item counts in sidebars, headers, and module rows.
pub fn count_badge(label: impl Into<String>, active: bool) -> El {
    let p = palette();
    el().min_w(22.0)
        .px(7.0)
        .py(2.0)
        .center()
        .shrink_by(0.0)
        .radius(r_pill())
        .continuous_corners()
        .fill(if active {
            tint(p.accent, 0x26)
        } else {
            tint(p.foreground, 0x0f)
        })
        .border(
            1.0,
            if active {
                tint(p.accent, 0x44)
            } else {
                tint(p.foreground, 0x16)
            },
        )
        .child(
            text(label.into())
                .font(font_mono(11.0, 600.0))
                .color(if active { rgb(p.accent) } else { rgb(p.muted) }),
        )
}

pub fn icon_control(key: impl Into<String>, hint: &str, child: El) -> El {
    let p = palette();
    motion::interactive(
        el().key(key.into())
            .role("button")
            .label(hint)
            .help(hint)
            .size(34.0, 34.0)
            .center()
            .radius(r_md())
            .continuous_corners()
            .cursor(Cursor::Pointer)
            .hover_fill(tint(p.foreground, 0x14))
            .press_fill(tint(p.foreground, 0x20))
            .child(child),
    )
}

pub fn caption(label: impl Into<String>) -> El {
    text(label.into())
        .font(font_ui(12.0, 400.0))
        .color(rgb(palette().muted))
}

pub fn rim_colors() -> (Color, Color) {
    let p = palette();
    let bg_luma = (((p.background >> 16) & 0xff) as f32 * 0.299)
        + (((p.background >> 8) & 0xff) as f32 * 0.587)
        + ((p.background & 0xff) as f32 * 0.114);
    if bg_luma > 128.0 {
        (tint(0x000000, 0x14), tint(0x000000, 0x24))
    } else {
        (tint(0xffffff, 0x24), tint(p.foreground, 0x0e))
    }
}

pub fn button(key: impl Into<String>, label: impl Into<String>) -> El {
    let p = palette();
    let (rim_top, rim_bot) = rim_colors();
    let label = label.into();
    let mut b = motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .px(13.0)
            .py(7.0)
            .items_center()
            .gap(7.0)
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.raised))
            .border_gradient(1.0, rim_top, rim_bot)
            .hover_fill(tint(p.foreground, 0x16))
            .hover_border(tint(p.foreground, 0x2e))
            .press_fill(tint(p.foreground, 0x22))
            .cursor(Cursor::Pointer),
    );
    if !label.is_empty() {
        b = b.child(
            text(label)
                .font(font_ui(12.5, 500.0))
                .color(rgb(p.foreground)),
        );
    }
    b
}

pub fn button_accent(key: impl Into<String>, label: impl Into<String>) -> El {
    let p = palette();
    let fg = contrast_text(p.accent);
    motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .px(14.0)
            .py(7.5)
            .items_center()
            .gap(7.0)
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.accent))
            .border_gradient(1.0, tint(0xffffff, 0x38), tint(0x000000, 0x22))
            .hover_brightness(1.08)
            .press_brightness(0.92)
            .cursor(Cursor::Pointer)
            .child(text(label.into()).font(font_ui(12.5, 600.0)).color(fg)),
    )
}

pub fn button_icon(key: impl Into<String>, icon_name: &str, label: impl Into<String>) -> El {
    let p = palette();
    let label = label.into();
    button(key, "")
        .child(icon(icon_name, 14.0, rgb(p.foreground)))
        .child(
            text(label)
                .font(font_ui(12.5, 500.0))
                .color(rgb(p.foreground)),
        )
}

pub fn button_icon_accent(key: impl Into<String>, icon_name: &str, label: impl Into<String>) -> El {
    let p = palette();
    let fg = contrast_text(p.accent);
    motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .px(14.0)
            .py(7.5)
            .items_center()
            .gap(7.0)
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.accent))
            .border_gradient(1.0, tint(0xffffff, 0x38), tint(0x000000, 0x22))
            .hover_brightness(1.08)
            .press_brightness(0.92)
            .cursor(Cursor::Pointer)
            .child(icon(icon_name, 14.0, fg))
            .child(text(label.into()).font(font_ui(12.5, 600.0)).color(fg)),
    )
}

pub fn glass_tokens() -> (Color, Color, Color) {
    let p = palette();
    let bg_luma = (((p.background >> 16) & 0xff) as f32 * 0.299)
        + (((p.background >> 8) & 0xff) as f32 * 0.587)
        + ((p.background & 0xff) as f32 * 0.114);
    if bg_luma > 128.0 {
        (
            tint(p.panel, 0xEC),
            tint(0xffffff, 0x90),
            tint(0x000000, 0x1A),
        )
    } else {
        (
            tint(p.panel, 0xE6),
            tint(0xffffff, 0x24),
            tint(0x000000, 0x3C),
        )
    }
}

pub fn glass_circle_button(key: impl Into<String>, icon_name: &str, hint: &str) -> El {
    let p = palette();
    let (fill, rim, shadow) = glass_tokens();
    motion::interactive(
        el().key(key.into())
            .role("button")
            .label(hint)
            .help(hint)
            .size(36.0, 36.0)
            .center()
            .radius(18.0)
            .continuous_corners()
            .fill(fill)
            .border(1.0, rim)
            .shadow(4.0, 14.0, shadow)
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .child(icon(icon_name, 16.0, rgb(p.foreground))),
    )
}

pub fn glass_pill_button(key: impl Into<String>, icon_name: &str, label: impl Into<String>) -> El {
    let p = palette();
    let (fill, rim, shadow) = glass_tokens();
    motion::interactive(
        row()
            .key(key.into())
            .role("button")
            .h(36.0)
            .px(12.0)
            .items_center()
            .gap(6.0)
            .radius(18.0)
            .continuous_corners()
            .fill(fill)
            .border(1.0, rim)
            .shadow(4.0, 14.0, shadow)
            .cursor(Cursor::Pointer)
            .min_w(0.0)
            .shrink()
            .child(icon(icon_name, 14.0, rgb(p.foreground)))
            .child(
                text(label.into())
                    .min_w(0.0)
                    .truncate()
                    .font(font_ui(12.0, 600.0))
                    .color(rgb(p.foreground)),
            ),
    )
}

pub fn glass_capsule(inner: El) -> El {
    let (fill, rim, shadow) = glass_tokens();
    inner
        .h(36.0)
        .px(4.0)
        .items_center()
        .gap(2.0)
        .radius(18.0)
        .continuous_corners()
        .fill(fill)
        .border(1.0, rim)
        .shadow(4.0, 14.0, shadow)
        .shrink_by(0.0)
}

fn progress_arc(start: f32, fraction: f32) -> rune::Path {
    let start_angle = start * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let mut path = rune::Path::new().move_to([
        48.0 + 42.0 * start_angle.cos(),
        48.0 + 42.0 * start_angle.sin(),
    ]);
    let steps = (fraction * 128.0).ceil().max(1.0) as usize;
    for step in 1..=steps {
        let angle = (start + fraction * step as f32 / steps as f32) * std::f32::consts::TAU
            - std::f32::consts::FRAC_PI_2;
        path = path.line_to([48.0 + 42.0 * angle.cos(), 48.0 + 42.0 * angle.sin()]);
    }
    path
}

pub fn assessment_loading_state(
    key: &str,
    label: &str,
    progress: Option<&crate::LoadProgress>,
) -> El {
    let p = palette();
    let fraction = progress.and_then(|p| p.fraction).map(|f| f.clamp(0.0, 1.0));
    let track = rune::Shape::new().view_box(96.0, 96.0).stroke_path(
        &progress_arc(0.0, 1.0),
        4.0,
        rune::LineCap::Round,
        tint(p.accent, 0x18),
    );
    // Rune's rotation loops animate icon glyphs; canvases do not consume the loop angle.
    let arc = rune_icon(&crate::assets::ICON_LOADING_SWEEP, 80.0)
        .color(rgb(p.accent))
        .key(format!("{key}/circle/arc"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden()
        .animate_if_enabled(rune::LoopSpec::rotation(1.15));
    let mut circle = el()
        .key(format!("{key}/circle"))
        .w_full()
        .max_w(80.0)
        .min_w(0.0)
        .aspect_ratio(1.0)
        .shrink_by(0.0)
        .center()
        .role("progressbar")
        .label(progress.map_or(label, |p| p.label.as_str()))
        .child(
            rune::canvas(track)
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .a11y_hidden(),
        )
        .child(arc);
    if let Some(fraction) = fraction {
        circle = circle.range_value(fraction as f64, 0.0, 1.0).child(
            text(format!("{:.0}%", fraction * 100.0))
                .key(format!("{key}/percent"))
                .font(font_mono(16.0, 600.0))
                .color(rgb(p.accent)),
        );
    }
    let stage = progress.map_or(label, |p| p.label.as_str());
    let stage_lower = stage.to_lowercase();
    let steps: &[(&str, &str)] =
        if stage_lower.contains("result") || stage_lower.contains("feedback and answers") {
            &[("award", "Results"), ("file_text", "Review")]
        } else if stage_lower.contains("question") || stage_lower.contains("opening quiz") {
            &[
                ("clipboard-check", "Attempt"),
                ("file_text", "Questions"),
                ("list", "Navigation"),
            ]
        } else if key.contains("quiz") {
            &[
                ("clipboard-check", "Quiz details"),
                ("clock", "Availability"),
                ("layers", "Past attempts"),
            ]
        } else {
            &[
                ("file_text", "Instructions"),
                ("layers", "Submissions"),
                ("award", "Feedback"),
            ]
        };
    let short_stage = if stage_lower.contains("navigation") {
        "Preparing quiz"
    } else if stage_lower.contains("feedback and answers") {
        "Preparing review"
    } else if stage_lower.contains("result") {
        "Results"
    } else if stage_lower.contains("instruction") {
        "Instructions"
    } else if stage_lower.contains("submission") {
        "Submissions"
    } else if stage_lower.contains("feedback") {
        "Feedback"
    } else if stage_lower.contains("availability") {
        "Availability"
    } else if stage_lower.contains("previous attempts") {
        "Past attempts"
    } else if stage_lower.contains("opening quiz") {
        "Opening attempt"
    } else if stage_lower.contains("question") {
        "Questions"
    } else if key.contains("quiz") {
        "Quiz details"
    } else {
        "Assignment details"
    };
    let completed = (fraction.unwrap_or(0.0) * steps.len() as f32).round() as usize;
    let mut step_icons = row()
        .key(format!("{key}/steps"))
        .items_center()
        .gap(8.0)
        .max_w(104.0)
        .w_full()
        .min_w(0.0);
    for (ix, (symbol, name)) in steps.iter().enumerate() {
        let active = ix == completed.min(steps.len() - 1);
        let done = ix < completed;
        let color = if active {
            p.accent
        } else if done {
            p.green
        } else {
            p.muted
        };
        step_icons = step_icons.child(
            el().key(format!("{key}/step/{ix}"))
                .grow(1.0)
                .min_w(0.0)
                .h(28.0)
                .center()
                .radius(r_pill())
                .fill(if active {
                    tint(p.accent, 0x20)
                } else {
                    Color::TRANSPARENT
                })
                .label(format!(
                    "{name}: {}",
                    if done {
                        "complete"
                    } else if active {
                        "loading"
                    } else {
                        "pending"
                    }
                ))
                .help(*name)
                .child(icon(if done { "check" } else { symbol }, 14.0, rgb(color))),
        );
    }
    let content = rune::col()
        .key(format!("{key}/content"))
        .w_full()
        .max_w(360.0)
        .min_w(0.0)
        .items_center()
        .gap(12.0)
        .child(circle)
        .child(step_icons)
        .child(
            text(short_stage)
                .help(stage)
                .key(format!("{key}/stage"))
                .w_full()
                .min_w(0.0)
                .font(font_ui(12.0, 500.0))
                .color(rgb(p.muted))
                .align(rune::Align::Center)
                .wrap_anywhere()
                .max_lines(2),
        );
    rune::col()
        .key(format!("{key}/root"))
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .grow(1.0)
        .items_center()
        .padding(16.0)
        .scroll(scroll_spec())
        .transition(motion::backdrop_transition())
        .transition_motion(
            rune::Curve::tween(0.16, rune::Easing::EASE_IN),
            rune::Curve::tween(0.08, rune::Easing::EASE_OUT),
        )
        .child(el().grow(1.0).min_h(0.0))
        .child(content.shrink_by(0.0))
        .child(el().grow(1.0).min_h(0.0))
}

pub fn loading_state(key: impl Into<String>, label: impl Into<String>) -> El {
    let p = palette();
    let k = key.into();
    let label = label.into();
    let mut c = rune::col()
        .key(format!("{k}/wrap"))
        .w_full()
        .grow(1.0)
        .center()
        .gap(12.0)
        .transition(motion::backdrop_transition())
        .transition_motion(
            rune::Curve::tween(0.16, rune::Easing::EASE_IN),
            rune::Curve::tween(0.08, rune::Easing::EASE_OUT),
        )
        .child(
            icon("loader", 26.0, rgb(p.accent))
                .key(k)
                .animate_if_enabled(rune::LoopSpec::rotation(0.85)),
        );
    if !label.is_empty() {
        c = c.child(caption(label));
    }
    c
}

/// Inserts zero-width break opportunities after common filename separators so
/// long unbroken names (e.g. `CTEC2710C_Assessment_ModuleSelectorGUI`) wrap
/// cleanly instead of clipping horizontally.
pub fn breakable_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 16);
    for ch in name.chars() {
        out.push(ch);
        if matches!(ch, '_' | '-' | '/' | '.') {
            out.push('\u{200B}');
        }
    }
    out
}

/// RAD-inspired non-blocking stale-while-revalidate loading bar overlaid at the top edge
/// of a pane while cached/previous content remains interactive underneath.
pub fn stale_loading_bar(key: impl Into<String>, fraction: Option<f32>) -> El {
    let p = palette();
    let k = key.into();
    let track = el()
        .key(format!("{k}/track"))
        .w_full()
        .h(2.5)
        .shrink_by(0.0)
        .fill(tint(p.accent, 0x1c))
        .transition(motion::backdrop_transition())
        .transition_motion(
            rune::Curve::tween(0.14, rune::Easing::EASE_IN),
            rune::Curve::tween(0.08, rune::Easing::EASE_OUT),
        );
    if let Some(frac) = fraction {
        let clamped = frac.clamp(0.0, 1.0);
        track.child(
            el().key(format!("{k}/fill"))
                .h_full()
                .w_frac(if clamped <= 0.0 {
                    0.0
                } else {
                    clamped.max(0.02)
                })
                .fill(rgb(p.accent))
                .motion(motion::smooth()),
        )
    } else {
        track.child(
            el().key(format!("{k}/sweep"))
                .h_full()
                .w(140.0)
                .fill(tint(p.accent, 0xdd))
                .animate_if_enabled(rune::LoopSpec::slide(1.15, [-140.0, 0.0], [520.0, 0.0])),
        )
    }
}

/// Compact floating mono keycap badge shown during Hold-Alt shortcut discovery.
pub fn alt_keycap(label: &str) -> El {
    let p = palette();
    el().px(4.5)
        .py(1.0)
        .radius(3.5)
        .continuous_corners()
        .fill(rgb(p.accent))
        .shrink_by(0.0)
        .child(
            text(label)
                .font(font_mono(9.5, 700.0))
                .color(rgb(p.background)),
        )
}

fn progress_accent(label: &str, p: &crate::theme::Theme) -> u32 {
    let upper = label.to_ascii_uppercase();
    if upper.contains("PDF") {
        p.red
    } else if upper.contains("PPT") || upper.contains("KEY") || upper.contains("SLIDE") {
        p.yellow
    } else if upper.contains("XLS")
        || upper.contains("CSV")
        || upper.contains("ODS")
        || upper.contains("SPREADSHEET")
    {
        p.green
    } else if upper.contains("ZIP")
        || upper.contains("TAR")
        || upper.contains("7Z")
        || upper.contains("RAR")
    {
        p.purple
    } else if upper.contains("DOC") || upper.contains("RTF") || upper.contains("TXT") {
        p.blue
    } else {
        p.accent
    }
}

fn brighten_color(hex: u32, amount: f32) -> Color {
    let r = ((hex >> 16) & 0xff) as f32;
    let g = ((hex >> 8) & 0xff) as f32;
    let b = (hex & 0xff) as f32;
    let mix = |c: f32| ((c + (255.0 - c) * amount).clamp(0.0, 255.0).round() as u32) & 0xff;
    rgb((mix(r) << 16) | (mix(g) << 8) | mix(b))
}

fn progress_bar_colored(
    key: impl Into<String>,
    fraction: Option<f32>,
    height: f32,
    accent: u32,
) -> El {
    let k = key.into();
    let radius = height * 0.5;
    let bar_motion = if motion::reduced_motion() {
        rune::Spring::NONE
    } else {
        rune::Spring::new(0.32, 0.0)
    };
    let track = el()
        .key(format!("{k}/track"))
        .w_full()
        .h(height)
        .radius(radius)
        .clip_rounded(radius)
        .fill(tint(accent, 0x18))
        .border(1.0, tint(accent, 0x24));

    if let Some(frac) = fraction {
        let clamped = frac.clamp(0.0, 1.0);
        let fill_frac = if clamped <= 0.0 {
            0.0
        } else {
            clamped.max(0.025)
        };
        let mut fill = el()
            .key(format!("{k}/fill"))
            .h_full()
            .w_frac(fill_frac)
            .radius(radius)
            .clip_rounded(radius)
            .fill(rgb(accent))
            .linear_gradient(
                std::f32::consts::FRAC_PI_2,
                [
                    (0.0, tint(accent, 0xcc)),
                    (0.75, rgb(accent)),
                    (1.0, brighten_color(accent, 0.25)),
                ],
            )
            .motion(bar_motion);
        if !motion::reduced_motion() && clamped > 0.0 && clamped < 1.0 {
            fill = fill.child(
                el().key(format!("{k}/shimmer"))
                    .h_full()
                    .w(76.0)
                    .linear_gradient(
                        std::f32::consts::FRAC_PI_2,
                        [
                            (0.0, Color::TRANSPARENT),
                            (0.5, tint(0xffffff, 0x48)),
                            (1.0, Color::TRANSPARENT),
                        ],
                    )
                    .animate_if_enabled(rune::LoopSpec::slide(1.35, [-80.0, 0.0], [340.0, 0.0])),
            );
        }
        track.child(fill)
    } else {
        track.child(
            el().key(format!("{k}/indeterminate"))
                .h_full()
                .w(116.0)
                .radius(radius)
                .fill(tint(accent, 0xd8))
                .linear_gradient(
                    std::f32::consts::FRAC_PI_2,
                    [
                        (0.0, Color::TRANSPARENT),
                        (0.35, rgb(accent)),
                        (0.65, brighten_color(accent, 0.25)),
                        (1.0, Color::TRANSPARENT),
                    ],
                )
                .animate_if_enabled(rune::LoopSpec::slide(1.2, [-116.0, 0.0], [340.0, 0.0])),
        )
    }
}

pub fn progress_bar(key: impl Into<String>, fraction: Option<f32>, height: f32) -> El {
    progress_bar_colored(key, fraction, height, palette().accent)
}

pub fn progress_card(
    key: impl Into<String>,
    label: impl Into<String>,
    detail: Option<&str>,
    fraction: Option<f32>,
    compact: bool,
) -> El {
    let p = palette();
    let k = key.into();
    let label = label.into();
    let accent = progress_accent(&label, &p);
    let pct_text = fraction.map(|f| {
        if f > 0. && f < 0.01 {
            "<1%".to_owned()
        } else if (0.995..1.).contains(&f) {
            "99%".to_owned()
        } else {
            format!("{}%", (f.clamp(0.0, 1.0) * 100.0).round() as u32)
        }
    });

    let spinner_size = if compact { 24.0 } else { 28.0 };
    let mut header = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(10.0)
        .child(
            row()
                .items_center()
                .gap(9.0)
                .grow(1.0)
                .min_w(0.0)
                .child(
                    el().size(spinner_size, spinner_size)
                        .radius(r_pill())
                        .fill(tint(accent, 0x1a))
                        .border(1.0, tint(accent, 0x36))
                        .center()
                        .shrink_by(0.0)
                        .child(
                            icon("loader", if compact { 12.5 } else { 14.5 }, rgb(accent))
                                .key(format!("{k}/spin"))
                                .animate_if_enabled(rune::LoopSpec::rotation(0.9)),
                        ),
                )
                .child(
                    text(label)
                        .font(font_ui(if compact { 12.5 } else { 13.5 }, 600.0))
                        .color(rgb(p.foreground))
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                ),
        );

    if let Some(pct) = pct_text {
        header = header.child(
            el().px(8.0)
                .py(3.0)
                .radius(r_pill())
                .continuous_corners()
                .fill(tint(accent, 0x1e))
                .border(1.0, tint(accent, 0x3a))
                .shrink_by(0.0)
                .child(
                    text(pct)
                        .font(font_mono(if compact { 11.0 } else { 11.5 }, 600.0))
                        .color(rgb(accent)),
                ),
        );
    }

    let mut card = rune::col()
        .key(format!("{k}/card"))
        .w_full()
        .padding(if compact { 14.0 } else { 18.0 })
        .gap(if compact { 10.0 } else { 13.0 })
        .radius(r_lg())
        .continuous_corners()
        .fill(if compact {
            tint(p.foreground, 0x05)
        } else {
            rgb(p.panel)
        })
        .border(1.0, tint(accent, 0x2e))
        .child(header)
        .child(progress_bar_colored(
            format!("{k}/bar"),
            fraction,
            if compact { 5.5 } else { 7.0 },
            accent,
        ));

    if let Some(d) = detail
        && !d.is_empty()
    {
        let parts: Vec<&str> = d
            .split("   ")
            .flat_map(|seg| seg.split(" · "))
            .map(str::trim)
            .filter(|seg| !seg.is_empty())
            .collect();
        let font_size = if compact { 10.5 } else { 11.0 };
        let mut meta = row()
            .key(format!("{k}/detail"))
            .w_full()
            .items_center()
            .gap(6.0)
            .flex_wrap();
        for part in parts {
            let is_speed = part.ends_with("/s");
            let is_eta = part.ends_with("left");
            let (bg, rim, fg) = if is_speed {
                (tint(accent, 0x1a), tint(accent, 0x38), rgb(accent))
            } else if is_eta {
                (tint(p.blue, 0x16), tint(p.blue, 0x32), rgb(p.blue))
            } else {
                (
                    tint(p.foreground, 0x0a),
                    divider_subtle(),
                    tint(p.foreground, 0xd8),
                )
            };
            let mut chip = row()
                .px(if compact { 7.0 } else { 8.5 })
                .py(if compact { 3.0 } else { 3.5 })
                .items_center()
                .gap(4.5)
                .radius(r_sm())
                .continuous_corners()
                .fill(bg)
                .border(1.0, rim)
                .shrink_by(0.0);
            if is_eta {
                chip = chip.child(icon("clock", 10.5, fg));
            }
            chip = chip.child(text(part).font(font_mono(font_size, 500.0)).color(fg));
            meta = meta.child(chip);
        }
        card = card.child(meta);
    }

    if compact {
        card
    } else {
        rune::col()
            .w_full()
            .grow(1.0)
            .center()
            .px(24.0)
            .child(card.max_w(350.0))
    }
}

pub fn label_icon(icon_name: &str, label: impl Into<String>) -> El {
    let p = palette();
    row()
        .items_center()
        .gap(7.0)
        .child(icon(icon_name, 14.5, rgb(p.foreground)))
        .child(
            text(label.into())
                .font(font_ui(13.0, 500.0))
                .color(rgb(p.foreground)),
        )
}

pub fn pill(label: impl Into<String>, color: u32) -> El {
    let label = label.into();
    el().px(8.0)
        .min_w(0.0)
        .shrink()
        .py(2.5)
        .radius(r_pill())
        .continuous_corners()
        .fill(tint(color, 0x24))
        .child(
            text(&label)
                .min_w(0.0)
                .shrink()
                .wrap_anywhere()
                .max_lines(2)
                .font(font_ui(10.5, 600.0))
                .color(rgb(color))
                .help(label),
        )
}

pub fn kbd(label: impl Into<String>) -> El {
    let p = palette();
    el().px(6.0)
        .py(2.0)
        .radius(4.0)
        .fill(tint(p.foreground, 0x10))
        .border(1.0, tint(p.foreground, 0x1c))
        .child(
            text(label.into())
                .font(font_mono(10.5, 500.0))
                .color(rgb(p.muted)),
        )
}

pub fn contrast_text(bg_hex: u32) -> Color {
    let r = ((bg_hex >> 16) & 0xff) as f32;
    let g = ((bg_hex >> 8) & 0xff) as f32;
    let b = (bg_hex & 0xff) as f32;
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    if luma > 155.0 {
        rgb(0x111113)
    } else {
        rgb(0xf8f8fa)
    }
}

pub fn scroll_spec() -> ScrollSpec {
    ScrollSpec::default()
}

/// Applies `backdrop_blur` on desktop targets while skipping it on Android, where
/// backdrop blur disables Rune's retained-frame partial redraw and forces TBDR
/// render-pass splits every frame.
pub fn adaptive_backdrop_blur(node: El, radius: f32) -> El {
    if cfg!(target_os = "android") {
        node
    } else {
        node.backdrop_blur(radius)
    }
}

#[cfg(test)]
mod assessment_circle_tests {
    use super::*;

    fn view(
        state: &(f32, Option<crate::LoadProgress>),
        cx: &mut rune::Cx<(f32, Option<crate::LoadProgress>)>,
    ) -> El {
        cx.zoom(state.0);
        assessment_loading_state("test/loading", "Loading assessment…", state.1.as_ref())
    }

    #[test]
    fn download_progress_fits_phone_widths() {
        for width in [320.0, 360.0, 390.0, 430.0] {
            for compact in [false, true] {
                let mut rt = rune::Runtime::new(
                    compact,
                    |compact, _| {
                        progress_card(
                            "download",
                            "Downloading PPTX…",
                            Some("35.0 MB / 80.2 MB   1.9 MB/s   0:24\u{a0}left"),
                            Some(0.28),
                            *compact,
                        )
                    },
                    (width, 640.0),
                    rune::Env::new(true, 1.0),
                );
                rt.frame(0.0);
                let rect = |key: &str| {
                    rt.elements()
                        .iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap()
                        .rect
                };
                let [x, y, w, h] = rect("download/card");
                let [dx, dy, dw, dh] = rect("download/detail");
                assert!(dh > 0.0 && x >= 0.0 && x + w <= width);
                assert!(dx >= x && dx + dw <= x + w && dy + dh <= y + h);
            }
        }
    }

    #[test]
    fn loading_sweep_rotates_while_progress_is_unchanged() {
        let progress = crate::LoadProgress {
            label: "Loading assignment instructions…".into(),
            detail: None,
            fraction: Some(0.0),
        };
        let mut rt = rune::Runtime::new(
            (1.0, Some(progress)),
            view,
            (390.0, 600.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let initial: Vec<_> = rt.instances.iter().map(|i| i.params[0]).collect();
        rt.frame(0.2);
        let later: Vec<_> = rt.instances.iter().map(|i| i.params[0]).collect();
        assert_eq!(initial.len(), later.len());
        assert!(
            initial
                .iter()
                .zip(&later)
                .any(|(a, b)| (a - b).abs() > 0.01),
            "the sweep must visibly rotate while the network request is pending"
        );
    }

    #[test]
    fn loading_circle_and_wrapped_labels_fit_mobile_and_desktop() {
        for (width, height) in [
            (240.0, 640.0),
            (320.0, 640.0),
            (390.0, 844.0),
            (1240.0, 820.0),
        ] {
            for zoom in [1.0, 2.0] {
                for fraction in [None, Some(0.0), Some(1.0 / 3.0), Some(1.0)] {
                    let mut theme = (*palette()).clone();
                    theme.font_size = 22.0;
                    crate::theme::apply(theme);
                    let progress = fraction.map(|fraction| crate::LoadProgress {
                        label: "Loading submission history from LearningZone…".into(),
                        detail: Some("1 of 3 loading steps complete".into()),
                        fraction: Some(fraction),
                    });
                    let mut rt = rune::Runtime::new(
                        (zoom, progress),
                        view,
                        (width, height),
                        rune::Env::new(true, 1.0),
                    );
                    rt.frame(0.0);
                    assert!(rt.find("test/loading/detail").is_none());
                    assert!(rt.find("test/loading/circle/arc").is_some());
                    let bounds = [width / zoom, height / zoom];
                    for item in rt.elements().iter().filter(|e| {
                        e.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("test/loading/"))
                    }) {
                        assert!(
                            item.rect[0] >= -0.1
                                && item.rect[0] + item.rect[2] <= bounds[0] + 0.1
                                && item.rect[1] >= -0.1
                                && item.rect[1] + item.rect[3] <= bounds[1] + 0.1,
                            "{:?} {:?} exceeds {bounds:?}",
                            item.key,
                            item.rect
                        );
                    }
                    let circle = rt
                        .elements()
                        .iter()
                        .find(|e| e.key.as_deref() == Some("test/loading/circle"))
                        .unwrap()
                        .rect;
                    assert!((circle[2] - circle[3]).abs() < 0.1);
                    if let Some(percent) = rt
                        .elements()
                        .iter()
                        .find(|e| e.key.as_deref() == Some("test/loading/percent"))
                    {
                        assert!(
                            percent.rect[0] >= circle[0]
                                && percent.rect[0] + percent.rect[2] <= circle[0] + circle[2] + 0.1
                        );
                    }
                }
            }
        }
    }
}

use crate::motion::MotionExt as _;
