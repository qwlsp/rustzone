//! A round icon that says how a step is going: waiting, under way inside a turning or filling
//! ring, or done, when its circle fills up.
use crate::{
    motion::{self, MotionExt as _},
    theme::palette,
    ui::{contrast_text, icon, progress_arc, rgb, tint},
};
use rune::{Beat, Curve, Easing, El, LoopSpec, Sequence, Spring, Transition, el, icon as glyph};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Stage {
    Waiting,
    /// Under way, with how much is done if that's known.
    Busy(Option<f32>),
    Done,
}

/// Takes off to the top right and comes back from the bottom left.
const FLY: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.45),
    Beat::new(0.8)
        .translate(13.0, -13.0)
        .opacity(0.0)
        .easing(Easing::EASE_IN),
    Beat::new(0.81).translate(-13.0, 13.0).opacity(0.0),
    Beat::new(1.25).easing(Easing::EASE_OUT),
    Beat::new(1.5),
];
const LIFT: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.5).translate(0.0, -3.0),
    Beat::new(1.0),
];
const BREATHE: &[Beat] = &[Beat::new(0.0), Beat::new(0.55).scale(1.14), Beat::new(1.1)];
/// A ring that spreads out once as a step finishes.
const RIPPLE: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).scale(0.9),
    Beat::new(0.15).opacity(0.0).scale(0.9),
    Beat::new(0.2).opacity(0.7).scale(1.0),
    Beat::new(0.75)
        .opacity(0.0)
        .scale(1.4)
        .easing(Easing::EASE_OUT),
];

/// `name` is the step's icon.
pub(super) fn status_badge(key: &str, name: &str, stage: Stage, size: f32) -> El {
    let p = palette();
    let still = motion::reduced_motion();
    let unit = size / 96.0;
    let width = 4.0 * unit;
    let circle = |inset: f32| {
        el().absolute(inset, inset)
            .size(size - inset * 2.0, size - inset * 2.0)
            .radius(size * 0.5 - inset)
            .a11y_hidden()
    };
    let arc = |fraction: f32, color: u32| {
        rune::canvas(rune::Shape::new().view_box(96.0, 96.0).stroke_path(
            &progress_arc(0.0, fraction),
            4.0,
            rune::LineCap::Round,
            rgb(color),
        ))
        .absolute(0.0, 0.0)
        .size(size, size)
        .a11y_hidden()
    };
    let color = match stage {
        Stage::Waiting => None,
        Stage::Busy(_) => Some(p.accent),
        Stage::Done => Some(p.accent),
    };
    let mut badge = el()
        .key(key.to_owned())
        .size(size, size)
        .shrink_by(0.0)
        .center()
        .child(
            circle(6.0 * unit - width * 0.5)
                .key(format!("{key}/disc"))
                .fill(color.map_or(tint(p.foreground, 0x08), |c| tint(c, 0x1c)))
                .border(width, tint(p.foreground, 0x14))
                .motion(motion::smooth()),
        );
    badge = match stage {
        Stage::Waiting => badge,
        Stage::Busy(None) => badge.child(
            glyph(&crate::assets::ICON_LOADING_SWEEP, size)
                .color(rgb(p.accent))
                .key(format!("{key}/sweep"))
                .absolute(0.0, 0.0)
                .a11y_hidden()
                .animate_if_enabled(LoopSpec::rotation(1.1)),
        ),
        Stage::Busy(Some(fraction)) => {
            badge.child(arc(fraction.clamp(0.01, 1.0), p.accent).key(format!("{key}/arc")))
        }
        Stage::Done => {
            // Fills from the middle, over the ring it had.
            let full = circle(6.0 * unit - width * 0.5)
                .key(format!("{key}/full"))
                .fill(rgb(p.accent));
            let full = if still {
                full.transition(Transition::identity())
            } else {
                full.transition(Transition::scale(0.0))
                    .transition_motion(Spring::new(0.42, 0.2), motion::hover_exit())
            };
            let ripple = (!still).then(|| {
                circle(6.0 * unit)
                    .key(format!("{key}/ripple"))
                    .border(1.5, rgb(p.accent))
                    .looping(LoopSpec::sequence(Sequence::new(RIPPLE)))
            });
            badge.children(ripple).child(full)
        }
    };
    let ink = match stage {
        Stage::Waiting => tint(p.foreground, 0x70),
        Stage::Busy(_) => rgb(p.accent),
        Stage::Done => contrast_text(p.accent),
    };
    let mark = icon(name, size * 0.42, ink);
    let mark = match stage {
        Stage::Busy(_) => mark.animate_if_enabled(LoopSpec::sequence(
            Sequence::new(match name {
                "send" => FLY,
                "upload" | "save" => LIFT,
                _ => BREATHE,
            })
            .repeating(),
        )),
        _ => mark,
    };
    // The icon pops as its step finishes, and as a different one takes over.
    let done = stage == Stage::Done;
    let mark = el()
        .key(format!("{key}/{name}/{done}"))
        .center()
        .child(mark);
    badge.child(if still {
        mark.transition(Transition::identity())
    } else {
        mark.transition(Transition::opacity().combined(Transition::scale(0.4)))
            .transition_motion(
                Spring::new(0.38, 0.35),
                Curve::tween(0.05, Easing::EASE_OUT),
            )
    })
}
