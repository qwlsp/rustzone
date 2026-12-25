//! Highlights drawn on PDF, Word and slide pages: anchoring them to words, editing them, and the
//! selection bar and touch handles.
use crate::{
    PdfSelection, RustZone,
    annotations::TextHighlight,
    motion, platform,
    preview::PdfPageLayout,
    theme::palette,
    ui::{glass_tokens, icon, icon_control, rgb, tint},
};
use rune::{Cursor, Drag, El, Phase, Tx, el, row};
use std::sync::Arc;

/// Names are stored in `annotations.json`, so keep existing ones.
pub const COLORS: [(&str, &str, u32); 5] = [
    ("yellow", "Yellow", 0xffd54a),
    ("green", "Green", 0x6fd672),
    ("blue", "Blue", 0x62b4ff),
    ("pink", "Pink", 0xff86bb),
    ("orange", "Orange", 0xffa040),
];

/// Words of preceding text kept to tell repeated phrases apart.
const CONTEXT_WORDS: usize = 6;
const HANDLE: f32 = 44.0;
const BAR_BUTTON: f32 = 36.0;
pub const BAR_HEIGHT: f32 = 46.0;

/// Highlights saved before colours existed carry "accent".
pub fn color_hex(name: &str) -> u32 {
    COLORS
        .iter()
        .find(|c| c.0 == name)
        .map_or_else(|| palette().accent, |c| c.2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedHighlight {
    pub id: u64,
    pub color: u32,
    pub range: PdfSelection,
}

/// Finds each highlight's words. The saved position is used while its text still matches.
/// Otherwise the text is searched for, since Word pages reflow and lecturers replace files.
pub fn place(layouts: &[PdfPageLayout], highlights: &[TextHighlight]) -> Vec<PlacedHighlight> {
    let mut flat: Option<Vec<(usize, usize, &str)>> = None;
    highlights
        .iter()
        .filter_map(|h| {
            let quote: Vec<&str> = h.text.split_whitespace().collect();
            if quote.is_empty() {
                return None;
            }
            let range = saved_range(layouts, h, &quote).or_else(|| {
                let flat = flat.get_or_insert_with(|| {
                    layouts
                        .iter()
                        .enumerate()
                        .flat_map(|(page, layout)| {
                            layout.words.iter().enumerate().flat_map(move |(ix, w)| {
                                w.text.split_whitespace().map(move |t| (page, ix, t))
                            })
                        })
                        .collect()
                });
                search(flat, h, &quote)
            })?;
            Some(PlacedHighlight {
                id: h.id,
                color: color_hex(&h.color),
                range,
            })
        })
        .collect()
}

fn selection(anchor: (usize, usize), focus: (usize, usize)) -> PdfSelection {
    PdfSelection {
        anchor,
        focus,
        dragging: false,
    }
}

fn saved_range(
    layouts: &[PdfPageLayout],
    h: &TextHighlight,
    quote: &[&str],
) -> Option<PdfSelection> {
    let [sp, sw, ep, ew] = h.range?;
    if sp > ep || layouts.get(sp)?.words.len() <= sw || layouts.get(ep)?.words.len() <= ew {
        return None;
    }
    let range = selection((sp, sw), (ep, ew));
    let mut expected = quote.iter().copied();
    for (page, layout) in layouts.iter().enumerate().take(ep + 1).skip(sp) {
        let Some((start, end)) = range.page_range(page, layout.words.len()) else {
            continue;
        };
        for word in &layout.words[start..=end] {
            for token in word.text.split_whitespace() {
                if expected.next() != Some(token) {
                    return None;
                }
            }
        }
    }
    expected.next().is_none().then_some(range)
}

fn search(
    flat: &[(usize, usize, &str)],
    h: &TextHighlight,
    quote: &[&str],
) -> Option<PdfSelection> {
    let before: Vec<&str> = h.before.split_whitespace().collect();
    flat.windows(quote.len())
        .enumerate()
        .filter(|(_, w)| w.iter().map(|t| t.2).eq(quote.iter().copied()))
        .min_by_key(|(at, w)| {
            let context = flat[..*at]
                .iter()
                .rev()
                .zip(before.iter().rev())
                .take_while(|(t, b)| t.2 == **b)
                .count();
            (std::cmp::Reverse(context), w[0].0.abs_diff(h.page_ix))
        })
        .map(|(_, w)| {
            let (first, last) = (w[0], w[w.len() - 1]);
            selection((first.0, first.1), (last.0, last.1))
        })
}

fn text_before(layouts: &[PdfPageLayout], page: usize, word: usize) -> String {
    let Some(words) = layouts.get(page).and_then(|l| l.words.get(..word)) else {
        return String::new();
    };
    let tokens: Vec<&str> = words[words.len().saturating_sub(CONTEXT_WORDS)..]
        .iter()
        .flat_map(|w| w.text.split_whitespace())
        .collect();
    tokens[tokens.len().saturating_sub(CONTEXT_WORDS)..].join(" ")
}

/// Where the page column sits inside the scrolled content.
#[derive(Clone)]
pub struct PageMap {
    pub x0: f32,
    pub page_w: f32,
    pub bottoms: Arc<Vec<f32>>,
}

impl PageMap {
    pub fn top(&self, page: usize) -> f32 {
        page.checked_sub(1)
            .and_then(|p| self.bottoms.get(p))
            .copied()
            .unwrap_or(0.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0
            && x <= self.x0 + self.page_w
            && y >= 0.0
            && self.bottoms.last().is_some_and(|&b| y <= b)
    }

    /// Nearest page, and the point on it as fractions of its size.
    pub fn locate(&self, x: f32, y: f32) -> Option<(usize, f32, f32)> {
        let max_y = *self.bottoms.last()?;
        let y = y.clamp(0.0, (max_y - 0.5).max(0.0));
        let page = self
            .bottoms
            .partition_point(|&b| b <= y)
            .min(self.bottoms.len() - 1);
        let top = self.top(page);
        let h = (self.bottoms[page] - top).max(1.0);
        Some((
            page,
            ((x - self.x0) / self.page_w).clamp(0.0, 1.0),
            ((y - top) / h).clamp(0.0, 1.0),
        ))
    }
}

/// Translucent marker ink. The renderer has no multiply blend, so a fully saturated colour at low
/// strength tints the white page while keeping black text dark.
pub fn ink(hex: u32, strength: u8) -> rune::Color {
    let channels = [16, 8, 0].map(|shift| (hex >> shift) & 0xff);
    let low = channels.into_iter().min().unwrap_or(0);
    let span = channels.into_iter().max().unwrap_or(0) - low;
    if span < 24 {
        return tint(hex, strength);
    }
    let vivid = channels
        .into_iter()
        .fold(0, |all, c| (all << 8) | ((c - low) * 255 / span));
    tint(vivid, strength)
}

/// Draws one translucent box per line of `range` over a page.
pub fn paint_range(
    mut page: El,
    layout: &PdfPageLayout,
    page_ix: usize,
    range: PdfSelection,
    size: (f32, f32),
    color: rune::Color,
) -> El {
    let Some((start, end)) = range.page_range(page_ix, layout.words.len()) else {
        return page;
    };
    let (w, h) = size;
    for [x0, y0, x1, y1] in layout.selection_rects(start, end) {
        let rx = (x0 * w - 2.0).max(0.0);
        let ry = y0 * h;
        let rw = ((x1 - x0) * w + 4.0).min(w - rx).max(2.0);
        let rh = ((y1 - y0) * h).max(4.0);
        page = page.child(el().absolute(rx, ry).size(rw, rh).radius(2.5).fill(color));
    }
    page
}

impl RustZone {
    /// Matches saved highlights to the open document. Call after either changes.
    pub(crate) fn place_preview_highlights(&mut self) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        let saved = prev
            .course_id
            .and_then(|cid| self.annotations.get(cid, prev.topic.topic_id));
        prev.placed_highlights = saved
            .map(|a| place(&prev.page_layouts, &a.highlights))
            .unwrap_or_default();
        if let Some(id) = prev.active_highlight
            && !prev.placed_highlights.iter().any(|h| h.id == id)
        {
            prev.active_highlight = None;
        }
    }

    /// Colours the tapped highlight, or saves the selected text as a new one.
    pub(crate) fn highlight_preview(&mut self, color: &str) {
        let selected = self.preview_selected_text();
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        let Some(course_id) = prev.course_id else {
            return;
        };
        let topic_id = prev.topic.topic_id;
        if let (Some(sel), Some(text)) = (prev.selection.take(), selected) {
            prev.drag_anchor = None;
            prev.active_highlight = None;
            let (start, end) = sel.ordered();
            let same = prev
                .placed_highlights
                .iter()
                .find(|h| h.range.ordered() == (start, end))
                .map(|h| h.id);
            if let Some(id) = same {
                self.annotations
                    .set_highlight_color(course_id, topic_id, id, color);
            } else {
                let before = text_before(&prev.page_layouts, start.0, start.1);
                self.annotations.add_highlight(
                    course_id,
                    topic_id,
                    [start.0, start.1, end.0, end.1],
                    text,
                    before,
                    color,
                );
            }
        } else if let Some(id) = prev.active_highlight {
            self.annotations
                .set_highlight_color(course_id, topic_id, id, color);
        } else {
            self.push_toast("Select text in the document first to highlight it");
            return;
        }
        self.place_preview_highlights();
    }

    pub(crate) fn remove_preview_highlight(&mut self, course_id: u64, topic_id: u64, id: u64) {
        self.annotations.remove_highlight(course_id, topic_id, id);
        self.place_preview_highlights();
    }

    /// Clears the selection or tapped highlight. Returns whether there was one.
    pub(crate) fn dismiss_preview_marks(&mut self) -> bool {
        self.doc_preview.as_mut().is_some_and(|prev| {
            prev.drag_anchor = None;
            // Not `||`: both must be cleared.
            prev.selection.take().is_some() | prev.active_highlight.take().is_some()
        })
    }

    /// A click or tap on the pages. The first tap on a highlighted link edits the highlight and
    /// the second follows the link. `dismissed` is whether the press already cleared a selection,
    /// which is then all it does.
    pub(crate) fn tap_preview(
        &mut self,
        map: &PageMap,
        [x, y]: [f32; 2],
        dismissed: bool,
        tx: &mut Tx,
    ) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        let had_selection = prev.selection.take().is_some() || dismissed;
        prev.drag_anchor = None;
        let was_active = prev.active_highlight.take();
        if had_selection || !map.contains(x, y) {
            return;
        }
        let Some((page, nx, ny)) = map.locate(x, y) else {
            return;
        };
        let Some(layout) = prev.page_layouts.get(page) else {
            return;
        };
        let hit = layout.hit_word_exact(nx, ny).and_then(|word| {
            prev.placed_highlights.iter().rev().find(|h| {
                h.range
                    .page_range(page, layout.words.len())
                    .is_some_and(|(s, e)| (s..=e).contains(&word))
            })
        });
        let link = layout.hit_link(nx, ny);
        if let Some(hit) = hit
            && (link.is_none() || was_active != Some(hit.id))
        {
            prev.active_highlight = Some(hit.id);
        } else if let Some(link) = link {
            if let Some(dest) = link.dest_page.filter(|&d| d < map.bottoms.len()) {
                tx.scroll_to("scroll/preview", 0.0, map.top(dest));
            } else if !link.uri.is_empty() {
                let _ = platform::open_target(&link.uri);
            }
        }
    }

    /// Selects the word under a held finger. Returns false away from text.
    pub(crate) fn hold_preview_word(&mut self, map: &PageMap, x: f32, y: f32) -> bool {
        let Some(prev) = &mut self.doc_preview else {
            return false;
        };
        if !map.contains(x, y) {
            return false;
        }
        let Some((page, nx, ny)) = map.locate(x, y) else {
            return false;
        };
        let Some(layout) = prev.page_layouts.get(page) else {
            return false;
        };
        // A fingertip is rarely exactly on the word, so accept one within 14 points.
        let page_h = map.bottoms[page] - map.top(page);
        let Some(word) = layout.hit_word(nx, ny).filter(|&ix| {
            let w = &layout.words[ix];
            let dx = (w.x0 - nx).max(nx - w.x1).max(0.0) * map.page_w;
            let dy = (w.y0 - ny).max(ny - w.y1).max(0.0) * page_h;
            dx.hypot(dy) <= 14.0
        }) else {
            return false;
        };
        prev.active_highlight = None;
        prev.touch_selection = true;
        prev.selection = Some(selection((page, word), (page, word)));
        true
    }

    /// The two draggable ends of a touch selection, positioned in the page column.
    /// `edges` are the window heights above and below which dragging scrolls the pages.
    pub(crate) fn selection_handles(&self, map: &PageMap, edges: [f32; 2]) -> Vec<El> {
        let Some(prev) = &self.doc_preview else {
            return Vec::new();
        };
        let Some(sel) = prev.selection else {
            return Vec::new();
        };
        let forward = sel.anchor <= sel.focus;
        [(true, sel.anchor), (false, sel.focus)]
            .into_iter()
            .filter_map(|(is_anchor, (page, word))| {
                let w = prev.page_layouts.get(page)?.words.get(word)?;
                let top = map.top(page);
                let page_h = map.bottoms.get(page)? - top;
                let leading = is_anchor == forward;
                let x = map.x0 + if leading { w.x0 } else { w.x1 } * map.page_w;
                let y = top + w.y1 * page_h;
                // Track the middle of the word, not the knob that hangs below it.
                let grab = [
                    map.x0 + (w.x0 + w.x1) * 0.5 * map.page_w,
                    top + (w.y0 + w.y1) * 0.5 * page_h,
                ];
                let map = map.clone();
                let knob = el()
                    .absolute((HANDLE - 18.0) * 0.5, 2.0)
                    .size(18.0, 18.0)
                    .radius(9.0)
                    .fill(rgb(palette().accent))
                    .border(2.0, rgb(0xffffff))
                    .shadow(1.0, 4.0, tint(0x000000, 0x40));
                Some(
                    el().key(if is_anchor {
                        "preview/handle-anchor"
                    } else {
                        "preview/handle-focus"
                    })
                    .label(if leading {
                        "Selection start"
                    } else {
                        "Selection end"
                    })
                    .absolute(x - HANDLE * 0.5, y)
                    .size(HANDLE, HANDLE)
                    .motion(rune::Spring::NONE)
                    .touch_drags_at_once()
                    .on_drag(move |s: &mut RustZone, drag: &mut Drag, tx: &mut Tx| {
                        s.drag_selection_handle(&map, is_anchor, grab, edges, drag, tx);
                    })
                    .child(knob),
                )
            })
            .collect()
    }

    fn drag_selection_handle(
        &mut self,
        map: &PageMap,
        is_anchor: bool,
        grab: [f32; 2],
        edges: [f32; 2],
        drag: &mut Drag,
        tx: &mut Tx,
    ) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        let (offset, viewport) = *prev.scroll_pos.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sel) = &mut prev.selection else {
            return;
        };
        match drag.phase {
            Phase::Down => {
                drag.set_data_rect([grab[0], grab[1], offset[0], offset[1]]);
                sel.dragging = true;
            }
            Phase::Move => {
                // Travel is in window points, so add what the pages scrolled meanwhile.
                let [gx, gy, ox, oy] = drag.data_rect();
                let x = gx + drag.dx + offset[0] - ox;
                let y = gy + drag.dy + offset[1] - oy;
                if let Some((page, nx, ny)) = map.locate(x, y)
                    && let Some(word) = prev
                        .page_layouts
                        .get(page)
                        .and_then(|layout| layout.hit_word(nx, ny))
                {
                    if is_anchor {
                        sel.anchor = (page, word);
                    } else {
                        sel.focus = (page, word);
                    }
                }
                let pointer_y = drag.window_point()[1];
                let step = if pointer_y < edges[0] {
                    -9.0
                } else if pointer_y > edges[1] {
                    9.0
                } else {
                    return;
                };
                let max = (map.bottoms.last().copied().unwrap_or(0.0) - viewport[1]).max(0.0);
                let next = (offset[1] + step).clamp(0.0, max.max(offset[1]));
                if (next - offset[1]).abs() > 0.5 {
                    tx.scroll_to_instant("scroll/preview", offset[0], next);
                    tx.drag_repeat_next_frame();
                }
            }
            Phase::Up => sel.dragging = false,
        }
    }

    /// Colours, copy and delete for the selection or tapped highlight. Takes the page pill's place.
    pub(crate) fn highlight_bar(&self, viewport_w: f32, bottom: f32) -> Option<El> {
        let prev = self.doc_preview.as_ref()?;
        let selecting = prev.selection.is_some_and(|s| !s.dragging);
        let active = prev.active_highlight.filter(|_| prev.selection.is_none());
        if !selecting && active.is_none() {
            return None;
        }
        let topic_id = prev.topic.topic_id;
        let course_id = prev.course_id;
        let current = active.and_then(|id| {
            self.annotations
                .get(course_id?, topic_id)?
                .highlights
                .iter()
                .find(|h| h.id == id)
        });
        let p = palette();
        let (fill, rim, shadow) = glass_tokens();
        let mut bar = row().items_center();
        let mut buttons = 2;
        if course_id.is_some() {
            buttons += COLORS.len();
            for (name, label, hex) in COLORS {
                let on = current.is_some_and(|h| h.color == name);
                bar = bar.child(motion::interactive(
                    el().key(format!("preview/hl-{name}"))
                        .role("button")
                        .label(label)
                        .help(label)
                        .size(BAR_BUTTON, BAR_BUTTON)
                        .center()
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| s.highlight_preview(name))
                        .child(el().size(22.0, 22.0).radius(11.0).fill(rgb(hex)).border(
                            if on { 2.5 } else { 1.0 },
                            if on {
                                rgb(p.foreground)
                            } else {
                                tint(p.foreground, 0x30)
                            },
                        )),
                ));
            }
        }
        bar = bar.child(
            icon_control(
                "preview/hl-copy",
                "Copy text",
                icon("copy", 16.0, rgb(p.foreground)),
            )
            .size(BAR_BUTTON, BAR_BUTTON)
            .on_press_tx(|s: &mut RustZone, tx: &mut Tx| s.copy_preview_mark(tx)),
        );
        if let (Some(id), Some(course_id)) = (active, course_id) {
            buttons += 1;
            bar = bar.child(
                icon_control(
                    "preview/hl-delete",
                    "Delete highlight",
                    icon("trash", 16.0, rgb(p.red)),
                )
                .size(BAR_BUTTON, BAR_BUTTON)
                .on_press(move |s: &mut RustZone| {
                    s.remove_preview_highlight(course_id, topic_id, id);
                }),
            );
        }
        bar = bar.child(
            icon_control(
                "preview/hl-close",
                "Close",
                icon("close", 16.0, rgb(p.muted)),
            )
            .size(BAR_BUTTON, BAR_BUTTON)
            .on_press(|s: &mut RustZone| {
                s.dismiss_preview_marks();
            }),
        );
        let w = buttons as f32 * BAR_BUTTON + 14.0;
        Some(
            bar.key("preview/highlight-bar")
                .absolute(
                    ((viewport_w - w) * 0.5).max(0.0),
                    (bottom - BAR_HEIGHT).max(8.0),
                )
                .size(w, BAR_HEIGHT)
                .justify_center()
                .radius(BAR_HEIGHT * 0.5)
                .continuous_corners()
                .fill(if cfg!(target_os = "android") {
                    tint(p.panel, 0xF4)
                } else {
                    fill
                })
                .border(1.0, rim)
                .shadow(8.0, 24.0, shadow)
                // Presses between buttons must not reach the page and clear the selection.
                .on_press(|_: &mut RustZone| {}),
        )
    }

    fn copy_preview_mark(&mut self, tx: &mut Tx) {
        let copied = self.preview_selected_text().or_else(|| {
            let prev = self.doc_preview.as_ref()?;
            let id = prev.active_highlight?;
            self.annotations
                .get(prev.course_id?, prev.topic.topic_id)?
                .highlights
                .iter()
                .find(|h| h.id == id)
                .map(|h| h.text.clone())
        });
        if let Some(text) = copied {
            tx.copy(text);
            self.dismiss_preview_marks();
            self.push_toast("Copied to clipboard");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PdfWord;
    use rune::TouchPhase;

    /// Four words per line, twenty lines down the page.
    fn page(text: &str) -> PdfPageLayout {
        PdfPageLayout {
            aspect: 1.0,
            words: text
                .split_whitespace()
                .enumerate()
                .map(|(i, t)| {
                    let (x, y) = ((i % 4) as f32 * 0.25, (i / 4) as f32 * 0.05);
                    PdfWord {
                        x0: x + 0.02,
                        y0: y + 0.01,
                        x1: x + 0.22,
                        y1: y + 0.04,
                        text: t.into(),
                    }
                })
                .collect(),
            links: Vec::new(),
        }
    }

    fn saved(text: &str, range: Option<[usize; 4]>, before: &str) -> TextHighlight {
        TextHighlight {
            id: 1,
            page_ix: range.map_or(0, |r| r[0]),
            text: text.into(),
            color: "green".into(),
            created_at: 0,
            range,
            before: before.into(),
        }
    }

    fn found(
        layouts: &[PdfPageLayout],
        h: TextHighlight,
    ) -> Option<((usize, usize), (usize, usize))> {
        place(layouts, &[h]).first().map(|p| p.range.ordered())
    }

    #[test]
    fn highlights_follow_their_text_when_the_document_changes() {
        let old = [page("the cat sat on the mat"), page("a page table maps")];
        let h = saved("page table", Some([1, 1, 1, 2]), "a");
        assert_eq!(found(&old, h.clone()), Some(((1, 1), (1, 2))));
        // Pushed to the next page.
        let new = [page("new"), page("the cat"), page("so a page table maps")];
        assert_eq!(found(&new, h.clone()), Some(((2, 2), (2, 3))));
        assert_eq!(found(&[page("gone")], h), None);
        // Text split over two pages.
        let h = saved("mat\n\na page", Some([0, 5, 1, 1]), "");
        assert_eq!(found(&old, h), Some(((0, 5), (1, 1))));
        // Saved before positions existed.
        assert_eq!(
            found(&old, saved("cat sat", None, "")),
            Some(((0, 1), (0, 2)))
        );
    }

    #[test]
    fn preceding_words_pick_between_repeated_phrases() {
        let pages = [page("one key point two key point")];
        let h = saved("key point", Some([0, 9, 0, 9]), "two");
        assert_eq!(found(&pages, h), Some(((0, 4), (0, 5))));
    }

    fn open(size: (f32, f32)) -> rune::Runtime<RustZone> {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport(size, 1.0);
        let words = |n: usize| {
            (0..80)
                .map(|i| format!("w{n}x{i}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        rt.update(move |s, tx| {
            crate::demo_scene_viewer(s, "pdf");
            let prev = s.doc_preview.as_mut().unwrap();
            prev.course_id = Some(101);
            prev.total_pages = 3;
            prev.page_layouts = (0..3).map(|n| page(&words(n))).collect();
            prev.page_images = (0..3)
                .map(|n| {
                    (
                        n,
                        rune::Pixels::from_shared(1, 1, Arc::<[u8]>::from([255u8; 4])),
                    )
                })
                .collect();
            tx.instant();
        });
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        rt
    }

    fn tap(rt: &mut rune::Runtime<RustZone>, x: f32, y: f32) {
        rt.touch(1, TouchPhase::Started, x, y, 0.0);
        rt.frame(1.0 / 60.0);
        rt.touch(1, TouchPhase::Ended, x, y, 0.05);
        rt.frame(1.0 / 60.0);
    }

    fn sel(rt: &rune::Runtime<RustZone>) -> Option<((usize, usize), (usize, usize))> {
        rt.state
            .doc_preview
            .as_ref()?
            .selection
            .map(|s| s.ordered())
    }

    #[test]
    fn a_phone_selects_by_holding_and_highlights_with_the_bar() {
        let mut rt = open((390.0, 844.0));
        // First word of the third line. Pages start under the 52 point toolbar.
        let (x, y) = (45.0, 52.0 + 390.0 * 0.125);
        rt.touch(1, TouchPhase::Started, x, y, 0.0);
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        rt.touch(1, TouchPhase::Ended, x, y, 0.7);
        rt.frame(1.0 / 60.0);
        assert_eq!(sel(&rt), Some(((0, 8), (0, 8))));
        assert!(rt.state.context_menu.is_none());

        // Pull the end handle two lines down.
        let (hx, hy) = rt.find("preview/handle-focus").unwrap();
        rt.touch(1, TouchPhase::Started, hx, hy, 1.0);
        rt.touch(1, TouchPhase::Moved, hx, hy + 39.0, 1.1);
        rt.frame(1.0 / 60.0);
        rt.touch(1, TouchPhase::Ended, hx, hy + 39.0, 1.2);
        rt.frame(1.0 / 60.0);
        assert_eq!(sel(&rt), Some(((0, 8), (0, 16))));

        let (bx, by) = rt.find("preview/hl-green").unwrap();
        tap(&mut rt, bx, by);
        assert_eq!(sel(&rt), None);
        let prev = rt.state.doc_preview.as_ref().unwrap();
        assert_eq!(prev.placed_highlights.len(), 1);
        assert_eq!(prev.placed_highlights[0].range.ordered(), ((0, 8), (0, 16)));
        assert!(rt.find("preview/highlight-bar").is_none());

        // Tap it to recolour, then delete.
        tap(&mut rt, x, y);
        let (bx, by) = rt.find("preview/hl-blue").unwrap();
        tap(&mut rt, bx, by);
        let prev = rt.state.doc_preview.as_ref().unwrap();
        assert_eq!(prev.placed_highlights[0].color, color_hex("blue"));
        let (bx, by) = rt.find("preview/hl-delete").unwrap();
        tap(&mut rt, bx, by);
        assert!(
            rt.state
                .doc_preview
                .as_ref()
                .unwrap()
                .placed_highlights
                .is_empty()
        );
    }

    #[test]
    fn dragging_a_handle_to_the_edge_scrolls_the_pages() {
        let mut rt = open((390.0, 844.0));
        rt.state.doc_preview.as_mut().unwrap().selection = Some(selection((0, 8), (0, 8)));
        rt.update(|_, _| {});
        rt.frame(1.0 / 60.0);
        let (hx, hy) = rt.find("preview/handle-focus").unwrap();
        rt.touch(1, TouchPhase::Started, hx, hy, 0.0);
        rt.touch(1, TouchPhase::Moved, hx, 800.0, 0.1);
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        let offset = rt
            .state
            .doc_preview
            .as_ref()
            .unwrap()
            .scroll_pos
            .lock()
            .unwrap()
            .0[1];
        assert!(offset > 100.0, "scrolled {offset}");
        assert!(sel(&rt).unwrap().1.0 >= 2);
        rt.touch(1, TouchPhase::Ended, hx, 800.0, 0.8);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn a_finger_still_scrolls_the_pages() {
        let mut rt = open((390.0, 844.0));
        rt.touch(1, TouchPhase::Started, 200.0, 600.0, 0.0);
        for i in 1..10 {
            rt.touch(
                1,
                TouchPhase::Moved,
                200.0,
                600.0 - i as f32 * 20.0,
                i as f64 * 0.016,
            );
            rt.frame(1.0 / 60.0);
        }
        rt.touch(1, TouchPhase::Ended, 200.0, 420.0, 0.2);
        rt.frame(1.0 / 60.0);
        assert_eq!(sel(&rt), None);
        assert!(
            rt.state
                .doc_preview
                .as_ref()
                .unwrap()
                .scroll_pos
                .lock()
                .unwrap()
                .0[1]
                > 50.0
        );
    }

    #[test]
    fn a_mouse_drags_to_select_and_clicks_a_highlight() {
        let mut rt = open((1000.0, 800.0));
        let line = |n: f32| 52.0 + (n * 0.05 + 0.025) * 1000.0;
        rt.pointer_down(100.0, line(1.0));
        rt.pointer_move(600.0, line(1.0));
        rt.frame(1.0 / 60.0);
        rt.pointer_up(600.0, line(1.0));
        rt.frame(1.0 / 60.0);
        assert_eq!(sel(&rt), Some(((0, 4), (0, 6))));
        rt.click("preview/hl-pink");
        rt.frame(1.0 / 60.0);
        rt.pointer_down(350.0, line(1.0));
        rt.pointer_up(350.0, line(1.0));
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state
                .doc_preview
                .as_ref()
                .unwrap()
                .active_highlight
                .is_some()
        );
        assert!(rt.find("preview/hl-delete").is_some());
    }

    /// Presses and lets go without moving, with the marks as they are in between.
    fn click(rt: &mut rune::Runtime<RustZone>, x: f32, y: f32) {
        rt.pointer_down(x, y);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn a_click_that_dismisses_a_selection_does_nothing_else() {
        let mut rt = open((1000.0, 800.0));
        let line = |n: f32| 52.0 + (n * 0.05 + 0.025) * 1000.0;
        rt.update(|s, _| {
            let prev = s.doc_preview.as_mut().unwrap();
            prev.page_layouts[0].links.push(crate::preview::PdfLink {
                x0: 0.0,
                y0: 0.10,
                x1: 0.5,
                y1: 0.15,
                uri: String::new(),
                dest_page: Some(2),
            });
            prev.selection = Some(selection((0, 4), (0, 6)));
        });
        rt.frame(1.0 / 60.0);
        let offset = |rt: &rune::Runtime<RustZone>| {
            let prev = rt.state.doc_preview.as_ref().unwrap();
            prev.scroll_pos.lock().unwrap().0[1]
        };
        click(&mut rt, 100.0, line(2.0));
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!((sel(&rt), offset(&rt)), (None, 0.0));
        // Long enough after the first that it isn't a double click.
        click(&mut rt, 100.0, line(2.0));
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        assert!(offset(&rt) > 100.0, "the link still works: {}", offset(&rt));
    }

    #[test]
    fn selecting_text_with_a_mouse_lets_go_of_the_highlight() {
        let line = |n: f32| 52.0 + (n * 0.05 + 0.025) * 1000.0;
        let active = |rt: &rune::Runtime<RustZone>| {
            let prev = rt.state.doc_preview.as_ref().unwrap();
            prev.active_highlight.is_some()
        };
        let marked = || {
            let mut rt = open((1000.0, 800.0));
            rt.update(|s, _| {
                s.doc_preview.as_mut().unwrap().selection = Some(selection((0, 4), (0, 6)));
                s.highlight_preview("pink");
                let prev = s.doc_preview.as_mut().unwrap();
                prev.active_highlight = Some(prev.placed_highlights[0].id);
            });
            rt.frame(1.0 / 60.0);
            rt
        };
        // Dragging, even if it's then cancelled.
        let mut rt = marked();
        rt.pointer_down(100.0, line(4.0));
        rt.pointer_move(600.0, line(4.0));
        rt.frame(1.0 / 60.0);
        assert!(!active(&rt) && sel(&rt).is_some());
        // Double click.
        let mut rt = marked();
        click(&mut rt, 100.0, line(1.0));
        assert!(active(&rt));
        click(&mut rt, 100.0, line(1.0));
        assert!(!active(&rt) && sel(&rt).is_some());
        // Under the last page, however far the pointer moves.
        let mut rt = marked();
        rt.update(|s, _| {
            s.doc_preview.as_mut().unwrap().zoom = 0.5;
        });
        rt.frame(1.0 / 60.0);
        rt.pointer_down(20.0, line(4.0));
        rt.pointer_move(60.0, line(4.0));
        rt.frame(1.0 / 60.0);
        rt.pointer_up(60.0, line(4.0));
        rt.frame(1.0 / 60.0);
        assert!(!active(&rt) && sel(&rt).is_none());
    }

    #[test]
    fn a_desktop_touchscreen_holds_to_select_and_has_handles() {
        let mut rt = open((1000.0, 700.0));
        let (x, y) = (100.0, 52.0 + 0.075 * 1000.0);
        rt.touch(1, TouchPhase::Started, x, y, 0.0);
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        rt.touch(1, TouchPhase::Ended, x, y, 0.7);
        rt.frame(1.0 / 60.0);
        assert_eq!(sel(&rt), Some(((0, 4), (0, 4))));
        let (hx, hy) = rt.find("preview/handle-focus").unwrap();
        rt.touch(1, TouchPhase::Started, hx, hy, 1.0);
        rt.touch(1, TouchPhase::Moved, hx, hy + 100.0, 1.1);
        rt.frame(1.0 / 60.0);
        rt.touch(1, TouchPhase::Ended, hx, hy + 100.0, 1.2);
        rt.frame(1.0 / 60.0);
        assert_eq!(sel(&rt), Some(((0, 4), (0, 12))));
        // A mouse selection has none.
        click(&mut rt, 600.0, 400.0);
        rt.pointer_down(100.0, y);
        rt.pointer_move(600.0, y);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(600.0, y);
        rt.frame(1.0 / 60.0);
        assert!(sel(&rt).is_some());
        assert!(rt.find("preview/handle-focus").is_none());
    }
}
