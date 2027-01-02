//! Geometry primitives, coordinate sanitization, corner specifications,
//! decomposed node transforms, y-down `kurbo::BezPath` builders, path
//! simplification / freehand stroke smoothing, and `VectorNetwork <-> BezPath`
//! conversions.

use crate::stroke::{FreehandStrokeOptions, FreehandTaperMode};
use crate::vector_network::{
    HandleMirroring, VectorNetwork, VectorRegion, VectorSegment, VectorVertex, WindingRule,
};
pub use kurbo::{
    Affine, BezPath, CubicBez, ParamCurve, PathEl, Point, QuadBez, Rect, Shape, Size, Vec2,
};
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI, TAU};

/// Maximum finite coordinate magnitude accepted at model boundaries.
pub const MAX_COORD: f64 = 1e9;
/// Default curve flattening / arc approximation tolerance in stage pixels.
pub const DEFAULT_ARC_TOLERANCE: f64 = 0.1;

/// Clamp `v` into `[min, max]`, substituting `default` when non-finite.
#[inline]
pub fn sanitize_f64(v: f64, default: f64, min: f64, max: f64) -> f64 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

/// Clamp `v` into `[min, max]`, substituting `default` when non-finite.
#[inline]
pub fn sanitize_f32(v: f32, default: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

/// Clamp a coordinate value into `[-MAX_COORD, MAX_COORD]`, substituting `0.0` if non-finite.
#[inline]
pub fn sanitize_coord(v: f64) -> f64 {
    sanitize_f64(v, 0.0, -MAX_COORD, MAX_COORD)
}

/// Clamp a non-negative dimension into `[0.0, MAX_COORD]`, substituting `0.0` if non-finite.
#[inline]
pub fn sanitize_dim(v: f64) -> f64 {
    sanitize_f64(v, 0.0, 0.0, MAX_COORD)
}

/// Compute a scale-adaptive curve flattening tolerance in local units.
pub fn adaptive_arc_tolerance(scale: f64) -> f64 {
    let s = sanitize_f64(scale.abs(), 1.0, 1e-4, 1e4);
    (DEFAULT_ARC_TOLERANCE / s).clamp(1e-4, 4.0)
}

/// Corner geometry treatment applied to rectangles and polygonal shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerStyle {
    #[default]
    Round,
    Chamfer,
    Concave,
    Notch,
}

/// Independent corner radii for a rectangular frame or shape (clockwise from top-left).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CornerRadii {
    #[serde(default)]
    pub tl: f64,
    #[serde(default)]
    pub tr: f64,
    #[serde(default)]
    pub br: f64,
    #[serde(default)]
    pub bl: f64,
}

impl CornerRadii {
    pub const ZERO: Self = Self {
        tl: 0.0,
        tr: 0.0,
        br: 0.0,
        bl: 0.0,
    };

    pub fn uniform(radius: f64) -> Self {
        let r = sanitize_dim(radius);
        Self {
            tl: r,
            tr: r,
            br: r,
            bl: r,
        }
    }

    pub fn is_zero(&self) -> bool {
        self.tl <= 0.0 && self.tr <= 0.0 && self.br <= 0.0 && self.bl <= 0.0
    }

    pub fn max_radius(&self) -> f64 {
        self.tl.max(self.tr).max(self.br).max(self.bl)
    }

    pub fn sanitize(&mut self) {
        self.tl = sanitize_dim(self.tl);
        self.tr = sanitize_dim(self.tr);
        self.br = sanitize_dim(self.br);
        self.bl = sanitize_dim(self.bl);
    }

    /// Return radii proportionally scaled down so adjacent corners never exceed `width`/`height`.
    pub fn clamped_to_box(&self, width: f64, height: f64) -> Self {
        let mut r = *self;
        r.sanitize();
        let w = sanitize_dim(width);
        let h = sanitize_dim(height);
        if w <= 0.0 || h <= 0.0 {
            return Self::ZERO;
        }
        let mut factor = 1.0_f64;
        for (sum, limit) in [
            (r.tl + r.tr, w),
            (r.bl + r.br, w),
            (r.tl + r.bl, h),
            (r.tr + r.br, h),
        ] {
            if sum > limit && sum > 0.0 {
                factor = factor.min(limit / sum);
            }
        }
        Self {
            tl: r.tl * factor,
            tr: r.tr * factor,
            br: r.br * factor,
            bl: r.bl * factor,
        }
    }
}

/// Complete corner specification including independent radii, cut style, and squircle smoothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Corners {
    #[serde(default)]
    pub radii: CornerRadii,
    #[serde(default)]
    pub style: CornerStyle,
    /// Continuous corner smoothing factor in `0.0..=1.0` (0 = circular arc, 0.6 ≈ iOS squircle).
    #[serde(default)]
    pub smoothing: f64,
}

impl Default for Corners {
    fn default() -> Self {
        Self {
            radii: CornerRadii::ZERO,
            style: CornerStyle::Round,
            smoothing: 0.0,
        }
    }
}

impl Corners {
    pub fn uniform(radius: f64, style: CornerStyle, smoothing: f64) -> Self {
        let mut c = Self {
            radii: CornerRadii::uniform(radius),
            style,
            smoothing,
        };
        c.sanitize();
        c
    }

    pub fn sanitize(&mut self) {
        self.radii.sanitize();
        self.smoothing = sanitize_f64(self.smoothing, 0.0, 0.0, 1.0);
    }
}

/// Decomposed local node bounds and transform in y-down clip-local coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeTransform {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub width: f64,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub flip_x: bool,
    #[serde(default)]
    pub flip_y: bool,
}

impl Default for NodeTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
        }
    }
}

impl NodeTransform {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        let mut t = Self {
            x,
            y,
            width,
            height,
            ..Self::default()
        };
        t.sanitize();
        t
    }

    /// Unrotated local content rectangle `[0, 0]..[width, height]`.
    pub fn local_bounds(&self) -> Rect {
        Rect::new(0.0, 0.0, sanitize_dim(self.width), sanitize_dim(self.height))
    }

    /// Convert to a parent-space `kurbo::Affine`, rotating and flipping around the box center.
    pub fn to_affine(&self) -> Affine {
        let w = sanitize_dim(self.width);
        let h = sanitize_dim(self.height);
        let x = sanitize_coord(self.x);
        let y = sanitize_coord(self.y);
        let rot = sanitize_f64(self.rotation_deg, 0.0, -36_000.0, 36_000.0).to_radians();
        let sx = if self.flip_x { -1.0 } else { 1.0 };
        let sy = if self.flip_y { -1.0 } else { 1.0 };
        let cx = w * 0.5;
        let cy = h * 0.5;

        Affine::translate((x + cx, y + cy))
            * Affine::rotate(rot)
            * Affine::scale_non_uniform(sx, sy)
            * Affine::translate((-cx, -cy))
    }

    pub fn sanitize(&mut self) {
        self.x = sanitize_coord(self.x);
        self.y = sanitize_coord(self.y);
        self.width = sanitize_dim(self.width);
        self.height = sanitize_dim(self.height);
        self.rotation_deg = if self.rotation_deg.is_finite() {
            let r = self.rotation_deg % 360.0;
            if r == 0.0 {
                0.0
            } else {
                r
            }
        } else {
            0.0
        };
    }
}

// ============================================================================
// Primitive Path Builders (y-down local coordinates `[0, 0]..[width, height]`)
// ============================================================================

/// Build a rectangular `BezPath` in `[0, 0]..[width, height]` supporting 4
/// independent radii, `Round`/`Chamfer`/`Concave`/`Notch`, and continuous
/// squircle `smoothing` (`0.0` = exact circular arc, `0.6` ≈ iOS squircle).
pub fn rect_path(width: f64, height: f64, corners: &Corners) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    let mut path = BezPath::new();
    if w <= 0.0 || h <= 0.0 {
        return path;
    }

    let r = corners.radii.clamped_to_box(w, h);
    if r.is_zero() {
        path.move_to((0.0, 0.0));
        path.line_to((w, 0.0));
        path.line_to((w, h));
        path.line_to((0.0, h));
        path.close_path();
        return path;
    }

    let smoothing = sanitize_f64(corners.smoothing, 0.0, 0.0, 1.0);
    // Reserve symmetric shoulder budget along each shared straight edge so
    // adjacent squircle corners can never cross or overlap.
    let top_slack = (w - (r.tl + r.tr)).max(0.0) * 0.5;
    let right_slack = (h - (r.tr + r.br)).max(0.0) * 0.5;
    let bottom_slack = (w - (r.bl + r.br)).max(0.0) * 0.5;
    let left_slack = (h - (r.tl + r.bl)).max(0.0) * 0.5;

    let tr_p = corner_extent(r.tr, smoothing, top_slack.min(right_slack));
    let br_p = corner_extent(r.br, smoothing, right_slack.min(bottom_slack));
    let bl_p = corner_extent(r.bl, smoothing, bottom_slack.min(left_slack));
    let tl_p = corner_extent(r.tl, smoothing, left_slack.min(top_slack));

    let use_smooth = corners.style == CornerStyle::Round && smoothing > 1e-4;
    let corner_specs = [
        (Point::new(w, 0.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0), r.tr, tr_p),
        (Point::new(w, h), Vec2::new(0.0, -1.0), Vec2::new(-1.0, 0.0), r.br, br_p),
        (Point::new(0.0, h), Vec2::new(1.0, 0.0), Vec2::new(0.0, -1.0), r.bl, bl_p),
        (Point::new(0.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(1.0, 0.0), r.tl, tl_p),
    ];

    let start = Point::new(if use_smooth { tl_p } else { r.tl }, 0.0);
    path.move_to(start);

    for (corner, u_in, u_out, radius, extent) in corner_specs {
        let p_in = corner + u_in * if use_smooth { extent } else { radius };
        let p_out = corner + u_out * if use_smooth { extent } else { radius };
        emit_rect_line_to(&mut path, p_in);
        if radius > 1e-9 {
            emit_right_angle_corner(
                &mut path,
                corners.style,
                smoothing,
                corner,
                u_in,
                u_out,
                radius,
                extent,
                p_in,
                p_out,
            );
        }
    }

    path.close_path();
    path
}

fn corner_extent(radius: f64, smoothing: f64, slack: f64) -> f64 {
    if radius <= 0.0 || smoothing <= 0.0 || slack <= 0.0 {
        return radius;
    }
    radius + (radius * smoothing * 0.6).min(slack)
}

fn emit_rect_line_to(path: &mut BezPath, p: Point) {
    if let Some(last) = path.elements().last().copied() {
        let prev = match last {
            PathEl::MoveTo(pt) | PathEl::LineTo(pt) => Some(pt),
            PathEl::QuadTo(_, pt) | PathEl::CurveTo(_, _, pt) => Some(pt),
            PathEl::ClosePath => None,
        };
        if let Some(prev_pt) = prev {
            if (prev_pt - p).hypot2() <= 1e-12 {
                return;
            }
        }
    }
    path.line_to(p);
}

#[allow(clippy::too_many_arguments)]
fn emit_right_angle_corner(
    path: &mut BezPath,
    style: CornerStyle,
    smoothing: f64,
    corner: Point,
    u_in: Vec2,
    u_out: Vec2,
    radius: f64,
    extent: f64,
    start: Point,
    end: Point,
) {
    let kappa = (4.0 / 3.0) * FRAC_PI_8.tan();
    match style {
        CornerStyle::Chamfer => path.line_to(end),
        CornerStyle::Round => {
            let extra = extent - radius;
            let s_eff = if radius > 1e-9 && extra > 1e-6 {
                smoothing * (extra / (radius * smoothing * 0.6).max(1e-9)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if s_eff <= 1e-3 {
                let c1 = start - u_in * (radius * kappa);
                let c2 = end - u_out * (radius * kappa);
                path.curve_to(c1, c2, end);
            } else {
                emit_smooth_right_angle_corner(path, corner, u_in, u_out, radius, extent, s_eff);
            }
        }
        CornerStyle::Concave => {
            let opp = Point::new(start.x + end.x - corner.x, start.y + end.y - corner.y);
            let c1 = start + (opp - start) * kappa;
            let c2 = end + (opp - end) * kappa;
            path.curve_to(c1, c2, end);
        }
        CornerStyle::Notch => {
            let opp = Point::new(start.x + end.x - corner.x, start.y + end.y - corner.y);
            path.line_to(opp);
            path.line_to(end);
        }
    }
}

/// Smooth 90° squircle corner built from two G1-continuous shoulder cubics
/// flanking a central circular arc (degrades cleanly to circular when `s -> 0`).
fn emit_smooth_right_angle_corner(
    path: &mut BezPath,
    corner: Point,
    u_in: Vec2,
    u_out: Vec2,
    r: f64,
    p: f64,
    s: f64,
) {
    let to_world = |a: f64, b: f64| corner + u_in * a + u_out * b;

    let theta = (FRAC_PI_4 * s.clamp(0.0, 1.0)).clamp(0.0, FRAC_PI_4);
    let (sin_t, cos_t) = theta.sin_cos();

    // Arc endpoints along the inscribed circle centered at local (r, r).
    let a_arc = r * (1.0 - sin_t);
    let b_arc = r * (1.0 - cos_t);
    let arc_start = to_world(a_arc, b_arc);
    let arc_end = to_world(b_arc, a_arc);

    // Intersection of arc tangent line at (a_arc, b_arc) with edge b = 0.
    let tan_t = theta.tan();
    let a_int = if tan_t > 1e-6 {
        (a_arc + b_arc / tan_t).clamp(a_arc, p)
    } else {
        r.min(p)
    };
    let int_in = to_world(a_int, 0.0);
    let int_out = to_world(0.0, a_int);

    let p_start = to_world(p, 0.0);
    let p_end = to_world(0.0, p);

    // Lead-in cubic shoulder: tangent along -u_in at p_start, tangent to arc at arc_start.
    let c1_in = p_start + (int_in - p_start) * 0.55;
    let c2_in = arc_start + (int_in - arc_start) * 0.55;
    path.curve_to(c1_in, c2_in, arc_start);

    // Middle circular arc spanning (PI/2 - 2*theta).
    let arc_sweep = (FRAC_PI_2 - 2.0 * theta).max(0.0);
    if arc_sweep > 1e-4 {
        let alpha = (4.0 / 3.0) * (arc_sweep * 0.25).tan();
        let t_start = Vec2::new(-cos_t, sin_t);
        let t_end = Vec2::new(-sin_t, cos_t);
        let mc1 = to_world(a_arc + t_start.x * r * alpha, b_arc + t_start.y * r * alpha);
        let mc2 = to_world(b_arc - t_end.x * r * alpha, a_arc - t_end.y * r * alpha);
        path.curve_to(mc1, mc2, arc_end);
    }

    // Lead-out cubic shoulder (exact mirror of lead-in).
    let c1_out = arc_end + (int_out - arc_end) * 0.55;
    let c2_out = p_end + (int_out - p_end) * 0.55;
    path.curve_to(c1_out, c2_out, p_end);
}

/// Build an axis-aligned ellipse `BezPath` inscribed in `[0, 0]..[width, height]`.
pub fn ellipse_path(width: f64, height: f64) -> BezPath {
    ellipse_arc_path(width, height, -90.0, 360.0, 0.0)
}

/// Build an ellipse, donut ring, pie wedge, or partial ring arc inscribed in
/// `[0, 0]..[width, height]`.
///
/// - `start_deg`: start angle in degrees (`0°` = +X right, `-90°` = top in y-down).
/// - `sweep_deg`: angular sweep in degrees (positive = clockwise in y-down, clamped to `[-360, 360]`).
/// - `inner_radius_ratio`: hole ratio in `0.0..=0.99`.
pub fn ellipse_arc_path(
    width: f64,
    height: f64,
    start_deg: f64,
    sweep_deg: f64,
    inner_radius_ratio: f64,
) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    let mut path = BezPath::new();
    if w <= 0.0 || h <= 0.0 {
        return path;
    }

    let sweep_clamped = sanitize_f64(sweep_deg, 360.0, -360.0, 360.0);
    if sweep_clamped.abs() <= 0.01 {
        return path;
    }

    let start_rad = (sanitize_f64(start_deg, -90.0, -36_000.0, 36_000.0) % 360.0).to_radians();
    let inner = sanitize_f64(inner_radius_ratio, 0.0, 0.0, 0.99);
    let rx = w * 0.5;
    let ry = h * 0.5;
    let cx = rx;
    let cy = ry;
    let has_hole = inner > 0.001;
    let irx = rx * inner;
    let iry = ry * inner;

    if sweep_clamped.abs() >= 359.99 {
        let dir = if sweep_clamped >= 0.0 { 1.0 } else { -1.0 };
        append_elliptical_arc(&mut path, cx, cy, rx, ry, start_rad, TAU * dir, true);
        path.close_path();
        if has_hole {
            // Opposite winding cuts out the inner hole under both NonZero and EvenOdd.
            append_elliptical_arc(&mut path, cx, cy, irx, iry, start_rad, -TAU * dir, true);
            path.close_path();
        }
    } else {
        let sweep_rad = sweep_clamped.to_radians();
        if has_hole {
            append_elliptical_arc(&mut path, cx, cy, rx, ry, start_rad, sweep_rad, true);
            let end_a = start_rad + sweep_rad;
            path.line_to((cx + irx * end_a.cos(), cy + iry * end_a.sin()));
            append_elliptical_arc(&mut path, cx, cy, irx, iry, end_a, -sweep_rad, false);
            path.close_path();
        } else {
            path.move_to((cx, cy));
            path.line_to((cx + rx * start_rad.cos(), cy + ry * start_rad.sin()));
            append_elliptical_arc(&mut path, cx, cy, rx, ry, start_rad, sweep_rad, false);
            path.close_path();
        }
    }
    path
}

#[allow(clippy::too_many_arguments)]
fn append_elliptical_arc(
    path: &mut BezPath,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    start_rad: f64,
    sweep_rad: f64,
    move_first: bool,
) {
    let segs = (sweep_rad.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let step = sweep_rad / (segs as f64);
    let alpha = (4.0 / 3.0) * (step * 0.25).tan();

    if move_first {
        path.move_to((cx + rx * start_rad.cos(), cy + ry * start_rad.sin()));
    }
    for i in 0..segs {
        let a0 = start_rad + step * (i as f64);
        let a1 = a0 + step;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p0x = cx + rx * c0;
        let p0y = cy + ry * s0;
        let p1x = cx + rx * c1;
        let p1y = cy + ry * s1;
        path.curve_to(
            (p0x - alpha * rx * s0, p0y + alpha * ry * c0),
            (p1x + alpha * rx * s1, p1y - alpha * ry * c1),
            (p1x, p1y),
        );
    }
}

/// Build a regular `sides`-gon `BezPath` inscribed in `[0, 0]..[width, height]`.
pub fn polygon_path(width: f64, height: f64, sides: u32) -> BezPath {
    rounded_polygon_path(width, height, sides, &Corners::default())
}

/// Build a regular `sides`-gon `BezPath` with corner rounding matching legacy orientations.
pub fn rounded_polygon_path(width: f64, height: f64, sides: u32, corners: &Corners) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    if w <= 0.0 || h <= 0.0 {
        return BezPath::new();
    }
    let count = sides.clamp(3, 128);
    let rx = w * 0.5;
    let ry = h * 0.5;
    let pts: Vec<Point> = match count {
        3 => vec![Point::new(rx, 0.0), Point::new(w, h), Point::new(0.0, h)],
        8 => regular_polygon_points(rx, ry, rx, ry, 8, -FRAC_PI_2 + PI / 8.0),
        n => regular_polygon_points(rx, ry, rx, ry, n as usize, -FRAC_PI_2),
    };
    round_polygon_corners(&pts, corners)
}

/// Build a `points`-tipped star `BezPath` inscribed in `[0, 0]..[width, height]`.
pub fn star_path(width: f64, height: f64, points: u32, inner_ratio: f64) -> BezPath {
    rounded_star_path(width, height, points, inner_ratio, &Corners::default())
}

/// Build a `points`-tipped star `BezPath` with corner rounding.
pub fn rounded_star_path(
    width: f64,
    height: f64,
    points: u32,
    inner_ratio: f64,
    corners: &Corners,
) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    if w <= 0.0 || h <= 0.0 {
        return BezPath::new();
    }
    let tips = points.clamp(3, 128) as usize;
    let ratio = sanitize_f64(inner_ratio, 0.45, 0.01, 1.0);
    let rx = w * 0.5;
    let ry = h * 0.5;
    let total = tips * 2;
    let mut pts = Vec::with_capacity(total);
    for i in 0..total {
        let angle = -FRAC_PI_2 + TAU * (i as f64) / (total as f64);
        let scale = if i % 2 == 0 { 1.0 } else { ratio };
        pts.push(Point::new(
            rx + rx * scale * angle.cos(),
            ry + ry * scale * angle.sin(),
        ));
    }
    round_polygon_corners(&pts, corners)
}

/// Build a straight horizontal segment across `[0, 0]..[width, height]` (vertical when `width == 0`).
pub fn line_path(width: f64, height: f64) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    let mut path = BezPath::new();
    if w <= 0.0 && h > 0.0 {
        path.move_to((0.0, 0.0));
        path.line_to((0.0, h));
    } else {
        let mid_y = h * 0.5;
        path.move_to((0.0, mid_y));
        path.line_to((w, mid_y));
    }
    path
}

/// Build an open line-and-chevron arrow `BezPath` inside `[0, 0]..[width, height]`.
pub fn arrow_path(width: f64, height: f64) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    let mut path = BezPath::new();
    if w <= 0.0 && h <= 0.0 {
        return path;
    }
    if w <= 0.0 {
        let wing = (h * 0.25).clamp(2.0, h * 0.5);
        path.move_to((0.0, 0.0));
        path.line_to((0.0, h));
        path.move_to((-wing, h - wing));
        path.line_to((0.0, h));
        path.line_to((wing, h - wing));
        return path;
    }

    let mid_y = h * 0.5;
    let wing_y = if h > 0.0 {
        (h * 0.5).min(w * 0.5)
    } else {
        (w * 0.25).clamp(2.0, 32.0)
    };
    let wing_x = wing_y.min(w);

    path.move_to((0.0, mid_y));
    path.line_to((w, mid_y));
    path.move_to((w - wing_x, mid_y - wing_y));
    path.line_to((w, mid_y));
    path.line_to((w - wing_x, mid_y + wing_y));
    path
}

/// Build a symmetric cubic-Bézier heart filling `[0, 0]..[width, height]`.
pub fn heart_path(width: f64, height: f64) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    let mut path = BezPath::new();
    if w <= 0.0 || h <= 0.0 {
        return path;
    }
    let cx = w * 0.5;
    let cleft_y = h * 0.28;
    let side_y = h * 0.34;
    path.move_to((cx, cleft_y));
    path.curve_to((cx + w * 0.12, -h * 0.04), (w, h * 0.02), (w, side_y));
    path.curve_to((w, h * 0.64), (cx + w * 0.30, h * 0.82), (cx, h));
    path.curve_to((cx - w * 0.30, h * 0.82), (0.0, h * 0.64), (0.0, side_y));
    path.curve_to((0.0, h * 0.02), (cx - w * 0.12, -h * 0.04), (cx, cleft_y));
    path.close_path();
    path
}

/// Build a diamond `BezPath` inscribed in `[0, 0]..[width, height]` with corner rounding.
pub fn diamond_path(width: f64, height: f64, corners: &Corners) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    if w <= 0.0 || h <= 0.0 {
        return BezPath::new();
    }
    let cx = w * 0.5;
    let cy = h * 0.5;
    let pts = [
        Point::new(cx, 0.0),
        Point::new(w, cy),
        Point::new(cx, h),
        Point::new(0.0, cy),
    ];
    round_polygon_corners(&pts, corners)
}

/// Build a legacy-parity plus/cross `BezPath` in `[0, 0]..[width, height]`.
pub fn cross_path(
    width: f64,
    height: f64,
    arm_thickness_percent: f64,
    corners: &Corners,
) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    if w <= 0.0 || h <= 0.0 {
        return BezPath::new();
    }
    let pct = sanitize_f64(arm_thickness_percent, 33.0, 1.0, 99.0) / 100.0;
    let cx = w * 0.5;
    let cy = h * 0.5;
    let arm_w = (w * pct).clamp(1.0_f64.min(w), (w - 1.0).max(w * 0.01));
    let arm_h = (h * pct).clamp(1.0_f64.min(h), (h - 1.0).max(h * 0.01));
    let x1 = cx - arm_w * 0.5;
    let x2 = cx + arm_w * 0.5;
    let y1 = cy - arm_h * 0.5;
    let y2 = cy + arm_h * 0.5;
    let pts = [
        Point::new(x1, 0.0),
        Point::new(x2, 0.0),
        Point::new(x2, y1),
        Point::new(w, y1),
        Point::new(w, y2),
        Point::new(x2, y2),
        Point::new(x2, h),
        Point::new(x1, h),
        Point::new(x1, y2),
        Point::new(0.0, y2),
        Point::new(0.0, y1),
        Point::new(x1, y1),
    ];
    round_polygon_corners(&pts, corners)
}

/// Build a legacy-parity filled block arrow `BezPath` pointing right in `[0, 0]..[width, height]`.
pub fn block_arrow_path(
    width: f64,
    height: f64,
    shaft_width_percent: f64,
    head_length_percent: f64,
    corners: &Corners,
) -> BezPath {
    let w = sanitize_dim(width);
    let h = sanitize_dim(height);
    if w <= 0.0 || h <= 0.0 {
        return BezPath::new();
    }
    let shaft_pct = sanitize_f64(shaft_width_percent, 40.0, 1.0, 99.0) / 100.0;
    let head_pct = sanitize_f64(head_length_percent, 40.0, 1.0, 99.0) / 100.0;
    let cy = h * 0.5;
    let head_len = (w * head_pct).clamp(1.0_f64.min(w), (w - 1.0).max(w * 0.01));
    let shaft_h = (h * shaft_pct).clamp(1.0_f64.min(h), (h - 1.0).max(h * 0.01));
    let neck_x = w - head_len;
    let top_y = cy - shaft_h * 0.5;
    let bot_y = cy + shaft_h * 0.5;
    let pts = [
        Point::new(0.0, top_y),
        Point::new(neck_x, top_y),
        Point::new(neck_x, 0.0),
        Point::new(w, cy),
        Point::new(neck_x, h),
        Point::new(neck_x, bot_y),
        Point::new(0.0, bot_y),
    ];
    round_polygon_corners(&pts, corners)
}

fn regular_polygon_points(
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    sides: usize,
    start_angle: f64,
) -> Vec<Point> {
    (0..sides)
        .map(|i| {
            let a = start_angle + TAU * (i as f64) / (sides as f64);
            Point::new(cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

/// Apply corner rounding (`Round`/`Chamfer`/`Concave`/`Notch` + `smoothing`)
/// uniformly to a closed polygon's vertices.
pub fn round_polygon_corners(pts: &[Point], corners: &Corners) -> BezPath {
    let n = pts.len();
    let mut path = BezPath::new();
    if n < 3 {
        return path;
    }

    let radius = sanitize_dim(corners.radii.tl);
    if radius <= 0.01 {
        path.move_to(pts[0]);
        for &p in &pts[1..] {
            path.line_to(p);
        }
        path.close_path();
        return path;
    }

    let smoothing = sanitize_f64(corners.smoothing, 0.0, 0.0, 1.0);
    let is_continuous = corners.style == CornerStyle::Round && smoothing > 0.01;
    let radii: Vec<f64> = vec![radius; n];
    build_rounded_closed_polyline(&mut path, pts, &radii, corners.style, smoothing, is_continuous);
    path
}

fn build_rounded_closed_polyline(
    path: &mut BezPath,
    pts: &[Point],
    radii: &[f64],
    style: CornerStyle,
    smoothing: f64,
    is_continuous: bool,
) {
    let n = pts.len();
    let mut started = false;
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let r = sanitize_dim(radii.get(i).copied().unwrap_or(0.0));
        if r <= 0.01 {
            if !started {
                path.move_to(curr);
                started = true;
            } else {
                path.line_to(curr);
            }
            continue;
        }
        let emitted = emit_polyline_corner(
            path,
            prev,
            curr,
            next,
            r,
            style,
            smoothing,
            is_continuous,
            !started,
        );
        if emitted {
            started = true;
        }
    }
    if started {
        path.close_path();
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_polyline_corner(
    path: &mut BezPath,
    prev: Point,
    curr: Point,
    next: Point,
    corner_radius: f64,
    style: CornerStyle,
    smoothing: f64,
    is_continuous: bool,
    is_first: bool,
) -> bool {
    if !prev.x.is_finite()
        || !prev.y.is_finite()
        || !curr.x.is_finite()
        || !curr.y.is_finite()
        || !next.x.is_finite()
        || !next.y.is_finite()
    {
        return false;
    }
    let prev = Point::new(sanitize_coord(prev.x), sanitize_coord(prev.y));
    let curr = Point::new(sanitize_coord(curr.x), sanitize_coord(curr.y));
    let next = Point::new(sanitize_coord(next.x), sanitize_coord(next.y));
    let corner_radius = sanitize_dim(corner_radius);
    let vin = prev - curr;
    let vout = next - curr;
    let len_in = vin.hypot();
    let len_out = vout.hypot();
    if len_in < 1e-6 || len_out < 1e-6 {
        if is_first {
            path.move_to(curr);
        } else {
            path.line_to(curr);
        }
        return true;
    }

    let uin = vin / len_in;
    let uout = vout / len_out;
    let cos_theta = (uin.dot(uout)).clamp(-1.0, 1.0);
    let theta = cos_theta.acos();
    let tan_half = (theta * 0.5).tan();
    if !tan_half.is_finite() || tan_half.abs() < 1e-4 || (PI - theta).abs() < 1e-3 {
        if is_first {
            path.move_to(curr);
        } else {
            path.line_to(curr);
        }
        return true;
    }

    let max_d = 0.495 * len_in.min(len_out);
    let base_d = corner_radius / tan_half;
    let d = if is_continuous {
        (base_d * (1.0 + smoothing * 0.46)).min(max_d)
    } else {
        base_d.min(max_d)
    };

    let a = curr + uin * d;
    let b = curr + uout * d;
    if is_first {
        path.move_to(a);
    } else {
        path.line_to(a);
    }

    match style {
        CornerStyle::Chamfer => path.line_to(b),
        CornerStyle::Round if is_continuous => {
            let handle = d * (0.55 + smoothing * 0.25).clamp(0.5, 0.85);
            path.curve_to(a - uin * handle, b - uout * handle, b);
        }
        CornerStyle::Round => {
            let r_eff = d * tan_half;
            let sweep = PI - theta;
            let handle = (r_eff * (4.0 / 3.0) * (sweep * 0.25).tan()).min(d * 0.99);
            path.curve_to(a - uin * handle, b - uout * handle, b);
        }
        CornerStyle::Concave => {
            let opp = Point::new(a.x + b.x - curr.x, a.y + b.y - curr.y);
            let k = (4.0 / 3.0) * FRAC_PI_8.tan();
            path.curve_to(a + (opp - a) * k, b + (opp - b) * k, b);
        }
        CornerStyle::Notch => {
            let opp = Point::new(a.x + b.x - curr.x, a.y + b.y - curr.y);
            path.line_to(opp);
            path.line_to(b);
        }
    }
    true
}

// ============================================================================
// Path Simplification (RDP + Least-Squares Cubic Curve Fitting)
// ============================================================================

/// Simplify a `BezPath` using Ramer-Douglas-Peucker decimation followed by
/// chord-length least-squares cubic Bézier fitting on each subpath.
pub fn simplify_path(path: &BezPath, tolerance: f64) -> BezPath {
    let tol = sanitize_f64(tolerance, 1.0, 1e-4, 1e4);
    let mut out = BezPath::new();

    for (pts, closed) in flatten_to_subpaths(path, (tol * 0.25).clamp(1e-4, 2.0)) {
        if pts.len() < 2 {
            continue;
        }
        let simplified = simplify_polyline_rdp(&pts, tol, closed);
        if simplified.len() < 2 {
            continue;
        }
        if simplified.len() == 2 {
            out.move_to(simplified[0]);
            out.line_to(simplified[1]);
            if closed {
                out.close_path();
            }
            continue;
        }

        let cubics = fit_cubics_to_polyline(&simplified, tol * 1.5, closed);
        if cubics.is_empty() {
            out.move_to(simplified[0]);
            for &p in &simplified[1..] {
                out.line_to(p);
            }
            if closed {
                out.close_path();
            }
        } else {
            out.move_to(cubics[0].p0);
            for c in &cubics {
                let d1 = (c.p1 - c.p0).hypot();
                let d2 = (c.p2 - c.p3).hypot();
                let chord = c.p3 - c.p0;
                let clen = chord.hypot();
                if clen <= 1e-9 {
                    continue;
                }
                let unit = chord / clen;
                let dev1 = ((c.p1 - c.p0).cross(unit)).abs();
                let dev2 = ((c.p2 - c.p0).cross(unit)).abs();
                if (d1 < 1e-6 && d2 < 1e-6) || (dev1 <= tol * 0.05 && dev2 <= tol * 0.05) {
                    out.line_to(c.p3);
                } else {
                    out.curve_to(c.p1, c.p2, c.p3);
                }
            }
            if closed {
                out.close_path();
            }
        }
    }
    out
}

/// Flatten a `BezPath` into finite, deduplicated `(points, closed)` polylines.
pub(crate) fn flatten_to_subpaths(path: &BezPath, tolerance: f64) -> Vec<(Vec<Point>, bool)> {
    let tol = sanitize_f64(tolerance, DEFAULT_ARC_TOLERANCE, 1e-4, 4.0);
    let mut subpaths: Vec<(Vec<Point>, bool)> = Vec::new();
    let mut current: Vec<Point> = Vec::new();

    kurbo::flatten(path.iter().filter(|el| el_is_finite(*el)), tol, |el| match el {
        PathEl::MoveTo(p) => {
            if !current.is_empty() {
                subpaths.push((std::mem::take(&mut current), false));
            }
            current.push(Point::new(sanitize_coord(p.x), sanitize_coord(p.y)));
        }
        PathEl::LineTo(p) => {
            let pt = Point::new(sanitize_coord(p.x), sanitize_coord(p.y));
            if current.last().map(|&last| (last - pt).hypot2() > 1e-12).unwrap_or(true) {
                current.push(pt);
            }
        }
        PathEl::ClosePath => {
            if !current.is_empty() {
                if current.len() > 2 {
                    if let (Some(&first), Some(&last)) = (current.first(), current.last()) {
                        if (first - last).hypot2() <= 1e-12 {
                            current.pop();
                        }
                    }
                }
                subpaths.push((std::mem::take(&mut current), true));
            }
        }
        PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
    });

    if !current.is_empty() {
        subpaths.push((current, false));
    }
    subpaths
}

pub(crate) fn el_is_finite(el: PathEl) -> bool {
    match el {
        PathEl::MoveTo(p) | PathEl::LineTo(p) => p.x.is_finite() && p.y.is_finite(),
        PathEl::QuadTo(p1, p2) => {
            p1.x.is_finite() && p1.y.is_finite() && p2.x.is_finite() && p2.y.is_finite()
        }
        PathEl::CurveTo(p1, p2, p3) => {
            p1.x.is_finite()
                && p1.y.is_finite()
                && p2.x.is_finite()
                && p2.y.is_finite()
                && p3.x.is_finite()
                && p3.y.is_finite()
        }
        PathEl::ClosePath => true,
    }
}

/// Iterative Ramer-Douglas-Peucker polyline simplification (stack-safe on large inputs).
pub fn simplify_polyline_rdp(pts: &[Point], epsilon: f64, closed: bool) -> Vec<Point> {
    if pts.len() <= 2 || epsilon <= 0.0 {
        return pts.to_vec();
    }
    let work: Vec<Point> = if closed {
        let mut v = pts.to_vec();
        if (v[0] - v[v.len() - 1]).hypot2() > 1e-12 {
            v.push(v[0]);
        }
        v
    } else {
        pts.to_vec()
    };

    let n = work.len();
    let eps_sq = epsilon * epsilon;
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;

    let mut stack = vec![(0usize, n - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let a = work[start];
        let b = work[end];
        let ab = b - a;
        let len_sq = ab.hypot2();

        let mut max_d2 = -1.0_f64;
        let mut max_idx = start;
        for (i, &p) in work.iter().enumerate().take(end).skip(start + 1) {
            let d2 = if len_sq <= 1e-18 {
                (p - a).hypot2()
            } else {
                let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
                let proj = a + ab * t;
                (p - proj).hypot2()
            };
            if d2 > max_d2 {
                max_d2 = d2;
                max_idx = i;
            }
        }
        if max_d2 > eps_sq && max_idx > start && max_idx < end {
            keep[max_idx] = true;
            stack.push((start, max_idx));
            stack.push((max_idx, end));
        }
    }

    let mut out: Vec<Point> = work
        .into_iter()
        .enumerate()
        .filter_map(|(i, p)| keep[i].then_some(p))
        .collect();
    if closed && out.len() > 2 && (out[0] - out[out.len() - 1]).hypot2() <= 1e-12 {
        out.pop();
    }
    out
}

/// Fit piecewise cubic Bézier curves to `pts` within `max_error`.
pub fn fit_cubics_to_polyline(pts: &[Point], max_error: f64, closed: bool) -> Vec<CubicBez> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let err = sanitize_f64(max_error, 1.0, 1e-4, 1e4);
    let mut work = pts.to_vec();
    if closed && (work[0] - work[work.len() - 1]).hypot2() > 1e-12 {
        work.push(work[0]);
    }
    if work.len() == 2 {
        let p0 = work[0];
        let p3 = work[1];
        let p1 = p0.lerp(p3, 1.0 / 3.0);
        let p2 = p0.lerp(p3, 2.0 / 3.0);
        return vec![CubicBez::new(p0, p1, p2, p3)];
    }

    // Split at sharp corners (> 45° turn) so hard edges remain crisp.
    let mut corners = vec![0usize];
    for i in 1..(work.len() - 1) {
        let v1 = work[i] - work[i - 1];
        let v2 = work[i + 1] - work[i];
        let l1 = v1.hypot();
        let l2 = v2.hypot();
        if l1 > 1e-9 && l2 > 1e-9 {
            let cos_a = (v1.dot(v2) / (l1 * l2)).clamp(-1.0, 1.0);
            if cos_a < FRAC_PI_4.cos() {
                corners.push(i);
            }
        }
    }
    corners.push(work.len() - 1);

    let mut out = Vec::new();
    for pair in corners.windows(2) {
        let span = &work[pair[0]..=pair[1]];
        if span.len() < 2 {
            continue;
        }
        let t_hat1 = normalize_vec(span[1] - span[0]);
        let t_hat2 = normalize_vec(span[span.len() - 2] - span[span.len() - 1]);
        fit_cubic_span(span, t_hat1, t_hat2, err * err, 0, &mut out);
    }
    out
}

fn normalize_vec(v: Vec2) -> Vec2 {
    let len = v.hypot();
    if len > 1e-12 {
        v / len
    } else {
        Vec2::new(1.0, 0.0)
    }
}

fn fit_cubic_span(
    pts: &[Point],
    t_hat1: Vec2,
    t_hat2: Vec2,
    err_sq: f64,
    depth: u32,
    out: &mut Vec<CubicBez>,
) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    if n == 2 {
        let dist = (pts[1] - pts[0]).hypot() / 3.0;
        out.push(CubicBez::new(
            pts[0],
            pts[0] + t_hat1 * dist,
            pts[1] + t_hat2 * dist,
            pts[1],
        ));
        return;
    }

    let mut u = vec![0.0_f64; n];
    for i in 1..n {
        u[i] = u[i - 1] + (pts[i] - pts[i - 1]).hypot();
    }
    let total = u[n - 1];
    if total <= 1e-12 {
        return;
    }
    for ui in &mut u {
        *ui /= total;
    }

    let mut bez = generate_bezier(pts, &u, t_hat1, t_hat2);
    let (mut max_err, mut split) = compute_max_cubic_error(pts, &bez, &u);
    if max_err < err_sq || depth >= 12 {
        out.push(bez);
        return;
    }

    // Attempt a few Newton-Raphson reparameterizations if close to tolerance.
    if max_err < err_sq * 16.0 {
        for _ in 0..4 {
            reparameterize(pts, &mut u, &bez);
            bez = generate_bezier(pts, &u, t_hat1, t_hat2);
            let (e, s) = compute_max_cubic_error(pts, &bez, &u);
            max_err = e;
            split = s;
            if max_err < err_sq {
                out.push(bez);
                return;
            }
        }
    }

    let split = split.clamp(1, n - 2);
    let mid_tan = normalize_vec(pts[split - 1] - pts[split + 1]);
    fit_cubic_span(&pts[..=split], t_hat1, mid_tan, err_sq, depth + 1, out);
    fit_cubic_span(&pts[split..], -mid_tan, t_hat2, err_sq, depth + 1, out);
}

fn generate_bezier(pts: &[Point], u: &[f64], t_hat1: Vec2, t_hat2: Vec2) -> CubicBez {
    let p0 = pts[0];
    let p3 = pts[pts.len() - 1];
    let mut c = [[0.0_f64; 2]; 2];
    let mut x = [0.0_f64; 2];

    for (i, &p) in pts.iter().enumerate() {
        let t = u[i];
        let mt = 1.0 - t;
        let b0 = mt * mt * mt;
        let b1 = 3.0 * mt * mt * t;
        let b2 = 3.0 * mt * t * t;
        let b3 = t * t * t;
        let a1 = t_hat1 * b1;
        let a2 = t_hat2 * b2;

        c[0][0] += a1.dot(a1);
        c[0][1] += a1.dot(a2);
        c[1][0] = c[0][1];
        c[1][1] += a2.dot(a2);

        let base = p0.to_vec2() * (b0 + b1) + p3.to_vec2() * (b2 + b3);
        let tmp = p.to_vec2() - base;
        x[0] += a1.dot(tmp);
        x[1] += a2.dot(tmp);
    }

    let det = c[0][0] * c[1][1] - c[0][1] * c[1][0];
    let (alpha_l, alpha_r) = if det.abs() > 1e-12 {
        (
            (x[0] * c[1][1] - c[0][1] * x[1]) / det,
            (c[0][0] * x[1] - x[0] * c[1][0]) / det,
        )
    } else {
        (0.0, 0.0)
    };

    let seg_len = (p3 - p0).hypot();
    let eps = 1e-6 * seg_len;
    if alpha_l < eps || alpha_r < eps {
        let d = seg_len / 3.0;
        CubicBez::new(p0, p0 + t_hat1 * d, p3 + t_hat2 * d, p3)
    } else {
        CubicBez::new(p0, p0 + t_hat1 * alpha_l, p3 + t_hat2 * alpha_r, p3)
    }
}

fn compute_max_cubic_error(pts: &[Point], bez: &CubicBez, u: &[f64]) -> (f64, usize) {
    let mut max_d2 = 0.0_f64;
    let mut split = pts.len() / 2;
    for (i, &p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let q = bez.eval(u[i]);
        let d2 = (q - p).hypot2();
        if d2 >= max_d2 {
            max_d2 = d2;
            split = i;
        }
    }
    (max_d2, split)
}

fn reparameterize(pts: &[Point], u: &mut [f64], bez: &CubicBez) {
    let q1 = QuadBez::new(
        ((bez.p1 - bez.p0) * 3.0).to_point(),
        ((bez.p2 - bez.p1) * 3.0).to_point(),
        ((bez.p3 - bez.p2) * 3.0).to_point(),
    );
    let d2_a = (q1.p1 - q1.p0) * 2.0;
    let d2_b = (q1.p2 - q1.p1) * 2.0;
    for i in 1..(pts.len() - 1) {
        let t = u[i];
        let p = bez.eval(t) - pts[i];
        let d1 = q1.eval(t).to_vec2();
        let d2 = d2_a * (1.0 - t) + d2_b * t;
        let denom = d1.dot(d1) + p.dot(d2);
        if denom.abs() > 1e-12 {
            u[i] = (t - p.dot(d1) / denom).clamp(0.0, 1.0);
        }
    }
}

// ============================================================================
// Freehand Pressure / Velocity Stroke Smoothing
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct SmoothSample {
    pt: Point,
    pressure: f64,
    dir: Vec2,
    running_len: f64,
}

/// Generate a closed variable-width outline `BezPath` from `(x, y, pressure)`
/// samples using streamline smoothing, velocity-simulated pressure, tapering,
/// and semicircular caps matching the existing freehand stroke feel.
pub fn smooth_stroke(
    raw_points: &[(f64, f64, Option<f32>)],
    options: &FreehandStrokeOptions,
    base_width: f64,
) -> BezPath {
    let mut opts = options.clone();
    opts.sanitize();

    let mut filtered: Vec<(Point, Option<f64>)> = raw_points
        .iter()
        .filter(|&&(x, y, _)| x.is_finite() && y.is_finite())
        .map(|&(x, y, p)| {
            let pr = p
                .filter(|v| v.is_finite())
                .map(|v| sanitize_f64(f64::from(v), 0.5, 0.0, 1.0));
            (Point::new(sanitize_coord(x), sanitize_coord(y)), pr)
        })
        .collect();

    if filtered.is_empty() {
        return BezPath::new();
    }

    let size = (sanitize_dim(base_width) * opts.width_scale).clamp(0.5, 1024.0);

    // 1. Optional RDP simplification.
    if opts.simplification_tolerance > 0.01 && filtered.len() > 2 {
        filtered = simplify_pressure_points(&filtered, opts.simplification_tolerance);
    }

    // 2. Optional max-spacing subdivision.
    if opts.max_subdivision_spacing >= 1.0 && filtered.len() >= 2 {
        filtered = subdivide_pressure_points(&filtered, opts.max_subdivision_spacing);
    }

    if filtered.len() == 1 {
        let (pt, pr) = filtered[0];
        let r = freehand_radius(size, opts.thinning, pr.unwrap_or(0.5));
        return circle_bezpath(pt, r);
    }

    // 3. Streamline EMA + velocity-based pressure simulation.
    let alpha = 0.15 + (1.0 - opts.streamline) * 0.85;
    let mut samples = Vec::with_capacity(filtered.len());
    let mut prev_pos = filtered[0].0;
    let mut prev_pressure = filtered[0].1.unwrap_or(0.5);
    let mut running_len = 0.0_f64;

    samples.push(SmoothSample {
        pt: prev_pos,
        pressure: prev_pressure,
        dir: Vec2::new(1.0, 0.0),
        running_len: 0.0,
    });

    for (idx, &(pt, pr_opt)) in filtered.iter().enumerate().skip(1) {
        let is_last = idx + 1 == filtered.len();
        let next_pos = if is_last {
            pt
        } else {
            prev_pos + (pt - prev_pos) * alpha
        };
        let delta = next_pos - prev_pos;
        let dist = delta.hypot();
        if dist <= 1e-4 && !is_last {
            continue;
        }
        let dir = if dist > 1e-6 {
            delta / dist
        } else {
            samples.last().map(|s| s.dir).unwrap_or(Vec2::new(1.0, 0.0))
        };
        let pressure = match pr_opt {
            Some(p) => p,
            None => {
                let sp = (dist / size.max(1.0)).min(1.0);
                let rp = (1.0 - sp).min(1.0);
                (prev_pressure + (rp - prev_pressure) * (sp * 0.275)).clamp(0.0, 1.0)
            }
        };
        running_len += dist;
        samples.push(SmoothSample {
            pt: next_pos,
            pressure,
            dir,
            running_len,
        });
        prev_pos = next_pos;
        prev_pressure = pressure;
    }

    if samples.len() >= 2 {
        samples[0].dir = samples[1].dir;
    }
    let total_len = samples.last().map(|s| s.running_len).unwrap_or(0.0);
    if total_len <= 0.25 || samples.len() < 2 {
        let r = freehand_radius(size, opts.thinning, samples[0].pressure);
        return circle_bezpath(samples[0].pt, r);
    }

    // 4. Taper spans.
    let (taper_start, taper_end) = match opts.taper_mode {
        FreehandTaperMode::None => (0.0, 0.0),
        FreehandTaperMode::Full => (total_len * 0.5, total_len * 0.5),
        FreehandTaperMode::Distance => {
            let d = opts.taper_distance.max(0.0).min(total_len * 0.5);
            (d, d)
        }
    };

    // 5. Left/right variable-radius ribs with averaged tangent & reversal fan.
    let min_dist_sq = (size * opts.smoothing).powi(2);
    let mut left_pts = Vec::with_capacity(samples.len());
    let mut right_pts = Vec::with_capacity(samples.len());
    let mut prev_left = samples[0].pt;
    let mut prev_right = samples[0].pt;
    let mut prev_dir = samples[0].dir;
    let mut first_radius = freehand_radius(size, opts.thinning, samples[0].pressure);
    let mut last_radius = first_radius;

    let n = samples.len();
    for (i, s) in samples.iter().enumerate() {
        let is_first = i == 0;
        let is_last = i + 1 == n;
        let mut r = freehand_radius(size, opts.thinning, s.pressure);
        if taper_start > 1e-4 && s.running_len < taper_start {
            let u = (s.running_len / taper_start).clamp(0.0, 1.0);
            r *= (u * (2.0 - u)).max(0.04);
        }
        let dist_end = (total_len - s.running_len).max(0.0);
        if taper_end > 1e-4 && dist_end < taper_end {
            let u = (dist_end / taper_end).clamp(0.0, 1.0);
            r *= (u * (2.0 - u)).max(0.04);
        }
        r = r.max(0.15);
        if is_first {
            first_radius = r;
        }
        if is_last {
            last_radius = r;
        }

        let dir = if !is_first && !is_last {
            let avg = s.dir + samples[i + 1].dir;
            if avg.hypot() > 1e-5 {
                avg / avg.hypot()
            } else {
                s.dir
            }
        } else {
            s.dir
        };

        let dot = prev_dir.dot(dir);
        let perp = Vec2::new(-dir.y, dir.x);
        let lp = s.pt + perp * r;
        let rp = s.pt - perp * r;

        if !is_first && dot < -0.15 {
            let start_ang = (prev_right.y - s.pt.y).atan2(prev_right.x - s.pt.x);
            for step in 1..=6 {
                let ang = start_ang + PI * (step as f64 / 6.0);
                let unit = Vec2::new(ang.cos(), ang.sin());
                left_pts.push(s.pt + unit * r);
                right_pts.push(s.pt - unit * r);
            }
        }

        if is_first
            || is_last
            || (lp - prev_left).hypot2() >= min_dist_sq
            || (rp - prev_right).hypot2() >= min_dist_sq
        {
            left_pts.push(lp);
            right_pts.push(rp);
            prev_left = lp;
            prev_right = rp;
        }
        prev_dir = dir;
    }

    if left_pts.is_empty() || right_pts.is_empty() {
        return BezPath::new();
    }

    // 6. Stitch closed contour: left -> end cap -> reversed right -> start cap.
    let mut outline = Vec::with_capacity(left_pts.len() + right_pts.len() + 20);
    outline.extend_from_slice(&left_pts);

    let last_pt = samples[n - 1].pt;
    if opts.end_cap && taper_end <= 1e-4 && last_radius > 0.4 {
        append_semicircle_cap(
            &mut outline,
            last_pt,
            *left_pts.last().unwrap(),
            *right_pts.last().unwrap(),
            samples[n - 1].dir,
            8,
        );
    } else if taper_end > 1e-4 {
        outline.push(last_pt);
    }

    for &p in right_pts.iter().rev() {
        outline.push(p);
    }

    let first_pt = samples[0].pt;
    if opts.start_cap && taper_start <= 1e-4 && first_radius > 0.4 {
        append_semicircle_cap(
            &mut outline,
            first_pt,
            right_pts[0],
            left_pts[0],
            -samples[0].dir,
            8,
        );
    } else if taper_start > 1e-4 {
        outline.push(first_pt);
    }

    let mut path = BezPath::new();
    if outline.len() >= 3 {
        path.move_to(outline[0]);
        for &p in &outline[1..] {
            path.line_to(p);
        }
        path.close_path();
    }
    path
}

fn freehand_radius(size: f64, thinning: f64, pressure: f64) -> f64 {
    (size * (0.5 - thinning * (0.5 - pressure))).max(0.25)
}

fn circle_bezpath(center: Point, radius: f64) -> BezPath {
    let r = radius.max(0.5);
    let mut p = ellipse_path(r * 2.0, r * 2.0);
    p.apply_affine(Affine::translate((center.x - r, center.y - r)));
    p
}

fn append_semicircle_cap(
    out: &mut Vec<Point>,
    center: Point,
    from: Point,
    to: Point,
    outward_dir: Vec2,
    steps: usize,
) {
    let r = (from - center).hypot();
    if r <= 0.25 {
        return;
    }
    let a0 = (from.y - center.y).atan2(from.x - center.x);
    let a1 = (to.y - center.y).atan2(to.x - center.x);
    let mut delta = a1 - a0;
    while delta > PI {
        delta -= TAU;
    }
    while delta < -PI {
        delta += TAU;
    }
    let mid_a = a0 + delta * 0.5;
    if mid_a.cos() * outward_dir.x + mid_a.sin() * outward_dir.y < 0.0 {
        delta = if delta >= 0.0 { delta - TAU } else { delta + TAU };
    }
    for i in 1..steps {
        let a = a0 + delta * (i as f64 / steps as f64);
        out.push(Point::new(center.x + a.cos() * r, center.y + a.sin() * r));
    }
}

fn simplify_pressure_points(
    pts: &[(Point, Option<f64>)],
    epsilon: f64,
) -> Vec<(Point, Option<f64>)> {
    if pts.len() <= 2 || epsilon <= 0.0 {
        return pts.to_vec();
    }
    let n = pts.len();
    let eps_sq = epsilon * epsilon;
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let a = pts[start].0;
        let b = pts[end].0;
        let ab = b - a;
        let len_sq = ab.hypot2();
        let mut max_d2 = -1.0_f64;
        let mut max_idx = start;
        for (i, &(p, _)) in pts.iter().enumerate().take(end).skip(start + 1) {
            let d2 = if len_sq <= 1e-18 {
                (p - a).hypot2()
            } else {
                let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
                (p - (a + ab * t)).hypot2()
            };
            if d2 > max_d2 {
                max_d2 = d2;
                max_idx = i;
            }
        }
        if max_d2 > eps_sq && max_idx > start && max_idx < end {
            keep[max_idx] = true;
            stack.push((start, max_idx));
            stack.push((max_idx, end));
        }
    }
    pts.iter()
        .enumerate()
        .filter_map(|(i, &item)| keep[i].then_some(item))
        .collect()
}

fn subdivide_pressure_points(
    pts: &[(Point, Option<f64>)],
    max_spacing: f64,
) -> Vec<(Point, Option<f64>)> {
    if pts.len() < 2 || max_spacing < 1.0 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len());
    out.push(pts[0]);
    for pair in pts.windows(2) {
        let (a, pa) = pair[0];
        let (b, pb) = pair[1];
        let dist = (b - a).hypot();
        let segs = (dist / max_spacing).ceil() as usize;
        if segs > 1 {
            let clamped = segs.min(64);
            for k in 1..clamped {
                let u = k as f64 / clamped as f64;
                let pr = match (pa, pb) {
                    (Some(a_p), Some(b_p)) => Some((a_p + (b_p - a_p) * u).clamp(0.0, 1.0)),
                    (Some(a_p), None) => Some(a_p),
                    (None, Some(b_p)) => Some(b_p),
                    (None, None) => None,
                };
                out.push((a.lerp(b, u), pr));
            }
        }
        out.push(pair[1]);
    }
    out
}

// ============================================================================
// VectorNetwork <-> BezPath Conversion, Vertex Rounding, Handle Mirroring
// ============================================================================

/// Convert a [`VectorNetwork`] to a `kurbo::BezPath` (y-down coordinates).
///
/// When `network.regions` is non-empty, closed region loops are emitted;
/// otherwise segment chains are emitted in order (preserving cubic tangents).
pub fn network_to_bezpath(network: &VectorNetwork) -> BezPath {
    let mut path = BezPath::new();
    if !network.regions.is_empty() {
        for region in &network.regions {
            for lp in &region.loops {
                append_segment_loop(&mut path, network, lp, true);
            }
        }
        return path;
    }

    let mut last_end: Option<usize> = None;
    for seg in &network.segments {
        let (Some(v0), Some(v1)) = (
            network.vertices.get(seg.start),
            network.vertices.get(seg.end),
        ) else {
            continue;
        };
        if !v0.x.is_finite() || !v0.y.is_finite() || !v1.x.is_finite() || !v1.y.is_finite() {
            continue;
        }
        let p0 = Point::new(sanitize_coord(v0.x), sanitize_coord(v0.y));
        let p1 = Point::new(sanitize_coord(v1.x), sanitize_coord(v1.y));
        if last_end != Some(seg.start) {
            path.move_to(p0);
        }
        emit_network_segment(&mut path, p0, p1, seg);
        last_end = Some(seg.end);
    }
    path
}

fn append_segment_loop(
    path: &mut BezPath,
    network: &VectorNetwork,
    seg_indices: &[usize],
    close: bool,
) {
    let mut started = false;
    let mut cur_v: Option<usize> = None;
    for &idx in seg_indices {
        let Some(seg) = network.segments.get(idx) else {
            continue;
        };
        let (Some(v0), Some(v1)) = (
            network.vertices.get(seg.start),
            network.vertices.get(seg.end),
        ) else {
            continue;
        };
        if !v0.x.is_finite() || !v0.y.is_finite() || !v1.x.is_finite() || !v1.y.is_finite() {
            continue;
        }
        let p0 = Point::new(sanitize_coord(v0.x), sanitize_coord(v0.y));
        let p1 = Point::new(sanitize_coord(v1.x), sanitize_coord(v1.y));
        if !started {
            path.move_to(p0);
            started = true;
            cur_v = Some(seg.start);
        }
        if cur_v == Some(seg.start) {
            emit_network_segment(path, p0, p1, seg);
            cur_v = Some(seg.end);
        } else if cur_v == Some(seg.end) {
            // Segment is reversed relative to loop traversal.
            let rev = VectorSegment {
                start: seg.end,
                end: seg.start,
                tangent_start: seg.tangent_end,
                tangent_end: seg.tangent_start,
            };
            emit_network_segment(path, p1, p0, &rev);
            cur_v = Some(seg.start);
        } else {
            path.line_to(p0);
            emit_network_segment(path, p0, p1, seg);
            cur_v = Some(seg.end);
        }
    }
    if started && close {
        path.close_path();
    }
}

fn emit_network_segment(path: &mut BezPath, p0: Point, p1: Point, seg: &VectorSegment) {
    let ts0 = sanitize_coord(seg.tangent_start[0]);
    let ts1 = sanitize_coord(seg.tangent_start[1]);
    let te0 = sanitize_coord(seg.tangent_end[0]);
    let te1 = sanitize_coord(seg.tangent_end[1]);
    let has_t = ts0.abs() > 1e-9 || ts1.abs() > 1e-9 || te0.abs() > 1e-9 || te1.abs() > 1e-9;
    if has_t {
        path.curve_to(
            Point::new(p0.x + ts0, p0.y + ts1),
            Point::new(p1.x + te0, p1.y + te1),
            p1,
        );
    } else {
        path.line_to(p1);
    }
}

/// Convert a `kurbo::BezPath` into a sanitized [`VectorNetwork`], elevating
/// quadratics to exact cubic tangents and recording closed subpaths as region loops.
pub fn bezpath_to_network(path: &BezPath) -> VectorNetwork {
    let mut vertices: Vec<VectorVertex> = Vec::new();
    let mut segments: Vec<VectorSegment> = Vec::new();
    let mut loops: Vec<Vec<usize>> = Vec::new();

    let mut start_v: Option<usize> = None;
    let mut cur_v: Option<usize> = None;
    let mut cur_loop: Vec<usize> = Vec::new();

    let finish_open = |start_v: &mut Option<usize>,
                       cur_v: &mut Option<usize>,
                       cur_loop: &mut Vec<usize>| {
        *start_v = None;
        *cur_v = None;
        cur_loop.clear();
    };

    for el in path.iter() {
        if !el_is_finite(el) {
            continue;
        }
        match el {
            PathEl::MoveTo(p) => {
                finish_open(&mut start_v, &mut cur_v, &mut cur_loop);
                let idx = vertices.len();
                vertices.push(VectorVertex::new(p.x, p.y));
                start_v = Some(idx);
                cur_v = Some(idx);
            }
            PathEl::LineTo(p) => {
                let Some(from) = cur_v else {
                    let idx = vertices.len();
                    vertices.push(VectorVertex::new(p.x, p.y));
                    start_v = Some(idx);
                    cur_v = Some(idx);
                    continue;
                };
                let fp = Point::new(vertices[from].x, vertices[from].y);
                let tp = Point::new(sanitize_coord(p.x), sanitize_coord(p.y));
                if (tp - fp).hypot2() <= 1e-12 {
                    continue;
                }
                let to = vertices.len();
                vertices.push(VectorVertex::new(tp.x, tp.y));
                let s_idx = segments.len();
                segments.push(VectorSegment::line(from, to));
                cur_loop.push(s_idx);
                cur_v = Some(to);
            }
            PathEl::QuadTo(p1, p2) => {
                let Some(from) = cur_v else { continue };
                let p0 = Point::new(vertices[from].x, vertices[from].y);
                let q1 = Point::new(sanitize_coord(p1.x), sanitize_coord(p1.y));
                let p3 = Point::new(sanitize_coord(p2.x), sanitize_coord(p2.y));
                if (p3 - p0).hypot2() <= 1e-12 && (q1 - p0).hypot2() <= 1e-12 {
                    continue;
                }
                let c1 = p0 + (q1 - p0) * (2.0 / 3.0);
                let c2 = p3 + (q1 - p3) * (2.0 / 3.0);
                let to = vertices.len();
                vertices.push(VectorVertex::new(p3.x, p3.y));
                let s_idx = segments.len();
                segments.push(VectorSegment {
                    start: from,
                    end: to,
                    tangent_start: [c1.x - p0.x, c1.y - p0.y],
                    tangent_end: [c2.x - p3.x, c2.y - p3.y],
                });
                cur_loop.push(s_idx);
                cur_v = Some(to);
            }
            PathEl::CurveTo(p1, p2, p3) => {
                let Some(from) = cur_v else { continue };
                let p0 = Point::new(vertices[from].x, vertices[from].y);
                let c1 = Point::new(sanitize_coord(p1.x), sanitize_coord(p1.y));
                let c2 = Point::new(sanitize_coord(p2.x), sanitize_coord(p2.y));
                let end = Point::new(sanitize_coord(p3.x), sanitize_coord(p3.y));
                if (end - p0).hypot2() <= 1e-12
                    && (c1 - p0).hypot2() <= 1e-12
                    && (c2 - p0).hypot2() <= 1e-12
                {
                    continue;
                }
                let to = vertices.len();
                vertices.push(VectorVertex::new(end.x, end.y));
                let s_idx = segments.len();
                segments.push(VectorSegment {
                    start: from,
                    end: to,
                    tangent_start: [c1.x - p0.x, c1.y - p0.y],
                    tangent_end: [c2.x - end.x, c2.y - end.y],
                });
                cur_loop.push(s_idx);
                cur_v = Some(to);
            }
            PathEl::ClosePath => {
                if let (Some(sv), Some(cv)) = (start_v, cur_v) {
                    if sv != cv && !cur_loop.is_empty() {
                        let sp = Point::new(vertices[sv].x, vertices[sv].y);
                        let cp = Point::new(vertices[cv].x, vertices[cv].y);
                        if (sp - cp).hypot2() <= 1e-12 {
                            // Merge duplicate closing vertex into start vertex.
                            if let Some(&last_seg_idx) = cur_loop.last() {
                                let last_seg = &mut segments[last_seg_idx];
                                if last_seg.end == cv {
                                    last_seg.end = sv;
                                }
                            }
                            if cv == vertices.len() - 1 {
                                vertices.pop();
                            }
                        } else {
                            let s_idx = segments.len();
                            segments.push(VectorSegment::line(cv, sv));
                            cur_loop.push(s_idx);
                        }
                    }
                    if !cur_loop.is_empty() {
                        loops.push(std::mem::take(&mut cur_loop));
                    }
                }
                start_v = None;
                cur_v = None;
            }
        }
    }

    let regions = if loops.is_empty() {
        Vec::new()
    } else {
        vec![VectorRegion {
            winding_rule: WindingRule::NonZero,
            loops,
            fills: Vec::new(),
        }]
    };

    let mut net = VectorNetwork {
        vertices,
        segments,
        regions,
    };
    net.sanitize();
    net
}

/// Convert a [`VectorNetwork`] to a `BezPath` while applying each vertex's
/// `corner_radius` at degree-2 straight-line corners.
pub fn round_network_vertex_corners(
    network: &VectorNetwork,
    style: CornerStyle,
    smoothing: f64,
) -> BezPath {
    let has_radii = network.vertices.iter().any(|v| v.corner_radius > 0.01);
    if !has_radii {
        return network_to_bezpath(network);
    }

    let smooth = sanitize_f64(smoothing, 0.0, 0.0, 1.0);
    let is_continuous = style == CornerStyle::Round && smooth > 0.01;
    let mut path = BezPath::new();

    if !network.regions.is_empty() {
        for region in &network.regions {
            for lp in &region.loops {
                let ordered = extract_loop_vertices(network, lp);
                if ordered.len() < 3 {
                    append_segment_loop(&mut path, network, lp, true);
                    continue;
                }
                let all_straight = lp.iter().all(|&si| {
                    network
                        .segments
                        .get(si)
                        .map(segment_is_straight)
                        .unwrap_or(false)
                });
                if all_straight {
                    let mut pts = Vec::with_capacity(ordered.len());
                    let mut radii = Vec::with_capacity(ordered.len());
                    for &vi in &ordered {
                        let v = &network.vertices[vi];
                        if v.x.is_finite() && v.y.is_finite() {
                            pts.push(Point::new(sanitize_coord(v.x), sanitize_coord(v.y)));
                            radii.push(sanitize_dim(v.corner_radius));
                        }
                    }
                    if pts.len() >= 3 {
                        build_rounded_closed_polyline(
                            &mut path,
                            &pts,
                            &radii,
                            style,
                            smooth,
                            is_continuous,
                        );
                    } else {
                        append_segment_loop(&mut path, network, lp, true);
                    }
                } else {
                    append_segment_loop(&mut path, network, lp, true);
                }
            }
        }
        return path;
    }

    // Open / sequential polyline fallback.
    let all_straight = !network.segments.is_empty()
        && network.segments.iter().all(segment_is_straight);
    if all_straight && network.segments.len() >= 2 {
        let mut pts = Vec::with_capacity(network.segments.len() + 1);
        let mut radii = Vec::with_capacity(network.segments.len() + 1);
        if let Some(first) = network.segments.first() {
            if let Some(v0) = network.vertices.get(first.start) {
                if v0.x.is_finite() && v0.y.is_finite() {
                    pts.push(Point::new(sanitize_coord(v0.x), sanitize_coord(v0.y)));
                    radii.push(sanitize_dim(v0.corner_radius));
                }
            }
        }
        for seg in &network.segments {
            if let Some(v1) = network.vertices.get(seg.end) {
                if v1.x.is_finite() && v1.y.is_finite() {
                    pts.push(Point::new(sanitize_coord(v1.x), sanitize_coord(v1.y)));
                    radii.push(sanitize_dim(v1.corner_radius));
                }
            }
        }
        if pts.len() >= 3 {
            path.move_to(pts[0]);
            for i in 1..(pts.len() - 1) {
                if radii[i] > 0.01 {
                    emit_polyline_corner(
                        &mut path,
                        pts[i - 1],
                        pts[i],
                        pts[i + 1],
                        radii[i],
                        style,
                        smooth,
                        is_continuous,
                        false,
                    );
                } else {
                    path.line_to(pts[i]);
                }
            }
            path.line_to(*pts.last().unwrap());
            return path;
        }
    }

    network_to_bezpath(network)
}

fn segment_is_straight(seg: &VectorSegment) -> bool {
    seg.tangent_start[0].abs() <= 1e-9
        && seg.tangent_start[1].abs() <= 1e-9
        && seg.tangent_end[0].abs() <= 1e-9
        && seg.tangent_end[1].abs() <= 1e-9
}

fn extract_loop_vertices(network: &VectorNetwork, seg_indices: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(seg_indices.len());
    let mut cur: Option<usize> = None;
    for &si in seg_indices {
        let Some(seg) = network.segments.get(si) else {
            return Vec::new();
        };
        if seg.start >= network.vertices.len() || seg.end >= network.vertices.len() {
            return Vec::new();
        }
        match cur {
            None => {
                out.push(seg.start);
                cur = Some(seg.end);
            }
            Some(c) if c == seg.start => {
                out.push(seg.start);
                cur = Some(seg.end);
            }
            Some(c) if c == seg.end => {
                out.push(seg.end);
                cur = Some(seg.start);
            }
            Some(_) => return Vec::new(),
        }
    }
    out
}

/// Enforce a vertex's [`HandleMirroring`] rule after one incident tangent handle moves.
///
/// Updates all *other* tangent handles anchored at `vertex_idx` when the vertex
/// has `Angle` or `AngleAndLength` mirroring enabled.
pub fn apply_handle_mirroring(
    network: &mut VectorNetwork,
    vertex_idx: usize,
    moved_seg_idx: usize,
    moved_start: bool,
) {
    let Some(vertex) = network.vertices.get(vertex_idx) else {
        return;
    };
    let mode = vertex.handle_mirroring;
    if mode == HandleMirroring::None {
        return;
    }
    let Some(moved_seg) = network.segments.get(moved_seg_idx) else {
        return;
    };
    let matches_vertex = if moved_start {
        moved_seg.start == vertex_idx
    } else {
        moved_seg.end == vertex_idx
    };
    if !matches_vertex {
        return;
    }

    let raw = if moved_start {
        moved_seg.tangent_start
    } else {
        moved_seg.tangent_end
    };
    let t = Vec2::new(sanitize_coord(raw[0]), sanitize_coord(raw[1]));
    let len = t.hypot();
    if len <= 1e-9 {
        return;
    }
    let opp_dir = -t / len;

    for (idx, seg) in network.segments.iter_mut().enumerate() {
        if seg.start == vertex_idx && !(idx == moved_seg_idx && moved_start) {
            let target_len = match mode {
                HandleMirroring::AngleAndLength => len,
                HandleMirroring::Angle => Vec2::new(
                    sanitize_coord(seg.tangent_start[0]),
                    sanitize_coord(seg.tangent_start[1]),
                )
                .hypot(),
                HandleMirroring::None => unreachable!(),
            };
            seg.tangent_start = [
                sanitize_coord(opp_dir.x * target_len),
                sanitize_coord(opp_dir.y * target_len),
            ];
        }
        if seg.end == vertex_idx && !(idx == moved_seg_idx && !moved_start) {
            let target_len = match mode {
                HandleMirroring::AngleAndLength => len,
                HandleMirroring::Angle => Vec2::new(
                    sanitize_coord(seg.tangent_end[0]),
                    sanitize_coord(seg.tangent_end[1]),
                )
                .hypot(),
                HandleMirroring::None => unreachable!(),
            };
            seg.tangent_end = [
                sanitize_coord(opp_dir.x * target_len),
                sanitize_coord(opp_dir.y * target_len),
            ];
        }
    }
}
