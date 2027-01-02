//! Path boolean operations (via `linesweeper`), full-featured stroke
//! outlining (`Inside`/`Center`/`Outside`, dashes, joins/miter, caps &
//! arrowheads, per-side rectangle weights, variable `WidthProfile`, and
//! deterministic `DynamicStroke` wobble), and corner rounding on paths.

use crate::geom::{
    el_is_finite, emit_polyline_corner, flatten_to_subpaths, sanitize_coord, sanitize_f64,
    BezPath, Corners, PathEl, Point, Rect, Shape, Vec2,
};
use crate::stroke::{
    DynamicStroke, PerSideWeight, StrokeAlign, StrokeCap, StrokeJoin, StrokeProps, WidthProfile,
};
use crate::vector_network::WindingRule;
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::fmt;

/// Constructive solid geometry boolean operation between closed paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoolOp {
    #[default]
    Union,
    Subtract,
    Intersect,
    Exclude,
}

/// Errors produced by path boolean operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathOpError {
    EmptyInput,
    InvalidGeometry,
    BooleanFailed(String),
}

impl fmt::Display for PathOpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "path boolean operation received empty input"),
            Self::InvalidGeometry => write!(f, "path contains invalid non-finite geometry"),
            Self::BooleanFailed(msg) => write!(f, "path boolean operation failed: {msg}"),
        }
    }
}

impl std::error::Error for PathOpError {}

// ============================================================================
// Pre-sanitization & `kurbo 0.11 <-> 0.13` Conversion
// ============================================================================

/// Strip non-finite elements, clamp coordinates to `[-MAX_COORD, MAX_COORD]`,
/// drop zero-length segments, and drop orphan `MoveTo` commands.
pub fn sanitize_path(path: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut pending_move: Option<Point> = None;
    let mut cur: Option<Point> = None;
    let mut sub_start: Option<Point> = None;
    let mut has_draw = false;

    for el in path.iter() {
        if !el_is_finite(el) {
            continue;
        }
        match el {
            PathEl::MoveTo(p) => {
                pending_move = Some(Point::new(sanitize_coord(p.x), sanitize_coord(p.y)));
                has_draw = false;
            }
            PathEl::LineTo(p) => {
                let end = Point::new(sanitize_coord(p.x), sanitize_coord(p.y));
                if let Some(m) = pending_move.take() {
                    if (end - m).hypot2() <= 1e-12 {
                        pending_move = Some(m);
                        continue;
                    }
                    out.move_to(m);
                    cur = Some(m);
                    sub_start = Some(m);
                }
                let Some(start) = cur else {
                    pending_move = Some(end);
                    continue;
                };
                if (end - start).hypot2() <= 1e-12 {
                    continue;
                }
                out.line_to(end);
                cur = Some(end);
                has_draw = true;
            }
            PathEl::QuadTo(p1, p2) => {
                let c = Point::new(sanitize_coord(p1.x), sanitize_coord(p1.y));
                let end = Point::new(sanitize_coord(p2.x), sanitize_coord(p2.y));
                if let Some(m) = pending_move.take() {
                    if (end - m).hypot2() <= 1e-12 && (c - m).hypot2() <= 1e-12 {
                        pending_move = Some(m);
                        continue;
                    }
                    out.move_to(m);
                    cur = Some(m);
                    sub_start = Some(m);
                }
                let Some(start) = cur else { continue };
                if (end - start).hypot2() <= 1e-12 && (c - start).hypot2() <= 1e-12 {
                    continue;
                }
                out.quad_to(c, end);
                cur = Some(end);
                has_draw = true;
            }
            PathEl::CurveTo(p1, p2, p3) => {
                let c1 = Point::new(sanitize_coord(p1.x), sanitize_coord(p1.y));
                let c2 = Point::new(sanitize_coord(p2.x), sanitize_coord(p2.y));
                let end = Point::new(sanitize_coord(p3.x), sanitize_coord(p3.y));
                if let Some(m) = pending_move.take() {
                    if (end - m).hypot2() <= 1e-12
                        && (c1 - m).hypot2() <= 1e-12
                        && (c2 - m).hypot2() <= 1e-12
                    {
                        pending_move = Some(m);
                        continue;
                    }
                    out.move_to(m);
                    cur = Some(m);
                    sub_start = Some(m);
                }
                let Some(start) = cur else { continue };
                if (end - start).hypot2() <= 1e-12
                    && (c1 - start).hypot2() <= 1e-12
                    && (c2 - start).hypot2() <= 1e-12
                {
                    continue;
                }
                out.curve_to(c1, c2, end);
                cur = Some(end);
                has_draw = true;
            }
            PathEl::ClosePath => {
                if has_draw {
                    out.close_path();
                    cur = sub_start;
                }
                pending_move = None;
                has_draw = false;
            }
        }
    }
    out
}

/// Sanitize `path` and close every subpath so `linesweeper` receives valid closed loops.
pub fn ensure_closed_path(path: &BezPath) -> BezPath {
    let clean = sanitize_path(path);
    let mut out = BezPath::new();
    let mut has_draw = false;
    let mut sub_start: Option<Point> = None;

    for el in clean.iter() {
        match el {
            PathEl::MoveTo(p) => {
                if has_draw {
                    out.close_path();
                    has_draw = false;
                }
                out.move_to(p);
                sub_start = Some(p);
            }
            PathEl::LineTo(p) => {
                out.line_to(p);
                has_draw = true;
            }
            PathEl::QuadTo(c, p) => {
                out.quad_to(c, p);
                has_draw = true;
            }
            PathEl::CurveTo(c1, c2, p) => {
                out.curve_to(c1, c2, p);
                has_draw = true;
            }
            PathEl::ClosePath => {
                if has_draw {
                    out.close_path();
                    has_draw = false;
                }
                let _ = sub_start;
                sub_start = None;
            }
        }
    }
    if has_draw {
        out.close_path();
    }
    out
}

fn to_ls_path(path: &BezPath) -> kurbo_ls::BezPath {
    let mut out = kurbo_ls::BezPath::new();
    for el in path.iter() {
        match el {
            PathEl::MoveTo(p) => out.move_to((p.x, p.y)),
            PathEl::LineTo(p) => out.line_to((p.x, p.y)),
            PathEl::QuadTo(p1, p2) => out.quad_to((p1.x, p1.y), (p2.x, p2.y)),
            PathEl::CurveTo(p1, p2, p3) => {
                out.curve_to((p1.x, p1.y), (p2.x, p2.y), (p3.x, p3.y))
            }
            PathEl::ClosePath => out.close_path(),
        }
    }
    out
}

fn from_ls_contours(contours: &linesweeper::topology::Contours) -> BezPath {
    let mut out = BezPath::new();
    for contour in contours.contours() {
        for el in contour.path.iter() {
            match el {
                kurbo_ls::PathEl::MoveTo(p) => out.move_to((p.x, p.y)),
                kurbo_ls::PathEl::LineTo(p) => out.line_to((p.x, p.y)),
                kurbo_ls::PathEl::QuadTo(p1, p2) => out.quad_to((p1.x, p1.y), (p2.x, p2.y)),
                kurbo_ls::PathEl::CurveTo(p1, p2, p3) => {
                    out.curve_to((p1.x, p1.y), (p2.x, p2.y), (p3.x, p3.y))
                }
                kurbo_ls::PathEl::ClosePath => out.close_path(),
            }
        }
    }
    sanitize_path(&out)
}

// ============================================================================
// Boolean Operations (linesweeper)
// ============================================================================

/// Execute a boolean operation between two closed paths using `NonZero` fill semantics.
pub fn boolean_op(a: &BezPath, b: &BezPath, op: BoolOp) -> Result<BezPath, PathOpError> {
    boolean_op_with_rule(a, b, op, WindingRule::NonZero)
}

/// Execute a boolean operation between two closed paths with an explicit winding rule.
pub fn boolean_op_with_rule(
    a: &BezPath,
    b: &BezPath,
    op: BoolOp,
    winding: WindingRule,
) -> Result<BezPath, PathOpError> {
    let ca = ensure_closed_path(a);
    let cb = ensure_closed_path(b);

    let a_empty = ca.is_empty();
    let b_empty = cb.is_empty();
    if a_empty && b_empty {
        return Ok(BezPath::new());
    }
    if a_empty {
        return Ok(match op {
            BoolOp::Union | BoolOp::Exclude => cb,
            BoolOp::Subtract | BoolOp::Intersect => BezPath::new(),
        });
    }
    if b_empty {
        return Ok(match op {
            BoolOp::Union | BoolOp::Subtract | BoolOp::Exclude => ca,
            BoolOp::Intersect => BezPath::new(),
        });
    }

    let ls_a = to_ls_path(&ca);
    let ls_b = to_ls_path(&cb);
    let ls_rule = match winding {
        WindingRule::NonZero => linesweeper::FillRule::NonZero,
        WindingRule::EvenOdd => linesweeper::FillRule::EvenOdd,
    };
    let ls_op = match op {
        BoolOp::Union => linesweeper::BinaryOp::Union,
        BoolOp::Subtract => linesweeper::BinaryOp::Difference,
        BoolOp::Intersect => linesweeper::BinaryOp::Intersection,
        BoolOp::Exclude => linesweeper::BinaryOp::Xor,
    };

    let bbox = ca.bounding_box().union(cb.bounding_box());
    let max_abs = [bbox.x0, bbox.y0, bbox.x1, bbox.y1]
        .into_iter()
        .map(f64::abs)
        .fold(0.0_f64, f64::max);
    if !max_abs.is_finite() {
        return Err(PathOpError::InvalidGeometry);
    }
    let eps = (max_abs * (f64::EPSILON * 64.0)).max(1e-6);

    let result = linesweeper::binary_op_with_eps(&ls_a, &ls_b, ls_rule, ls_op, eps)
        .map_err(|err| PathOpError::BooleanFailed(err.to_string()))?;
    Ok(from_ls_contours(&result))
}

/// Fold a [`BoolOp`] left-to-right across a slice of closed paths.
pub fn boolean_op_many(paths: &[BezPath], op: BoolOp) -> Result<BezPath, PathOpError> {
    let mut iter = paths.iter();
    let Some(first) = iter.next() else {
        return Err(PathOpError::EmptyInput);
    };
    let mut acc = ensure_closed_path(first);
    for next in iter {
        acc = boolean_op(&acc, next, op)?;
    }
    Ok(acc)
}

/// Normalize a possibly self-overlapping closed path into clean non-overlapping
/// CW-outer / CCW-hole contours via `linesweeper` self-union.
fn normalize_solid_union(path: &BezPath) -> BezPath {
    let clean = ensure_closed_path(path);
    if clean.is_empty() {
        return clean;
    }
    boolean_op_with_rule(&clean, &BezPath::new(), BoolOp::Union, WindingRule::NonZero)
        .unwrap_or(clean)
}

// ============================================================================
// Stroke Outlining
// ============================================================================

/// Expand a stroked `BezPath` into a filled outline `BezPath`.
///
/// Supports:
/// - `StrokeAlign::{Inside, Center, Outside}`
/// - Dash arrays and dash offset (wrapping across closed loops)
/// - `StrokeJoin::{Miter (miter_limit), Bevel, Round}`
/// - `StrokeCap::{None, Round, Square, ArrowLines, ArrowEquilateral, ArrowTriangle, Diamond, Circle}`
/// - Per-side rectangle border weights (`props.per_side`)
/// - Variable width profiles (`props.width_profile`)
/// - Deterministic procedural wobble (`props.dynamic_stroke`)
pub fn outline_stroke(path: &BezPath, props: &StrokeProps, closed: bool) -> BezPath {
    let mut p = props.clone();
    p.sanitize();

    let clean = sanitize_path(path);
    if clean.is_empty() {
        return BezPath::new();
    }

    // Per-side rectangle weights fast path for closed 4-corner axis-aligned rects.
    if let Some(ps) = p.per_side {
        if let Some(rect) = detect_axis_aligned_rect(&clean) {
            return outline_rect_per_side(rect, ps, p.align);
        }
    }

    let weight = p.weight;
    if weight <= 1e-6 {
        return BezPath::new();
    }

    let clip_align = closed && p.align != StrokeAlign::Center;
    let eff_weight = if clip_align { weight * 2.0 } else { weight };
    let half_w = eff_weight * 0.5;

    let tol = (weight * 0.04).clamp(0.05, 0.5);
    let mut subpaths = flatten_to_subpaths(&clean, tol);
    if subpaths.is_empty() {
        return BezPath::new();
    }

    // Honor explicit `closed` hint when input subpath didn't end with ClosePath.
    for (_, is_closed) in &mut subpaths {
        if closed {
            *is_closed = true;
        }
    }

    let mut raw_outline = BezPath::new();
    let has_dashes = p.dashes.iter().any(|&d| d > 1e-6);

    for (sub_idx, (mut pts, is_closed)) in subpaths.into_iter().enumerate() {
        if pts.len() < 2 {
            continue;
        }
        if let Some(ds) = p.dynamic_stroke {
            if ds.amplitude > 1e-6 && ds.frequency > 1e-6 {
                pts = apply_dynamic_wobble(&pts, is_closed, ds, sub_idx as u64);
            }
        }

        let intervals = if has_dashes {
            apply_dashes(&pts, is_closed, &p.dashes, p.dash_offset)
        } else {
            vec![(pts, is_closed)]
        };

        for (seg_pts, seg_closed) in intervals {
            if seg_pts.len() < 2 {
                continue;
            }
            let seg_len = polyline_length(&seg_pts, seg_closed);
            if seg_len <= 1e-6 {
                continue;
            }
            let piece = build_stroked_polyline(
                &seg_pts,
                seg_closed,
                half_w,
                &p,
                seg_len,
            );
            raw_outline.extend(piece.elements().iter().copied());
        }
    }

    let raw_outline = sanitize_path(&raw_outline);
    if raw_outline.is_empty() {
        return raw_outline;
    }

    if !clip_align {
        return raw_outline;
    }

    let solid_stroke = normalize_solid_union(&raw_outline);
    let shape_closed = ensure_closed_path(&clean);
    let op = match p.align {
        StrokeAlign::Inside => BoolOp::Intersect,
        StrokeAlign::Outside => BoolOp::Subtract,
        StrokeAlign::Center => unreachable!(),
    };
    boolean_op(&solid_stroke, &shape_closed, op).unwrap_or(solid_stroke)
}

fn detect_axis_aligned_rect(path: &BezPath) -> Option<Rect> {
    let subs = flatten_to_subpaths(path, 0.05);
    if subs.len() != 1 {
        return None;
    }
    let (pts, is_closed) = &subs[0];
    if !is_closed || pts.len() != 4 {
        return None;
    }
    let bb = path.bounding_box();
    let eps = 1e-3 * bb.width().max(bb.height()).max(1.0);
    for p in pts {
        let on_x = (p.x - bb.x0).abs() <= eps || (p.x - bb.x1).abs() <= eps;
        let on_y = (p.y - bb.y0).abs() <= eps || (p.y - bb.y1).abs() <= eps;
        if !(on_x && on_y) {
            return None;
        }
    }
    if bb.width() > 1e-6 && bb.height() > 1e-6 {
        Some(bb)
    } else {
        None
    }
}

fn outline_rect_per_side(rect: Rect, ps: PerSideWeight, align: StrokeAlign) -> BezPath {
    let (ot, or, ob, ol, it, ir, ib, il) = match align {
        StrokeAlign::Inside => (0.0, 0.0, 0.0, 0.0, ps.top, ps.right, ps.bottom, ps.left),
        StrokeAlign::Outside => (ps.top, ps.right, ps.bottom, ps.left, 0.0, 0.0, 0.0, 0.0),
        StrokeAlign::Center => (
            ps.top * 0.5,
            ps.right * 0.5,
            ps.bottom * 0.5,
            ps.left * 0.5,
            ps.top * 0.5,
            ps.right * 0.5,
            ps.bottom * 0.5,
            ps.left * 0.5,
        ),
    };

    if ps.top <= 1e-6 && ps.right <= 1e-6 && ps.bottom <= 1e-6 && ps.left <= 1e-6 {
        return BezPath::new();
    }

    let ox0 = rect.x0 - ol;
    let oy0 = rect.y0 - ot;
    let ox1 = rect.x1 + or;
    let oy1 = rect.y1 + ob;

    let mut path = BezPath::new();
    // Outer contour CW in y-down.
    path.move_to((ox0, oy0));
    path.line_to((ox1, oy0));
    path.line_to((ox1, oy1));
    path.line_to((ox0, oy1));
    path.close_path();

    let ix0 = (rect.x0 + il).min(rect.x1);
    let iy0 = (rect.y0 + it).min(rect.y1);
    let ix1 = (rect.x1 - ir).max(rect.x0);
    let iy1 = (rect.y1 - ib).max(rect.y0);
    if ix1 > ix0 + 1e-6 && iy1 > iy0 + 1e-6 {
        // Inner contour CCW in y-down cuts the hollow center.
        path.move_to((ix0, iy0));
        path.line_to((ix0, iy1));
        path.line_to((ix1, iy1));
        path.line_to((ix1, iy0));
        path.close_path();
    }
    path
}

fn polyline_length(pts: &[Point], closed: bool) -> f64 {
    let mut len = 0.0_f64;
    for pair in pts.windows(2) {
        len += (pair[1] - pair[0]).hypot();
    }
    if closed && pts.len() >= 2 {
        len += (pts[0] - pts[pts.len() - 1]).hypot();
    }
    len
}

fn sample_width_profile(profile: Option<&WidthProfile>, t: f64) -> f64 {
    let Some(wp) = profile else {
        return 1.0;
    };
    if wp.stops.is_empty() {
        return 1.0;
    }
    let u = sanitize_f64(t, 0.0, 0.0, 1.0);
    if wp.stops.len() == 1 || u <= wp.stops[0].t {
        return wp.stops[0].width_ratio.max(0.0);
    }
    for pair in wp.stops.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if u <= b.t {
            let span = (b.t - a.t).max(1e-9);
            let frac = ((u - a.t) / span).clamp(0.0, 1.0);
            return (a.width_ratio + (b.width_ratio - a.width_ratio) * frac).max(0.0);
        }
    }
    wp.stops.last().unwrap().width_ratio.max(0.0)
}

fn apply_dynamic_wobble(
    pts: &[Point],
    closed: bool,
    ds: DynamicStroke,
    sub_seed: u64,
) -> Vec<Point> {
    let total = polyline_length(pts, closed);
    if total <= 1e-6 {
        return pts.to_vec();
    }
    // Resample to smooth wobble resolution without exploding vertex counts.
    let step = (total / (ds.frequency * 12.0).max(8.0)).clamp(1.0, total / 8.0);
    let max_samples = 1024usize;
    let step = step.max(total / (max_samples as f64));

    let seg_count = if closed { pts.len() } else { pts.len() - 1 };
    let mut out = Vec::new();
    let mut dist_acc = 0.0_f64;

    for i in 0..seg_count {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % pts.len()];
        let seg = p1 - p0;
        let slen = seg.hypot();
        if slen <= 1e-9 {
            continue;
        }
        let normal = Vec2::new(-seg.y / slen, seg.x / slen);
        let steps = (slen / step).ceil().max(1.0) as usize;
        for k in 0..steps {
            let frac = k as f64 / steps as f64;
            let base = p0.lerp(p1, frac);
            let s = dist_acc + slen * frac;
            let phase = s * ds.frequency * 0.05;
            let n = deterministic_wobble_noise(phase, ds.seed ^ sub_seed.wrapping_mul(0x9e37_79b9));
            out.push(base + normal * (n * ds.amplitude));
        }
        dist_acc += slen;
    }
    if !closed {
        if let Some(&last) = pts.last() {
            let s = dist_acc;
            let prev = pts[pts.len() - 2];
            let seg = last - prev;
            let slen = seg.hypot().max(1e-9);
            let normal = Vec2::new(-seg.y / slen, seg.x / slen);
            let phase = s * ds.frequency * 0.05;
            let n = deterministic_wobble_noise(phase, ds.seed ^ sub_seed.wrapping_mul(0x9e37_79b9));
            out.push(last + normal * (n * ds.amplitude));
        }
    }
    out
}

fn deterministic_wobble_noise(x: f64, seed: u64) -> f64 {
    let i = x.floor() as i64;
    let f = x - x.floor();
    let u = f * f * (3.0 - 2.0 * f);
    let h0 = hash_to_signed(i, seed);
    let h1 = hash_to_signed(i.wrapping_add(1), seed);
    h0 + (h1 - h0) * u
}

fn hash_to_signed(i: i64, seed: u64) -> f64 {
    let mut z = (i as u64) ^ seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    ((z as f64) / (u64::MAX as f64)) * 2.0 - 1.0
}

fn apply_dashes(
    pts: &[Point],
    closed: bool,
    dashes: &[f64],
    dash_offset: f64,
) -> Vec<(Vec<Point>, bool)> {
    let mut pattern: Vec<f64> = dashes.iter().copied().map(|d| d.max(0.0)).collect();
    if pattern.is_empty() {
        return vec![(pts.to_vec(), closed)];
    }
    if pattern.len() % 2 == 1 {
        let copy = pattern.clone();
        pattern.extend(copy);
    }
    let cycle: f64 = pattern.iter().sum();
    if cycle <= 1e-6 {
        return vec![(pts.to_vec(), closed)];
    }

    let total = polyline_length(pts, closed);
    if total <= 1e-6 {
        return Vec::new();
    }

    // Build flattened edge list with cumulative arc length.
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };
    let mut edges = Vec::with_capacity(seg_count);
    let mut acc = 0.0_f64;
    for i in 0..seg_count {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % pts.len()];
        let l = (p1 - p0).hypot();
        if l > 1e-9 {
            edges.push((acc, acc + l, p0, p1));
            acc += l;
        }
    }
    if edges.is_empty() {
        return Vec::new();
    }

    let mut phase = dash_offset.rem_euclid(cycle);
    let mut pat_idx = 0usize;
    while phase >= pattern[pat_idx] && pattern[pat_idx] >= 0.0 {
        phase -= pattern[pat_idx];
        pat_idx = (pat_idx + 1) % pattern.len();
    }

    let mut pos = 0.0_f64;
    let mut out = Vec::new();
    let max_dashes = 4096usize;
    while pos < acc - 1e-9 && out.len() < max_dashes {
        let rem = (pattern[pat_idx] - phase).max(0.0);
        phase = 0.0;
        let is_on = pat_idx.is_multiple_of(2);
        let end_pos = (pos + rem).min(acc);
        if is_on && end_pos - pos > 1e-6 {
            let sub = slice_edges(&edges, pos, end_pos);
            if sub.len() >= 2 {
                out.push((sub, false));
            }
        }
        pos = if rem <= 1e-9 { end_pos + 1e-9 } else { end_pos };
        pat_idx = (pat_idx + 1) % pattern.len();
    }
    out
}

fn slice_edges(edges: &[(f64, f64, Point, Point)], start_s: f64, end_s: f64) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for &(s0, s1, p0, p1) in edges {
        if s1 < start_s - 1e-9 {
            continue;
        }
        if s0 > end_s + 1e-9 {
            break;
        }
        let len = (s1 - s0).max(1e-9);
        let a = start_s.max(s0);
        let b = end_s.min(s1);
        if b < a - 1e-9 {
            continue;
        }
        let pa = p0.lerp(p1, ((a - s0) / len).clamp(0.0, 1.0));
        let pb = p0.lerp(p1, ((b - s0) / len).clamp(0.0, 1.0));
        if out
            .last()
            .map(|&last| (last - pa).hypot2() > 1e-12)
            .unwrap_or(true)
        {
            out.push(pa);
        }
        if (*out.last().unwrap() - pb).hypot2() > 1e-12 {
            out.push(pb);
        }
    }
    out
}

fn build_stroked_polyline(
    pts: &[Point],
    closed: bool,
    base_half_w: f64,
    props: &StrokeProps,
    total_len: f64,
) -> BezPath {
    let mut path = BezPath::new();
    let wp = props.width_profile.as_ref();
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };

    // Build segment arc-length offsets and unit directions.
    let mut segs: Vec<(Point, Point, Vec2, Vec2, f64, f64)> = Vec::with_capacity(seg_count);
    let mut acc = 0.0_f64;
    for i in 0..seg_count {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % pts.len()];
        let d = p1 - p0;
        let len = d.hypot();
        if len <= 1e-9 {
            continue;
        }
        let dir = d / len;
        let nrm = Vec2::new(-dir.y, dir.x);
        segs.push((p0, p1, dir, nrm, acc, acc + len));
        acc += len;
    }
    if segs.is_empty() {
        return path;
    }

    let eff_len = total_len.max(acc).max(1e-9);
    let has_variable_width = wp.is_some_and(|w| !w.stops.is_empty());

    // Emit each segment as a thick quad (subdivided smoothly when using a WidthProfile).
    for &(p0, p1, _dir, nrm, s0, s1) in &segs {
        if has_variable_width {
            let steps = (((s1 - s0) / 4.0).ceil() as usize).clamp(1, 32);
            let mut left = Vec::with_capacity(steps + 1);
            let mut right = Vec::with_capacity(steps + 1);
            for k in 0..=steps {
                let u = k as f64 / steps as f64;
                let s = s0 + (s1 - s0) * u;
                let hw = (base_half_w * sample_width_profile(wp, s / eff_len)).max(0.0);
                let pt = p0.lerp(p1, u);
                left.push(pt + nrm * hw);
                right.push(pt - nrm * hw);
            }
            path.move_to(left[0]);
            for &lp in &left[1..] {
                path.line_to(lp);
            }
            for &rp in right.iter().rev() {
                path.line_to(rp);
            }
            path.close_path();
        } else {
            let hw = base_half_w;
            path.move_to(p0 + nrm * hw);
            path.line_to(p1 + nrm * hw);
            path.line_to(p1 - nrm * hw);
            path.line_to(p0 - nrm * hw);
            path.close_path();
        }
    }

    // Emit joins between adjacent segments.
    let join_count = if closed { segs.len() } else { segs.len().saturating_sub(1) };
    for i in 0..join_count {
        let a = segs[i];
        let b = segs[(i + 1) % segs.len()];
        let hw = (base_half_w * sample_width_profile(wp, a.5 / eff_len)).max(0.0);
        if hw > 1e-6 {
            append_join(&mut path, a.1, a.2, a.3, b.2, b.3, hw, props.join, props.miter_limit);
        }
    }

    // Emit start and end caps / arrowheads on open subpaths.
    if !closed {
        let first = segs[0];
        let last = *segs.last().unwrap();
        let hw_start = (base_half_w * sample_width_profile(wp, 0.0)).max(0.0);
        let hw_end = (base_half_w * sample_width_profile(wp, 1.0)).max(0.0);
        if hw_start > 1e-6 {
            append_cap(&mut path, first.0, -first.2, hw_start, props.start_cap);
        }
        if hw_end > 1e-6 {
            append_cap(&mut path, last.1, last.2, hw_end, props.end_cap);
        }
    }

    path
}

#[allow(clippy::too_many_arguments)]
fn append_join(
    path: &mut BezPath,
    vertex: Point,
    dir_in: Vec2,
    nrm_in: Vec2,
    dir_out: Vec2,
    nrm_out: Vec2,
    hw: f64,
    join: StrokeJoin,
    miter_limit: f64,
) {
    let cross = dir_in.cross(dir_out);
    if cross.abs() <= 1e-5 {
        return;
    }
    // Outer side of the turn.
    let (p_in, p_out) = if cross > 0.0 {
        (vertex - nrm_in * hw, vertex - nrm_out * hw)
    } else {
        (vertex + nrm_in * hw, vertex + nrm_out * hw)
    };

    match join {
        StrokeJoin::Bevel => {
            path.move_to(vertex);
            path.line_to(p_in);
            path.line_to(p_out);
            path.close_path();
        }
        StrokeJoin::Round => {
            let a0 = (p_in.y - vertex.y).atan2(p_in.x - vertex.x);
            let a1 = (p_out.y - vertex.y).atan2(p_out.x - vertex.x);
            let mut delta = a1 - a0;
            while delta > PI {
                delta -= TAU;
            }
            while delta < -PI {
                delta += TAU;
            }
            let steps = ((delta.abs() / (PI / 12.0)).ceil() as usize).clamp(2, 16);
            path.move_to(vertex);
            path.line_to(p_in);
            for k in 1..=steps {
                let a = a0 + delta * (k as f64 / steps as f64);
                path.line_to((vertex.x + a.cos() * hw, vertex.y + a.sin() * hw));
            }
            path.close_path();
        }
        StrokeJoin::Miter => {
            let denom = dir_in.cross(dir_out);
            let miter = if denom.abs() > 1e-9 {
                let t = (p_out - p_in).cross(dir_out) / denom;
                let candidate = p_in + dir_in * t;
                let ratio = (candidate - vertex).hypot() / hw.max(1e-9);
                (ratio.is_finite() && ratio <= miter_limit.max(1.0))
                    .then_some(candidate)
            } else {
                None
            };
            path.move_to(vertex);
            path.line_to(p_in);
            if let Some(mp) = miter {
                path.line_to(mp);
            }
            path.line_to(p_out);
            path.close_path();
        }
    }
}

fn append_cap(path: &mut BezPath, tip: Point, out_dir: Vec2, hw: f64, cap: StrokeCap) {
    let nrm = Vec2::new(-out_dir.y, out_dir.x);
    let weight = hw * 2.0;
    match cap {
        StrokeCap::None => {}
        StrokeCap::Square => {
            let p0 = tip + nrm * hw;
            let p1 = p0 + out_dir * hw;
            let p2 = tip - nrm * hw + out_dir * hw;
            let p3 = tip - nrm * hw;
            path.move_to(p0);
            path.line_to(p1);
            path.line_to(p2);
            path.line_to(p3);
            path.close_path();
        }
        StrokeCap::Round => {
            let base_a = nrm.y.atan2(nrm.x);
            let steps = 12usize;
            path.move_to(tip + nrm * hw);
            for k in 1..=steps {
                let a = base_a - PI * (k as f64 / steps as f64);
                path.line_to((tip.x + a.cos() * hw, tip.y + a.sin() * hw));
            }
            path.close_path();
        }
        StrokeCap::ArrowLines => {
            let wing = (weight * 2.6).max(4.0);
            let head_back = tip - out_dir * wing;
            let left = head_back + nrm * wing;
            let right = head_back - nrm * wing;
            for side in [left, right] {
                let seg = tip - side;
                let sl = seg.hypot().max(1e-9);
                let sn = Vec2::new(-seg.y / sl, seg.x / sl) * hw;
                path.move_to(side + sn);
                path.line_to(tip + sn);
                path.line_to(tip - sn);
                path.line_to(side - sn);
                path.close_path();
            }
            // Small round hub at tip for crisp arrowhead apex.
            append_disk(path, tip, hw);
        }
        StrokeCap::ArrowTriangle | StrokeCap::ArrowEquilateral => {
            let side = (weight * 3.0).max(5.0);
            let len = if cap == StrokeCap::ArrowEquilateral {
                side * (3.0_f64.sqrt() * 0.5)
            } else {
                side * 0.85
            };
            let base = tip - out_dir * (len * 0.25);
            let apex = base + out_dir * len;
            path.move_to(apex);
            path.line_to(base + nrm * (side * 0.5));
            path.line_to(base - nrm * (side * 0.5));
            path.close_path();
        }
        StrokeCap::Diamond => {
            let r = (weight * 1.8).max(3.5);
            path.move_to(tip + out_dir * r);
            path.line_to(tip + nrm * r);
            path.line_to(tip - out_dir * r);
            path.line_to(tip - nrm * r);
            path.close_path();
        }
        StrokeCap::Circle => {
            let r = (weight * 1.4).max(3.0);
            append_disk(path, tip, r);
        }
    }
}

fn append_disk(path: &mut BezPath, center: Point, r: f64) {
    let k = (4.0 / 3.0) * (FRAC_PI_2 * 0.25).tan() * r;
    path.move_to((center.x, center.y - r));
    path.curve_to(
        (center.x + k, center.y - r),
        (center.x + r, center.y - k),
        (center.x + r, center.y),
    );
    path.curve_to(
        (center.x + r, center.y + k),
        (center.x + k, center.y + r),
        (center.x, center.y + r),
    );
    path.curve_to(
        (center.x - k, center.y + r),
        (center.x - r, center.y + k),
        (center.x - r, center.y),
    );
    path.curve_to(
        (center.x - r, center.y - k),
        (center.x - k, center.y - r),
        (center.x, center.y - r),
    );
    path.close_path();
}

// ============================================================================
// Corner Rounding on Arbitrary Paths
// ============================================================================

/// Round straight-line vertices of `path` using `corners.radii.tl`,
/// `corners.style` (`Round`/`Chamfer`/`Concave`/`Notch`), and `corners.smoothing`.
///
/// Curved segments in subpaths that contain `QuadTo`/`CurveTo` are preserved
/// unchanged; polygonal subpaths receive exact per-vertex fillet geometry.
pub fn round_path_corners(path: &BezPath, corners: &Corners) -> BezPath {
    let mut c = *corners;
    c.sanitize();
    let radius = c.radii.tl;
    let clean = sanitize_path(path);
    if radius <= 0.01 || clean.is_empty() {
        return clean;
    }

    let is_continuous = c.style == crate::geom::CornerStyle::Round && c.smoothing > 0.01;
    let mut out = BezPath::new();

    // Split into raw subpaths so curved subpaths are preserved untouched.
    let mut raw_sub: Vec<PathEl> = Vec::new();
    for el in clean.iter() {
        match el {
            PathEl::MoveTo(_) => {
                if !raw_sub.is_empty() {
                    emit_rounded_subpath(&mut out, &raw_sub, radius, &c, is_continuous);
                    raw_sub.clear();
                }
                raw_sub.push(el);
            }
            PathEl::ClosePath => {
                raw_sub.push(el);
                emit_rounded_subpath(&mut out, &raw_sub, radius, &c, is_continuous);
                raw_sub.clear();
            }
            _ => raw_sub.push(el),
        }
    }
    if !raw_sub.is_empty() {
        emit_rounded_subpath(&mut out, &raw_sub, radius, &c, is_continuous);
    }
    out
}

fn emit_rounded_subpath(
    out: &mut BezPath,
    els: &[PathEl],
    radius: f64,
    corners: &Corners,
    is_continuous: bool,
) {
    let has_curves = els
        .iter()
        .any(|el| matches!(el, PathEl::QuadTo(..) | PathEl::CurveTo(..)));
    if has_curves {
        out.extend(els.iter().copied());
        return;
    }

    let mut pts = Vec::new();
    let mut closed = false;
    for &el in els {
        match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => {
                if pts.last().map(|&last: &Point| (last - p).hypot2() > 1e-12).unwrap_or(true) {
                    pts.push(p);
                }
            }
            PathEl::ClosePath => closed = true,
            _ => {}
        }
    }
    if closed && pts.len() > 2 && (pts[0] - pts[pts.len() - 1]).hypot2() <= 1e-12 {
        pts.pop();
    }

    if pts.len() < 3 {
        out.extend(els.iter().copied());
        return;
    }

    if closed {
        let mut started = false;
        let n = pts.len();
        for i in 0..n {
            let emitted = emit_polyline_corner(
                out,
                pts[(i + n - 1) % n],
                pts[i],
                pts[(i + 1) % n],
                radius,
                corners.style,
                corners.smoothing,
                is_continuous,
                !started,
            );
            if emitted {
                started = true;
            }
        }
        if started {
            out.close_path();
        }
    } else {
        out.move_to(pts[0]);
        for i in 1..(pts.len() - 1) {
            emit_polyline_corner(
                out,
                pts[i - 1],
                pts[i],
                pts[i + 1],
                radius,
                corners.style,
                corners.smoothing,
                is_continuous,
                false,
            );
        }
        out.line_to(*pts.last().unwrap());
    }
}
