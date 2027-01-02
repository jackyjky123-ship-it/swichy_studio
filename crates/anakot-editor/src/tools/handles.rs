//! Stage selection handles: 8 resize handles, 4 corner rotate zones, and
//! parametric handles (4 corner radii, ellipse arc/inner ratio, star ratio/count,
//! gradient start/end/width) with Shift (constrain / 15° snap) and Alt (from center).

use crate::tools::ToolCursor;
use anakot_core::{NodeKind, VectorNode};
use anakot_vector::{sanitize_coord, sanitize_dim, sanitize_f64, CornerRadii, NodeTransform, PaintKind, Point};
use serde_json::{json, Value};
use std::f64::consts::TAU;

/// Eight resize anchors around a node's local bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResizeHandle {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

impl ResizeHandle {
    pub const ALL: [Self; 8] = [
        Self::Nw,
        Self::N,
        Self::Ne,
        Self::E,
        Self::Se,
        Self::S,
        Self::Sw,
        Self::W,
    ];

    pub fn normalized_pos(self) -> [f64; 2] {
        match self {
            Self::Nw => [0.0, 0.0],
            Self::N => [0.5, 0.0],
            Self::Ne => [1.0, 0.0],
            Self::E => [1.0, 0.5],
            Self::Se => [1.0, 1.0],
            Self::S => [0.5, 1.0],
            Self::Sw => [0.0, 1.0],
            Self::W => [0.0, 0.5],
        }
    }

    pub fn cursor(self) -> ToolCursor {
        match self {
            Self::N | Self::S => ToolCursor::RowResize,
            Self::E | Self::W => ToolCursor::ColResize,
            Self::Nw | Self::Se => ToolCursor::NwseResize,
            Self::Ne | Self::Sw => ToolCursor::NeswResize,
        }
    }
}

/// Four exterior corner zones initiating free rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RotateCorner {
    Nw,
    Ne,
    Se,
    Sw,
}

/// Parametric on-canvas drag handles exposed for primitives and gradients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParametricHandleKind {
    CornerRadiusTl,
    CornerRadiusTr,
    CornerRadiusBr,
    CornerRadiusBl,
    EllipseArcStart,
    EllipseArcSweep,
    EllipseInnerRatio,
    StarInnerRatio,
    StarPoints,
    GradientStart,
    GradientEnd,
    GradientWidth,
}

/// Concrete stage-space handle position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandlePoint {
    pub pos: [f64; 2],
    pub hit: HandleHit,
}

/// Result of hit-testing stage handles against a pointer coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HandleHit {
    #[default]
    None,
    Resize(ResizeHandle),
    Rotate(RotateCorner),
    Parametric(ParametricHandleKind),
}

impl HandleHit {
    pub fn cursor(self) -> ToolCursor {
        match self {
            Self::None => ToolCursor::Default,
            Self::Resize(h) => h.cursor(),
            Self::Rotate(_) => ToolCursor::Grab,
            Self::Parametric(_) => ToolCursor::Move,
        }
    }
}

/// Compute all stage-space resize, rotate, and parametric handles for `node`.
pub fn node_handles(node: &VectorNode) -> Vec<HandlePoint> {
    let w = sanitize_dim(node.transform.width);
    let h = sanitize_dim(node.transform.height);
    let aff = node.transform.to_affine();
    let to_stage = |lx: f64, ly: f64| -> [f64; 2] {
        let p = aff * Point::new(lx, ly);
        [p.x, p.y]
    };

    let mut out = Vec::with_capacity(20);

    // 8 resize handles.
    for rh in ResizeHandle::ALL {
        let [u, v] = rh.normalized_pos();
        out.push(HandlePoint {
            pos: to_stage(u * w, v * h),
            hit: HandleHit::Resize(rh),
        });
    }

    // 4 exterior corner rotate zones (18px diagonally outside box corners).
    let rot_pad = 18.0;
    for (rc, lx, ly) in [
        (RotateCorner::Nw, -rot_pad, -rot_pad),
        (RotateCorner::Ne, w + rot_pad, -rot_pad),
        (RotateCorner::Se, w + rot_pad, h + rot_pad),
        (RotateCorner::Sw, -rot_pad, h + rot_pad),
    ] {
        out.push(HandlePoint {
            pos: to_stage(lx, ly),
            hit: HandleHit::Rotate(rc),
        });
    }

    // Parametric handles.
    match &node.kind {
        NodeKind::Rect { corners } | NodeKind::Frame { corners } if w >= 24.0 && h >= 24.0 => {
            let r = corners.radii.clamped_to_box(w, h);
            let min_off = 10.0_f64.min(w.min(h) * 0.25);
            out.push(HandlePoint {
                pos: to_stage(r.tl.max(min_off), r.tl.max(min_off)),
                hit: HandleHit::Parametric(ParametricHandleKind::CornerRadiusTl),
            });
            out.push(HandlePoint {
                pos: to_stage(w - r.tr.max(min_off), r.tr.max(min_off)),
                hit: HandleHit::Parametric(ParametricHandleKind::CornerRadiusTr),
            });
            out.push(HandlePoint {
                pos: to_stage(w - r.br.max(min_off), h - r.br.max(min_off)),
                hit: HandleHit::Parametric(ParametricHandleKind::CornerRadiusBr),
            });
            out.push(HandlePoint {
                pos: to_stage(r.bl.max(min_off), h - r.bl.max(min_off)),
                hit: HandleHit::Parametric(ParametricHandleKind::CornerRadiusBl),
            });
        }
        NodeKind::Ellipse {
            arc_start_deg,
            arc_sweep_deg,
            inner_radius_ratio,
        } if w >= 20.0 && h >= 20.0 => {
            let cx = w * 0.5;
            let cy = h * 0.5;
            let a0 = arc_start_deg.to_radians();
            let a1 = (arc_start_deg + arc_sweep_deg).to_radians();
            out.push(HandlePoint {
                pos: to_stage(cx + cx * 0.85 * a0.cos(), cy + cy * 0.85 * a0.sin()),
                hit: HandleHit::Parametric(ParametricHandleKind::EllipseArcStart),
            });
            out.push(HandlePoint {
                pos: to_stage(cx + cx * 0.85 * a1.cos(), cy + cy * 0.85 * a1.sin()),
                hit: HandleHit::Parametric(ParametricHandleKind::EllipseArcSweep),
            });
            let ir = inner_radius_ratio.clamp(0.0, 0.99);
            let mid = (a0 + a1) * 0.5;
            out.push(HandlePoint {
                pos: to_stage(cx + cx * ir * mid.cos(), cy + cy * ir * mid.sin()),
                hit: HandleHit::Parametric(ParametricHandleKind::EllipseInnerRatio),
            });
        }
        NodeKind::Star {
            points,
            inner_radius_ratio,
            ..
        } if w >= 20.0 && h >= 20.0 => {
            let cx = w * 0.5;
            let cy = h * 0.5;
            let n = (*points).clamp(3, 128) as f64;
            let valley_a = -std::f64::consts::FRAC_PI_2 + TAU / (n * 2.0);
            let ir = inner_radius_ratio.clamp(0.01, 0.99);
            out.push(HandlePoint {
                pos: to_stage(cx + cx * ir * valley_a.cos(), cy + cy * ir * valley_a.sin()),
                hit: HandleHit::Parametric(ParametricHandleKind::StarInnerRatio),
            });
            let tip_a = -std::f64::consts::FRAC_PI_2 + TAU / n;
            out.push(HandlePoint {
                pos: to_stage(cx + cx * tip_a.cos(), cy + cy * tip_a.sin()),
                hit: HandleHit::Parametric(ParametricHandleKind::StarPoints),
            });
        }
        _ => {}
    }

    // Gradient stop/angle handles from the first visible gradient fill.
    if let Some(PaintKind::Gradient(grad)) = node
        .fills
        .iter()
        .find(|f| f.visible && matches!(f.kind, PaintKind::Gradient(_)))
        .map(|f| &f.kind)
    {
        out.push(HandlePoint {
            pos: to_stage(grad.handles.start[0] * w, grad.handles.start[1] * h),
            hit: HandleHit::Parametric(ParametricHandleKind::GradientStart),
        });
        out.push(HandlePoint {
            pos: to_stage(grad.handles.end[0] * w, grad.handles.end[1] * h),
            hit: HandleHit::Parametric(ParametricHandleKind::GradientEnd),
        });
        out.push(HandlePoint {
            pos: to_stage(grad.handles.width[0] * w, grad.handles.width[1] * h),
            hit: HandleHit::Parametric(ParametricHandleKind::GradientWidth),
        });
    }

    out
}

/// Hit-test resize, parametric, and corner rotate handles in priority order.
pub fn hit_test_handles(node: &VectorNode, stage_pt: [f64; 2], hit_radius: f64) -> HandleHit {
    let r = sanitize_f64(hit_radius, 8.0, 1.0, 64.0);
    let r2 = r * r;
    let handles = node_handles(node);

    // Prioritize resize & parametric handles over exterior rotate zones.
    let mut best: Option<(f64, HandleHit)> = None;
    for hp in handles {
        if matches!(hp.hit, HandleHit::Rotate(_)) {
            continue;
        }
        let dx = stage_pt[0] - hp.pos[0];
        let dy = stage_pt[1] - hp.pos[1];
        let d2 = dx * dx + dy * dy;
        if d2 <= r2 && best.map(|(bd, _)| d2 < bd).unwrap_or(true) {
            best = Some((d2, hp.hit));
        }
    }
    if let Some((_, hit)) = best {
        return hit;
    }

    for hp in node_handles(node) {
        if !matches!(hp.hit, HandleHit::Rotate(_)) {
            continue;
        }
        let dx = stage_pt[0] - hp.pos[0];
        let dy = stage_pt[1] - hp.pos[1];
        if dx * dx + dy * dy <= (r * 1.4).powi(2) {
            return hp.hit;
        }
    }
    HandleHit::None
}

/// Compute a resized [`NodeTransform`] from a drag delta in parent coordinates.
///
/// Supports `shift_constrain` (lock initial aspect ratio) and `alt_from_center`
/// (symmetric expansion around box center). Guarantees finite dimensions >= 1.0.
pub fn apply_resize_drag(
    initial: &NodeTransform,
    handle: ResizeHandle,
    delta: [f64; 2],
    shift_constrain: bool,
    alt_from_center: bool,
) -> NodeTransform {
    let dx = sanitize_coord(delta[0]);
    let dy = sanitize_coord(delta[1]);
    let iw = sanitize_dim(initial.width).max(1.0);
    let ih = sanitize_dim(initial.height).max(1.0);
    let aspect = iw / ih;
    let mult = if alt_from_center { 2.0 } else { 1.0 };

    let mut x = sanitize_coord(initial.x);
    let mut y = sanitize_coord(initial.y);
    let mut w = iw;
    let mut h = ih;

    match handle {
        ResizeHandle::E => w += dx * mult,
        ResizeHandle::W => {
            w -= dx * mult;
            if !alt_from_center {
                x += dx;
            }
        }
        ResizeHandle::S => h += dy * mult,
        ResizeHandle::N => {
            h -= dy * mult;
            if !alt_from_center {
                y += dy;
            }
        }
        ResizeHandle::Se => {
            w += dx * mult;
            h += dy * mult;
        }
        ResizeHandle::Sw => {
            w -= dx * mult;
            h += dy * mult;
            if !alt_from_center {
                x += dx;
            }
        }
        ResizeHandle::Ne => {
            w += dx * mult;
            h -= dy * mult;
            if !alt_from_center {
                y += dy;
            }
        }
        ResizeHandle::Nw => {
            w -= dx * mult;
            h -= dy * mult;
            if !alt_from_center {
                x += dx;
                y += dy;
            }
        }
    }

    w = w.max(1.0);
    h = h.max(1.0);

    if shift_constrain {
        match handle {
            ResizeHandle::E | ResizeHandle::W => h = (w / aspect).max(1.0),
            ResizeHandle::N | ResizeHandle::S => w = (h * aspect).max(1.0),
            _ => {
                if (w / iw - 1.0).abs() >= (h / ih - 1.0).abs() {
                    h = (w / aspect).max(1.0);
                } else {
                    w = (h * aspect).max(1.0);
                }
            }
        }
    }

    if alt_from_center {
        let cx = initial.x + iw * 0.5;
        let cy = initial.y + ih * 0.5;
        x = cx - w * 0.5;
        y = cy - h * 0.5;
    } else {
        if matches!(handle, ResizeHandle::W | ResizeHandle::Nw | ResizeHandle::Sw) {
            x = initial.x + (iw - w);
        }
        if matches!(handle, ResizeHandle::N | ResizeHandle::Nw | ResizeHandle::Ne) {
            y = initial.y + (ih - h);
        }
    }

    let mut out = *initial;
    out.x = x;
    out.y = y;
    out.width = w;
    out.height = h;
    out.sanitize();
    out
}

/// Compute a rotated angle in degrees around `center`, snapping to 15° steps when `shift_snap_15`.
pub fn apply_rotate_drag(
    center: [f64; 2],
    start_pt: [f64; 2],
    cur_pt: [f64; 2],
    initial_deg: f64,
    shift_snap_15: bool,
) -> f64 {
    let a0 = (start_pt[1] - center[1]).atan2(start_pt[0] - center[0]);
    let a1 = (cur_pt[1] - center[1]).atan2(cur_pt[0] - center[0]);
    if !a0.is_finite() || !a1.is_finite() {
        return initial_deg;
    }
    let mut deg = initial_deg + (a1 - a0).to_degrees();
    if shift_snap_15 {
        deg = (deg / 15.0).round() * 15.0;
    }
    let norm = deg % 360.0;
    if norm == 0.0 {
        0.0
    } else {
        norm
    }
}

/// Translate a parametric handle drag (in node-local coords) into a core command + params.
pub fn compute_parametric_drag(
    node: &VectorNode,
    handle: ParametricHandleKind,
    local_pt: [f64; 2],
) -> Option<(&'static str, Value)> {
    let w = sanitize_dim(node.transform.width).max(1.0);
    let h = sanitize_dim(node.transform.height).max(1.0);
    let lx = sanitize_coord(local_pt[0]);
    let ly = sanitize_coord(local_pt[1]);
    let max_r = (w.min(h) * 0.5).max(0.0);

    match handle {
        ParametricHandleKind::CornerRadiusTl
        | ParametricHandleKind::CornerRadiusTr
        | ParametricHandleKind::CornerRadiusBr
        | ParametricHandleKind::CornerRadiusBl => {
            let (mut radii, style, smoothing) = match &node.kind {
                NodeKind::Rect { corners } | NodeKind::Frame { corners } => {
                    (corners.radii, corners.style, corners.smoothing)
                }
                _ => (CornerRadii::ZERO, anakot_vector::CornerStyle::Round, 0.0),
            };
            match handle {
                ParametricHandleKind::CornerRadiusTl => radii.tl = lx.max(ly).clamp(0.0, max_r),
                ParametricHandleKind::CornerRadiusTr => {
                    radii.tr = (w - lx).max(ly).clamp(0.0, max_r);
                }
                ParametricHandleKind::CornerRadiusBr => {
                    radii.br = (w - lx).max(h - ly).clamp(0.0, max_r);
                }
                ParametricHandleKind::CornerRadiusBl => {
                    radii.bl = lx.max(h - ly).clamp(0.0, max_r);
                }
                _ => unreachable!(),
            }
            Some((
                "shape.set_corners",
                json!({
                    "nodeId": node.id,
                    "radii": radii,
                    "style": style,
                    "smoothing": smoothing,
                }),
            ))
        }
        ParametricHandleKind::EllipseArcStart
        | ParametricHandleKind::EllipseArcSweep
        | ParametricHandleKind::EllipseInnerRatio => {
            let NodeKind::Ellipse {
                arc_start_deg,
                arc_sweep_deg,
                inner_radius_ratio,
            } = node.kind
            else {
                return None;
            };
            let dx = (lx - w * 0.5) / (w * 0.5);
            let dy = (ly - h * 0.5) / (h * 0.5);
            let angle_deg = dy.atan2(dx).to_degrees();
            let ratio = dx.hypot(dy).clamp(0.0, 0.99);
            let (ns, nsw, nir) = match handle {
                ParametricHandleKind::EllipseArcStart => (angle_deg, arc_sweep_deg, inner_radius_ratio),
                ParametricHandleKind::EllipseArcSweep => {
                    let sweep = (angle_deg - arc_start_deg).rem_euclid(360.0);
                    (arc_start_deg, if sweep < 1.0 { 360.0 } else { sweep }, inner_radius_ratio)
                }
                ParametricHandleKind::EllipseInnerRatio => (arc_start_deg, arc_sweep_deg, ratio),
                _ => unreachable!(),
            };
            Some((
                "shape.set_ellipse_arc",
                json!({
                    "nodeId": node.id,
                    "arcStartDeg": ns,
                    "arcSweepDeg": nsw,
                    "innerRadiusRatio": nir,
                }),
            ))
        }
        ParametricHandleKind::StarInnerRatio | ParametricHandleKind::StarPoints => {
            let NodeKind::Star {
                points,
                inner_radius_ratio,
                ..
            } = node.kind
            else {
                return None;
            };
            let dx = (lx - w * 0.5) / (w * 0.5);
            let dy = (ly - h * 0.5) / (h * 0.5);
            let (np, nir) = match handle {
                ParametricHandleKind::StarInnerRatio => (points, dx.hypot(dy).clamp(0.05, 0.99)),
                ParametricHandleKind::StarPoints => {
                    let a = (dy.atan2(dx) + std::f64::consts::FRAC_PI_2).rem_euclid(TAU);
                    let est = (TAU / a.max(0.05)).round().clamp(3.0, 64.0) as u32;
                    (est, inner_radius_ratio)
                }
                _ => unreachable!(),
            };
            Some((
                "shape.set_star",
                json!({ "nodeId": node.id, "points": np, "innerRadiusRatio": nir }),
            ))
        }
        ParametricHandleKind::GradientStart
        | ParametricHandleKind::GradientEnd
        | ParametricHandleKind::GradientWidth => {
            let (idx, fill) = node
                .fills
                .iter()
                .enumerate()
                .find(|(_, f)| f.visible && matches!(f.kind, PaintKind::Gradient(_)))?;
            let mut updated = fill.clone();
            let u = (lx / w).clamp(-2.0, 3.0);
            let v = (ly / h).clamp(-2.0, 3.0);
            if let PaintKind::Gradient(ref mut g) = updated.kind {
                match handle {
                    ParametricHandleKind::GradientStart => g.handles.start = [u, v],
                    ParametricHandleKind::GradientEnd => g.handles.end = [u, v],
                    ParametricHandleKind::GradientWidth => g.handles.width = [u, v],
                    _ => unreachable!(),
                }
                g.sanitize();
            }
            Some((
                "paint.update_fill",
                json!({ "nodeId": node.id, "index": idx, "paint": updated }),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::VectorNodeId;
    use anakot_vector::Corners;

    #[test]
    fn resize_shift_aspect_alt_center_and_rotate_snap() {
        let base = NodeTransform::new(100.0, 50.0, 200.0, 100.0);
        let se = apply_resize_drag(&base, ResizeHandle::Se, [100.0, 10.0], true, false);
        assert!((se.width / se.height - 2.0).abs() < 1e-6);

        let alt = apply_resize_drag(&base, ResizeHandle::Se, [20.0, 10.0], false, true);
        let base_cx = base.x + base.width * 0.5;
        let alt_cx = alt.x + alt.width * 0.5;
        assert!((base_cx - alt_cx).abs() < 1e-6);
        assert!((alt.width - 240.0).abs() < 1e-6);

        let rot = apply_rotate_drag([0.0, 0.0], [10.0, 0.0], [10.0, 3.0], 0.0, true);
        assert!((rot % 15.0).abs() < 1e-6);
    }

    #[test]
    fn hit_test_and_parametric_drag_emit_valid_commands() {
        let mut rect = VectorNode::new(
            VectorNodeId(1),
            "Card",
            NodeKind::Rect {
                corners: Corners::default(),
            },
        );
        rect.transform = NodeTransform::new(10.0, 20.0, 100.0, 80.0);
        assert_eq!(
            hit_test_handles(&rect, [110.0, 100.0], 8.0),
            HandleHit::Resize(ResizeHandle::Se)
        );
        let (cmd, params) =
            compute_parametric_drag(&rect, ParametricHandleKind::CornerRadiusTl, [24.0, 10.0])
                .expect("corner cmd");
        assert_eq!(cmd, "shape.set_corners");
        assert_eq!(params["radii"]["tl"], 24.0);
    }
}
