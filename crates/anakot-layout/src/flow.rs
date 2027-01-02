//! Pure Figma-semantics auto-layout solver for `Horizontal`, `Vertical`, and
//! `Wrap` containers with `Fixed`/`Hug`/`Fill` sizing, min/max clamping,
//! per-side padding, `SpaceBetween`, cross wrap gap, `strokes_included_in_layout`,
//! absolute children, baseline alignment, and injected [`SceneTextMeasure`].

use crate::constraints::{apply_constraints_to_children, clamp_dim_opt, write_transform, ConstraintWalk};
use crate::grid::solve_grid_container;
use anakot_core::{
    AutoLayout, AxisSizing, ContentAlign, CrossAlign, LayoutMode, LayoutPadding,
    MainAlign, NodeKind, SceneStore, SceneTextMeasure, TextAutoResize, VectorNode, VectorNodeId,
};
use anakot_vector::{sanitize_coord, sanitize_dim, sanitize_f64, StrokeAlign};
use std::collections::HashSet;

pub(crate) const EPS: f64 = 1e-6;
pub(crate) const MAX_DEPTH: usize = 64;

/// Per-side stroke inset or outer bleed computed when `strokes_included_in_layout` is enabled.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StrokeInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl StrokeInsets {
    pub fn zero() -> Self {
        Self::default()
    }

    pub fn h(self) -> f64 {
        self.left + self.right
    }

    pub fn v(self) -> f64 {
        self.top + self.bottom
    }
}

pub(crate) fn layout_padding_sanitized(p: LayoutPadding) -> LayoutPadding {
    let mut out = p;
    out.sanitize();
    out
}

fn node_has_visible_stroke(node: &VectorNode) -> bool {
    node.strokes.iter().any(|p| p.visible && p.opacity > 0.0)
}

fn raw_stroke_sides(node: &VectorNode) -> (f64, f64, f64, f64) {
    if let Some(ps) = node.stroke.per_side {
        (
            sanitize_dim(ps.top),
            sanitize_dim(ps.right),
            sanitize_dim(ps.bottom),
            sanitize_dim(ps.left),
        )
    } else {
        let w = sanitize_dim(node.stroke.weight);
        (w, w, w, w)
    }
}

pub(crate) fn container_inner_stroke_insets(node: &VectorNode, included: bool) -> StrokeInsets {
    if !included || !node_has_visible_stroke(node) {
        return StrokeInsets::zero();
    }
    let (t, r, b, l) = raw_stroke_sides(node);
    match node.stroke.align {
        StrokeAlign::Inside => StrokeInsets {
            top: t,
            right: r,
            bottom: b,
            left: l,
        },
        StrokeAlign::Center => StrokeInsets {
            top: t * 0.5,
            right: r * 0.5,
            bottom: b * 0.5,
            left: l * 0.5,
        },
        StrokeAlign::Outside => StrokeInsets::zero(),
    }
}

pub(crate) fn child_outer_stroke_bleed(node: &VectorNode, included: bool) -> StrokeInsets {
    if !included || !node_has_visible_stroke(node) {
        return StrokeInsets::zero();
    }
    let (t, r, b, l) = raw_stroke_sides(node);
    match node.stroke.align {
        StrokeAlign::Inside => StrokeInsets::zero(),
        StrokeAlign::Center => StrokeInsets {
            top: t * 0.5,
            right: r * 0.5,
            bottom: b * 0.5,
            left: l * 0.5,
        },
        StrokeAlign::Outside => StrokeInsets {
            top: t,
            right: r,
            bottom: b,
            left: l,
        },
    }
}

pub(crate) fn effective_sizing_h(node: &VectorNode) -> AxisSizing {
    if let Some(cl) = &node.child_layout {
        if cl.sizing_h != AxisSizing::Fixed {
            return cl.sizing_h;
        }
    }
    if let Some(al) = &node.auto_layout {
        if al.mode != LayoutMode::None && al.sizing_h != AxisSizing::Fixed {
            return al.sizing_h;
        }
    }
    if let NodeKind::Text { data } = &node.kind {
        return match data.auto_resize {
            TextAutoResize::WidthAndHeight => AxisSizing::Hug,
            TextAutoResize::Height | TextAutoResize::None => AxisSizing::Fixed,
        };
    }
    AxisSizing::Fixed
}

pub(crate) fn effective_sizing_v(node: &VectorNode) -> AxisSizing {
    if let Some(cl) = &node.child_layout {
        if cl.sizing_v != AxisSizing::Fixed {
            return cl.sizing_v;
        }
    }
    if let Some(al) = &node.auto_layout {
        if al.mode != LayoutMode::None && al.sizing_v != AxisSizing::Fixed {
            return al.sizing_v;
        }
    }
    if let NodeKind::Text { data } = &node.kind {
        return match data.auto_resize {
            TextAutoResize::WidthAndHeight | TextAutoResize::Height => AxisSizing::Hug,
            TextAutoResize::None => AxisSizing::Fixed,
        };
    }
    AxisSizing::Fixed
}

pub(crate) fn is_auto_layout_container(node: &VectorNode) -> bool {
    node.auto_layout
        .as_ref()
        .is_some_and(|al| al.mode != LayoutMode::None)
}

pub(crate) fn is_absolute_child(node: &VectorNode) -> bool {
    node.child_layout.as_ref().is_some_and(|cl| cl.absolute)
}

pub(crate) fn clamp_node_size(node: &VectorNode, width: f64, height: f64) -> (f64, f64) {
    if let Some(cl) = &node.child_layout {
        (
            clamp_dim_opt(width, cl.min_width, cl.max_width),
            clamp_dim_opt(height, cl.min_height, cl.max_height),
        )
    } else {
        (sanitize_dim(width), sanitize_dim(height))
    }
}

pub(crate) fn clamp_node_w(node: &VectorNode, width: f64) -> f64 {
    if let Some(cl) = &node.child_layout {
        clamp_dim_opt(width, cl.min_width, cl.max_width)
    } else {
        sanitize_dim(width)
    }
}

pub(crate) fn clamp_node_h(node: &VectorNode, height: f64) -> f64 {
    if let Some(cl) = &node.child_layout {
        clamp_dim_opt(height, cl.min_height, cl.max_height)
    } else {
        sanitize_dim(height)
    }
}

/// Measure a text node respecting `TextAutoResize`, `child_layout` sizing, and min/max clamping.
pub(crate) fn measure_text_node_size(
    node: &VectorNode,
    forced_w: Option<f64>,
    forced_h: Option<f64>,
    text_measure: &dyn SceneTextMeasure,
) -> (f64, f64, f64) {
    let NodeKind::Text { data } = &node.kind else {
        return (
            sanitize_dim(node.transform.width),
            sanitize_dim(node.transform.height),
            sanitize_dim(node.transform.height),
        );
    };

    let sizing_h = effective_sizing_h(node);
    let sizing_v = effective_sizing_v(node);

    let (raw_w, raw_h, baseline) = if let Some(fw) = forced_w {
        let w = clamp_node_w(node, fw);
        let m = text_measure.measure_text(data, Some(w), forced_h);
        let h = if let Some(fh) = forced_h {
            clamp_node_h(node, fh)
        } else if sizing_v == AxisSizing::Fixed && data.auto_resize == TextAutoResize::None {
            clamp_node_h(node, node.transform.height)
        } else {
            clamp_node_h(node, m.height)
        };
        (w, h, sanitize_dim(m.baseline))
    } else {
        let wrap_limit = match (data.auto_resize, sizing_h) {
            (TextAutoResize::WidthAndHeight, AxisSizing::Hug) => None,
            (TextAutoResize::WidthAndHeight, _) => Some(clamp_node_w(node, node.transform.width)),
            (TextAutoResize::Height, _) | (TextAutoResize::None, _) => {
                Some(clamp_node_w(node, node.transform.width))
            }
        };
        let mut m = text_measure.measure_text(data, wrap_limit, forced_h);
        let mut w = match sizing_h {
            AxisSizing::Hug => clamp_node_w(node, m.width),
            AxisSizing::Fixed | AxisSizing::Fill => clamp_node_w(node, node.transform.width),
        };
        // If min/max width clamped a hugging text node narrower than its natural width,
        // re-measure so wrapped line count and height reflect the clamped width.
        if sizing_h == AxisSizing::Hug && (w - m.width).abs() > EPS && w < m.width {
            m = text_measure.measure_text(data, Some(w), forced_h);
            w = clamp_node_w(node, w);
        }
        let h = if let Some(fh) = forced_h {
            clamp_node_h(node, fh)
        } else if sizing_v == AxisSizing::Hug {
            clamp_node_h(node, m.height)
        } else {
            clamp_node_h(node, node.transform.height)
        };
        (w, h, sanitize_dim(m.baseline))
    };

    (sanitize_dim(raw_w), sanitize_dim(raw_h), baseline)
}

/// Compute a node's first-line baseline offset from its own local top edge `y = 0`.
pub(crate) fn node_baseline_offset(
    scene: &SceneStore,
    id: VectorNodeId,
    text_measure: &dyn SceneTextMeasure,
    depth: usize,
) -> f64 {
    let Some(node) = scene.get(id) else {
        return 0.0;
    };
    if depth >= MAX_DEPTH {
        return sanitize_dim(node.transform.height);
    }
    if let NodeKind::Text { data } = &node.kind {
        let w = sanitize_dim(node.transform.width);
        let limit = (data.auto_resize != TextAutoResize::WidthAndHeight || w > 0.0).then_some(w);
        let m = text_measure.measure_text(data, limit, None);
        if m.baseline > 0.0 {
            return sanitize_dim(m.baseline);
        }
        return sanitize_dim(node.transform.height);
    }
    for &child_id in &node.children {
        if let Some(child) = scene.get(child_id) {
            if !child.visible {
                continue;
            }
            if matches!(child.kind, NodeKind::Text { .. }) {
                return sanitize_dim(
                    child.transform.y + node_baseline_offset(scene, child_id, text_measure, depth + 1),
                );
            }
        }
    }
    sanitize_dim(node.transform.height)
}

pub(crate) struct SolveCtx<'a> {
    pub scene: &'a mut SceneStore,
    pub text_measure: &'a dyn SceneTextMeasure,
    pub updated: &'a mut Vec<VectorNodeId>,
    pub seen: &'a mut HashSet<VectorNodeId>,
    pub stack: &'a mut Vec<VectorNodeId>,
}

/// Resolve a single node's size (and subtree if it is an auto-layout container),
/// returning its resulting `(width, height)`.
///
/// The caller owns `node.transform.x` and `node.transform.y`.
pub(crate) fn solve_node(
    ctx: &mut SolveCtx<'_>,
    id: VectorNodeId,
    forced_w: Option<f64>,
    forced_h: Option<f64>,
) -> (f64, f64) {
    if ctx.stack.len() >= MAX_DEPTH || ctx.stack.contains(&id) {
        return ctx
            .scene
            .get(id)
            .map(|n| (sanitize_dim(n.transform.width), sanitize_dim(n.transform.height)))
            .unwrap_or((0.0, 0.0));
    }

    let Some(snapshot) = ctx.scene.get(id).cloned() else {
        return (0.0, 0.0);
    };

    ctx.stack.push(id);
    let result = if let Some(al) = snapshot.auto_layout.clone() {
        match al.mode {
            LayoutMode::Horizontal => solve_flow_linear(ctx, &snapshot, &al, true, forced_w, forced_h),
            LayoutMode::Vertical => solve_flow_linear(ctx, &snapshot, &al, false, forced_w, forced_h),
            LayoutMode::Wrap => solve_flow_wrap(ctx, &snapshot, &al, forced_w, forced_h),
            LayoutMode::Grid => solve_grid_container(ctx, &snapshot, &al, forced_w, forced_h).0,
            LayoutMode::None => solve_non_layout_node(ctx, &snapshot, forced_w, forced_h),
        }
    } else {
        solve_non_layout_node(ctx, &snapshot, forced_w, forced_h)
    };
    ctx.stack.pop();
    result
}

fn solve_non_layout_node(
    ctx: &mut SolveCtx<'_>,
    node: &VectorNode,
    forced_w: Option<f64>,
    forced_h: Option<f64>,
) -> (f64, f64) {
    let old_t = node.transform;
    let (new_w, new_h) = match &node.kind {
        NodeKind::Text { .. } => {
            let (w, h, _) = measure_text_node_size(node, forced_w, forced_h, ctx.text_measure);
            (w, h)
        }
        _ => {
            let w = forced_w.unwrap_or(old_t.width);
            let h = forced_h.unwrap_or(old_t.height);
            clamp_node_size(node, w, h)
        }
    };

    let mut next_t = old_t;
    next_t.width = new_w;
    next_t.height = new_h;
    write_transform(ctx.scene, node.id, next_t, ctx.updated, ctx.seen);

    if !matches!(node.kind, NodeKind::Text { .. }) && !node.children.is_empty() {
        if (new_w - old_t.width).abs() > EPS || (new_h - old_t.height).abs() > EPS {
            let mut walk = ConstraintWalk {
                updated: ctx.updated,
                seen: ctx.seen,
                stack: ctx.stack,
            };
            apply_constraints_to_children(
                ctx.scene,
                node.id,
                (old_t.width, old_t.height),
                (new_w, new_h),
                false,
                &mut walk,
            );
        }
        for &child_id in &node.children {
            let needs_solve = ctx
                .scene
                .get(child_id)
                .is_some_and(|c| c.visible && (is_auto_layout_container(c) || has_auto_layout_descendant(ctx.scene, child_id, 0)));
            if needs_solve {
                let _ = solve_node(ctx, child_id, None, None);
            }
        }
    }

    (new_w, new_h)
}

fn has_auto_layout_descendant(scene: &SceneStore, id: VectorNodeId, depth: usize) -> bool {
    if depth >= MAX_DEPTH {
        return false;
    }
    let Some(node) = scene.get(id) else {
        return false;
    };
    if is_auto_layout_container(node) {
        return true;
    }
    node.children
        .iter()
        .any(|&c| has_auto_layout_descendant(scene, c, depth + 1))
}

#[derive(Debug, Clone)]
struct FlowChildItem {
    id: VectorNodeId,
    sizing_main: AxisSizing,
    sizing_cross: AxisSizing,
    min_main: Option<f64>,
    max_main: Option<f64>,
    min_cross: Option<f64>,
    max_cross: Option<f64>,
    bleed: StrokeInsets,
    inner_main: f64,
    inner_cross: f64,
    baseline: f64,
}

impl FlowChildItem {
    fn bleed_main_start(&self, horiz: bool) -> f64 {
        if horiz { self.bleed.left } else { self.bleed.top }
    }

    fn bleed_main(&self, horiz: bool) -> f64 {
        if horiz { self.bleed.h() } else { self.bleed.v() }
    }

    fn bleed_cross_start(&self, horiz: bool) -> f64 {
        if horiz { self.bleed.top } else { self.bleed.left }
    }

    fn bleed_cross_end(&self, horiz: bool) -> f64 {
        if horiz { self.bleed.bottom } else { self.bleed.right }
    }

    fn bleed_cross(&self, horiz: bool) -> f64 {
        if horiz { self.bleed.v() } else { self.bleed.h() }
    }

    fn outer_main(&self, horiz: bool) -> f64 {
        self.inner_main + self.bleed_main(horiz)
    }

    fn outer_cross(&self, horiz: bool) -> f64 {
        self.inner_cross + self.bleed_cross(horiz)
    }
}

fn build_flow_item(
    child: &VectorNode,
    horiz: bool,
    strokes_included: bool,
    inner_w: f64,
    inner_h: f64,
    baseline: f64,
) -> FlowChildItem {
    let sh = effective_sizing_h(child);
    let sv = effective_sizing_v(child);
    let cl = child.child_layout.as_ref();
    let (sizing_main, sizing_cross, min_main, max_main, min_cross, max_cross, inner_main, inner_cross) =
        if horiz {
            (
                sh,
                sv,
                cl.and_then(|c| c.min_width),
                cl.and_then(|c| c.max_width),
                cl.and_then(|c| c.min_height),
                cl.and_then(|c| c.max_height),
                inner_w,
                inner_h,
            )
        } else {
            (
                sv,
                sh,
                cl.and_then(|c| c.min_height),
                cl.and_then(|c| c.max_height),
                cl.and_then(|c| c.min_width),
                cl.and_then(|c| c.max_width),
                inner_h,
                inner_w,
            )
        };
    FlowChildItem {
        id: child.id,
        sizing_main,
        sizing_cross,
        min_main,
        max_main,
        min_cross,
        max_cross,
        bleed: child_outer_stroke_bleed(child, strokes_included),
        inner_main,
        inner_cross,
        baseline,
    }
}

/// Water-filling distribution for `Fill` items on a single line along the main axis,
/// respecting each item's `min_main`/`max_main` bounds.
fn allocate_fill_main(
    items: &mut [FlowChildItem],
    indices: &[usize],
    inner_main: f64,
    gap: f64,
    horiz: bool,
) {
    let count = indices.len();
    if count == 0 {
        return;
    }
    let gap_total = if count > 1 {
        gap * ((count - 1) as f64)
    } else {
        0.0
    };
    let mut fixed_sum = gap_total;
    let mut unfrozen = Vec::new();
    for &idx in indices {
        let it = &items[idx];
        if it.sizing_main == AxisSizing::Fill {
            unfrozen.push(idx);
        } else {
            fixed_sum += it.outer_main(horiz);
        }
    }
    if unfrozen.is_empty() {
        return;
    }

    while !unfrozen.is_empty() {
        let remaining = (inner_main - fixed_sum).max(0.0);
        let share = remaining / (unfrozen.len() as f64);

        let mut delta = 0.0_f64;
        let mut clamped_min = Vec::new();
        let mut clamped_max = Vec::new();
        let mut trial = Vec::with_capacity(unfrozen.len());

        for &idx in &unfrozen {
            let it = &items[idx];
            let raw_inner = (share - it.bleed_main(horiz)).max(0.0);
            let clamped = clamp_dim_opt(raw_inner, it.min_main, it.max_main);
            delta += clamped - raw_inner;
            if clamped > raw_inner + EPS {
                clamped_min.push(idx);
            } else if clamped < raw_inner - EPS {
                clamped_max.push(idx);
            }
            trial.push((idx, clamped));
        }

        if clamped_min.is_empty() && clamped_max.is_empty() {
            for (idx, val) in trial {
                items[idx].inner_main = val;
            }
            break;
        }

        let to_freeze: Vec<usize> = if delta > EPS {
            clamped_min
        } else if delta < -EPS {
            clamped_max
        } else {
            clamped_min.into_iter().chain(clamped_max).collect()
        };

        for idx in &to_freeze {
            let raw_inner = (share - items[*idx].bleed_main(horiz)).max(0.0);
            let clamped = clamp_dim_opt(raw_inner, items[*idx].min_main, items[*idx].max_main);
            items[*idx].inner_main = clamped;
            fixed_sum += items[*idx].outer_main(horiz);
        }
        unfrozen.retain(|idx| !to_freeze.contains(idx));
    }
}

fn solve_flow_linear(
    ctx: &mut SolveCtx<'_>,
    container: &VectorNode,
    al: &AutoLayout,
    horiz: bool,
    forced_w: Option<f64>,
    forced_h: Option<f64>,
) -> (f64, f64) {
    let old_t = container.transform;
    let pad = layout_padding_sanitized(al.padding);
    let inner_stroke = container_inner_stroke_insets(container, al.strokes_included_in_layout);
    let pad_l = pad.left + inner_stroke.left;
    let pad_r = pad.right + inner_stroke.right;
    let pad_t = pad.top + inner_stroke.top;
    let pad_b = pad.bottom + inner_stroke.bottom;
    let (pad_main_start, pad_main_end, pad_cross_start, pad_cross_end) = if horiz {
        (pad_l, pad_r, pad_t, pad_b)
    } else {
        (pad_t, pad_b, pad_l, pad_r)
    };
    let pad_main = pad_main_start + pad_main_end;
    let pad_cross = pad_cross_start + pad_cross_end;

    let gap = sanitize_f64(al.gap, 0.0, -10_000.0, 10_000.0);
    let eff_gap = if al.main_align == MainAlign::SpaceBetween {
        0.0
    } else {
        gap
    };

    let (forced_main, forced_cross) = if horiz {
        (forced_w, forced_h)
    } else {
        (forced_h, forced_w)
    };
    let container_sizing_main = if horiz { al.sizing_h } else { al.sizing_v };
    let container_sizing_cross = if horiz { al.sizing_v } else { al.sizing_h };
    let main_is_hug = forced_main.is_none() && container_sizing_main == AxisSizing::Hug;
    let cross_is_hug = forced_cross.is_none() && container_sizing_cross == AxisSizing::Hug;

    let known_outer_main = forced_main.or_else(|| {
        (!main_is_hug).then_some(if horiz { old_t.width } else { old_t.height })
    });
    let known_outer_cross = forced_cross.or_else(|| {
        (!cross_is_hug).then_some(if horiz { old_t.height } else { old_t.width })
    });
    let known_inner_main = known_outer_main.map(|m| (m - pad_main).max(0.0));
    let known_inner_cross = known_outer_cross.map(|c| (c - pad_cross).max(0.0));

    let mut flow_ids = Vec::new();
    let mut abs_ids = Vec::new();
    for &cid in &container.children {
        if let Some(child) = ctx.scene.get(cid) {
            if !child.visible {
                continue;
            }
            if is_absolute_child(child) {
                abs_ids.push(cid);
            } else {
                flow_ids.push(cid);
            }
        }
    }

    // Pass 1: measure intrinsic sizes of visible flow children.
    let mut items = Vec::with_capacity(flow_ids.len());
    for &cid in &flow_ids {
        let Some(child_snap) = ctx.scene.get(cid).cloned() else {
            continue;
        };
        let (cw, ch) = solve_node(ctx, cid, None, None);
        let bl = if horiz && al.cross_align == CrossAlign::Baseline {
            node_baseline_offset(ctx.scene, cid, ctx.text_measure, 0)
        } else {
            ch
        };
        items.push(build_flow_item(
            &child_snap,
            horiz,
            al.strokes_included_in_layout,
            cw,
            ch,
            bl,
        ));
    }

    // Compute cross-axis inner size if known or hugging.
    let mut inner_cross = if let Some(kc) = known_inner_cross {
        kc
    } else {
        hug_cross_size(&items, horiz, al.cross_align)
    };

    // Apply container cross min/max when hugging.
    if cross_is_hug {
        let outer_c = inner_cross + pad_cross;
        let clamped_c = if horiz {
            clamp_node_h(container, outer_c)
        } else {
            clamp_node_w(container, outer_c)
        };
        inner_cross = (clamped_c - pad_cross).max(0.0);
    }

    // Allocate main-axis `Fill` children when container main size is known.
    let all_indices: Vec<usize> = (0..items.len()).collect();
    if let Some(km) = known_inner_main {
        allocate_fill_main(&mut items, &all_indices, km, eff_gap, horiz);
    }

    // Pass 2: re-solve children that receive forced main (`Fill`) or cross (`Fill`/`Stretch`) sizes.
    let mut any_re_solved = false;
    let mut non_fill_main_changed = false;
    for item in &mut items {
        let force_main = (!main_is_hug && item.sizing_main == AxisSizing::Fill)
            .then_some(item.inner_main);
        let stretch_cross = item.sizing_cross == AxisSizing::Fill
            || al.cross_align == CrossAlign::Stretch;
        let force_cross = stretch_cross.then(|| {
            clamp_dim_opt(
                (inner_cross - item.bleed_cross(horiz)).max(0.0),
                item.min_cross,
                item.max_cross,
            )
        });

        let (fw, fh) = if horiz {
            (force_main, force_cross)
        } else {
            (force_cross, force_main)
        };

        if fw.is_some() || fh.is_some() {
            let (nw, nh) = solve_node(ctx, item.id, fw, fh);
            let (nm, nc) = if horiz { (nw, nh) } else { (nh, nw) };
            if (nm - item.inner_main).abs() > EPS {
                any_re_solved = true;
                if item.sizing_main != AxisSizing::Fill {
                    non_fill_main_changed = true;
                }
            } else if (nc - item.inner_cross).abs() > EPS {
                any_re_solved = true;
            }
            item.inner_main = nm;
            item.inner_cross = nc;
            if horiz && al.cross_align == CrossAlign::Baseline {
                item.baseline = node_baseline_offset(ctx.scene, item.id, ctx.text_measure, 0);
            }
        }
    }

    // If re-solving a cross-Fill item (e.g. text wrapping in a vertical container) changed its
    // main-axis size, re-run main-axis `Fill` allocation so sibling Fill items do not overlap.
    if non_fill_main_changed {
        if let Some(km) = known_inner_main {
            allocate_fill_main(&mut items, &all_indices, km, eff_gap, horiz);
            for item in &mut items {
                if item.sizing_main != AxisSizing::Fill {
                    continue;
                }
                let stretch_cross = item.sizing_cross == AxisSizing::Fill
                    || al.cross_align == CrossAlign::Stretch;
                let force_cross = stretch_cross.then(|| {
                    clamp_dim_opt(
                        (inner_cross - item.bleed_cross(horiz)).max(0.0),
                        item.min_cross,
                        item.max_cross,
                    )
                });
                let (fw, fh) = if horiz {
                    (Some(item.inner_main), force_cross)
                } else {
                    (force_cross, Some(item.inner_main))
                };
                let (nw, nh) = solve_node(ctx, item.id, fw, fh);
                let (nm, nc) = if horiz { (nw, nh) } else { (nh, nw) };
                item.inner_main = nm;
                item.inner_cross = nc;
                if horiz && al.cross_align == CrossAlign::Baseline {
                    item.baseline = node_baseline_offset(ctx.scene, item.id, ctx.text_measure, 0);
                }
            }
        }
    }

    // If re-solving (e.g. wrapped text inside a Fill-width child) changed cross height on a hug
    // container, recompute `inner_cross`.
    if cross_is_hug && any_re_solved {
        let outer_c = hug_cross_size_post(&items, horiz, al.cross_align) + pad_cross;
        let clamped_c = if horiz {
            clamp_node_h(container, outer_c)
        } else {
            clamp_node_w(container, outer_c)
        };
        inner_cross = (clamped_c - pad_cross).max(0.0);
    }

    // Compute total occupied main size and final container dimensions.
    let content_main = sum_outer_main(&items, eff_gap, horiz);
    let mut outer_main = known_outer_main.unwrap_or_else(|| content_main.max(0.0) + pad_main);
    let mut outer_cross = known_outer_cross.unwrap_or(inner_cross + pad_cross);

    if main_is_hug || forced_main.is_some() {
        outer_main = if horiz {
            clamp_node_w(container, outer_main)
        } else {
            clamp_node_h(container, outer_main)
        };
    }
    if cross_is_hug || forced_cross.is_some() {
        outer_cross = if horiz {
            clamp_node_h(container, outer_cross)
        } else {
            clamp_node_w(container, outer_cross)
        };
    }

    let final_inner_main = (outer_main - pad_main).max(0.0);
    let final_inner_cross = (outer_cross - pad_cross).max(0.0);

    // Position children along main and cross axes.
    let (start_main, step_gap) = match al.main_align {
        MainAlign::Start => (pad_main_start, eff_gap),
        MainAlign::Center => (pad_main_start + (final_inner_main - content_main) * 0.5, eff_gap),
        MainAlign::End => (pad_main_start + (final_inner_main - content_main), eff_gap),
        MainAlign::SpaceBetween => {
            if items.len() > 1 {
                let extra = (final_inner_main - content_main).max(0.0);
                (pad_main_start, extra / ((items.len() - 1) as f64))
            } else {
                (pad_main_start, 0.0)
            }
        }
    };

    let max_baseline = if horiz && al.cross_align == CrossAlign::Baseline {
        items
            .iter()
            .map(|it| it.bleed_cross_start(horiz) + it.baseline)
            .fold(0.0_f64, f64::max)
    } else {
        0.0
    };

    let mut cursor = start_main;
    for item in &items {
        let child_main_pos = cursor + item.bleed_main_start(horiz);
        let child_outer_c = item.outer_cross(horiz);
        let child_cross_pos = match al.cross_align {
            CrossAlign::Start | CrossAlign::Stretch => {
                pad_cross_start + item.bleed_cross_start(horiz)
            }
            CrossAlign::Center => {
                pad_cross_start
                    + (final_inner_cross - child_outer_c) * 0.5
                    + item.bleed_cross_start(horiz)
            }
            CrossAlign::End => {
                pad_cross_start + (final_inner_cross - child_outer_c) - item.bleed_cross_end(horiz)
            }
            CrossAlign::Baseline => {
                if horiz {
                    pad_cross_start + (max_baseline - item.baseline)
                } else {
                    pad_cross_start + item.bleed_cross_start(horiz)
                }
            }
        };

        let Some(mut t) = ctx.scene.get(item.id).map(|n| n.transform) else {
            continue;
        };
        if horiz {
            t.x = sanitize_coord(child_main_pos);
            t.y = sanitize_coord(child_cross_pos);
            t.width = sanitize_dim(item.inner_main);
            t.height = sanitize_dim(item.inner_cross);
        } else {
            t.x = sanitize_coord(child_cross_pos);
            t.y = sanitize_coord(child_main_pos);
            t.width = sanitize_dim(item.inner_cross);
            t.height = sanitize_dim(item.inner_main);
        }
        write_transform(ctx.scene, item.id, t, ctx.updated, ctx.seen);
        cursor += item.outer_main(horiz) + step_gap;
    }

    let (new_w, new_h) = if horiz {
        (outer_main, outer_cross)
    } else {
        (outer_cross, outer_main)
    };
    let mut next_container = old_t;
    next_container.width = sanitize_dim(new_w);
    next_container.height = sanitize_dim(new_h);
    write_transform(ctx.scene, container.id, next_container, ctx.updated, ctx.seen);

    if !abs_ids.is_empty() {
        let mut walk = ConstraintWalk {
            updated: ctx.updated,
            seen: ctx.seen,
            stack: ctx.stack,
        };
        apply_constraints_to_children(
            ctx.scene,
            container.id,
            (old_t.width, old_t.height),
            (new_w, new_h),
            true,
            &mut walk,
        );
        for cid in abs_ids {
            let _ = solve_node(ctx, cid, None, None);
        }
    }

    (new_w, new_h)
}

fn hug_cross_size(items: &[FlowChildItem], horiz: bool, cross_align: CrossAlign) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let has_non_fill = items.iter().any(|it| it.sizing_cross != AxisSizing::Fill);
    if horiz && cross_align == CrossAlign::Baseline {
        let mut max_ascent = 0.0_f64;
        let mut max_descent = 0.0_f64;
        for it in items {
            if has_non_fill && it.sizing_cross == AxisSizing::Fill {
                let min_c = it.min_cross.unwrap_or(0.0);
                max_descent = max_descent.max(min_c + it.bleed_cross(horiz));
                continue;
            }
            let ascent = it.bleed_cross_start(horiz) + it.baseline;
            let descent = (it.inner_cross - it.baseline).max(0.0) + it.bleed_cross_end(horiz);
            max_ascent = max_ascent.max(ascent);
            max_descent = max_descent.max(descent);
        }
        return max_ascent + max_descent;
    }

    let mut max_c = 0.0_f64;
    for it in items {
        let val = if has_non_fill && it.sizing_cross == AxisSizing::Fill {
            it.min_cross.unwrap_or(0.0) + it.bleed_cross(horiz)
        } else {
            it.outer_cross(horiz)
        };
        max_c = max_c.max(val);
    }
    max_c
}

fn hug_cross_size_post(items: &[FlowChildItem], horiz: bool, cross_align: CrossAlign) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    if horiz && cross_align == CrossAlign::Baseline {
        let mut max_ascent = 0.0_f64;
        let mut max_descent = 0.0_f64;
        for it in items {
            let ascent = it.bleed_cross_start(horiz) + it.baseline;
            let descent = (it.inner_cross - it.baseline).max(0.0) + it.bleed_cross_end(horiz);
            max_ascent = max_ascent.max(ascent);
            max_descent = max_descent.max(descent);
        }
        return max_ascent + max_descent;
    }
    items
        .iter()
        .map(|it| it.outer_cross(horiz))
        .fold(0.0_f64, f64::max)
}

fn sum_outer_main(items: &[FlowChildItem], gap: f64, horiz: bool) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let sum: f64 = items.iter().map(|it| it.outer_main(horiz)).sum();
    sum + gap * ((items.len() - 1) as f64)
}

fn solve_flow_wrap(
    ctx: &mut SolveCtx<'_>,
    container: &VectorNode,
    al: &AutoLayout,
    forced_w: Option<f64>,
    forced_h: Option<f64>,
) -> (f64, f64) {
    let old_t = container.transform;
    let pad = layout_padding_sanitized(al.padding);
    let inner_stroke = container_inner_stroke_insets(container, al.strokes_included_in_layout);
    let pad_l = pad.left + inner_stroke.left;
    let pad_r = pad.right + inner_stroke.right;
    let pad_t = pad.top + inner_stroke.top;
    let pad_b = pad.bottom + inner_stroke.bottom;
    let pad_h = pad_l + pad_r;
    let pad_v = pad_t + pad_b;

    let gap = sanitize_f64(al.gap, 0.0, -10_000.0, 10_000.0);
    let eff_gap = if al.main_align == MainAlign::SpaceBetween {
        0.0
    } else {
        gap
    };
    let cross_gap = sanitize_dim(al.cross_gap);

    let w_is_hug = forced_w.is_none() && al.sizing_h == AxisSizing::Hug;
    let h_is_hug = forced_h.is_none() && al.sizing_v == AxisSizing::Hug;
    let known_outer_w = forced_w.or_else(|| (!w_is_hug).then_some(old_t.width));
    let known_outer_h = forced_h.or_else(|| (!h_is_hug).then_some(old_t.height));
    let wrap_limit = known_outer_w
        .map(|w| (w - pad_h).max(0.0))
        .or_else(|| {
            container
                .child_layout
                .as_ref()
                .and_then(|cl| cl.max_width)
                .map(|mw| (sanitize_dim(mw) - pad_h).max(0.0))
        });

    let mut flow_ids = Vec::new();
    let mut abs_ids = Vec::new();
    for &cid in &container.children {
        if let Some(child) = ctx.scene.get(cid) {
            if !child.visible {
                continue;
            }
            if is_absolute_child(child) {
                abs_ids.push(cid);
            } else {
                flow_ids.push(cid);
            }
        }
    }

    // Pass 1: measure intrinsic sizes.
    let mut items = Vec::with_capacity(flow_ids.len());
    for &cid in &flow_ids {
        let Some(child_snap) = ctx.scene.get(cid).cloned() else {
            continue;
        };
        let (cw, ch) = solve_node(ctx, cid, None, None);
        let bl = if al.cross_align == CrossAlign::Baseline {
            node_baseline_offset(ctx.scene, cid, ctx.text_measure, 0)
        } else {
            ch
        };
        items.push(build_flow_item(
            &child_snap,
            true,
            al.strokes_included_in_layout,
            cw,
            ch,
            bl,
        ));
    }

    // Partition flow items into horizontal rows.
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut cur_line: Vec<usize> = Vec::new();
    let mut cur_w = 0.0_f64;
    for (idx, item) in items.iter().enumerate() {
        let item_w = if item.sizing_main == AxisSizing::Fill {
            item.min_main.map(|m| m + item.bleed_main(true)).unwrap_or_else(|| item.outer_main(true))
        } else {
            item.outer_main(true)
        };
        let candidate_w = if cur_line.is_empty() {
            item_w
        } else {
            cur_w + eff_gap + item_w
        };
        let overflows = wrap_limit.is_some_and(|lim| candidate_w > lim + EPS);
        if !cur_line.is_empty() && overflows {
            lines.push(cur_line);
            cur_line = vec![idx];
            cur_w = item_w;
        } else {
            cur_line.push(idx);
            cur_w = candidate_w;
        }
    }
    if !cur_line.is_empty() {
        lines.push(cur_line);
    }

    // Pass 2: distribute Fill items inside each wrapped line and re-solve children.
    let mut line_widths = Vec::with_capacity(lines.len());
    let mut line_heights = Vec::with_capacity(lines.len());
    let mut line_baselines = Vec::with_capacity(lines.len());

    for line in &lines {
        if let Some(lim) = wrap_limit {
            allocate_fill_main(&mut items, line, lim, eff_gap, true);
        }
        // First re-solve Fill-width items so wrapped text determines final row height.
        for &idx in line {
            let item = &mut items[idx];
            if item.sizing_main == AxisSizing::Fill && wrap_limit.is_some() {
                let (nw, nh) = solve_node(ctx, item.id, Some(item.inner_main), None);
                item.inner_main = nw;
                item.inner_cross = nh;
                if al.cross_align == CrossAlign::Baseline {
                    item.baseline = node_baseline_offset(ctx.scene, item.id, ctx.text_measure, 0);
                }
            }
        }

        let line_items: Vec<FlowChildItem> = line.iter().map(|&i| items[i].clone()).collect();
        let line_h = hug_cross_size_post(&line_items, true, al.cross_align);

        // Stretch / Fill children vertically to line cross height.
        for &idx in line {
            let item = &mut items[idx];
            if item.sizing_cross == AxisSizing::Fill || al.cross_align == CrossAlign::Stretch {
                let target_h = clamp_dim_opt(
                    (line_h - item.bleed_cross(true)).max(0.0),
                    item.min_cross,
                    item.max_cross,
                );
                let (nw, nh) = solve_node(ctx, item.id, Some(item.inner_main), Some(target_h));
                item.inner_main = nw;
                item.inner_cross = nh;
            }
        }

        let lw = if line.is_empty() {
            0.0
        } else {
            let s: f64 = line.iter().map(|&i| items[i].outer_main(true)).sum();
            s + eff_gap * ((line.len() - 1) as f64)
        };
        let max_bl = if al.cross_align == CrossAlign::Baseline {
            line.iter()
                .map(|&i| items[i].bleed_cross_start(true) + items[i].baseline)
                .fold(0.0_f64, f64::max)
        } else {
            0.0
        };
        let final_lh = line
            .iter()
            .map(|&i| items[i].outer_cross(true))
            .fold(line_h, f64::max);

        line_widths.push(lw);
        line_heights.push(final_lh);
        line_baselines.push(max_bl);
    }

    let max_line_w = line_widths.iter().copied().fold(0.0_f64, f64::max);
    let total_lines_h = if lines.is_empty() {
        0.0
    } else {
        line_heights.iter().sum::<f64>() + cross_gap * ((lines.len() - 1) as f64)
    };

    let outer_w = clamp_node_w(container, known_outer_w.unwrap_or(max_line_w + pad_h));
    let outer_h = clamp_node_h(container, known_outer_h.unwrap_or(total_lines_h + pad_v));
    let final_inner_w = (outer_w - pad_h).max(0.0);
    let final_inner_h = (outer_h - pad_v).max(0.0);

    // Compute vertical starting offset and inter-line gap using `content_align`.
    let raw_lines_sum: f64 = line_heights.iter().sum();
    let (mut y_cursor, line_step_gap) = match al.content_align {
        ContentAlign::Start => (pad_t, cross_gap),
        ContentAlign::Center => (pad_t + (final_inner_h - total_lines_h) * 0.5, cross_gap),
        ContentAlign::End => (pad_t + (final_inner_h - total_lines_h), cross_gap),
        ContentAlign::SpaceBetween => {
            if lines.len() > 1 {
                let extra = (final_inner_h - raw_lines_sum).max(0.0);
                (pad_t, extra / ((lines.len() - 1) as f64))
            } else {
                (pad_t, 0.0)
            }
        }
    };

    for (line_idx, line) in lines.iter().enumerate() {
        let lw = line_widths[line_idx];
        let lh = line_heights[line_idx];
        let max_bl = line_baselines[line_idx];

        let (mut x_cursor, item_step_gap) = match al.main_align {
            MainAlign::Start => (pad_l, eff_gap),
            MainAlign::Center => (pad_l + (final_inner_w - lw) * 0.5, eff_gap),
            MainAlign::End => (pad_l + (final_inner_w - lw), eff_gap),
            MainAlign::SpaceBetween => {
                if line.len() > 1 {
                    let extra = (final_inner_w - lw).max(0.0);
                    (pad_l, extra / ((line.len() - 1) as f64))
                } else {
                    (pad_l, 0.0)
                }
            }
        };

        for &idx in line {
            let item = &items[idx];
            let x = x_cursor + item.bleed_main_start(true);
            let outer_c = item.outer_cross(true);
            let y = match al.cross_align {
                CrossAlign::Start | CrossAlign::Stretch => y_cursor + item.bleed_cross_start(true),
                CrossAlign::Center => {
                    y_cursor + (lh - outer_c) * 0.5 + item.bleed_cross_start(true)
                }
                CrossAlign::End => y_cursor + (lh - outer_c) - item.bleed_cross_end(true),
                CrossAlign::Baseline => y_cursor + (max_bl - item.baseline),
            };
            if let Some(mut t) = ctx.scene.get(item.id).map(|n| n.transform) {
                t.x = sanitize_coord(x);
                t.y = sanitize_coord(y);
                t.width = sanitize_dim(item.inner_main);
                t.height = sanitize_dim(item.inner_cross);
                write_transform(ctx.scene, item.id, t, ctx.updated, ctx.seen);
            }
            x_cursor += item.outer_main(true) + item_step_gap;
        }
        y_cursor += lh + line_step_gap;
    }

    let mut next_container = old_t;
    next_container.width = sanitize_dim(outer_w);
    next_container.height = sanitize_dim(outer_h);
    write_transform(ctx.scene, container.id, next_container, ctx.updated, ctx.seen);

    if !abs_ids.is_empty() {
        let mut walk = ConstraintWalk {
            updated: ctx.updated,
            seen: ctx.seen,
            stack: ctx.stack,
        };
        apply_constraints_to_children(
            ctx.scene,
            container.id,
            (old_t.width, old_t.height),
            (outer_w, outer_h),
            true,
            &mut walk,
        );
        for cid in abs_ids {
            let _ = solve_node(ctx, cid, None, None);
        }
    }

    (outer_w, outer_h)
}
