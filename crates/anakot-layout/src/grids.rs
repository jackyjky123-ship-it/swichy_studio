//! Visual `LayoutGrid` line, column, and row geometry plus snap-line generation.

use anakot_core::{LayoutGrid, LayoutGridKind};
use anakot_vector::{sanitize_dim, sanitize_f64};

const MAX_GRID_ITEMS_PER_AXIS: usize = 512;
const SNAP_DEDUP_EPS: f64 = 1e-4;

/// Axis-aligned shaded band rectangle for `Columns` and `Rows` layout grids.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridBandRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Generated visual overlay geometry for a single [`LayoutGrid`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayoutGridGeometry {
    pub vertical_lines: Vec<f64>,
    pub horizontal_lines: Vec<f64>,
    pub bands: Vec<GridBandRect>,
}

/// Aggregated, sorted, deduplicated snap coordinates derived from visible layout grids.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridSnapLines {
    pub vertical: Vec<f64>,
    pub horizontal: Vec<f64>,
}

/// Compute visual lines and shaded column/row bands for a single [`LayoutGrid`]
/// inside a frame of size `(width, height)`.
pub fn layout_grid_geometry(grid: &LayoutGrid, width: f64, height: f64) -> LayoutGridGeometry {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    if !grid.visible || w <= 0.0 || h <= 0.0 {
        return LayoutGridGeometry::default();
    }

    let size = sanitize_f64(grid.size, 8.0, 1.0, 2000.0);
    let gutter = sanitize_dim(grid.gutter);
    let margin = sanitize_dim(grid.margin);
    let offset = sanitize_f64(grid.offset, 0.0, -10_000.0, 10_000.0);
    let count = grid.count.min(256);

    match grid.kind {
        LayoutGridKind::Grid => {
            let vertical_lines = repeating_lines(w, size, offset);
            let horizontal_lines = repeating_lines(h, size, offset);
            LayoutGridGeometry {
                vertical_lines,
                horizontal_lines,
                bands: Vec::new(),
            }
        }
        LayoutGridKind::Columns => {
            let spans = track_spans(w, size, count, gutter, margin, offset);
            let mut vertical_lines = Vec::with_capacity(spans.len() * 2);
            let mut bands = Vec::with_capacity(spans.len());
            for (start, band_w) in spans {
                vertical_lines.push(start);
                vertical_lines.push(start + band_w);
                bands.push(GridBandRect {
                    x: start,
                    y: 0.0,
                    width: band_w,
                    height: h,
                });
            }
            LayoutGridGeometry {
                vertical_lines,
                horizontal_lines: Vec::new(),
                bands,
            }
        }
        LayoutGridKind::Rows => {
            let spans = track_spans(h, size, count, gutter, margin, offset);
            let mut horizontal_lines = Vec::with_capacity(spans.len() * 2);
            let mut bands = Vec::with_capacity(spans.len());
            for (start, band_h) in spans {
                horizontal_lines.push(start);
                horizontal_lines.push(start + band_h);
                bands.push(GridBandRect {
                    x: 0.0,
                    y: start,
                    width: w,
                    height: band_h,
                });
            }
            LayoutGridGeometry {
                vertical_lines: Vec::new(),
                horizontal_lines,
                bands,
            }
        }
    }
}

/// Compute sorted, deduplicated vertical and horizontal snap coordinates across
/// all visible layout grids attached to a container of size `(width, height)`.
pub fn grid_snap_lines(grids: &[LayoutGrid], width: f64, height: f64) -> GridSnapLines {
    let mut vertical = Vec::new();
    let mut horizontal = Vec::new();
    for grid in grids {
        if !grid.visible {
            continue;
        }
        let geom = layout_grid_geometry(grid, width, height);
        vertical.extend(geom.vertical_lines);
        horizontal.extend(geom.horizontal_lines);
    }
    dedup_sorted(&mut vertical);
    dedup_sorted(&mut horizontal);
    GridSnapLines {
        vertical,
        horizontal,
    }
}

fn repeating_lines(extent: f64, step: f64, offset: f64) -> Vec<f64> {
    let mut lines = Vec::new();
    let rem = offset.rem_euclid(step);
    let mut pos = if rem.abs() <= 1e-9 { 0.0 } else { rem };
    while pos <= extent + 1e-6 && lines.len() < MAX_GRID_ITEMS_PER_AXIS {
        lines.push(pos.min(extent));
        pos += step;
    }
    lines
}

fn track_spans(
    extent: f64,
    size: f64,
    count: u32,
    gutter: f64,
    margin: f64,
    offset: f64,
) -> Vec<(f64, f64)> {
    let mut spans = Vec::new();
    if count > 0 {
        let n = count as usize;
        let total_gutter = gutter * (n.saturating_sub(1) as f64);
        let usable = (extent - 2.0 * margin - total_gutter).max(0.0);
        let track_size = usable / (n as f64);
        let mut cursor = margin + offset;
        for _ in 0..n {
            spans.push((cursor, track_size));
            cursor += track_size + gutter;
        }
    } else {
        let step = (size + gutter).max(1.0);
        let mut cursor = if offset != 0.0 { offset } else { margin };
        while cursor < 0.0 && cursor + size <= 0.0 {
            cursor += step;
        }
        while cursor < extent && spans.len() < MAX_GRID_ITEMS_PER_AXIS {
            spans.push((cursor, size));
            cursor += step;
        }
    }
    spans
}

fn dedup_sorted(values: &mut Vec<f64>) {
    values.sort_by(f64::total_cmp);
    values.dedup_by(|a, b| (*a - *b).abs() <= SNAP_DEDUP_EPS);
}
