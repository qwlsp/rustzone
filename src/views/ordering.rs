//! Dragging rows into order. The held row moves up and down only, and where it lands depends
//! on its height in the list alone, so the pointer can wander sideways. Rows keep their places
//! in layout until the drop and only step aside, so nothing moves under the pointer.
use crate::{
    RustZone, motion,
    theme::palette,
    ui::{card_shadow, divider_subtle, r_md, rgb, tint},
};
use rune::{Anim, Color, Drag, El, Phase, Tx, col, el, row};
use std::rc::Rc;

const GAP: f32 = 6.;
/// How far a press travels before it's a drag.
const THRESHOLD: f32 = 4.;

/// A row being dragged. Heights and places are measured from the top of its list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeldRow {
    /// Which list it's in, where a page has several.
    pub list: usize,
    pub item: usize,
    pub from: usize,
    pub to: usize,
    /// Past the threshold, so the list shows it.
    pub moving: bool,
    dy: f32,
    /// Where on the row it was picked up.
    grab: f32,
    /// Every row's top and height, as they were when it was picked up.
    rows: Vec<[f32; 2]>,
}

impl HeldRow {
    /// Follows the pointer, staying within the list.
    fn follow(&mut self, pointer: f32) {
        let (Some(&[top, h]), Some(&[last, last_h])) = (self.rows.get(self.from), self.rows.last())
        else {
            return;
        };
        let at = (pointer - self.grab).min(last + last_h - h).max(0.);
        self.dy = at - top;
        // A row steps aside once the held one covers half of it.
        let middle = |&[top, h]: &[f32; 2]| top + h * 0.5;
        let above = self.rows[..self.from]
            .iter()
            .filter(|r| middle(r) < at)
            .count();
        let below = self.rows[self.from + 1..]
            .iter()
            .filter(|r| middle(r) < at + h)
            .count();
        self.to = above + below;
    }

    /// Where the row at `position` shows while this one is held.
    pub(super) fn position_of(&self, position: usize) -> usize {
        if position == self.from {
            self.to
        } else if self.from < position && position <= self.to {
            position - 1
        } else if self.to <= position && position < self.from {
            position + 1
        } else {
            position
        }
    }

    /// The dashed place it will land in: its top and height.
    fn slot(&self) -> Option<[f32; 2]> {
        let h = self.rows.get(self.from)?[1];
        let [top, target_h] = *self.rows.get(self.to)?;
        Some([
            if self.to > self.from {
                top + target_h - h
            } else {
                top
            },
            h,
        ])
    }
}

/// Where the screen keeps its held row.
type HeldIn = fn(&mut RustZone) -> Option<&mut Option<HeldRow>>;

/// The rows of a list that can be put in order.
#[derive(Clone)]
pub(super) struct Reorder {
    /// Which list this is, and its key.
    pub list: usize,
    pub key: String,
    /// The rows' keys, top to bottom.
    pub rows: Rc<[String]>,
    pub held_in: HeldIn,
    /// Runs once as a row is lifted, to close anything open on it.
    pub on_lift: fn(&mut RustZone),
    /// Moves an item from one position to another.
    pub on_drop: fn(&mut RustZone, HeldRow),
}

impl Reorder {
    /// The list itself, with the held row's slot behind the rows.
    pub(super) fn list(&self, held: Option<&HeldRow>, rows: Vec<El>) -> El {
        let p = palette();
        let slot = held.and_then(HeldRow::slot).map(|[top, h]| {
            el().key(format!("{}/slot", self.key))
                .absolute(0., top)
                .w_full()
                .h(h)
                .radius(r_md())
                .fill(tint(p.accent, 0x0c))
                .border(1., tint(p.accent, 0x90))
                .border_dash(5., 4.)
                .motion(motion::smooth())
        });
        col()
            .key(self.key.clone())
            .w_full()
            .gap(GAP)
            .children(slot)
            .children(rows)
    }

    /// One row, lifted if it's the held one and aside if the held one has passed it.
    pub(super) fn row(&self, position: usize, held: Option<&HeldRow>, open: bool) -> El {
        let p = palette();
        let row = row()
            .key(self.rows[position].clone())
            .w_full()
            .px(8.)
            .py(5.)
            .gap(12.)
            .items_center()
            .radius(r_md())
            .motion(motion::smooth());
        if let Some(held) = held.filter(|held| held.from == position) {
            return row
                .fill(rgb(p.raised))
                .border(1., tint(p.foreground, 0x30))
                .box_shadow(card_shadow())
                .raise()
                .offset(0., held.dy)
                .offset_motion(Anim::INSTANT);
        }
        let aside = held.map_or(0., |held| {
            let step = held.rows.get(held.from).map_or(0., |r| r[1]) + GAP;
            step * (held.position_of(position) as f32 - position as f32)
        });
        row.fill(if open {
            tint(p.accent, 0x16)
        } else {
            rgb(p.background)
        })
        .hover_fill(rgb(p.raised))
        .border(1., divider_subtle())
        .offset(0., aside)
    }

    /// Makes `handle` drag the row at `position`.
    pub(super) fn handle(&self, handle: El, item: usize, position: usize) -> El {
        let this = self.clone();
        handle.on_drag(move |s: &mut RustZone, drag: &mut Drag, tx: &mut Tx| {
            this.dragged(s, drag, tx, item, position);
        })
    }

    fn dragged(&self, s: &mut RustZone, drag: &Drag, tx: &mut Tx, item: usize, from: usize) {
        let held_in = self.held_in;
        let Some(held) = held_in(s) else { return };
        let pointer = drag.window_point()[1];
        match drag.phase {
            Phase::Down => {
                *held = Some(HeldRow {
                    list: self.list,
                    item,
                    from,
                    to: from,
                    grab: pointer,
                    ..Default::default()
                });
                for (ix, key) in self.rows.iter().enumerate() {
                    tx.read_layout(key.clone(), move |s: &mut RustZone, rect, _| {
                        if let (Some(Some(held)), Some([_, y, _, h])) = (held_in(s), rect) {
                            if ix == held.from {
                                held.grab = pointer - y;
                            }
                            held.rows.push([y, h]);
                        }
                    });
                }
                tx.read_layout(self.key.clone(), move |s: &mut RustZone, rect, _| {
                    if let (Some(Some(held)), Some([_, top, ..])) = (held_in(s), rect) {
                        for row in &mut held.rows {
                            row[0] -= top;
                        }
                    }
                });
            }
            Phase::Move => {
                let Some(held) = held else { return };
                if !held.moving && drag.dy.abs() < THRESHOLD {
                    return;
                }
                if !std::mem::replace(&mut held.moving, true) {
                    (self.on_lift)(s);
                }
                // The list may have scrolled since, so where it is now is what counts.
                let count = self.rows.len();
                tx.read_layout(self.key.clone(), move |s: &mut RustZone, rect, _| {
                    if let (Some(Some(held)), Some([_, top, ..])) = (held_in(s), rect)
                        && held.rows.len() == count
                    {
                        held.follow(pointer - top);
                    }
                });
                tx.animated();
            }
            Phase::Up => {
                let held = held.take();
                tx.animated();
                if let Some(held) = held
                    && !drag.cancelled()
                    && held.moving
                    && held.to != held.from
                {
                    (self.on_drop)(s, held);
                }
            }
        }
    }
}

/// Holding a row near the edge of its scroll area scrolls to the rest of a long list. Rune sends
/// the drag again as it scrolls, so the row keeps up with a pointer that isn't moving.
pub(super) fn edge_scroll(held: Option<&HeldRow>) -> rune::DragAutoScroll {
    rune::DragAutoScroll::default().on_pointer_drag(held.is_some_and(|held| held.moving))
}

/// Six dots: this can be dragged.
pub(super) fn grip(color: Color) -> El {
    let dot = || el().size(3., 3.).radius(1.5).fill(color);
    col()
        .gap(3.)
        .shrink_by(0.)
        .children((0..3).map(|_| row().gap(3.).child(dot()).child(dot())))
}

#[test]
fn a_held_row_lands_by_height_and_stays_in_its_list() {
    // The second row is twice as tall as the others.
    let mut held = HeldRow {
        from: 0,
        grab: 10.,
        rows: vec![[0., 40.], [46., 80.], [132., 40.]],
        ..Default::default()
    };
    for (pointer, to, dy) in [
        (10., 0, 0.),
        (55., 0, 45.),
        (57., 1, 47.),
        (900., 2, 132.),
        (-900., 0, 0.),
    ] {
        held.follow(pointer);
        assert_eq!((held.to, held.dy), (to, dy), "{pointer}");
    }
    held.to = 2;
    assert_eq!([0, 1, 2].map(|i| held.position_of(i)), [2, 0, 1]);
    held.from = 2;
    held.to = 0;
    assert_eq!([0, 1, 2].map(|i| held.position_of(i)), [1, 2, 0]);
}

#[test]
fn flashcard_answers_drag_into_order_however_far_sideways() {
    use crate::{flashcards::FlashcardDrill, quiz::*};
    let order_items = ["First", "Second", "Third"].map(|label| QuizResultOrderItem {
        label: label.into(),
        user_rank: String::new(),
        expected_rank: None,
        correct: None,
    });
    let question = QuizResultQuestion {
        number: 1,
        score: String::new(),
        prompt: "Put these in order".into(),
        prompt_doc: None,
        options: vec![],
        matches: vec![],
        blanks: vec![],
        order_items: order_items.into(),
        answers: vec![],
        feedback: None,
        correct: None,
    };
    for zoom in [1., 1.5] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 900.), 1.);
        rt.update(|s, tx| {
            s.ui_zoom = crate::zoom::UiZoom::new(zoom);
            s.flashcard_drill =
                FlashcardDrill::from_quiz_questions("Drill".into(), vec![question.clone()]);
            tx.instant();
        });
        rt.frame(0.);
        rt.frame(2.);
        let seq = rt.state.flashcard_drill.as_ref().unwrap().card_seq;
        let row = |rt: &rune::Runtime<RustZone>, item| {
            let key = format!("drill/ord/{seq}/{item}");
            rt.presented(&key).unwrap().0
        };
        let (first, last) = (row(&rt, 0), row(&rt, 2));
        let (x, y) = (first[0] + first[2] * 0.6, first[1] + first[3] * 0.5);
        rt.pointer_down(x, y);
        rt.frame(0.02);
        rt.pointer_move(1270., y + last[1] - first[1]);
        rt.frame(0.02);
        rt.frame(1.);
        assert!((row(&rt, 0)[1] - last[1]).abs() < 1., "zoom {zoom}");
        assert!((row(&rt, 1)[1] - first[1]).abs() < 1., "zoom {zoom}");
        rt.pointer_up(1270., y + last[1] - first[1]);
        rt.frame(1.);
        let drill = rt.state.flashcard_drill.as_ref().unwrap();
        assert_eq!(drill.order_perm, [1, 2, 0], "zoom {zoom}");
    }
}

#[test]
fn a_row_held_still_at_the_edge_keeps_moving_as_the_list_scrolls() {
    use crate::{flashcards::FlashcardDrill, quiz::*};
    const COUNT: usize = 30;
    let choices: String = (1..=COUNT)
        .map(|n| format!(r#"<option value="{n}">{n}</option>"#))
        .collect();
    let rows: String = (1..=COUNT)
        .map(|n| {
            format!(
                r#"<tr><td><select name="tAtom1_{n}"><option value="" selected>--</option>{choices}</select></td><td><d2l-html-block html="Step {n}"></d2l-html-block></td></tr>"#
            )
        })
        .collect();
    let page = format!(
        r#"<div class="d2l-quiz-question-header-row"><h2><strong>Question 1</strong> <span>(1 points)</span></h2><d2l-html-block html="Order these."></d2l-html-block><fieldset><table>{rows}</table></fieldset></div>"#
    );
    let order_items = (1..=COUNT).map(|n| QuizResultOrderItem {
        label: format!("Step {n}"),
        user_rank: String::new(),
        expected_rank: None,
        correct: None,
    });
    let card = QuizResultQuestion {
        number: 1,
        score: String::new(),
        prompt: "Put these in order".into(),
        prompt_doc: None,
        options: vec![],
        matches: vec![],
        blanks: vec![],
        order_items: order_items.collect(),
        answers: vec![],
        feedback: None,
        correct: None,
    };
    for drill in [false, true] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 700.), 1.);
        rt.update(|s, tx| {
            if drill {
                s.flashcard_drill =
                    FlashcardDrill::from_quiz_questions("Drill".into(), vec![card.clone()]);
                s.flashcard_drill.as_mut().unwrap().order_picker = Some(0);
            } else {
                s.open_quiz(101, 22);
                let data = parse_quiz_page_html(&page, 101, 22, 7, 1);
                assert_eq!(data.questions[0].inputs.len(), COUNT);
                let quiz = s.quiz.as_mut().unwrap();
                quiz.loading = false;
                quiz.error = None;
                quiz.page_data = Some(data);
                s.quiz_picker = Some((0, 0));
            }
            tx.instant();
        });
        rt.frame(0.);
        rt.frame(2.);
        let key = if drill {
            let seq = rt.state.flashcard_drill.as_ref().unwrap().card_seq;
            format!("drill/ord/{seq}/0")
        } else {
            "quiz/order-item/0/0".into()
        };
        let held = |rt: &rune::Runtime<RustZone>| {
            let held = match drill {
                true => &rt.state.flashcard_drill.as_ref().unwrap().order_target,
                false => &rt.state.quiz.as_ref().unwrap().order_target,
            };
            held.clone().expect("held")
        };
        let row = rt.presented(&key).unwrap().0;
        // The open menu closes on the first press outside it.
        rt.pointer_down(row[0] + row[2] * 0.6, row[1] + row[3] * 0.5);
        rt.pointer_up(row[0] + row[2] * 0.6, row[1] + row[3] * 0.5);
        rt.frame(0.5);
        rt.pointer_down(row[0] + row[2] * 0.6, row[1] + row[3] * 0.5);
        rt.frame(0.02);
        // Even one that opened since.
        rt.update(|s, _| {
            s.quiz_picker = Some((0, 0));
            if let Some(d) = &mut s.flashcard_drill {
                d.order_picker = Some(0);
            }
        });
        let area = match &rt.state.flashcard_drill {
            Some(d) => format!("scroll/drill-body/{}", d.card_seq),
            None => "scroll/quiz-questions".into(),
        };
        let area = rt.presented(&area).unwrap().0;
        let bottom = area[1] + area[3] - 10.;
        // On its way there it reports several places, then nothing more.
        for short in [30., 10., 0.] {
            rt.pointer_move(row[0] + row[2] * 0.6, bottom - short);
            rt.frame(0.02);
        }
        match &rt.state.flashcard_drill {
            Some(d) => assert_eq!(d.order_picker, None),
            None => assert_eq!(rt.state.quiz_picker, None),
        }
        let before = held(&rt);
        for _ in 0..90 {
            rt.frame(1. / 60.);
        }
        let after = held(&rt);
        assert!(
            after.to > before.to + 3 && after.dy > before.dy + 100.,
            "drill {drill}: {} to {}, {} to {}",
            before.to,
            after.to,
            before.dy,
            after.dy
        );
        // It's still under the pointer.
        let shown = rt.presented(&key).unwrap().0;
        assert!(
            shown[1] <= bottom && bottom <= shown[1] + shown[3],
            "{shown:?}"
        );
    }
}
