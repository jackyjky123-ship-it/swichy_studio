//! Stage snapping engine: pixel grid, stage center/thirds/safe-area guides,
//! sibling edge/center alignment, equal-spacing detection, visual
//! `LayoutGrid` snap lines (via `anakot-layout`), and dimension/angle pills.

use anakot_core::LayoutGrid;
use anakot_layout::grid_snap_lines;
use anakot_vector::{sanitize_coord, sanitize_dim, sanitize_f64};

/// Axis direction of a visual snap guide line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapOrientation {
    Vertical,
    Horizontal,
}

/// Visual classification allowing the overlay renderer to color guides clearly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapGuideKind {
    #[allow(dead_code)]
    PixelGrid,
    StageCenter,
    StageThirds,
    SafeArea,
    SiblingEdge,
    SiblingCenter,
    EqualSpacing,
    LayoutGrid,
}

/// A rendered snap alignment line in stage coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapGuide {
    pub orientation: SnapOrientation,
    pub position: f64,
    pub span: [f64; 2],
    pub kind: SnapGuideKind,
}

/// Compact pill readout drawn near a dragged/resized/rotated object.
#[derive(Debug, Clone, PartialEq)]
pub struct DimensionPill {
    pub position: [f64; 2],
    pub text: String,
}

/// Scene geometry and toggle configuration fed into snapping calculations.
#[derive(Debug, Clone)]
pub struct SnapContext {
    pub stage_width: f64,
    pub stage_height: f64,
    pub threshold: f64,
    pub snap_pixel_grid: bool,
    pub show_thirds: bool,
    pub show_safe_area: bool,
    /// Sibling bounding rectangles `[x, y, width, height]` in stage coordinates.
    pub sibling_rects: Vec<[f64; 4]>,
    pub layout_grids: Vec<LayoutGrid>,
}

impl Default for SnapContext {
    fn default() -> Self {
        Self {
            stage_width: 1920.0,
            stage_height: 1080.0,
            threshold: 6.0,
            snap_pixel_grid: true,
            show_thirds: true,
            show_safe_area: true,
            sibling_rects: Vec::new(),
            layout_grids: Vec::new(),
        }
    }
}

/// Output of snapping a moving/drawn rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapOutcome {
    pub rect: [f64; 4],
    pub guides: Vec<SnapGuide>,
    pub spacing_gap: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct AxisCandidate {
    delta: f64,
    guide: SnapGuide,
}

/// Snap a rectangle `[x, y, width, height]` against stage guides, siblings,
/// equal-spacing intervals, `LayoutGrid` snap lines, and optional pixel grid.
pub fn snap_rect(rect: [f64; 4], ctx: &SnapContext) -> SnapOutcome {
    let mut x = sanitize_coord(rect[0]);
    let mut y = sanitize_coord(rect[1]);
    let w = sanitize_dim(rect[2]);
    let h = sanitize_dim(rect[3]);
    let sw = sanitize_dim(ctx.stage_width).max(1.0);
    let sh = sanitize_dim(ctx.stage_height).max(1.0);
    let thresh = sanitize_f64(ctx.threshold, 6.0, 0.0, 64.0);

    let mut v_targets: Vec<(f64, [f64; 2], SnapGuideKind)> = vec![
        (0.0, [0.0, sh], SnapGuideKind::SafeArea),
        (sw * 0.5, [0.0, sh], SnapGuideKind::StageCenter),
        (sw, [0.0, sh], SnapGuideKind::SafeArea),
    ];
    let mut h_targets: Vec<(f64, [f64; 2], SnapGuideKind)> = vec![
        (0.0, [0.0, sw], SnapGuideKind::SafeArea),
        (sh * 0.5, [0.0, sw], SnapGuideKind::StageCenter),
        (sh, [0.0, sw], SnapGuideKind::SafeArea),
    ];

    if ctx.show_thirds {
        v_targets.push((sw / 3.0, [0.0, sh], SnapGuideKind::StageThirds));
        v_targets.push((sw * 2.0 / 3.0, [0.0, sh], SnapGuideKind::StageThirds));
        h_targets.push((sh / 3.0, [0.0, sw], SnapGuideKind::StageThirds));
        h_targets.push((sh * 2.0 / 3.0, [0.0, sw], SnapGuideKind::StageThirds));
    }
    if ctx.show_safe_area {
        v_targets.push((sw * 0.05, [0.0, sh], SnapGuideKind::SafeArea));
        v_targets.push((sw * 0.95, [0.0, sh], SnapGuideKind::SafeArea));
        h_targets.push((sh * 0.05, [0.0, sw], SnapGuideKind::SafeArea));
        h_targets.push((sh * 0.95, [0.0, sw], SnapGuideKind::SafeArea));
    }

    for sr in &ctx.sibling_rects {
        let sx0 = sanitize_coord(sr[0]);
        let sy0 = sanitize_coord(sr[1]);
        let sw0 = sanitize_dim(sr[2]);
        let sh0 = sanitize_dim(sr[3]);
        let sy_span = [sy0.min(y), (sy0 + sh0).max(y + h)];
        let sx_span = [sx0.min(x), (sx0 + sw0).max(x + w)];
        v_targets.push((sx0, sy_span, SnapGuideKind::SiblingEdge));
        v_targets.push((sx0 + sw0 * 0.5, sy_span, SnapGuideKind::SiblingCenter));
        v_targets.push((sx0 + sw0, sy_span, SnapGuideKind::SiblingEdge));
        h_targets.push((sy0, sx_span, SnapGuideKind::SiblingEdge));
        h_targets.push((sy0 + sh0 * 0.5, sx_span, SnapGuideKind::SiblingCenter));
        h_targets.push((sy0 + sh0, sx_span, SnapGuideKind::SiblingEdge));
    }

    if !ctx.layout_grids.is_empty() {
        let grid_lines = grid_snap_lines(&ctx.layout_grids, sw, sh);
        for gx in grid_lines.vertical {
            v_targets.push((gx, [0.0, sh], SnapGuideKind::LayoutGrid));
        }
        for gy in grid_lines.horizontal {
            h_targets.push((gy, [0.0, sw], SnapGuideKind::LayoutGrid));
        }
    }

    let x_anchors = [x, x + w * 0.5, x + w];
    let y_anchors = [y, y + h * 0.5, y + h];

    let mut best_x = find_best_axis_snap(&x_anchors, &v_targets, SnapOrientation::Vertical, thresh);
    let best_y = find_best_axis_snap(&y_anchors, &h_targets, SnapOrientation::Horizontal, thresh);

    // Equal horizontal spacing snap between two neighboring siblings.
    let mut spacing_gap = None;
    if best_x.is_none() && ctx.sibling_rects.len() >= 2 {
        if let Some((cand, gap)) = find_equal_spacing_x(x, y, w, h, &ctx.sibling_rects, thresh) {
            best_x = Some(cand);
            spacing_gap = Some(gap);
        }
    }

    let mut guides = Vec::new();
    if let Some(cx) = best_x {
        x += cx.delta;
        guides.push(cx.guide);
    } else if ctx.snap_pixel_grid {
        x = x.round();
    }

    if let Some(cy) = best_y {
        y += cy.delta;
        guides.push(cy.guide);
    } else if ctx.snap_pixel_grid {
        y = y.round();
    }

    SnapOutcome {
        rect: [x, y, w, h],
        guides,
        spacing_gap,
    }
}

/// Snap a single stage point `[x, y]` against stage, sibling, and layout-grid lines.
#[allow(dead_code)]
pub fn snap_point(pt: [f64; 2], ctx: &SnapContext) -> ([f64; 2], Vec<SnapGuide>) {
    let outcome = snap_rect([pt[0], pt[1], 0.0, 0.0], ctx);
    ([outcome.rect[0], outcome.rect[1]], outcome.guides)
}

fn find_best_axis_snap(
    anchors: &[f64; 3],
    targets: &[(f64, [f64; 2], SnapGuideKind)],
    orientation: SnapOrientation,
    threshold: f64,
) -> Option<AxisCandidate> {
    let mut best: Option<AxisCandidate> = None;
    for &anchor in anchors {
        for &(target, span, kind) in targets {
            let delta = target - anchor;
            let dist = delta.abs();
            if dist <= threshold && best.map(|b| dist < b.delta.abs()).unwrap_or(true) {
                best = Some(AxisCandidate {
                    delta,
                    guide: SnapGuide {
                        orientation,
                        position: target,
                        span,
                        kind,
                    },
                });
            }
        }
    }
    best
}

fn find_equal_spacing_x(
    x: f64,
    y: f64,
    _w: f64,
    h: f64,
    siblings: &[[f64; 4]],
    threshold: f64,
) -> Option<(AxisCandidate, f64)> {
    let mut ordered: Vec<[f64; 4]> = siblings.to_vec();
    ordered.sort_by(|a, b| a[0].total_cmp(&b[0]));
    for pair in ordered.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let gap = b[0] - (a[0] + a[2]);
        if gap <= 1.0 {
            continue;
        }
        let target_x = b[0] + b[2] + gap;
        let delta = target_x - x;
        if delta.abs() <= threshold {
            return Some((
                AxisCandidate {
                    delta,
                    guide: SnapGuide {
                        orientation: SnapOrientation::Vertical,
                        position: target_x,
                        span: [y.min(b[1]), (y + h).max(b[1] + b[3])],
                        kind: SnapGuideKind::EqualSpacing,
                    },
                },
                gap,
            ));
        }
    }
    None
}

pub fn format_size_pill(width: f64, height: f64) -> String {
    format!("{} × {}", sanitize_dim(width).round() as i64, sanitize_dim(height).round() as i64)
}

pub fn format_angle_pill(deg: f64) -> String {
    format!("{:.1}°", sanitize_f64(deg, 0.0, -360.0, 360.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::LayoutGridKind;

    #[test]
    fn snaps_to_stage_center_siblings_equal_spacing_and_layout_grid() {
        let mut ctx = SnapContext {
            stage_width: 1000.0,
            stage_height: 600.0,
            threshold: 8.0,
            ..SnapContext::default()
        };
        let centered = snap_rect([454.0, 200.0, 100.0, 80.0], &ctx);
        assert!((centered.rect[0] - 450.0).abs() < 1e-6);
        assert!(centered
            .guides
            .iter()
            .any(|g| g.kind == SnapGuideKind::StageCenter));

        // Equal spacing: A=[0..50], B=[70..120] (gap 20), candidate near 140 snaps to 140.
        ctx.sibling_rects = vec![[0.0, 10.0, 50.0, 40.0], [70.0, 10.0, 50.0, 40.0]];
        let eq = snap_rect([143.0, 10.0, 50.0, 40.0], &ctx);
        assert!((eq.rect[0] - 140.0).abs() < 1e-6);
        assert_eq!(eq.spacing_gap, Some(20.0));

        // LayoutGrid snap lines.
        ctx.sibling_rects.clear();
        ctx.layout_grids = vec![LayoutGrid {
            visible: true,
            kind: LayoutGridKind::Columns,
            color: anakot_vector::Color::from_rgba8(255, 0, 80, 64),
            size: 100.0,
            count: 4,
            gutter: 20.0,
            margin: 40.0,
            offset: 0.0,
        }];
        let gridded = snap_rect([44.0, 120.0, 60.0, 60.0], &ctx);
        assert!((gridded.rect[0] - 40.0).abs() < 1e-6);
        assert!(gridded
            .guides
            .iter()
            .any(|g| g.kind == SnapGuideKind::LayoutGrid));
    }
}
