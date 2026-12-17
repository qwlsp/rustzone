//! Raddebugger-inspired n-ary split-tree layout engine with proportional sizing,
//! responsive minimum-size clamping, draggable splitters, and drag-to-dock pane rearrangement.
use crate::{
    RustZone, motion,
    theme::palette,
    ui::{divider_subtle, font_ui, glass_tokens, r_md, rgb, tint},
};
use rune::{Color, Cursor, El, PointerEvent, col, el, row, text};
use serde::{Deserialize, Serialize};

/// Split orientation of an internal node in a [`SplitNode`] tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitAxis {
    /// Children arranged left-to-right with vertical splitters between them.
    Horizontal,
    /// Children arranged top-to-bottom with horizontal splitters between them.
    Vertical,
}

impl SplitAxis {
    #[inline]
    pub fn flip(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }
}

/// Drop target zone when dragging one pane onto another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockZone {
    Left,
    Right,
    Top,
    Bottom,
    Swap,
}

impl DockZone {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Split left",
            Self::Right => "Split right",
            Self::Top => "Split top",
            Self::Bottom => "Split bottom",
            Self::Swap => "Swap panes",
        }
    }
}

/// One child entry inside a [`SplitNode::Split`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplitItem {
    /// Normalized share of the parent along the parent's [`SplitAxis`] (siblings sum to `1.0`).
    pub pct: f32,
    pub node: SplitNode,
}

/// Serializable raddebugger-style n-ary split tree.
///
/// Proportions (`pct`) are always stored normalized (`0.0..=1.0`), never raw pixels,
/// so resizing the window scales every pane cleanly without drift or clipping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SplitNode {
    Leaf(String),
    Split {
        axis: SplitAxis,
        children: Vec<SplitItem>,
    },
}

impl SplitNode {
    pub fn leaf(id: impl Into<String>) -> Self {
        Self::Leaf(id.into())
    }

    pub fn split(axis: SplitAxis, children: Vec<(f32, SplitNode)>) -> Self {
        let mut node = Self::Split {
            axis,
            children: children
                .into_iter()
                .map(|(pct, node)| SplitItem { pct, node })
                .collect(),
        };
        node.normalize();
        node
    }

    /// Default 3-pane desktop layout for Course Content.
    pub fn default_content() -> Self {
        Self::split(
            SplitAxis::Horizontal,
            vec![
                (0.20, Self::leaf("modules")),
                (0.44, Self::leaf("topics")),
                (0.36, Self::leaf("inspector")),
            ],
        )
    }

    /// Flattens same-axis nested splits, collapses 1-child splits, and re-normalizes `pct` to sum to `1.0`.
    pub fn normalize(&mut self) {
        if let Self::Split { axis, children } = self {
            let axis = *axis;
            let mut flat = Vec::with_capacity(children.len());
            for mut item in std::mem::take(children) {
                item.node.normalize();
                if !item.pct.is_finite() || item.pct <= 0.0 {
                    item.pct = 0.01;
                }
                match item.node {
                    Self::Split {
                        axis: _,
                        children: grand,
                    } if grand.is_empty() => {}
                    Self::Split {
                        axis: child_axis,
                        children: grand,
                    } if child_axis == axis => {
                        for g in grand {
                            flat.push(SplitItem {
                                pct: item.pct * g.pct,
                                node: g.node,
                            });
                        }
                    }
                    other => flat.push(SplitItem {
                        pct: item.pct,
                        node: other,
                    }),
                }
            }
            if flat.len() == 1 {
                *self = flat.pop().unwrap().node;
                return;
            }
            let sum: f32 = flat.iter().map(|c| c.pct).sum();
            if sum > 0.0 && sum.is_finite() {
                for c in &mut flat {
                    c.pct /= sum;
                }
            } else if !flat.is_empty() {
                let even = 1.0 / flat.len() as f32;
                for c in &mut flat {
                    c.pct = even;
                }
            }
            *children = flat;
        }
    }

    /// Collects all leaf IDs in tree order.
    pub fn leaves(&self, out: &mut Vec<String>) {
        match self {
            Self::Leaf(id) => out.push(id.clone()),
            Self::Split { children, .. } => {
                for c in children {
                    c.node.leaves(out);
                }
            }
        }
    }

    /// Ensures the tree contains the exact set of `required` panes (no duplicates, missing, or unknown IDs).
    /// Falls back to `default` if invalid.
    pub fn ensure_panes(&mut self, required: &[&str], default: &SplitNode) {
        self.normalize();
        let mut found = Vec::new();
        self.leaves(&mut found);
        let valid = found.len() == required.len()
            && required.iter().all(|r| found.iter().any(|f| f == r));
        if !valid {
            *self = default.clone();
            self.normalize();
        }
    }

    /// Looks up a mutable reference to the node at `path`.
    pub fn node_at_mut(&mut self, path: &[usize]) -> Option<&mut SplitNode> {
        let mut cur = self;
        for &ix in path {
            match cur {
                Self::Split { children, .. } => cur = &mut children.get_mut(ix)?.node,
                Self::Leaf(_) => return None,
            }
        }
        Some(cur)
    }

    /// Reads the saved `(pct_a, pct_b)` pair of two children under `parent_path`.
    pub fn child_pair_pct(&self, parent_path: &[usize], idx_a: usize, idx_b: usize) -> Option<(f32, f32)> {
        let mut cur = self;
        for &ix in parent_path {
            match cur {
                Self::Split { children, .. } => cur = &children.get(ix)?.node,
                Self::Leaf(_) => return None,
            }
        }
        match cur {
            Self::Split { children, .. } => {
                Some((children.get(idx_a)?.pct, children.get(idx_b)?.pct))
            }
            Self::Leaf(_) => None,
        }
    }

    /// Adjusts two sibling percentages in place (raddebugger boundary-drag algorithm).
    ///
    /// `visible_sum` is the sum of saved `pct` of all currently visible children in this split,
    /// allowing 1:1 pixel tracking even when another sibling (e.g. collapsed sidebar) is hidden.
    #[allow(clippy::too_many_arguments)]
    pub fn resize_pair(
        &mut self,
        parent_path: &[usize],
        idx_a: usize,
        idx_b: usize,
        pct_a0: f32,
        pct_b0: f32,
        visible_sum: f32,
        delta_px: f32,
        total_px: f32,
        min_a_px: f32,
        min_b_px: f32,
    ) {
        if total_px <= 1.0 || visible_sum <= 0.0 {
            return;
        }
        let Some(Self::Split { children, .. }) = self.node_at_mut(parent_path) else {
            return;
        };
        if idx_a >= children.len() || idx_b >= children.len() || idx_a == idx_b {
            return;
        }
        let pair_saved_sum = (pct_a0 + pct_b0).max(0.02);
        let pair_px = (pair_saved_sum / visible_sum) * total_px;
        if pair_px <= 1.0 {
            return;
        }
        // If container is smaller than min_a + min_b, scale minimums proportionally so drag still works cleanly.
        let min_sum = min_a_px + min_b_px;
        let (eff_min_a, eff_min_b) = if min_sum > pair_px && min_sum > 0.0 {
            let k = (pair_px * 0.85) / min_sum;
            (min_a_px * k, min_b_px * k)
        } else {
            (min_a_px, min_b_px)
        };
        let a_px0 = (pct_a0 / visible_sum) * total_px;
        let max_a_px = (pair_px - eff_min_b).max(eff_min_a);
        let a_px = (a_px0 + delta_px).clamp(eff_min_a, max_a_px);
        let new_pct_a = ((a_px / total_px) * visible_sum).clamp(0.01, pair_saved_sum - 0.01);
        let new_pct_b = pair_saved_sum - new_pct_a;
        children[idx_a].pct = new_pct_a;
        children[idx_b].pct = new_pct_b;
    }

    /// Equalizes two adjacent siblings (raddebugger double-click splitter behavior).
    pub fn equalize_pair(&mut self, parent_path: &[usize], idx_a: usize, idx_b: usize) {
        let Some(Self::Split { children, .. }) = self.node_at_mut(parent_path) else {
            return;
        };
        if idx_a >= children.len() || idx_b >= children.len() || idx_a == idx_b {
            return;
        }
        let half = 0.5 * (children[idx_a].pct + children[idx_b].pct);
        children[idx_a].pct = half;
        children[idx_b].pct = half;
    }

    /// Moves `source` onto `target` according to `zone` (Swap or directional Split).
    pub fn move_pane(&mut self, source: &str, target: &str, zone: DockZone) -> bool {
        if source == target {
            return false;
        }
        if zone == DockZone::Swap {
            let swapped = self.swap_leaves(source, target);
            if swapped {
                self.normalize();
            }
            return swapped;
        }
        let mut clone = self.clone();
        if !clone.remove_leaf(source) {
            return false;
        }
        clone.normalize();
        let (axis, before) = match zone {
            DockZone::Left => (SplitAxis::Horizontal, true),
            DockZone::Right => (SplitAxis::Horizontal, false),
            DockZone::Top => (SplitAxis::Vertical, true),
            DockZone::Bottom => (SplitAxis::Vertical, false),
            DockZone::Swap => unreachable!(),
        };
        if !clone.insert_beside(target, source, axis, before) {
            return false;
        }
        clone.normalize();
        *self = clone;
        true
    }

    fn swap_leaves(&mut self, a: &str, b: &str) -> bool {
        let mut found_a = false;
        let mut found_b = false;
        self.visit_leaves_mut(&mut |id| {
            if id == a {
                *id = b.to_owned();
                found_a = true;
            } else if id == b {
                *id = a.to_owned();
                found_b = true;
            }
        });
        found_a && found_b
    }

    fn visit_leaves_mut(&mut self, f: &mut impl FnMut(&mut String)) {
        match self {
            Self::Leaf(id) => f(id),
            Self::Split { children, .. } => {
                for c in children {
                    c.node.visit_leaves_mut(f);
                }
            }
        }
    }

    fn remove_leaf(&mut self, target: &str) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Split { children, .. } => {
                if let Some(pos) = children
                    .iter()
                    .position(|c| matches!(&c.node, Self::Leaf(id) if id == target))
                {
                    children.remove(pos);
                    return true;
                }
                for c in children {
                    if c.node.remove_leaf(target) {
                        return true;
                    }
                }
                false
            }
        }
    }

    fn insert_beside(&mut self, target: &str, source: &str, axis: SplitAxis, before: bool) -> bool {
        match self {
            Self::Leaf(id) if id == target => {
                let existing = Self::Leaf(id.clone());
                let incoming = Self::Leaf(source.to_owned());
                let pair = if before {
                    vec![(0.5, incoming), (0.5, existing)]
                } else {
                    vec![(0.5, existing), (0.5, incoming)]
                };
                *self = Self::split(axis, pair);
                true
            }
            Self::Leaf(_) => false,
            Self::Split {
                axis: cur_axis,
                children,
            } => {
                if *cur_axis == axis
                    && let Some(pos) = children
                        .iter()
                        .position(|c| matches!(&c.node, Self::Leaf(id) if id == target))
                {
                    let half = children[pos].pct * 0.5;
                    children[pos].pct = half;
                    let insert_at = if before { pos } else { pos + 1 };
                    children.insert(
                        insert_at,
                        SplitItem {
                            pct: half,
                            node: Self::Leaf(source.to_owned()),
                        },
                    );
                    return true;
                }
                for c in children {
                    if c.node.insert_beside(target, source, axis, before) {
                        return true;
                    }
                }
                false
            }
        }
    }
}

/// Typed drag payload for moving panes within a workspace.
#[derive(Clone, Debug)]
pub struct PaneDrag {
    pub workspace: &'static str,
    pub pane_id: String,
}

/// Active transient pane drag state stored on [`RustZone`].
#[derive(Clone, Debug, Default)]
pub struct PaneDragState {
    pub active: Option<ActivePaneDrag>,
}

#[derive(Clone, Debug)]
pub struct ActivePaneDrag {
    pub workspace: &'static str,
    pub source: String,
    pub target: Option<(String, DockZone)>,
}

/// Computes the docking zone from pointer coordinates local to a target pane.
pub fn dock_zone_from_pointer(ev: PointerEvent) -> DockZone {
    let w = ev.w.max(1.0);
    let h = ev.h.max(1.0);
    let nx = (ev.x / w).clamp(0.0, 1.0);
    let ny = (ev.y / h).clamp(0.0, 1.0);
    if (0.28..=0.72).contains(&nx) && (0.28..=0.72).contains(&ny) {
        return DockZone::Swap;
    }
    let dl = nx;
    let dr = 1.0 - nx;
    let dt = ny;
    let db = 1.0 - ny;
    let min_d = dl.min(dr).min(dt).min(db);
    if (min_d - dl).abs() < 1e-5 {
        DockZone::Left
    } else if (min_d - dr).abs() < 1e-5 {
        DockZone::Right
    } else if (min_d - dt).abs() < 1e-5 {
        DockZone::Top
    } else {
        DockZone::Bottom
    }
}

/// Wraps a pane's header / grip element so the user can drag it to rearrange or split panes.
pub fn pane_drag_handle(
    workspace: &'static str,
    pane_id: &'static str,
    label: &'static str,
    content: El,
) -> El {
    let id_start = pane_id.to_owned();
    content
        .cursor(Cursor::Grab)
        .drag_payload(PaneDrag {
            workspace,
            pane_id: pane_id.to_owned(),
        })
        .drag_preview_label(format!("Move {label}"))
        .on_payload_drag_start(move |s: &mut RustZone, _, _| {
            s.pane_drag.active = Some(ActivePaneDrag {
                workspace,
                source: id_start.clone(),
                target: None,
            });
        })
        .on_payload_drag_end(|s: &mut RustZone, _, _| {
            s.pane_drag.active = None;
        })
}

/// Clean, uniform 28px draggable header strip for split-tree panes.
///
/// The entire header bar acts as the drag handle (no stray grip icon needed),
/// keeping every pane visually aligned at the top.
pub fn pane_header(
    workspace: &'static str,
    pane_id: &'static str,
    title: &'static str,
    trailing: Option<El>,
) -> El {
    let p = palette();
    let glyph = match pane_id {
        "modules" => "layers",
        "topics" => "list",
        "inspector" => "eye",
        _ => "sidebar",
    };
    let mut bar = row()
        .key(format!("pane/hdr/{workspace}/{pane_id}"))
        .w_full()
        .h(32.0)
        .shrink_by(0.0)
        .px(12.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .fill(tint(p.foreground, 0x04))
        .border_sides([0.0, 0.0, 1.0, 0.0], divider_subtle())
        .hover_fill(tint(p.foreground, 0x0a))
        .help(format!("Drag to move {title}"))
        .child(
            row()
                .items_center()
                .gap(7.0)
                .child(crate::ui::icon(glyph, 12.5, tint(p.foreground, 0x7a)))
                .child(
                    text(title.to_ascii_uppercase())
                        .font(font_ui(10.5, 650.0))
                        .color(tint(p.foreground, 0x88)),
                ),
        );
    if let Some(right) = trailing {
        bar = bar.child(right);
    }
    pane_drag_handle(workspace, pane_id, title, bar)
}

/// Draggable column divider for table headers (7px hit target over a centered 1px hairline).
pub fn col_resize_handle(key: &'static str) -> El {
    let p = palette();
    motion::interactive_row(
        el().key(key)
            .size(7.0, 22.0)
            .shrink_by(0.0)
            .center()
            .radius(3.0)
            .cursor(Cursor::ResizeColumn)
            .help("Resize column (double-click to reset)")
            .fill(Color::TRANSPARENT)
            .hover_fill(tint(p.accent, 0x26))
            .press_fill(tint(p.accent, 0x48))
            .child(el().size(1.0, 14.0).fill(divider_subtle())),
    )
}

/// Translucent raddebugger-style drop preview + floating docking compass overlay.
fn dock_overlay(zone: DockZone) -> El {
    let p = palette();
    let (_, _, glass_rim) = glass_tokens();

    // Target half (or full) translucent highlight box
    let highlight = || {
        el().grow(1.0)
            .h_full()
            .w_full()
            .radius(r_md())
            .fill(tint(p.accent, 0x1A))
            .border(1.5, tint(p.accent, 0x7A))
    };
    let empty = || el().grow(1.0).h_full().w_full();

    let preview_region = match zone {
        DockZone::Swap => el().w_full().h_full().padding(8.0).child(highlight()),
        DockZone::Left => row()
            .w_full()
            .h_full()
            .padding(8.0)
            .gap(6.0)
            .child(highlight())
            .child(empty()),
        DockZone::Right => row()
            .w_full()
            .h_full()
            .padding(8.0)
            .gap(6.0)
            .child(empty())
            .child(highlight()),
        DockZone::Top => col()
            .w_full()
            .h_full()
            .padding(8.0)
            .gap(6.0)
            .child(highlight())
            .child(empty()),
        DockZone::Bottom => col()
            .w_full()
            .h_full()
            .padding(8.0)
            .gap(6.0)
            .child(empty())
            .child(highlight()),
    };

    // Miniature schematic tile like raddebugger's drop-site buttons
    let tile = |z: DockZone| {
        let active = z == zone;
        let fill_color = if active {
            rgb(p.accent)
        } else {
            tint(p.foreground, 0x26)
        };
        let box_border = if active {
            rgb(p.accent)
        } else {
            tint(p.foreground, 0x38)
        };
        let schematic = match z {
            DockZone::Left => row()
                .size(16.0, 12.0)
                .radius(2.5)
                .border(1.0, box_border)
                .clip_rounded(2.5)
                .child(el().w(8.0).h_full().fill(fill_color)),
            DockZone::Right => row()
                .size(16.0, 12.0)
                .radius(2.5)
                .border(1.0, box_border)
                .clip_rounded(2.5)
                .child(el().w(8.0).h_full())
                .child(el().w(8.0).h_full().fill(fill_color)),
            DockZone::Top => col()
                .size(16.0, 12.0)
                .radius(2.5)
                .border(1.0, box_border)
                .clip_rounded(2.5)
                .child(el().w_full().h(6.0).fill(fill_color)),
            DockZone::Bottom => col()
                .size(16.0, 12.0)
                .radius(2.5)
                .border(1.0, box_border)
                .clip_rounded(2.5)
                .child(el().w_full().h(6.0))
                .child(el().w_full().h(6.0).fill(fill_color)),
            DockZone::Swap => el()
                .size(16.0, 12.0)
                .radius(2.5)
                .border(1.0, box_border)
                .fill(if active {
                    tint(p.accent, 0x44)
                } else {
                    tint(p.foreground, 0x10)
                }),
        };
        el().size(28.0, 24.0)
            .center()
            .radius(5.0)
            .fill(if active {
                tint(p.accent, 0x22)
            } else {
                tint(p.panel, 0xDD)
            })
            .border(1.0, if active { rgb(p.accent) } else { glass_rim })
            .child(schematic)
    };

    let compass = col()
        .items_center()
        .gap(4.0)
        .padding(8.0)
        .radius(r_md())
        .fill(tint(p.panel, 0xEB))
        .border(1.0, glass_rim)
        .shadow(6.0, 18.0, Color::BLACK.alpha(0.32))
        .child(tile(DockZone::Top))
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(tile(DockZone::Left))
                .child(tile(DockZone::Swap))
                .child(tile(DockZone::Right)),
        )
        .child(tile(DockZone::Bottom))
        .child(
            text(zone.label())
                .font(font_ui(10.5, 600.0))
                .color(rgb(p.foreground)),
        );

    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(preview_region)
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .child(compass),
        )
}

/// Minimum pixel dimensions `(min_w, min_h)` of a visible subtree.
#[derive(Clone, Copy, Debug)]
pub struct MinSize {
    pub w: f32,
    pub h: f32,
}

/// Temporary projected node containing only currently visible panes, linked back to the saved tree.
enum VisibleNode {
    Leaf {
        id: String,
        min: MinSize,
    },
    Split {
        axis: SplitAxis,
        saved_path: Vec<usize>,
        visible_sum: f32,
        children: Vec<VisibleChild>,
        min: MinSize,
    },
}

struct VisibleChild {
    saved_idx: usize,
    /// Normalized share among *visible* siblings (sums to `1.0`).
    vis_pct: f32,
    node: VisibleNode,
}

impl VisibleNode {
    fn min(&self) -> MinSize {
        match self {
            Self::Leaf { min, .. } | Self::Split { min, .. } => *min,
        }
    }
}

const SPLITTER_THICKNESS: f32 = 5.0;

fn project_visible(
    node: &SplitNode,
    path: &mut Vec<usize>,
    is_visible: &impl Fn(&str) -> bool,
    min_size: &impl Fn(&str) -> MinSize,
) -> Option<VisibleNode> {
    match node {
        SplitNode::Leaf(id) => {
            if is_visible(id) {
                Some(VisibleNode::Leaf {
                    id: id.clone(),
                    min: min_size(id),
                })
            } else {
                None
            }
        }
        SplitNode::Split { axis, children } => {
            let mut kept = Vec::new();
            let mut vis_sum = 0.0f32;
            for (idx, item) in children.iter().enumerate() {
                path.push(idx);
                if let Some(vnode) = project_visible(&item.node, path, is_visible, min_size) {
                    let pct = item.pct.max(0.01);
                    vis_sum += pct;
                    kept.push((idx, pct, vnode));
                }
                path.pop();
            }
            if kept.is_empty() {
                return None;
            }
            if kept.len() == 1 {
                return Some(kept.pop().unwrap().2);
            }
            let splitter_total = SPLITTER_THICKNESS * (kept.len() - 1) as f32;
            let (min_w, min_h) = match axis {
                SplitAxis::Horizontal => (
                    kept.iter().map(|(_, _, n)| n.min().w).sum::<f32>() + splitter_total,
                    kept.iter().map(|(_, _, n)| n.min().h).fold(0.0f32, f32::max),
                ),
                SplitAxis::Vertical => (
                    kept.iter().map(|(_, _, n)| n.min().w).fold(0.0f32, f32::max),
                    kept.iter().map(|(_, _, n)| n.min().h).sum::<f32>() + splitter_total,
                ),
            };
            let vis_children = kept
                .into_iter()
                .map(|(saved_idx, pct, node)| VisibleChild {
                    saved_idx,
                    vis_pct: pct / vis_sum,
                    node,
                })
                .collect();
            Some(VisibleNode::Split {
                axis: *axis,
                saved_path: path.clone(),
                visible_sum: vis_sum,
                children: vis_children,
                min: MinSize { w: min_w, h: min_h },
            })
        }
    }
}

/// Solves pixel sizes along one split axis from normalized percentages and per-child minimums.
///
/// Guarantees:
/// - Total equals `avail_px` (never overflows the window).
/// - If `sum(mins) <= avail_px`, every child gets at least its minimum size.
/// - If `avail_px < sum(mins)` (extreme window shrink), scales proportionally without clipping or NaN.
pub fn solve_axis_sizes(pcts: &[f32], mins: &[f32], avail_px: f32) -> Vec<f32> {
    let n = pcts.len();
    if n == 0 {
        return Vec::new();
    }
    let avail = avail_px.max(0.0);
    let min_sum: f32 = mins.iter().copied().sum();
    if avail <= 0.0 {
        return vec![0.0; n];
    }
    if min_sum >= avail {
        // Extreme narrow viewport: distribute proportionally by minimum weights so nothing overflows.
        let denom = min_sum.max(1.0);
        return mins.iter().map(|&m| avail * (m / denom)).collect();
    }

    let mut sizes: Vec<f32> = pcts.iter().map(|&p| p * avail).collect();
    // Clamp undersized children up to their minimum, borrowing proportionally from slack children.
    for _ in 0..n {
        let mut deficit = 0.0f32;
        let mut slack_total = 0.0f32;
        for i in 0..n {
            if sizes[i] < mins[i] {
                deficit += mins[i] - sizes[i];
                sizes[i] = mins[i];
            } else {
                slack_total += sizes[i] - mins[i];
            }
        }
        if deficit <= 0.01 || slack_total <= 0.01 {
            break;
        }
        let take_ratio = (deficit / slack_total).min(1.0);
        for i in 0..n {
            if sizes[i] > mins[i] {
                sizes[i] -= (sizes[i] - mins[i]) * take_ratio;
            }
        }
    }
    sizes
}

/// Renders a raddebugger-style split tree into a `rune` element tree.
///
/// - `tree`: saved layout tree (cloned/borrowed for reading).
/// - `workspace`: unique workspace key (e.g. `"content"`).
/// - `avail_w`, `avail_h`: available container dimensions in logical pixels.
/// - `drag_state`: current active drag state for rendering drop overlays.
/// - `is_visible`: decides which leaves are currently shown (e.g. sidebar open, inspector width threshold).
/// - `min_size`: per-pane minimum `(w, h)`.
/// - `mut_tree`: accessor returning `&mut SplitNode` on `&mut RustZone` for drag/drop/splitter mutations.
/// - `render_leaf`: builds the pane's UI given `(pane_id, solved_w, solved_h)`.
#[allow(clippy::too_many_arguments)]
pub fn render_split_tree(
    tree: &SplitNode,
    workspace: &'static str,
    avail_w: f32,
    avail_h: f32,
    drag_state: &PaneDragState,
    is_visible: impl Fn(&str) -> bool,
    min_size: impl Fn(&str) -> MinSize,
    mut_tree: fn(&mut RustZone) -> &mut SplitNode,
    render_leaf: &impl Fn(&str, f32, f32) -> El,
) -> El {
    let mut path = Vec::new();
    let Some(root) = project_visible(tree, &mut path, &is_visible, &min_size) else {
        return el().w_full().grow(1.0).min_h(0.0);
    };
    render_visible_node(
        &root,
        workspace,
        avail_w.max(1.0),
        avail_h.max(1.0),
        drag_state,
        mut_tree,
        render_leaf,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_visible_node(
    node: &VisibleNode,
    workspace: &'static str,
    w: f32,
    h: f32,
    drag_state: &PaneDragState,
    mut_tree: fn(&mut RustZone) -> &mut SplitNode,
    render_leaf: &impl Fn(&str, f32, f32) -> El,
) -> El {
    match node {
        VisibleNode::Leaf { id, .. } => {
            let pane_id = id.clone();
            let hover_id = id.clone();
            let drop_id = id.clone();
            let mut body = col()
                .key(format!("layout/{workspace}/leaf/{id}"))
                .w_full()
                .h_full()
                .min_w(0.0)
                .min_h(0.0)
                .clip_rounded(0.0)
                .child(render_leaf(id, w, h))
                .on_payload_hover(move |s: &mut RustZone, hover, _| {
                    let Some(drag) = hover.downcast_ref::<PaneDrag>() else {
                        return;
                    };
                    if drag.workspace != workspace || drag.pane_id == hover_id {
                        return;
                    }
                    if hover.left() {
                        if let Some(active) = s.pane_drag.active.as_mut()
                            && active
                                .target
                                .as_ref()
                                .is_some_and(|(t, _)| t == &hover_id)
                        {
                            active.target = None;
                        }
                    } else if let Some(pt) = hover.point() {
                        let zone = dock_zone_from_pointer(pt);
                        if let Some(active) = s.pane_drag.active.as_mut() {
                            active.target = Some((hover_id.clone(), zone));
                        }
                    }
                })
                .on_payload_drop_as::<RustZone, PaneDrag>(move |s, drag, ev, _| {
                    s.pane_drag.active = None;
                    if drag.workspace != workspace || drag.pane_id == drop_id {
                        return;
                    }
                    let zone = dock_zone_from_pointer(ev);
                    if mut_tree(s).move_pane(&drag.pane_id, &drop_id, zone) {
                        s.state.save();
                    }
                });

            if let Some(active) = drag_state.active.as_ref()
                && active.workspace == workspace
                && active.source != pane_id
                && let Some((ref target_id, zone)) = active.target
                && target_id == &pane_id
            {
                body = body.child(dock_overlay(zone));
            }
            body
        }
        VisibleNode::Split {
            axis,
            saved_path,
            visible_sum,
            children,
            ..
        } => {
            let n = children.len();
            let splitters_px = SPLITTER_THICKNESS * n.saturating_sub(1) as f32;
            let total_axis_px = match axis {
                SplitAxis::Horizontal => (w - splitters_px).max(1.0),
                SplitAxis::Vertical => (h - splitters_px).max(1.0),
            };
            let pcts: Vec<f32> = children.iter().map(|c| c.vis_pct).collect();
            let mins: Vec<f32> = children
                .iter()
                .map(|c| match axis {
                    SplitAxis::Horizontal => c.node.min().w,
                    SplitAxis::Vertical => c.node.min().h,
                })
                .collect();
            let sizes = solve_axis_sizes(&pcts, &mins, total_axis_px);

            let mut container = match axis {
                SplitAxis::Horizontal => row().w_full().h_full().min_w(0.0).min_h(0.0),
                SplitAxis::Vertical => col().w_full().h_full().min_w(0.0).min_h(0.0),
            };

            for (i, child) in children.iter().enumerate() {
                let is_last = i + 1 == n;
                let (cw, ch) = match axis {
                    SplitAxis::Horizontal => (sizes[i], h),
                    SplitAxis::Vertical => (w, sizes[i]),
                };
                let inner = render_visible_node(
                    &child.node,
                    workspace,
                    cw,
                    ch,
                    drag_state,
                    mut_tree,
                    render_leaf,
                );
                let slot = match (axis, is_last) {
                    (SplitAxis::Horizontal, false) => el()
                        .w(sizes[i].round())
                        .h_full()
                        .min_h(0.0)
                        .shrink_by(0.0)
                        .child(inner),
                    (SplitAxis::Horizontal, true) => el()
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .min_h(0.0)
                        .child(inner),
                    (SplitAxis::Vertical, false) => el()
                        .w_full()
                        .h(sizes[i].round())
                        .min_w(0.0)
                        .shrink_by(0.0)
                        .child(inner),
                    (SplitAxis::Vertical, true) => el()
                        .w_full()
                        .grow(1.0)
                        .min_w(0.0)
                        .min_h(0.0)
                        .child(inner),
                };
                container = container.child(slot);

                if !is_last {
                    let next = &children[i + 1];
                    let path_drag = saved_path.clone();
                    let path_dbl = saved_path.clone();
                    let idx_a = child.saved_idx;
                    let idx_b = next.saved_idx;
                    let min_a = mins[i];
                    let min_b = mins[i + 1];
                    let vis_sum = *visible_sum;
                    let split_axis = *axis;
                    let key = format!(
                        "split/{workspace}/{:?}/{idx_a}-{idx_b}",
                        saved_path
                    );
                    let splitter = splitter_el(
                        key,
                        split_axis,
                        SplitterStyle::Flush,
                        "Resize (double-click to equalize)",
                    )
                        .on_drag(move |s: &mut RustZone, drag: &mut rune::Drag, tx: &mut rune::Tx| {
                            match drag.phase {
                                rune::Phase::Down => {
                                    if let Some((a0, b0)) =
                                        mut_tree(s).child_pair_pct(&path_drag, idx_a, idx_b)
                                    {
                                        drag.set_data_xy([a0, b0]);
                                    }
                                }
                                rune::Phase::Move => {
                                    let [a0, b0] = drag.data_xy();
                                    let delta = match split_axis {
                                        SplitAxis::Horizontal => drag.dx,
                                        SplitAxis::Vertical => drag.dy,
                                    };
                                    mut_tree(s).resize_pair(
                                        &path_drag,
                                        idx_a,
                                        idx_b,
                                        a0,
                                        b0,
                                        vis_sum,
                                        delta,
                                        total_axis_px,
                                        min_a,
                                        min_b,
                                    );
                                    tx.instant();
                                }
                                rune::Phase::Up => {
                                    let [a0, b0] = drag.data_xy();
                                    let delta = match split_axis {
                                        SplitAxis::Horizontal => drag.dx,
                                        SplitAxis::Vertical => drag.dy,
                                    };
                                    mut_tree(s).resize_pair(
                                        &path_drag,
                                        idx_a,
                                        idx_b,
                                        a0,
                                        b0,
                                        vis_sum,
                                        delta,
                                        total_axis_px,
                                        min_a,
                                        min_b,
                                    );
                                    s.state.save();
                                }
                            }
                        })
                        .on_double_press(move |s: &mut RustZone| {
                            mut_tree(s).equalize_pair(&path_dbl, idx_a, idx_b);
                            s.state.save();
                        });
                    container = container.child(splitter);
                }
            }
            container
        }
    }
}

/// Visual treatment of a pane splitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitterStyle {
    /// Flush edge-to-edge panes (Content, Reader, Quiz): quiet 1px seam at rest, soft highlight on hover.
    Flush,
    /// Floating card columns (Dashboard, Activity, Lecturer): invisible at rest, subtle rounded pill on hover.
    Gap,
}

/// Draggable splitter for horizontal or vertical split axes.
pub fn splitter_el(
    key: impl Into<String>,
    axis: SplitAxis,
    style: SplitterStyle,
    tooltip: &'static str,
) -> El {
    let p = palette();
    let key = key.into();
    match (axis, style) {
        (SplitAxis::Horizontal, SplitterStyle::Flush) => motion::interactive_row(
            el().key(key)
                .w(SPLITTER_THICKNESS)
                .h_full()
                .shrink_by(0.0)
                .center()
                .help(tooltip)
                .cursor(Cursor::ResizeColumn)
                .fill(Color::TRANSPARENT)
                .hover_fill(tint(p.accent, 0x26))
                .press_fill(tint(p.accent, 0x48))
                .child(el().w(1.0).h_full().fill(divider_subtle())),
        ),
        (SplitAxis::Vertical, SplitterStyle::Flush) => motion::interactive_row(
            el().key(key)
                .w_full()
                .h(SPLITTER_THICKNESS)
                .shrink_by(0.0)
                .center()
                .help(tooltip)
                .cursor(Cursor::ResizeRow)
                .fill(Color::TRANSPARENT)
                .hover_fill(tint(p.accent, 0x26))
                .press_fill(tint(p.accent, 0x48))
                .child(el().w_full().h(1.0).fill(divider_subtle())),
        ),
        (SplitAxis::Horizontal, SplitterStyle::Gap) => motion::interactive_row(
            el().key(key)
                .w(6.0)
                .h_full()
                .shrink_by(0.0)
                .radius(3.0)
                .help(tooltip)
                .cursor(Cursor::ResizeColumn)
                .fill(Color::TRANSPARENT)
                .hover_fill(tint(p.foreground, 0x16))
                .press_fill(tint(p.accent, 0x48)),
        ),
        (SplitAxis::Vertical, SplitterStyle::Gap) => motion::interactive_row(
            el().key(key)
                .w_full()
                .h(6.0)
                .shrink_by(0.0)
                .radius(3.0)
                .help(tooltip)
                .cursor(Cursor::ResizeRow)
                .fill(Color::TRANSPARENT)
                .hover_fill(tint(p.foreground, 0x16))
                .press_fill(tint(p.accent, 0x48)),
        ),
    }
}

/// Responsive 2-pane horizontal ratio splitter helper for desktop views that fall back
/// to stacked layouts on narrow/mobile screens.
///
/// Computes clamped left/right pixel widths from a saved `ratio` (`0.0..=1.0`) and returns
/// `(left_w, right_w, splitter_el)`. Dragging updates the ratio proportionally and double-click
/// resets to `default_ratio`.
#[allow(clippy::too_many_arguments)]
pub fn two_pane_horizontal_splitter(
    key: &'static str,
    style: SplitterStyle,
    avail_w: f32,
    ratio: f32,
    default_ratio: f32,
    min_left: f32,
    min_right: f32,
    get_ratio: fn(&RustZone) -> f32,
    set_ratio: fn(&mut RustZone, f32),
) -> (f32, f32, El) {
    let thickness = match style {
        SplitterStyle::Flush => SPLITTER_THICKNESS,
        SplitterStyle::Gap => 6.0,
    };
    let usable = (avail_w - thickness).max(1.0);
    let r = if ratio.is_finite() && ratio > 0.05 && ratio < 0.95 {
        ratio
    } else {
        default_ratio
    };
    let sizes = solve_axis_sizes(&[r, 1.0 - r], &[min_left, min_right], usable);
    let left_w = sizes[0];
    let right_w = sizes[1];

    let splitter = splitter_el(
        key,
        SplitAxis::Horizontal,
        style,
        "Resize (double-click to reset)",
    )
        .on_drag(move |s: &mut RustZone, drag: &mut rune::Drag, tx: &mut rune::Tx| {
            let apply = |s: &mut RustZone, r0: f32, dx: f32| {
                let min_sum = min_left + min_right;
                let (eff_l, eff_r) = if min_sum > usable && min_sum > 0.0 {
                    let k = (usable * 0.85) / min_sum;
                    (min_left * k, min_right * k)
                } else {
                    (min_left, min_right)
                };
                let max_l = (usable - eff_r).max(eff_l);
                let new_l = (r0 * usable + dx).clamp(eff_l, max_l);
                let new_r = (new_l / usable).clamp(0.10, 0.90);
                set_ratio(s, new_r);
            };
            match drag.phase {
                rune::Phase::Down => {
                    let cur = get_ratio(s);
                    drag.data = if cur.is_finite() && cur > 0.05 && cur < 0.95 {
                        cur
                    } else {
                        default_ratio
                    };
                }
                rune::Phase::Move => {
                    apply(s, drag.data, drag.dx);
                    tx.instant();
                }
                rune::Phase::Up => {
                    apply(s, drag.data, drag.dx);
                    s.state.save();
                }
            }
        })
        .on_double_press(move |s: &mut RustZone| {
            set_ratio(s, default_ratio);
            s.state.save();
        });

    (left_w, right_w, splitter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_flattens_same_axis_and_sums_to_one() {
        let mut tree = SplitNode::Split {
            axis: SplitAxis::Horizontal,
            children: vec![
                SplitItem {
                    pct: 0.4,
                    node: SplitNode::Split {
                        axis: SplitAxis::Horizontal,
                        children: vec![
                            SplitItem {
                                pct: 0.5,
                                node: SplitNode::leaf("a"),
                            },
                            SplitItem {
                                pct: 0.5,
                                node: SplitNode::leaf("b"),
                            },
                        ],
                    },
                },
                SplitItem {
                    pct: 0.6,
                    node: SplitNode::leaf("c"),
                },
            ],
        };
        tree.normalize();
        let SplitNode::Split { axis, children } = tree else {
            panic!("expected split");
        };
        assert_eq!(axis, SplitAxis::Horizontal);
        assert_eq!(children.len(), 3);
        let sum: f32 = children.iter().map(|c| c.pct).sum();
        assert!((sum - 1.0).abs() < 1e-4);
        assert!((children[0].pct - 0.2).abs() < 1e-4);
        assert!((children[1].pct - 0.2).abs() < 1e-4);
        assert!((children[2].pct - 0.6).abs() < 1e-4);
    }

    #[test]
    fn move_pane_swap_and_vertical_split_preserve_leaves() {
        let mut tree = SplitNode::default_content();
        assert!(tree.move_pane("inspector", "modules", DockZone::Swap));
        let mut leaves = Vec::new();
        tree.leaves(&mut leaves);
        assert_eq!(leaves, vec!["inspector", "topics", "modules"]);

        assert!(tree.move_pane("inspector", "topics", DockZone::Bottom));
        leaves.clear();
        tree.leaves(&mut leaves);
        assert_eq!(leaves.len(), 3);
        assert!(leaves.contains(&"modules".to_owned()));
        assert!(leaves.contains(&"topics".to_owned()));
        assert!(leaves.contains(&"inspector".to_owned()));
    }

    #[test]
    fn solve_axis_sizes_never_overflows_on_extreme_shrink() {
        let sizes = solve_axis_sizes(&[0.2, 0.44, 0.36], &[170.0, 260.0, 280.0], 500.0);
        let sum: f32 = sizes.iter().sum();
        assert!((sum - 500.0).abs() < 1e-3);
        assert!(sizes.iter().all(|&s| s > 0.0 && s.is_finite()));
    }

    #[test]
    fn solve_axis_sizes_respects_minimums_when_space_allows() {
        let sizes = solve_axis_sizes(&[0.05, 0.55, 0.40], &[170.0, 260.0, 280.0], 1200.0);
        let sum: f32 = sizes.iter().sum();
        assert!((sum - 1200.0).abs() < 1e-2);
        assert!(sizes[0] >= 169.9);
        assert!(sizes[1] >= 259.9);
        assert!(sizes[2] >= 279.9);
    }

    #[test]
    fn resize_pair_with_hidden_sibling_tracks_1_to_1() {
        let mut tree = SplitNode::default_content();
        // Suppose "modules" (0.20) is hidden, so visible siblings are topics (idx 1, 0.44) and inspector (idx 2, 0.36)
        let vis_sum = 0.44 + 0.36;
        tree.resize_pair(&[], 1, 2, 0.44, 0.36, vis_sum, 100.0, 1000.0, 200.0, 200.0);
        let (a, b) = tree.child_pair_pct(&[], 1, 2).unwrap();
        assert!((a + b - vis_sum).abs() < 1e-4);
        // 100px out of 1000px = 0.10 of visible_sum = 0.08 of total
        assert!((a - 0.52).abs() < 1e-3);
        assert!((b - 0.28).abs() < 1e-3);
    }
}
