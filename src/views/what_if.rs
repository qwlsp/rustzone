//! The What-If calculator on a course's Grades tab: where the module stands, what a target
//! takes, and a slider for every piece of work.
use super::submission::{banded_panel, section_title};
use crate::{
    RustZone,
    api::GradeValue,
    grade_calc::{self, GradeScheme, TargetOutcome, WhatIfItem},
    motion,
    theme::palette,
    ui::{caption, contrast_text, divider_subtle, font_ui, icon, icon_button, r_pill, rgb, tint},
};
use rune::{Cursor, El, col, el, row, text};
use std::collections::HashMap;

/// Where each part of the scale starts, its label and how a sentence names it. The parts are
/// equally wide, as most of the interest is between 40 and 80.
const SCALE: [(f64, &str, &str); 6] = [
    (0., "", "a fail"),
    (40., "Pass", "a pass"),
    (50., "2:2", "a 2:2"),
    (60., "2:1", "a 2:1"),
    (70., "First", "a First"),
    (80., "80+", "80% overall"),
];

fn target_name(target: f64) -> &'static str {
    let part = SCALE.iter().rev().find(|(from, ..)| target >= *from);
    part.map_or("a pass", |(.., name)| name)
}

/// The class a mark falls in, which has nothing above a First.
fn class_name(mark: f64) -> &'static str {
    target_name(mark.min(70.))
}

/// How much of the scale's part `ix` a mark fills.
fn filled(ix: usize, mark: f64) -> f32 {
    let from = SCALE[ix].0;
    let to = SCALE.get(ix + 1).map_or(100., |next| next.0);
    ((mark - from) / (to - from)).clamp(0., 1.) as f32
}

fn mark_color(mark: Option<f64>) -> u32 {
    let p = palette();
    match mark {
        Some(v) if v >= 70. => p.green,
        Some(v) if v >= 40. => p.yellow,
        Some(_) => p.red,
        None => p.foreground,
    }
}

/// Rounded up, so that getting this mark is enough.
fn needed_mark(outcome: &TargetOutcome) -> f64 {
    match outcome {
        TargetOutcome::NeededPct(needed) => (needed - 0.001).ceil().max(0.),
        TargetOutcome::Unreachable { .. } => 100.,
        TargetOutcome::AlreadyMet | TargetOutcome::NoRemainingWeight => 0.,
    }
}

/// The answer in words.
fn verdict(
    items: &[WhatIfItem],
    outcome: &TargetOutcome,
    target: f64,
    mark: Option<f64>,
) -> String {
    let goal = target_name(target);
    let mut left = items
        .iter()
        .filter(|i| !i.bonus && i.effective_pct().is_none());
    let (first, more) = (left.next(), left.next().is_some());
    match (outcome, first, mark) {
        (TargetOutcome::NeededPct(_), Some(only), _) if !more => {
            format!(
                "You need {:.0}% in {} for {goal}",
                needed_mark(outcome),
                only.name
            )
        }
        (TargetOutcome::NeededPct(_), ..) => format!(
            "You need {:.0}% on what's left for {goal}",
            needed_mark(outcome)
        ),
        (TargetOutcome::Unreachable { max_possible }, ..) => {
            let goal = goal.strip_prefix("a ").unwrap_or(goal);
            // Rounded down, or 69.97 would read as the 70 that can't be reached.
            let most = (max_possible * 10. + 1e-6).floor() / 10.;
            format!("{goal} is out of reach. The most you can get is {most}%")
        }
        (TargetOutcome::AlreadyMet, Some(_), _) => format!("You already have enough for {goal}"),
        (TargetOutcome::AlreadyMet, None, Some(mark)) => format!("That's {}", class_name(mark)),
        (_, _, Some(mark)) => format!("{:.1}% short of {goal}", (target - mark).max(0.1)),
        _ => "Nothing here counts towards the module yet".into(),
    }
}

impl RustZone {
    /// The scale, which is also where the target is chosen.
    fn grade_scale(&self, mark: Option<f64>) -> El {
        let p = palette();
        let mut scale = row().key("whatif/scale").w_full().gap(3.);
        for (ix, (from, label, _)) in SCALE.into_iter().enumerate() {
            let active = (self.what_if_target - from).abs() < 0.1;
            let fraction = mark.map_or(0., |mark| filled(ix, mark));
            let bar = row()
                .w_full()
                .h(8.)
                .radius(4.)
                .clip_rounded(4.)
                .fill(tint(p.foreground, 0x12))
                .child(
                    el().h_full()
                        .w_frac(fraction)
                        .fill(rgb(mark_color(mark)))
                        .motion(motion::smooth()),
                );
            let part = col().w(0.).grow(1.).min_w(0.).gap(6.);
            // Nobody aims for a fail.
            if label.is_empty() {
                scale = scale.child(part.child(el().h(26.)).child(bar).child(caption("0")));
                continue;
            }
            let name = el()
                .h(26.)
                .w_full()
                .center()
                .radius(r_pill())
                .continuous_corners()
                .fill(if active {
                    rgb(p.accent)
                } else {
                    tint(p.foreground, 0x0a)
                })
                .motion(motion::snappy())
                .child(
                    text(label)
                        .font(font_ui(11.5, if active { 650. } else { 500. }))
                        .color(if active {
                            contrast_text(p.accent)
                        } else {
                            tint(p.foreground, 0xb0)
                        }),
                );
            scale = scale.child(
                part.key(format!("whatif/target/{from}"))
                    .role("button")
                    .focusable(true)
                    .label(format!("Aim for {}", target_name(from)))
                    .help(format!("Aim for {}", target_name(from)))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.what_if_target = from)
                    .child(name)
                    .child(bar)
                    .child(caption(format!("{from:.0}"))),
            );
        }
        scale
    }

    /// One piece of work. Without a mark the slider rests on the mark the target needs.
    fn what_if_row(
        &self,
        course_id: u64,
        ix: usize,
        item: &WhatIfItem,
        needed: f64,
        share: Option<f64>,
        is_mobile: bool,
    ) -> El {
        let p = palette();
        let changed = item.override_pct.is_some();
        let shown = item.effective_pct();
        let value = shown.unwrap_or(if item.bonus { 0. } else { needed });
        let about = match (item.actual_pct, share) {
            (Some(actual), _) if changed => Some(format!("Your mark is {actual:.0}%")),
            _ if item.bonus => Some("Bonus marks".into()),
            (_, Some(share)) => Some(format!("{share:.0}% of the module")),
            _ => None,
        };
        let title = col()
            .gap(2.)
            .child(
                text(item.name.clone())
                    .font(font_ui(13.5, 600.))
                    .color(rgb(p.foreground))
                    .wrap(),
            )
            .children(about.map(caption));
        let key = (course_id, item.id.clone());
        let actual = item.actual_pct.map(f64::round);
        let slider = crate::syntax::slider(
            format!("whatif/slider/{course_id}/{ix}"),
            value as f32,
            0.,
            100.,
            1.,
            rgb(if changed { p.accent } else { p.foreground }),
            !is_mobile,
            {
                let key = key.clone();
                move |s: &mut RustZone, v, _, _| {
                    let v = f64::from(v.round());
                    // Back on the real mark, so nothing is changed any more.
                    if actual == Some(v) {
                        s.what_if_overrides.remove(&key);
                    } else {
                        s.what_if_overrides.insert(key.clone(), v);
                    }
                }
            },
        )
        // What was set stands out from what is only suggested.
        .opacity(if shown.is_none() { 0.45 } else { 1. });
        let undo = el()
            .size(24., 24.)
            .shrink_by(0.)
            .center()
            .children(changed.then(|| {
                icon_button(format!("whatif/clr/{course_id}/{ix}"), "close", "Undo")
                    .size(24., 24.)
                    .on_press(move |s: &mut RustZone| {
                        s.what_if_overrides.remove(&key);
                    })
            }));
        let readout = row().items_center().gap(4.).shrink_by(0.).child(
            text(format!("{value:.0}%"))
                .w(crate::ui::fs(44.))
                .align(rune::Align::End)
                .font(font_ui(15., 700.))
                .color(if changed {
                    rgb(p.accent)
                } else if shown.is_none() {
                    tint(p.foreground, 0x90)
                } else {
                    rgb(p.foreground)
                }),
        );
        let title = title.w(0.).grow(1.).min_w(0.);
        let line = |line: El| line.key(format!("whatif/item/{course_id}/{ix}")).w_full();
        if is_mobile {
            line(col())
                .py(9.)
                .gap(6.)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.)
                        .child(title)
                        .child(readout.child(undo)),
                )
                .child(slider)
        } else {
            line(row())
                .py(9.)
                .items_center()
                .gap(20.)
                .child(title)
                .child(col().w(0.).grow(1.4).min_w(0.).child(slider))
                .child(readout.child(undo))
        }
    }

    pub(super) fn what_if_panel(
        &self,
        course_id: u64,
        grades: &[GradeValue],
        scheme: Option<&GradeScheme>,
        is_mobile: bool,
    ) -> El {
        let p = palette();
        let overrides: HashMap<String, f64> = self
            .what_if_overrides
            .iter()
            .filter(|((course, _), _)| *course == course_id)
            .map(|((_, item), mark)| (item.clone(), *mark))
            .collect();
        let items = grade_calc::course_items(grades, scheme, &overrides);
        let summary = grade_calc::summarize(&items);
        let outcome = grade_calc::needed_for_target(&items, self.what_if_target);
        let mark = summary.projected_pct;
        let padding = if is_mobile { 14. } else { 18. };

        let mut heading = row()
            .w_full()
            .items_center()
            .gap(10.)
            .child(icon("question-calculator", 17., rgb(p.accent)))
            .child(section_title("What if").grow(1.));
        if summary.has_overrides {
            heading = heading.child(crate::ui::button("whatif/reset", "Start over").on_press(
                move |s: &mut RustZone| {
                    s.what_if_overrides.retain(|(id, _), _| *id != course_id);
                },
            ));
        }

        let about = if summary.has_overrides {
            "With your changes"
        } else if mark.is_none() {
            "No marks yet"
        } else if items.iter().any(|i| !i.bonus && i.actual_pct.is_none()) {
            "Average so far"
        } else {
            "Every mark is in"
        };
        let mut number = row().items_center().gap(10.).child(
            text(mark.map_or("—".into(), |m| format!("{m:.1}%")))
                .key("whatif/mark")
                .font(font_ui(30., 700.))
                .color(rgb(mark_color(mark))),
        );
        let change = (summary.current_pct.zip(mark))
            .map(|(now, then)| then - now)
            .filter(|change| summary.has_overrides && change.abs() >= 0.05);
        if let Some(change) = change {
            let color = if change > 0. { p.green } else { p.red };
            number = number.child(
                el().key("whatif/change")
                    .px(8.)
                    .py(3.)
                    .radius(r_pill())
                    .fill(tint(color, 0x20))
                    .help("Compared with your marks now")
                    .child(
                        text(format!("{change:+.1}"))
                            .font(font_ui(12., 650.))
                            .color(rgb(color)),
                    ),
            );
        }
        let answer = text(verdict(&items, &outcome, self.what_if_target, mark))
            .key("whatif/answer")
            .font(font_ui(if is_mobile { 14. } else { 15. }, 600.))
            .color(rgb(p.foreground))
            .wrap();
        let mark_side = col().gap(2.).child(number).child(caption(about));
        let top = if is_mobile {
            col().w_full().gap(12.).child(mark_side).child(answer)
        } else {
            row()
                .w_full()
                .items_center()
                .gap(24.)
                .child(mark_side.shrink_by(0.))
                .child(answer.align(rune::Align::End).w(0.).grow(1.).min_w(0.))
        };

        // What is still to come is what the calculator is for, so it goes first.
        let share = |item: &WhatIfItem| {
            let known = scheme.is_some() && summary.total_weight > 0.;
            known.then_some(item.weight / summary.total_weight * 100.)
        };
        let needed = needed_mark(&outcome);
        let mut body = col().w_full().child(
            col()
                .w_full()
                .padding(padding)
                .gap(18.)
                .child(top)
                .child(self.grade_scale(mark)),
        );
        for (title, marked) in [("Still to come", false), ("Marked", true)] {
            let mut group = items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.actual_pct.is_some() == marked)
                .peekable();
            if group.peek().is_none() {
                continue;
            }
            let mut rows = col()
                .w_full()
                .px(padding)
                .pt(12.)
                .pb(8.)
                .border_sides([1., 0., 0., 0.], divider_subtle())
                .child(text(title).font(font_ui(12., 600.)).color(rgb(p.muted)));
            for (ix, item) in group {
                rows = rows.child(self.what_if_row(
                    course_id,
                    ix,
                    item,
                    needed,
                    share(item),
                    is_mobile,
                ));
            }
            body = body.child(rows);
        }
        banded_panel(padding, heading, body).key(format!("grades/whatif-card/{course_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, mark: Option<f64>, weight: f64) -> WhatIfItem {
        WhatIfItem {
            id: name.into(),
            name: name.into(),
            actual_pct: mark,
            weight,
            bonus: false,
            override_pct: None,
        }
    }

    fn answer(items: &[WhatIfItem], target: f64) -> String {
        let mark = grade_calc::summarize(items).projected_pct;
        verdict(
            items,
            &grade_calc::needed_for_target(items, target),
            target,
            mark,
        )
    }

    #[test]
    fn an_unreachable_target_is_never_named_as_the_most() {
        let items = [item("Test", Some(39.95), 50.), item("Exam", None, 50.)];
        assert_eq!(
            answer(&items, 70.),
            "First is out of reach. The most you can get is 69.9%"
        );
        let items = [item("Test", Some(20.), 50.), item("Exam", None, 50.)];
        assert!(answer(&items, 70.).ends_with("The most you can get is 60%"));
    }

    #[test]
    fn the_answer_says_what_the_target_takes() {
        let one_left = [item("Test", Some(80.), 30.), item("Practical", None, 70.)];
        // (70 - 24) / 0.7 is 65.7, and 65 would not be enough.
        assert_eq!(
            answer(&one_left, 70.),
            "You need 66% in Practical for a First"
        );
        let two_left = [
            item("Test", Some(80.), 30.),
            item("Practical", None, 40.),
            item("Exam", None, 30.),
        ];
        assert_eq!(
            answer(&two_left, 70.),
            "You need 66% on what's left for a First"
        );
        let safe = [item("Test", Some(90.), 80.), item("Exam", None, 20.)];
        assert_eq!(answer(&safe, 70.), "You already have enough for a First");
        let lost = [item("Test", Some(20.), 80.), item("Exam", None, 20.)];
        assert_eq!(
            answer(&lost, 70.),
            "First is out of reach. The most you can get is 36%"
        );
        let done = [item("Test", Some(96.5), 100.)];
        assert_eq!(answer(&done, 40.), "That's a First");
        assert_eq!(
            answer(&[item("Test", Some(65.), 100.)], 70.),
            "5.0% short of a First"
        );
        assert_eq!(
            answer(&[], 70.),
            "Nothing here counts towards the module yet"
        );
    }

    #[test]
    fn the_scale_fills_up_to_the_mark() {
        let fills = |mark: f64| [0, 1, 2, 3, 4, 5].map(|ix| filled(ix, mark));
        assert_eq!(fills(0.), [0.; 6]);
        assert_eq!(fills(65.), [1., 1., 1., 0.5, 0., 0.]);
        assert_eq!(fills(90.), [1., 1., 1., 1., 1., 0.5]);
        assert_eq!(fills(100.), [1.; 6]);
    }
}
