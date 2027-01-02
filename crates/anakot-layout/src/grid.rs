//! 2D auto-layout grid solver supporting `Fixed`, `Fr`, and `Hug` tracks,
//! row/column spans, row-major occupancy packing, cell alignment, and
//! [`GridGeometry`] metadata for Phase 8 overlay drop-cell hit testing.

use crate::constraints::{apply_constraints_to_children, clamp_dim_opt, write_transform, ConstraintWalk};
use crate::flow::{
    child_outer_stroke_bleed, clamp_node_h, clamp_node_w, container_inner_stroke_insets,
    effective_sizing_h, effective_sizing_v, is_absolute_child, layout_padding_sanitized,
    solve_node, SolveCtx, StrokeInsets, EPS,
};
use anakot_core::{
    AutoLayout, AxisSizing, ContentAlign, CrossAlign, GridTrack, MainAlign, SceneStore,
    SceneTextMeasure, VectorNode, VectorNodeId,
};
use anakot_vector::{sanitize_coord, sanitize_dim, sanitize_f64};
use std::collections::HashSet;

/// Resolved position and thickness of a single column or row track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridTrackRect {
    pub index: usize,
    pub start: f64,
    pub size: f64,
}

/// Resolved grid cell placement for one visible flow child.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridCellPlacement {
    pub node_id: VectorNodeId,
    pub col: usize,
    pub row: usize,
    pub col_span: usize,
    pub row_span: usize,
    pub cell_x: f64,
    pub cell_y: f64,
    pub cell_width: f64,
    pub cell_height: f64,
}

/// Full resolved 2D grid geometry used by layout solving and overlay drop-cell tools.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridGeometry {
    pub columns: Vec<GridTrackRect>,
    pub rows: Vec<GridTrackRect>,
    pub col_gap: f64,
    pub row_gap: f64,
    pub placements: Vec<GridCellPlacement>,
}

impl GridGeometry {
    /// Return the `(col, row)` cell strictly containing local point `(x, y)`.
    pub fn cell_at_point(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let col = self
            .columns
            .iter()
            .find(|t| x >= t.start && x <= t.start + t.size)
            .map(|t| t.index)?;
        let row = self
            .rows
            .iter()
            .find(|t| y >= t.start && y <= t.start + t.size)
            .map(|t| t.index)?;
        Some((col, row))
    }

    /// Return the `(col, row)` cell whose center is nearest to `(x, y)` (for drag-drop overlays).
    pub fn nearest_cell(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        if self.columns.is_empty() || self.rows.is_empty() {
            return None;
        }
        let col = self
            .columns
            .iter()
            .min_by(|a, b| {
                let da = (x - (a.start + a.size * 0.5)).abs();
                let db = (x - (b.start + b.size * 0.5)).abs();
                da.total_cmp(&db)
            })
            .map(|t| t.index)?;
        let row = self
            .rows
            .iter()
            .min_by(|a, b| {
                let da = (y - (a.start + a.size * 0.5)).abs();
                let db = (y - (b.start + b.size * 0.5)).abs();
                da.total_cmp(&db)
            })
            .map(|t| t.index)?;
        Some((col, row))
    }

    /// Return `(x, y, width, height)` for a `(col, row)` cell span inside the container.
    pub fn cell_rect(
        &self,
        col: usize,
        row: usize,
        col_span: usize,
        row_span: usize,
    ) -> Option<(f64, f64, f64, f64)> {
        let cs = col_span.max(1);
        let rs = row_span.max(1);
        let col_end = col.checked_add(cs)?.checked_sub(1)?;
        let row_end = row.checked_add(rs)?.checked_sub(1)?;
        let c0 = self.columns.get(col)?;
        let c1 = self.columns.get(col_end)?;
        let r0 = self.rows.get(row)?;
        let r1 = self.rows.get(row_end)?;
        Some((
            c0.start,
            r0.start,
            (c1.start + c1.size - c0.start).max(0.0),
            (r1.start + r1.size - r0.start).max(0.0),
        ))
    }
}

/// Compute [`GridGeometry`] for a grid auto-layout container without mutating `scene`.
pub fn compute_grid_geometry(
    scene: &SceneStore,
    root_id: VectorNodeId,
    text_measure: &dyn SceneTextMeasure,
) -> Option<GridGeometry> {
    let snapshot = scene.get(root_id)?;
    let al = snapshot.auto_layout.as_ref()?;
    if al.mode != anakot_core::LayoutMode::Grid {
        return None;
    }
    let mut scratch = scene.clone();
    let mut updated = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![root_id];
    let mut ctx = SolveCtx {
        scene: &mut scratch,
        text_measure,
        updated: &mut updated,
        seen: &mut seen,
        stack: &mut stack,
    };
    let (_, geom) = solve_grid_container(&mut ctx, snapshot, al, None, None);
    Some(geom)
}

#[derive(Debug, Clone)]
struct GridItem {
    id: VectorNodeId,
    col: usize,
    row: usize,
    col_span: usize,
    row_span: usize,
    sizing_h: AxisSizing,
    sizing_v: AxisSizing,
    min_w: Option<f64>,
    max_w: Option<f64>,
    min_h: Option<f64>,
    max_h: Option<f64>,
    bleed: StrokeInsets,
    inner_w: f64,
    inner_h: f64,
}

impl GridItem {
    fn outer_w(&self) -> f64 {
        self.inner_w + self.bleed.h()
    }

    fn outer_h(&self) -> f64 {
        self.inner_h + self.bleed.v()
    }
}

pub(crate) fn solve_grid_container(
    ctx: &mut SolveCtx<'_>,
    container: &VectorNode,
    al: &AutoLayout,
    forced_w: Option<f64>,
    forced_h: Option<f64>,
) -> ((f64, f64), GridGeometry) {
    let old_t = container.transform;
    let pad = layout_padding_sanitized(al.padding);
    let inner_stroke = container_inner_stroke_insets(container, al.strokes_included_in_layout);
    let pad_l = pad.left + inner_stroke.left;
    let pad_r = pad.right + inner_stroke.right;
    let pad_t = pad.top + inner_stroke.top;
    let pad_b = pad.bottom + inner_stroke.bottom;
    let pad_h = pad_l + pad_r;
    let pad_v = pad_t + pad_b;

    let col_gap = sanitize_dim(al.gap);
    let row_gap = sanitize_dim(al.cross_gap);

    let mut col_tracks: Vec<GridTrack> = al
        .columns
        .iter()
        .copied()
        .map(|mut t| {
            t.sanitize();
            t
        })
        .collect();
    if col_tracks.is_empty() {
        col_tracks.push(GridTrack::Fr { weight: 1.0 });
    }
    let num_cols = col_tracks.len();

    let mut row_tracks: Vec<GridTrack> = al
        .rows
        .iter()
        .copied()
        .map(|mut t| {
            t.sanitize();
            t
        })
        .collect();

    let w_is_hug = forced_w.is_none() && al.sizing_h == AxisSizing::Hug;
    let h_is_hug = forced_h.is_none() && al.sizing_v == AxisSizing::Hug;
    let known_outer_w = forced_w.or_else(|| (!w_is_hug).then_some(old_t.width));
    let known_outer_h = forced_h.or_else(|| (!h_is_hug).then_some(old_t.height));
    let known_inner_w = known_outer_w.map(|w| (w - pad_h).max(0.0));
    let known_inner_h = known_outer_h.map(|h| (h - pad_v).max(0.0));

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

    // Step 1: occupancy packing (row-major first fit) + initial intrinsic measure.
    let mut occupied: Vec<Vec<bool>> = vec![vec![false; num_cols]; row_tracks.len()];
    let mut items = Vec::with_capacity(flow_ids.len());
    for &cid in &flow_ids {
        let Some(child_snap) = ctx.scene.get(cid).cloned() else {
            continue;
        };
        let col_span = child_snap
            .child_layout
            .as_ref()
            .map(|cl| sanitize_f64(cl.col_span, 1.0, 1.0, 64.0).round() as usize)
            .unwrap_or(1)
            .clamp(1, num_cols);
        let row_span = child_snap
            .child_layout
            .as_ref()
            .map(|cl| sanitize_f64(cl.row_span, 1.0, 1.0, 64.0).round() as usize)
            .unwrap_or(1)
            .clamp(1, 64);

        let (col, row) = find_first_fit(&mut occupied, num_cols, col_span, row_span);
        mark_occupied(&mut occupied, col, row, col_span, row_span);
        while row_tracks.len() < row + row_span {
            row_tracks.push(GridTrack::Hug);
        }

        let (iw, ih) = solve_node(ctx, cid, None, None);
        let cl = child_snap.child_layout.as_ref();
        items.push(GridItem {
            id: cid,
            col,
            row,
            col_span,
            row_span,
            sizing_h: effective_sizing_h(&child_snap),
            sizing_v: effective_sizing_v(&child_snap),
            min_w: cl.and_then(|c| c.min_width),
            max_w: cl.and_then(|c| c.max_width),
            min_h: cl.and_then(|c| c.min_height),
            max_h: cl.and_then(|c| c.max_height),
            bleed: child_outer_stroke_bleed(&child_snap, al.strokes_included_in_layout),
            inner_w: iw,
            inner_h: ih,
        });
    }

    if row_tracks.is_empty() && !items.is_empty() {
        row_tracks.push(GridTrack::Hug);
    }

    // Step 2: resolve column widths.
    let col_sizes = resolve_tracks(
        &col_tracks,
        known_inner_w,
        col_gap,
        items
            .iter()
            .map(|it| (it.col, it.col_span, it.outer_w(), it.sizing_h == AxisSizing::Fill)),
    );

    // Step 3: re-solve children whose horizontal size changed (fills cell width / text reflow).
    for item in &mut items {
        let cell_w = spanned_size(&col_sizes, item.col, item.col_span, col_gap);
        let force_w = (item.sizing_h == AxisSizing::Fill).then(|| {
            clamp_dim_opt(
                (cell_w - item.bleed.h()).max(0.0),
                item.min_w,
                item.max_w,
            )
        });
        if let Some(fw) = force_w {
            let (nw, nh) = solve_node(ctx, item.id, Some(fw), None);
            item.inner_w = nw;
            item.inner_h = nh;
        }
    }

    // Step 4: resolve row heights using post-reflow item heights.
    let row_sizes = resolve_tracks(
        &row_tracks,
        known_inner_h,
        row_gap,
        items
            .iter()
            .map(|it| (it.row, it.row_span, it.outer_h(), it.sizing_v == AxisSizing::Fill)),
    );

    // Step 5: compute total grid size and final container dimensions.
    let total_col_gap = if col_sizes.len() > 1 {
        col_gap * ((col_sizes.len() - 1) as f64)
    } else {
        0.0
    };
    let total_row_gap = if row_sizes.len() > 1 {
        row_gap * ((row_sizes.len() - 1) as f64)
    } else {
        0.0
    };
    let raw_cols_sum: f64 = col_sizes.iter().sum();
    let raw_rows_sum: f64 = row_sizes.iter().sum();
    let content_w = raw_cols_sum + total_col_gap;
    let content_h = raw_rows_sum + total_row_gap;

    let outer_w = clamp_node_w(container, known_outer_w.unwrap_or(content_w + pad_h));
    let outer_h = clamp_node_h(container, known_outer_h.unwrap_or(content_h + pad_v));
    let final_inner_w = (outer_w - pad_h).max(0.0);
    let final_inner_h = (outer_h - pad_v).max(0.0);

    let (col_start, eff_col_gap) =
        align_track_axis(pad_l, final_inner_w, raw_cols_sum, col_gap, col_sizes.len(), al.main_align);
    let (row_start, eff_row_gap) =
        align_track_axis_content(pad_t, final_inner_h, raw_rows_sum, row_gap, row_sizes.len(), al.content_align);

    let col_rects = build_track_rects(&col_sizes, col_start, eff_col_gap);
    let row_rects = build_track_rects(&row_sizes, row_start, eff_row_gap);

    // Step 6: place and optionally stretch/fill items inside their spanned cells.
    let mut placements = Vec::with_capacity(items.len());
    for item in &mut items {
        let cell_x = col_rects[item.col].start;
        let cell_w = (col_rects[item.col + item.col_span - 1].start
            + col_rects[item.col + item.col_span - 1].size
            - cell_x)
            .max(0.0);
        let cell_y = row_rects[item.row].start;
        let cell_h = (row_rects[item.row + item.row_span - 1].start
            + row_rects[item.row + item.row_span - 1].size
            - cell_y)
            .max(0.0);

        let stretch_h = item.sizing_h == AxisSizing::Fill;
        let stretch_v = item.sizing_v == AxisSizing::Fill || al.cross_align == CrossAlign::Stretch;
        let fw = stretch_h.then(|| {
            clamp_dim_opt((cell_w - item.bleed.h()).max(0.0), item.min_w, item.max_w)
        });
        let fh = stretch_v.then(|| {
            clamp_dim_opt((cell_h - item.bleed.v()).max(0.0), item.min_h, item.max_h)
        });
        if fw.is_some() || fh.is_some() {
            let (nw, nh) = solve_node(ctx, item.id, fw, fh);
            item.inner_w = nw;
            item.inner_h = nh;
        }

        let ow = item.outer_w();
        let oh = item.outer_h();
        let x = match al.main_align {
            MainAlign::Start | MainAlign::SpaceBetween => cell_x + item.bleed.left,
            MainAlign::Center => cell_x + (cell_w - ow) * 0.5 + item.bleed.left,
            MainAlign::End => cell_x + (cell_w - ow) - item.bleed.right,
        };
        let y = match al.cross_align {
            CrossAlign::Start | CrossAlign::Stretch | CrossAlign::Baseline => {
                cell_y + item.bleed.top
            }
            CrossAlign::Center => cell_y + (cell_h - oh) * 0.5 + item.bleed.top,
            CrossAlign::End => cell_y + (cell_h - oh) - item.bleed.bottom,
        };

        if let Some(mut t) = ctx.scene.get(item.id).map(|n| n.transform) {
            t.x = sanitize_coord(x);
            t.y = sanitize_coord(y);
            t.width = sanitize_dim(item.inner_w);
            t.height = sanitize_dim(item.inner_h);
            write_transform(ctx.scene, item.id, t, ctx.updated, ctx.seen);
        }

        placements.push(GridCellPlacement {
            node_id: item.id,
            col: item.col,
            row: item.row,
            col_span: item.col_span,
            row_span: item.row_span,
            cell_x,
            cell_y,
            cell_width: cell_w,
            cell_height: cell_h,
        });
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

    let geom = GridGeometry {
        columns: col_rects,
        rows: row_rects,
        col_gap: eff_col_gap,
        row_gap: eff_row_gap,
        placements,
    };
    ((outer_w, outer_h), geom)
}

fn find_first_fit(
    occupied: &mut Vec<Vec<bool>>,
    num_cols: usize,
    col_span: usize,
    row_span: usize,
) -> (usize, usize) {
    let mut row = 0usize;
    loop {
        while occupied.len() < row + row_span {
            occupied.push(vec![false; num_cols]);
        }
        let max_col = num_cols.saturating_sub(col_span);
        for col in 0..=max_col {
            let mut free = true;
            'check: for dr in 0..row_span {
                for dc in 0..col_span {
                    if occupied[row + dr][col + dc] {
                        free = false;
                        break 'check;
                    }
                }
            }
            if free {
                return (col, row);
            }
        }
        row += 1;
    }
}

fn mark_occupied(
    occupied: &mut Vec<Vec<bool>>,
    col: usize,
    row: usize,
    col_span: usize,
    row_span: usize,
) {
    let num_cols = occupied.first().map(|r| r.len()).unwrap_or(col + col_span);
    while occupied.len() < row + row_span {
        occupied.push(vec![false; num_cols]);
    }
    for dr in 0..row_span {
        for dc in 0..col_span {
            occupied[row + dr][col + dc] = true;
        }
    }
}

fn resolve_tracks<I>(tracks: &[GridTrack], inner_extent: Option<f64>, gap: f64, items: I) -> Vec<f64>
where
    I: Iterator<Item = (usize, usize, f64, bool)> + Clone,
{
    let mut sizes = vec![0.0_f64; tracks.len()];
    for (idx, track) in tracks.iter().enumerate() {
        if let GridTrack::Fixed { size } = *track {
            sizes[idx] = sanitize_dim(size);
        }
    }

    // Grow `Hug` tracks for single-track items first; fall back to fill items when a track
    // has no non-fill items so the track does not collapse to zero.
    let mut track_has_non_fill = vec![false; tracks.len()];
    for (start, span, item_size, is_fill) in items.clone() {
        if span == 1 && !is_fill && matches!(tracks.get(start), Some(GridTrack::Hug)) {
            track_has_non_fill[start] = true;
            sizes[start] = sizes[start].max(item_size);
        }
    }
    for (start, span, item_size, is_fill) in items.clone() {
        if span == 1
            && is_fill
            && !track_has_non_fill[start]
            && matches!(tracks.get(start), Some(GridTrack::Hug))
        {
            sizes[start] = sizes[start].max(item_size);
        }
    }

    // Distribute spanning item deficits evenly across spanned `Hug` tracks.
    for (start, span, item_size, is_fill) in items.clone() {
        if span > 1 && !is_fill {
            let current = spanned_size(&sizes, start, span, gap);
            if item_size > current + EPS {
                let hug_indices: Vec<usize> = (start..start + span)
                    .filter(|&i| matches!(tracks.get(i), Some(GridTrack::Hug)))
                    .collect();
                if !hug_indices.is_empty() {
                    let add = (item_size - current) / (hug_indices.len() as f64);
                    for i in hug_indices {
                        sizes[i] += add;
                    }
                }
            }
        }
    }

    // Resolve `Fr` tracks.
    let total_fr: f64 = tracks
        .iter()
        .filter_map(|t| match *t {
            GridTrack::Fr { weight } => Some(weight.max(0.01)),
            _ => None,
        })
        .sum();

    if total_fr > 0.0 {
        if let Some(inner) = inner_extent {
            let total_gaps = if tracks.len() > 1 {
                gap * ((tracks.len() - 1) as f64)
            } else {
                0.0
            };
            let used: f64 = sizes.iter().sum();
            let remaining = (inner - used - total_gaps).max(0.0);
            for (idx, track) in tracks.iter().enumerate() {
                if let GridTrack::Fr { weight } = *track {
                    sizes[idx] = remaining * (weight.max(0.01) / total_fr);
                }
            }
        } else {
            // Container is `Hug`: size `Fr` tracks from the largest intrinsic unit weight demand.
            let mut fr_unit = 0.0_f64;
            for (start, span, item_size, is_fill) in items {
                if is_fill {
                    continue;
                }
                let mut fr_w = 0.0_f64;
                let mut non_fr_sum = 0.0_f64;
                for i in start..(start + span).min(tracks.len()) {
                    match tracks[i] {
                        GridTrack::Fr { weight } => fr_w += weight.max(0.01),
                        _ => non_fr_sum += sizes[i],
                    }
                }
                if fr_w > 0.0 {
                    let internal_gaps = gap * (span.saturating_sub(1) as f64);
                    let needed = (item_size - non_fr_sum - internal_gaps).max(0.0);
                    fr_unit = fr_unit.max(needed / fr_w);
                }
            }
            for (idx, track) in tracks.iter().enumerate() {
                if let GridTrack::Fr { weight } = *track {
                    sizes[idx] = fr_unit * weight.max(0.01);
                }
            }
        }
    }

    sizes
}

fn spanned_size(sizes: &[f64], start: usize, span: usize, gap: f64) -> f64 {
    let end = (start + span).min(sizes.len());
    let sum: f64 = sizes[start..end].iter().sum();
    let count = end.saturating_sub(start);
    sum + if count > 1 {
        gap * ((count - 1) as f64)
    } else {
        0.0
    }
}

fn align_track_axis(
    pad_start: f64,
    inner_extent: f64,
    raw_sum: f64,
    gap: f64,
    count: usize,
    align: MainAlign,
) -> (f64, f64) {
    if count == 0 {
        return (pad_start, gap);
    }
    let total_gap = if count > 1 {
        gap * ((count - 1) as f64)
    } else {
        0.0
    };
    let content = raw_sum + total_gap;
    match align {
        MainAlign::Start => (pad_start, gap),
        MainAlign::Center => (pad_start + ((inner_extent - content) * 0.5).max(0.0), gap),
        MainAlign::End => (pad_start + (inner_extent - content).max(0.0), gap),
        MainAlign::SpaceBetween => {
            if count > 1 && inner_extent > raw_sum + total_gap {
                (pad_start, (inner_extent - raw_sum) / ((count - 1) as f64))
            } else {
                (pad_start, gap)
            }
        }
    }
}

fn align_track_axis_content(
    pad_start: f64,
    inner_extent: f64,
    raw_sum: f64,
    gap: f64,
    count: usize,
    align: ContentAlign,
) -> (f64, f64) {
    if count == 0 {
        return (pad_start, gap);
    }
    let total_gap = if count > 1 {
        gap * ((count - 1) as f64)
    } else {
        0.0
    };
    let content = raw_sum + total_gap;
    match align {
        ContentAlign::Start => (pad_start, gap),
        ContentAlign::Center => (pad_start + ((inner_extent - content) * 0.5).max(0.0), gap),
        ContentAlign::End => (pad_start + (inner_extent - content).max(0.0), gap),
        ContentAlign::SpaceBetween => {
            if count > 1 && inner_extent > raw_sum + total_gap {
                (pad_start, (inner_extent - raw_sum) / ((count - 1) as f64))
            } else {
                (pad_start, gap)
            }
        }
    }
}

fn build_track_rects(sizes: &[f64], start: f64, gap: f64) -> Vec<GridTrackRect> {
    let mut rects = Vec::with_capacity(sizes.len());
    let mut cursor = start;
    for (index, &size) in sizes.iter().enumerate() {
        rects.push(GridTrackRect {
            index,
            start: sanitize_coord(cursor),
            size: sanitize_dim(size),
        });
        cursor += size + gap;
    }
    rects
}
