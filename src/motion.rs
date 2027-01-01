//! Crisp spring physics and transition presets powered by Rune's render-thread motion engine.
use rune::{Curve, Easing, Edge, El, Spring, Transition};
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) trait MotionExt {
    fn animate_if_enabled(self, spec: rune::LoopSpec) -> Self;
}
impl MotionExt for El {
    fn animate_if_enabled(self, spec: rune::LoopSpec) -> Self {
        if reduced_motion() {
            self
        } else {
            self.looping(spec)
        }
    }
}

static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);

pub fn set_reduced_motion(enabled: bool) {
    REDUCED_MOTION.store(enabled, Ordering::Relaxed);
}

pub fn reduced_motion() -> bool {
    REDUCED_MOTION.load(Ordering::Relaxed)
}

/// Crisp, zero-overshoot spring for interactive controls, active tabs, and selection indicators.
const SNAPPY: Spring = Spring::new(0.14, 0.0);

/// Fast, zero-overshoot spring for layout panels, sidebars, and drawers.
const SMOOTH: Spring = Spring::new(0.18, 0.0);

/// Tight pop spring for modals, command palette, and toast notifications.
const POP: Spring = Spring::new(0.18, 0.04);

pub fn snappy() -> Spring {
    if reduced_motion() {
        Spring::NONE
    } else {
        SNAPPY
    }
}

pub fn smooth() -> Spring {
    if reduced_motion() {
        Spring::NONE
    } else {
        SMOOTH
    }
}

pub fn pop() -> Spring {
    if reduced_motion() { Spring::NONE } else { POP }
}

/// Near-instant hover enter / fast exponential-feel exit curves.
pub fn hover_enter() -> Curve {
    if reduced_motion() {
        Curve::tween(0.0, Easing::LINEAR)
    } else {
        Curve::tween(0.04, Easing::EASE_OUT)
    }
}

pub fn hover_exit() -> Curve {
    if reduced_motion() {
        Curve::tween(0.0, Easing::LINEAR)
    } else {
        Curve::tween(0.11, Easing::EASE_OUT)
    }
}

/// Subtle tactile press scale for compact buttons and cards.
pub const BTN_PRESS_SCALE: f32 = 0.975;
pub const CARD_PRESS_SCALE: f32 = 0.992;

/// Instant view/tab switching so navigating between workspaces never feels floaty.
pub fn view_transition() -> Transition {
    Transition::identity()
}

/// Tight scale + micro-rise + fade for modals and command palette.
pub fn modal_transition() -> Transition {
    if reduced_motion() {
        Transition::identity()
    } else {
        Transition::opacity()
            .combined(Transition::scale(0.98))
            .combined(Transition::offset(0.0, 6.0))
    }
}

/// The command palette settles down from just above its place.
pub fn palette_transition() -> Transition {
    if reduced_motion() {
        Transition::identity()
    } else {
        Transition::opacity()
            .combined(Transition::scale(0.97))
            .combined(Transition::offset(0.0, -10.0))
    }
}

pub fn palette_enter() -> Spring {
    if reduced_motion() {
        Spring::NONE
    } else {
        Spring::new(0.22, 0.1)
    }
}

/// Leaves faster than it came, so the page you picked isn't kept waiting.
pub fn palette_exit() -> Curve {
    let seconds = if reduced_motion() { 0.0 } else { 0.09 };
    Curve::tween(seconds, Easing::EASE_OUT)
}

/// Context menus open at the pointer all day long, so they only hint at where they came from.
pub fn menu_transition(origin: [f32; 2], sheet: bool) -> Transition {
    if reduced_motion() {
        Transition::identity()
    } else if sheet {
        Transition::opacity().combined(Transition::offset(0.0, 24.0))
    } else {
        Transition::scale_anchor(0.97, rune::Vec2::new(origin[0], origin[1]))
    }
}

pub fn menu_enter(sheet: bool) -> Curve {
    menu_curve(if sheet { 0.12 } else { 0.06 })
}

pub fn menu_exit(sheet: bool) -> Curve {
    menu_curve(if sheet { 0.08 } else { 0.04 })
}

/// Only a sheet dims the page. Elsewhere the backdrop must not slow the card down.
pub fn menu_backdrop_enter(sheet: bool) -> Curve {
    menu_curve(if sheet { 0.1 } else { 0.0 })
}

/// The highlight keeps up with the pointer as it runs down the rows.
pub fn menu_hover() -> Curve {
    menu_curve(0.0)
}

fn menu_curve(seconds: f32) -> Curve {
    Curve::tween(
        if reduced_motion() { 0.0 } else { seconds },
        Easing::EASE_OUT,
    )
}

/// A highlight following the selection from row to row.
pub fn glide() -> Spring {
    if reduced_motion() {
        Spring::NONE
    } else {
        Spring::new(0.16, 0.08)
    }
}

/// Backdrop dimmer fade.
pub fn backdrop_transition() -> Transition {
    if reduced_motion() {
        Transition::identity()
    } else {
        Transition::opacity()
    }
}

/// Slide-in from trailing edge for outline/inspector panels.
pub fn side_panel_transition() -> Transition {
    if reduced_motion() {
        Transition::identity()
    } else {
        Transition::opacity().combined(Transition::move_edge(Edge::Trailing))
    }
}

/// Toast notification pop-in from bottom.
pub fn toast_transition() -> Transition {
    if reduced_motion() {
        Transition::identity()
    } else {
        Transition::opacity()
            .combined(Transition::offset(0.0, 8.0))
            .combined(Transition::scale(0.98))
    }
}

/// Attaches crisp hover/press physics to a compact interactive button or pill.
pub fn interactive(el: El) -> El {
    if reduced_motion() {
        el
    } else if cfg!(target_os = "android") {
        el.press_scale(BTN_PRESS_SCALE)
    } else {
        el.press_scale(BTN_PRESS_SCALE)
            .hover_motion(hover_enter(), hover_exit())
    }
}

/// Attaches crisp hover feedback without rubbery press scaling for dense desktop rows and tabs.
pub fn interactive_row(el: El) -> El {
    if reduced_motion() || cfg!(target_os = "android") {
        el
    } else {
        el.hover_motion(hover_enter(), hover_exit())
    }
}

/// Attaches subtle card press physics and hover motion.
pub fn interactive_card(el: El) -> El {
    if reduced_motion() {
        el
    } else if cfg!(target_os = "android") {
        el.press_scale(CARD_PRESS_SCALE)
    } else {
        el.press_scale(CARD_PRESS_SCALE)
            .hover_motion(hover_enter(), hover_exit())
    }
}
