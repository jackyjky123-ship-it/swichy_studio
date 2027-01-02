//! Native Shape strip data model (`ShapeStripData`, `ShapeKind`, `RoundingStrategy`,
//! `ShapeStroke`, `ShapeShadow`, `ResolvedShape`), clip-local keyframe resolution
//! (`resolve_shape_for_clip`), and legacy transient single-layer [`MotionScene`] builder.

use crate::modifiers::{evaluate_clip_color_at, evaluate_clip_property_at, evaluate_clip_step_at};
use crate::motion_scene::{ColorRgba, LayerKind, LayerStroke, MotionLayer, MotionScene};
use crate::project::{BlendMode, Clip, ClipTransform};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Default fill color for newly created Shape layers (Anakot accent blue).
pub const DEFAULT_SHAPE_FILL: &str = "#3584e4";
/// Default stroke color when a Shape stroke is enabled.
pub const DEFAULT_SHAPE_STROKE_COLOR: &str = "#ffffff";
/// Default stroke width in canvas pixels.
pub const DEFAULT_SHAPE_STROKE_WIDTH: f32 = 4.0;
/// Default shadow color (black).
pub const DEFAULT_SHAPE_SHADOW_COLOR: &str = "#000000";
/// Default shadow direction in degrees (down-right).
pub const DEFAULT_SHAPE_SHADOW_DIRECTION_DEGREES: f32 = 45.0;
/// Default shape width in canvas pixels (Shrimply 300x300 default).
pub const DEFAULT_SHAPE_WIDTH: f32 = 300.0;
/// Default shape height in canvas pixels (Shrimply 300x300 default).
pub const DEFAULT_SHAPE_HEIGHT: f32 = 300.0;
/// Default corner radius in canvas pixels.
pub const DEFAULT_SHAPE_CORNER_RADIUS: f32 = 0.0;
/// Default star point count.
pub const DEFAULT_STAR_POINTS: u32 = 5;
/// Default star inner radius percentage.
pub const DEFAULT_STAR_INNER_RADIUS_PERCENT: f32 = 45.0;
/// Default arrow shaft width percentage.
pub const DEFAULT_ARROW_SHAFT_WIDTH_PERCENT: f32 = 40.0;
/// Default arrow head length percentage.
pub const DEFAULT_ARROW_HEAD_LENGTH_PERCENT: f32 = 40.0;
/// Default cross arm thickness percentage.
pub const DEFAULT_CROSS_ARM_THICKNESS_PERCENT: f32 = 33.0;
/// Default ellipse inner radius percentage (0 = solid ellipse, >0 = ring/donut).
pub const DEFAULT_ELLIPSE_INNER_RADIUS_PERCENT: f32 = 0.0;
/// Default ellipse completion angle in degrees (360 = full ellipse).
pub const DEFAULT_ELLIPSE_COMPLETION_DEGREES: f32 = 360.0;

const MIN_SHAPE_DIM: f32 = 1.0;
const MAX_SHAPE_DIM: f32 = 4096.0;
const MAX_RASTER_DIM: u32 = 4096;

fn default_shape_width() -> f32 {
    DEFAULT_SHAPE_WIDTH
}

fn default_shape_height() -> f32 {
    DEFAULT_SHAPE_HEIGHT
}

fn default_shape_corner_radius() -> f32 {
    DEFAULT_SHAPE_CORNER_RADIUS
}

fn default_shape_fill() -> Option<String> {
    Some(DEFAULT_SHAPE_FILL.to_string())
}

fn default_shape_stroke_color() -> String {
    DEFAULT_SHAPE_STROKE_COLOR.to_string()
}

fn default_shape_stroke_width() -> f32 {
    DEFAULT_SHAPE_STROKE_WIDTH
}

fn default_shape_shadow_color() -> String {
    DEFAULT_SHAPE_SHADOW_COLOR.to_string()
}

fn default_shape_shadow_direction() -> f32 {
    DEFAULT_SHAPE_SHADOW_DIRECTION_DEGREES
}

fn default_star_points() -> u32 {
    DEFAULT_STAR_POINTS
}

fn default_star_inner_radius_percent() -> f32 {
    DEFAULT_STAR_INNER_RADIUS_PERCENT
}

fn default_arrow_shaft_width_percent() -> f32 {
    DEFAULT_ARROW_SHAFT_WIDTH_PERCENT
}

fn default_arrow_head_length_percent() -> f32 {
    DEFAULT_ARROW_HEAD_LENGTH_PERCENT
}

fn default_cross_arm_thickness_percent() -> f32 {
    DEFAULT_CROSS_ARM_THICKNESS_PERCENT
}

fn default_ellipse_inner_radius_percent() -> f32 {
    DEFAULT_ELLIPSE_INNER_RADIUS_PERCENT
}

fn default_ellipse_completion_degrees() -> f32 {
    DEFAULT_ELLIPSE_COMPLETION_DEGREES
}

fn sanitize_f32(v: f32, default: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

/// All 11 Shrimply-parity geometric primitives for native `StripType::Shape` clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    #[default]
    #[serde(alias = "rectangle", alias = "rounded_rectangle")]
    Rect,
    Ellipse,
    Triangle,
    Star,
    Arrow,
    Diamond,
    Pentagon,
    Hexagon,
    Heart,
    Octagon,
    Cross,
}

#[allow(non_upper_case_globals)]
impl ShapeKind {
    /// Legacy alias preserved for callers/tests referencing `ShapeKind::Rectangle`.
    pub const Rectangle: Self = Self::Rect;
    /// Legacy alias preserved for callers/tests referencing `ShapeKind::RoundedRectangle`.
    pub const RoundedRectangle: Self = Self::Rect;

    pub const ALL: [Self; 11] = [
        Self::Rect,
        Self::Ellipse,
        Self::Triangle,
        Self::Star,
        Self::Arrow,
        Self::Diamond,
        Self::Pentagon,
        Self::Hexagon,
        Self::Heart,
        Self::Octagon,
        Self::Cross,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rect => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Triangle => "Triangle",
            Self::Star => "Star",
            Self::Arrow => "Arrow",
            Self::Diamond => "Diamond",
            Self::Pentagon => "Pentagon",
            Self::Hexagon => "Hexagon",
            Self::Heart => "Heart",
            Self::Octagon => "Octagon",
            Self::Cross => "Cross",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Rect => "Rect",
            Self::Ellipse => "Ellipse",
            Self::Triangle => "Tri",
            Self::Star => "Star",
            Self::Arrow => "Arrow",
            Self::Diamond => "Diamond",
            Self::Pentagon => "Pent",
            Self::Hexagon => "Hex",
            Self::Heart => "Heart",
            Self::Octagon => "Oct",
            Self::Cross => "Cross",
        }
    }

    pub const fn wire(self) -> &'static str {
        match self {
            Self::Rect => "rect",
            Self::Ellipse => "ellipse",
            Self::Triangle => "triangle",
            Self::Star => "star",
            Self::Arrow => "arrow",
            Self::Diamond => "diamond",
            Self::Pentagon => "pentagon",
            Self::Hexagon => "hexagon",
            Self::Heart => "heart",
            Self::Octagon => "octagon",
            Self::Cross => "cross",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "rect" | "rectangle" | "rounded_rectangle" => Some(Self::Rect),
            "ellipse" | "circle" => Some(Self::Ellipse),
            "triangle" => Some(Self::Triangle),
            "star" => Some(Self::Star),
            "arrow" => Some(Self::Arrow),
            "diamond" => Some(Self::Diamond),
            "pentagon" => Some(Self::Pentagon),
            "hexagon" => Some(Self::Hexagon),
            "heart" => Some(Self::Heart),
            "octagon" => Some(Self::Octagon),
            "cross" | "plus" => Some(Self::Cross),
            _ => None,
        }
    }

    /// True for polygon/rectangle primitives that support corner radius & rounding strategy.
    pub const fn supports_corner_rounding(self) -> bool {
        !matches!(self, Self::Ellipse | Self::Heart)
    }

    pub const fn discriminant_u8(self) -> u8 {
        match self {
            Self::Rect => 0,
            Self::Ellipse => 1,
            Self::Triangle => 2,
            Self::Star => 3,
            Self::Arrow => 4,
            Self::Diamond => 5,
            Self::Pentagon => 6,
            Self::Hexagon => 7,
            Self::Heart => 8,
            Self::Octagon => 9,
            Self::Cross => 10,
        }
    }
}

/// Corner rounding strategy for polygon & rectangle shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundingStrategy {
    /// Smooth squircle-like cubic corner smoothing (default).
    #[default]
    Continuous,
    /// True circular arc corner fillet.
    Circular,
    /// Straight diagonal beveled corner cut.
    Chamfer,
}

impl RoundingStrategy {
    pub const ALL: [Self; 3] = [Self::Continuous, Self::Circular, Self::Chamfer];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Continuous => "Continuous",
            Self::Circular => "Circular",
            Self::Chamfer => "Chamfer",
        }
    }

    pub const fn wire(self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::Circular => "circular",
            Self::Chamfer => "chamfer",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "continuous" | "squircle" => Some(Self::Continuous),
            "circular" | "round" => Some(Self::Circular),
            "chamfer" | "bevel" => Some(Self::Chamfer),
            _ => None,
        }
    }

    pub const fn discriminant_u8(self) -> u8 {
        match self {
            Self::Continuous => 0,
            Self::Circular => 1,
            Self::Chamfer => 2,
        }
    }
}

/// Stroke (outline) configuration for a [`ShapeStripData`] clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeStroke {
    #[serde(default = "default_shape_stroke_color")]
    pub color: String,
    #[serde(default = "default_shape_stroke_width")]
    pub width: f32,
}

impl ShapeStroke {
    pub fn new(color: impl Into<String>, width: f32) -> Self {
        let mut stroke = Self {
            color: color.into(),
            width,
        };
        stroke.sanitize();
        stroke
    }

    pub fn sanitize(&mut self) {
        if self.color.trim().is_empty() {
            self.color = DEFAULT_SHAPE_STROKE_COLOR.to_string();
        }
        self.width = sanitize_f32(self.width, DEFAULT_SHAPE_STROKE_WIDTH, 0.0, 256.0);
    }
}

impl Default for ShapeStroke {
    fn default() -> Self {
        Self {
            color: DEFAULT_SHAPE_STROKE_COLOR.to_string(),
            width: DEFAULT_SHAPE_STROKE_WIDTH,
        }
    }
}

/// Drop shadow configuration for a [`ShapeStripData`] clip.
///
/// Defaults to black (`#000000`) with zero distance/width/blur until enabled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeShadow {
    #[serde(default = "default_shape_shadow_color")]
    pub color: String,
    #[serde(default)]
    pub distance: f32,
    #[serde(default = "default_shape_shadow_direction")]
    pub direction_degrees: f32,
    #[serde(default)]
    pub width: f32,
    #[serde(default)]
    pub blur: f32,
}

impl ShapeShadow {
    /// Construct a visible drop-shadow preset when the user enables Shadow in the UI.
    pub fn default_enabled() -> Self {
        Self {
            color: "#000000a6".to_string(),
            distance: 12.0,
            direction_degrees: DEFAULT_SHAPE_SHADOW_DIRECTION_DEGREES,
            width: 0.0,
            blur: 16.0,
        }
    }

    pub fn sanitize(&mut self) {
        if self.color.trim().is_empty() {
            self.color = DEFAULT_SHAPE_SHADOW_COLOR.to_string();
        }
        self.distance = sanitize_f32(self.distance, 0.0, 0.0, 500.0);
        self.direction_degrees = if self.direction_degrees.is_finite() {
            self.direction_degrees.rem_euclid(360.0)
        } else {
            DEFAULT_SHAPE_SHADOW_DIRECTION_DEGREES
        };
        self.width = sanitize_f32(self.width, 0.0, 0.0, 200.0);
        self.blur = sanitize_f32(self.blur, 0.0, 0.0, 200.0);
    }

    /// True if any shadow displacement, spread width, or blur is non-zero.
    pub fn is_active(&self) -> bool {
        self.distance > 0.0 || self.width > 0.0 || self.blur > 0.0
    }
}

impl Default for ShapeShadow {
    fn default() -> Self {
        Self {
            color: DEFAULT_SHAPE_SHADOW_COLOR.to_string(),
            distance: 0.0,
            direction_degrees: DEFAULT_SHAPE_SHADOW_DIRECTION_DEGREES,
            width: 0.0,
            blur: 0.0,
        }
    }
}

/// Per-clip vector shape data stored inline on [`Clip::shape`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeStripData {
    #[serde(default)]
    pub kind: ShapeKind,
    #[serde(default = "default_shape_width")]
    pub width: f32,
    #[serde(default = "default_shape_height")]
    pub height: f32,
    #[serde(default = "default_shape_corner_radius")]
    pub corner_radius: f32,
    #[serde(default)]
    pub rounding_strategy: RoundingStrategy,
    /// Optional fill hex color (`#RRGGBB` or `#RRGGBBAA`). `None` disables fill.
    ///
    /// Note: intentionally serialized as `null` when `None` so deserialization
    /// distinguishes explicit no-fill from a missing field in partial JSON.
    #[serde(default = "default_shape_fill")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<ShapeStroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<ShapeShadow>,
    /// Number of outer star tips (3..=64, default 5). Used by [`ShapeKind::Star`].
    #[serde(default = "default_star_points")]
    pub star_points: u32,
    /// Inner vertex radius as a percentage of outer radius (5..=99, default 45).
    /// Used by [`ShapeKind::Star`].
    #[serde(default = "default_star_inner_radius_percent")]
    pub star_inner_radius_percent: f32,
    /// Arrow shaft thickness as a percentage of height (5..=95, default 40).
    /// Used by [`ShapeKind::Arrow`].
    #[serde(default = "default_arrow_shaft_width_percent")]
    pub arrow_shaft_width_percent: f32,
    /// Arrow head length as a percentage of width (5..=95, default 40).
    /// Used by [`ShapeKind::Arrow`].
    #[serde(default = "default_arrow_head_length_percent")]
    pub arrow_head_length_percent: f32,
    /// Cross arm thickness as a percentage of width/height (5..=95, default 33).
    /// Used by [`ShapeKind::Cross`].
    #[serde(default = "default_cross_arm_thickness_percent")]
    pub cross_arm_thickness_percent: f32,
    /// Ellipse inner hole radius as a percentage of outer radius (0..=99, default 0).
    /// Used by [`ShapeKind::Ellipse`].
    #[serde(default = "default_ellipse_inner_radius_percent")]
    pub ellipse_inner_radius_percent: f32,
    /// Ellipse arc sweep in degrees (0..=360, default 360).
    /// Used by [`ShapeKind::Ellipse`].
    #[serde(default = "default_ellipse_completion_degrees")]
    pub ellipse_completion_degrees: f32,
}

impl ShapeStripData {
    /// Construct the default centered shape for a project canvas.
    ///
    /// Uses the Shrimply `300 x 300` `ShapeKind::Rect` default whenever the canvas
    /// fits it comfortably, scaling down only for very small test canvases.
    pub fn default_for_canvas(canvas_width: u32, canvas_height: u32) -> Self {
        let cw = canvas_width.max(2) as f32;
        let ch = canvas_height.max(2) as f32;
        let short_side = cw.min(ch);
        let dim = if short_side >= 375.0 {
            DEFAULT_SHAPE_WIDTH
        } else {
            (short_side * 0.8).round().clamp(16.0, short_side)
        };
        Self {
            kind: ShapeKind::Rect,
            width: dim,
            height: dim,
            corner_radius: DEFAULT_SHAPE_CORNER_RADIUS,
            rounding_strategy: RoundingStrategy::Continuous,
            fill: Some(DEFAULT_SHAPE_FILL.to_string()),
            stroke: None,
            shadow: None,
            star_points: DEFAULT_STAR_POINTS,
            star_inner_radius_percent: DEFAULT_STAR_INNER_RADIUS_PERCENT,
            arrow_shaft_width_percent: DEFAULT_ARROW_SHAFT_WIDTH_PERCENT,
            arrow_head_length_percent: DEFAULT_ARROW_HEAD_LENGTH_PERCENT,
            cross_arm_thickness_percent: DEFAULT_CROSS_ARM_THICKNESS_PERCENT,
            ellipse_inner_radius_percent: DEFAULT_ELLIPSE_INNER_RADIUS_PERCENT,
            ellipse_completion_degrees: DEFAULT_ELLIPSE_COMPLETION_DEGREES,
        }
    }

    /// Construct a default shape of the requested [`ShapeKind`].
    pub fn default_for_kind(kind: ShapeKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// Reset geometry parameters to defaults while preserving appearance (fill/stroke/shadow).
    pub fn reset_geometry(&mut self) {
        self.width = DEFAULT_SHAPE_WIDTH;
        self.height = DEFAULT_SHAPE_HEIGHT;
        self.corner_radius = DEFAULT_SHAPE_CORNER_RADIUS;
        self.rounding_strategy = RoundingStrategy::Continuous;
        self.star_points = DEFAULT_STAR_POINTS;
        self.star_inner_radius_percent = DEFAULT_STAR_INNER_RADIUS_PERCENT;
        self.arrow_shaft_width_percent = DEFAULT_ARROW_SHAFT_WIDTH_PERCENT;
        self.arrow_head_length_percent = DEFAULT_ARROW_HEAD_LENGTH_PERCENT;
        self.cross_arm_thickness_percent = DEFAULT_CROSS_ARM_THICKNESS_PERCENT;
        self.ellipse_inner_radius_percent = DEFAULT_ELLIPSE_INNER_RADIUS_PERCENT;
        self.ellipse_completion_degrees = DEFAULT_ELLIPSE_COMPLETION_DEGREES;
    }

    /// Reset appearance parameters (fill, stroke, shadow) to defaults.
    pub fn reset_appearance(&mut self) {
        self.fill = Some(DEFAULT_SHAPE_FILL.to_string());
        self.stroke = None;
        self.shadow = None;
    }

    /// Clamp non-finite or out-of-range numeric values in place.
    pub fn sanitize(&mut self) {
        self.width = sanitize_f32(self.width, DEFAULT_SHAPE_WIDTH, MIN_SHAPE_DIM, MAX_SHAPE_DIM);
        self.height = sanitize_f32(self.height, DEFAULT_SHAPE_HEIGHT, MIN_SHAPE_DIM, MAX_SHAPE_DIM);
        let max_radius = 0.5 * self.width.min(self.height);
        self.corner_radius = sanitize_f32(self.corner_radius, 0.0, 0.0, max_radius);
        self.star_points = self.star_points.clamp(3, 64);
        self.star_inner_radius_percent = sanitize_f32(
            self.star_inner_radius_percent,
            DEFAULT_STAR_INNER_RADIUS_PERCENT,
            5.0,
            99.0,
        );
        self.arrow_shaft_width_percent = sanitize_f32(
            self.arrow_shaft_width_percent,
            DEFAULT_ARROW_SHAFT_WIDTH_PERCENT,
            5.0,
            95.0,
        );
        self.arrow_head_length_percent = sanitize_f32(
            self.arrow_head_length_percent,
            DEFAULT_ARROW_HEAD_LENGTH_PERCENT,
            5.0,
            95.0,
        );
        self.cross_arm_thickness_percent = sanitize_f32(
            self.cross_arm_thickness_percent,
            DEFAULT_CROSS_ARM_THICKNESS_PERCENT,
            5.0,
            95.0,
        );
        self.ellipse_inner_radius_percent = sanitize_f32(
            self.ellipse_inner_radius_percent,
            DEFAULT_ELLIPSE_INNER_RADIUS_PERCENT,
            0.0,
            99.0,
        );
        self.ellipse_completion_degrees = sanitize_f32(
            self.ellipse_completion_degrees,
            DEFAULT_ELLIPSE_COMPLETION_DEGREES,
            0.0,
            360.0,
        );
        if let Some(fill) = &self.fill {
            if fill.trim().is_empty() {
                self.fill = None;
            }
        }
        if let Some(stroke) = &mut self.stroke {
            stroke.sanitize();
        }
        if let Some(shadow) = &mut self.shadow {
            shadow.sanitize();
        }
    }
}

impl Default for ShapeStripData {
    fn default() -> Self {
        Self::default_for_canvas(1920, 1080)
    }
}

/// Evaluated drop shadow at a specific clip-local timestamp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedShapeShadow {
    pub color: [f32; 4],
    pub distance: f32,
    pub direction_degrees: f32,
    pub width: f32,
    pub blur: f32,
}

impl ResolvedShapeShadow {
    /// Cartesian shadow offset `[dx, dy]` in pixels (+x right, +y down).
    pub fn offset_xy(&self) -> [f32; 2] {
        let rad = self.direction_degrees.to_radians();
        [self.distance * rad.cos(), self.distance * rad.sin()]
    }

    pub fn is_visible(&self) -> bool {
        self.color[3] > 0.001 && (self.distance > 0.0 || self.width > 0.0 || self.blur > 0.0)
    }
}

/// Fully evaluated shape parameters at a clip-local timestamp, including
/// decoration outset and a deterministic content hash for GPU texture caching.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedShape {
    pub kind: ShapeKind,
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub rounding_strategy: RoundingStrategy,
    /// Straight RGBA8-normalized fill color (`None` when fill is disabled).
    pub fill: Option<[f32; 4]>,
    /// Straight RGBA8-normalized stroke color.
    pub stroke_color: [f32; 4],
    /// Stroke width in pixels (`0.0` disables stroke).
    pub stroke_width: f32,
    /// Evaluated drop shadow (`None` if disabled or fully invisible).
    pub shadow: Option<ResolvedShapeShadow>,
    pub star_points: u32,
    pub star_inner_radius_percent: f32,
    pub arrow_shaft_width_percent: f32,
    pub arrow_head_length_percent: f32,
    pub cross_arm_thickness_percent: f32,
    pub ellipse_inner_radius_percent: f32,
    pub ellipse_completion_degrees: f32,
    /// Symmetric pixel margin `[outset_x, outset_y]` added around the nominal
    /// `(width, height)` box so stroke joins and blurred drop shadows never clip.
    /// The nominal shape center always matches the center of the rasterized texture.
    pub decoration_outset: [f32; 2],
    /// Total rasterized texture width in pixels (`width + 2 * outset_x`, clamped).
    pub raster_width: u32,
    /// Total rasterized texture height in pixels (`height + 2 * outset_y`, clamped).
    pub raster_height: u32,
    /// Deterministic 64-bit FNV-1a cache key over all visual parameters & dimensions.
    pub cache_hash: u64,
}

impl ResolvedShape {
    /// Build a [`ResolvedShape`] directly from static [`ShapeStripData`] (no keyframes).
    pub fn from_strip_data(shape: &ShapeStripData) -> Self {
        let mut s = shape.clone();
        s.sanitize();
        let fill = s.fill.as_deref().map(parse_hex_or_default_fill);
        let (stroke_color, stroke_width) = match &s.stroke {
            Some(st) if st.width > 0.0 => (parse_hex_or_white(&st.color), st.width),
            _ => ([1.0, 1.0, 1.0, 1.0], 0.0),
        };
        let shadow = s.shadow.as_ref().and_then(|sh| {
            let resolved = ResolvedShapeShadow {
                color: parse_hex_or_black(&sh.color),
                distance: sh.distance,
                direction_degrees: sh.direction_degrees,
                width: sh.width,
                blur: sh.blur,
            };
            resolved.is_visible().then_some(resolved)
        });
        Self::finalize(
            s.kind,
            s.width,
            s.height,
            s.corner_radius,
            s.rounding_strategy,
            fill,
            stroke_color,
            stroke_width,
            shadow,
            s.star_points,
            s.star_inner_radius_percent,
            s.arrow_shaft_width_percent,
            s.arrow_head_length_percent,
            s.cross_arm_thickness_percent,
            s.ellipse_inner_radius_percent,
            s.ellipse_completion_degrees,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize(
        kind: ShapeKind,
        width: f32,
        height: f32,
        corner_radius: f32,
        rounding_strategy: RoundingStrategy,
        fill: Option<[f32; 4]>,
        stroke_color: [f32; 4],
        stroke_width: f32,
        shadow: Option<ResolvedShapeShadow>,
        star_points: u32,
        star_inner_radius_percent: f32,
        arrow_shaft_width_percent: f32,
        arrow_head_length_percent: f32,
        cross_arm_thickness_percent: f32,
        ellipse_inner_radius_percent: f32,
        ellipse_completion_degrees: f32,
    ) -> Self {
        let w = sanitize_f32(width, DEFAULT_SHAPE_WIDTH, MIN_SHAPE_DIM, MAX_SHAPE_DIM);
        let h = sanitize_f32(height, DEFAULT_SHAPE_HEIGHT, MIN_SHAPE_DIM, MAX_SHAPE_DIM);
        let max_r = 0.5 * w.min(h);
        let cr = sanitize_f32(corner_radius, 0.0, 0.0, max_r);
        let sw = sanitize_f32(stroke_width, 0.0, 0.0, 256.0);
        let fill_clean = fill.map(sanitize_rgba);
        let stroke_col_clean = sanitize_rgba(stroke_color);
        let shadow_clean = shadow.and_then(|sh| {
            let s = ResolvedShapeShadow {
                color: sanitize_rgba(sh.color),
                distance: sanitize_f32(sh.distance, 0.0, 0.0, 500.0),
                direction_degrees: if sh.direction_degrees.is_finite() {
                    sh.direction_degrees.rem_euclid(360.0)
                } else {
                    DEFAULT_SHAPE_SHADOW_DIRECTION_DEGREES
                },
                width: sanitize_f32(sh.width, 0.0, 0.0, 200.0),
                blur: sanitize_f32(sh.blur, 0.0, 0.0, 200.0),
            };
            s.is_visible().then_some(s)
        });

        // Compute symmetric decoration outset so stroke miter/joins and blurred drop
        // shadow never clip at the nominal bounds while keeping center aligned.
        let aa_pad = 2.0_f32;
        let stroke_pad = if sw > 0.0 { sw + aa_pad } else { aa_pad };
        let (outset_x, outset_y) = if let Some(sh) = shadow_clean {
            let [dx, dy] = sh.offset_xy();
            let blur_pad = (sh.blur * 2.0).ceil();
            let sx = dx.abs() + sh.width + stroke_pad + blur_pad;
            let sy = dy.abs() + sh.width + stroke_pad + blur_pad;
            (stroke_pad.max(sx).ceil(), stroke_pad.max(sy).ceil())
        } else {
            (stroke_pad.ceil(), stroke_pad.ceil())
        };

        let raw_rw = (w + 2.0 * outset_x).ceil().max(1.0) as u32;
        let raw_rh = (h + 2.0 * outset_y).ceil().max(1.0) as u32;
        let raster_width = raw_rw.clamp(1, MAX_RASTER_DIM);
        let raster_height = raw_rh.clamp(1, MAX_RASTER_DIM);
        let eff_outset_x = ((raster_width as f32) - w).max(0.0) * 0.5;
        let eff_outset_y = ((raster_height as f32) - h).max(0.0) * 0.5;

        let sp = star_points.clamp(3, 64);
        let sir = sanitize_f32(star_inner_radius_percent, DEFAULT_STAR_INNER_RADIUS_PERCENT, 5.0, 99.0);
        let asw = sanitize_f32(arrow_shaft_width_percent, DEFAULT_ARROW_SHAFT_WIDTH_PERCENT, 5.0, 95.0);
        let ahl = sanitize_f32(arrow_head_length_percent, DEFAULT_ARROW_HEAD_LENGTH_PERCENT, 5.0, 95.0);
        let cat = sanitize_f32(cross_arm_thickness_percent, DEFAULT_CROSS_ARM_THICKNESS_PERCENT, 5.0, 95.0);
        let eir = sanitize_f32(ellipse_inner_radius_percent, DEFAULT_ELLIPSE_INNER_RADIUS_PERCENT, 0.0, 99.0);
        let ecd = sanitize_f32(ellipse_completion_degrees, DEFAULT_ELLIPSE_COMPLETION_DEGREES, 0.0, 360.0);

        let mut h_acc = Fnv1a64::new();
        h_acc.u8(kind.discriminant_u8());
        h_acc.q_f32(w, 100.0);
        h_acc.q_f32(h, 100.0);
        h_acc.u32(raster_width);
        h_acc.u32(raster_height);
        if kind.supports_corner_rounding() {
            h_acc.q_f32(cr, 100.0);
            h_acc.u8(rounding_strategy.discriminant_u8());
        }
        match fill_clean {
            Some(c) => {
                h_acc.u8(1);
                h_acc.rgba(c);
            }
            None => h_acc.u8(0),
        }
        h_acc.q_f32(sw, 100.0);
        if sw > 0.0 {
            h_acc.rgba(stroke_col_clean);
        }
        match shadow_clean {
            Some(sh) => {
                h_acc.u8(1);
                h_acc.rgba(sh.color);
                h_acc.q_f32(sh.distance, 100.0);
                h_acc.q_f32(sh.direction_degrees, 100.0);
                h_acc.q_f32(sh.width, 100.0);
                h_acc.q_f32(sh.blur, 100.0);
            }
            None => h_acc.u8(0),
        }
        match kind {
            ShapeKind::Star => {
                h_acc.u32(sp);
                h_acc.q_f32(sir, 100.0);
            }
            ShapeKind::Arrow => {
                h_acc.q_f32(asw, 100.0);
                h_acc.q_f32(ahl, 100.0);
            }
            ShapeKind::Cross => {
                h_acc.q_f32(cat, 100.0);
            }
            ShapeKind::Ellipse => {
                h_acc.q_f32(eir, 100.0);
                h_acc.q_f32(ecd, 100.0);
            }
            _ => {}
        }

        Self {
            kind,
            width: w,
            height: h,
            corner_radius: cr,
            rounding_strategy,
            fill: fill_clean,
            stroke_color: stroke_col_clean,
            stroke_width: sw,
            shadow: shadow_clean,
            star_points: sp,
            star_inner_radius_percent: sir,
            arrow_shaft_width_percent: asw,
            arrow_head_length_percent: ahl,
            cross_arm_thickness_percent: cat,
            ellipse_inner_radius_percent: eir,
            ellipse_completion_degrees: ecd,
            decoration_outset: [eff_outset_x, eff_outset_y],
            raster_width,
            raster_height,
            cache_hash: h_acc.finish(),
        }
    }
}

struct Fnv1a64(u64);

impl Fnv1a64 {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;

    fn new() -> Self {
        Self(Self::OFFSET)
    }

    fn u8(&mut self, b: u8) {
        self.0 ^= b as u64;
        self.0 = self.0.wrapping_mul(Self::PRIME);
    }

    fn u32(&mut self, v: u32) {
        for b in v.to_le_bytes() {
            self.u8(b);
        }
    }

    fn i32(&mut self, v: i32) {
        for b in v.to_le_bytes() {
            self.u8(b);
        }
    }

    fn q_f32(&mut self, v: f32, scale: f32) {
        let q = (v * scale).round().clamp(i32::MIN as f32, i32::MAX as f32) as i32;
        self.i32(q);
    }

    fn rgba(&mut self, c: [f32; 4]) {
        for ch in c {
            let b = (ch.clamp(0.0, 1.0) * 255.0).round() as u8;
            self.u8(b);
        }
    }

    fn finish(self) -> u64 {
        self.0
    }
}

fn sanitize_rgba(c: [f32; 4]) -> [f32; 4] {
    [
        sanitize_f32(c[0], 0.0, 0.0, 1.0),
        sanitize_f32(c[1], 0.0, 0.0, 1.0),
        sanitize_f32(c[2], 0.0, 0.0, 1.0),
        sanitize_f32(c[3], 1.0, 0.0, 1.0),
    ]
}

fn default_fill_rgba() -> ColorRgba {
    ColorRgba::from_hex(DEFAULT_SHAPE_FILL).unwrap_or(ColorRgba::WHITE)
}

fn parse_hex_or_default_fill(hex: &str) -> [f32; 4] {
    ColorRgba::from_hex(hex.trim())
        .unwrap_or_else(default_fill_rgba)
        .to_array()
}

fn parse_hex_or_white(hex: &str) -> [f32; 4] {
    ColorRgba::from_hex(hex.trim())
        .unwrap_or(ColorRgba::WHITE)
        .to_array()
}

fn parse_hex_or_black(hex: &str) -> [f32; 4] {
    ColorRgba::from_hex(hex.trim())
        .unwrap_or(ColorRgba::BLACK)
        .to_array()
}

/// Evaluate all numeric, color, and step keyframes for a Shape clip at `local_t`
/// (seconds relative to clip start), producing a deterministic [`ResolvedShape`]
/// with decoration outset and cache hash.
///
/// Supported keyframe paths:
/// - Step: `shape.kind`, `shape.roundingStrategy`
/// - Numeric: `shape.width`, `shape.height`, `shape.cornerRadius`, `shape.strokeWidth`,
///   `shape.starPoints`, `shape.starInnerRadius`, `shape.arrowShaftWidth`,
///   `shape.arrowHeadLength`, `shape.crossArmThickness`, `shape.ellipseInnerRadius`,
///   `shape.ellipseCompletion`, `shape.shadow.distance`, `shape.shadow.direction`,
///   `shape.shadow.width`, `shape.shadow.blur`
/// - Color: `shape.fill`, `shape.strokeColor`, `shape.shadow.color`
pub fn resolve_shape_for_clip(clip: &Clip, local_t: f64) -> Option<ResolvedShape> {
    let base = clip.shape.as_ref()?;
    let t = if local_t.is_finite() {
        local_t.max(0.0)
    } else {
        0.0
    };

    let kind = evaluate_clip_step_at(clip, "shape.kind", t)
        .and_then(ShapeKind::from_wire)
        .unwrap_or(base.kind);

    let rounding_strategy = evaluate_clip_step_at(clip, "shape.roundingStrategy", t)
        .and_then(RoundingStrategy::from_wire)
        .unwrap_or(base.rounding_strategy);

    let width = evaluate_clip_property_at(clip, "shape.width", t)
        .map(|v| v as f32)
        .unwrap_or(base.width);
    let height = evaluate_clip_property_at(clip, "shape.height", t)
        .map(|v| v as f32)
        .unwrap_or(base.height);
    let corner_radius = evaluate_clip_property_at(clip, "shape.cornerRadius", t)
        .map(|v| v as f32)
        .unwrap_or(base.corner_radius);

    let fill_kf = evaluate_clip_color_at(clip, "shape.fill", t);
    let fill = match (fill_kf, base.fill.as_deref().map(str::trim).filter(|s| !s.is_empty())) {
        (Some(c), _) => Some(c),
        (None, Some(hex)) => Some(parse_hex_or_default_fill(hex)),
        (None, None) => None,
    };

    let base_stroke_w = base.stroke.as_ref().map(|s| s.width).unwrap_or(0.0);
    let stroke_width = evaluate_clip_property_at(clip, "shape.strokeWidth", t)
        .map(|v| v as f32)
        .unwrap_or(base_stroke_w);
    let stroke_color = evaluate_clip_color_at(clip, "shape.strokeColor", t).unwrap_or_else(|| {
        base.stroke
            .as_ref()
            .map(|s| parse_hex_or_white(&s.color))
            .unwrap_or([1.0, 1.0, 1.0, 1.0])
    });

    let sh_color_kf = evaluate_clip_color_at(clip, "shape.shadow.color", t)
        .or_else(|| evaluate_clip_color_at(clip, "shape.shadowColor", t));
    let sh_dist_kf = evaluate_clip_property_at(clip, "shape.shadow.distance", t)
        .or_else(|| evaluate_clip_property_at(clip, "shape.shadowDistance", t))
        .map(|v| v as f32);
    let sh_dir_kf = evaluate_clip_property_at(clip, "shape.shadow.direction", t)
        .or_else(|| evaluate_clip_property_at(clip, "shape.shadowDirection", t))
        .map(|v| v as f32);
    let sh_width_kf = evaluate_clip_property_at(clip, "shape.shadow.width", t)
        .or_else(|| evaluate_clip_property_at(clip, "shape.shadowWidth", t))
        .map(|v| v as f32);
    let sh_blur_kf = evaluate_clip_property_at(clip, "shape.shadow.blur", t)
        .or_else(|| evaluate_clip_property_at(clip, "shape.shadowBlur", t))
        .map(|v| v as f32);

    let has_shadow_kf = sh_color_kf.is_some()
        || sh_dist_kf.is_some()
        || sh_dir_kf.is_some()
        || sh_width_kf.is_some()
        || sh_blur_kf.is_some();

    let shadow = if base.shadow.is_some() || has_shadow_kf {
        let base_sh = base.shadow.clone().unwrap_or_default();
        let resolved = ResolvedShapeShadow {
            color: sh_color_kf.unwrap_or_else(|| parse_hex_or_black(&base_sh.color)),
            distance: sh_dist_kf.unwrap_or(base_sh.distance),
            direction_degrees: sh_dir_kf.unwrap_or(base_sh.direction_degrees),
            width: sh_width_kf.unwrap_or(base_sh.width),
            blur: sh_blur_kf.unwrap_or(base_sh.blur),
        };
        resolved.is_visible().then_some(resolved)
    } else {
        None
    };

    let star_points = evaluate_clip_property_at(clip, "shape.starPoints", t)
        .map(|v| v.round().clamp(3.0, 64.0) as u32)
        .unwrap_or(base.star_points);
    let star_inner_radius_percent = evaluate_clip_property_at(clip, "shape.starInnerRadius", t)
        .map(|v| v as f32)
        .unwrap_or(base.star_inner_radius_percent);
    let arrow_shaft_width_percent = evaluate_clip_property_at(clip, "shape.arrowShaftWidth", t)
        .map(|v| v as f32)
        .unwrap_or(base.arrow_shaft_width_percent);
    let arrow_head_length_percent = evaluate_clip_property_at(clip, "shape.arrowHeadLength", t)
        .map(|v| v as f32)
        .unwrap_or(base.arrow_head_length_percent);
    let cross_arm_thickness_percent = evaluate_clip_property_at(clip, "shape.crossArmThickness", t)
        .map(|v| v as f32)
        .unwrap_or(base.cross_arm_thickness_percent);
    let ellipse_inner_radius_percent =
        evaluate_clip_property_at(clip, "shape.ellipseInnerRadius", t)
            .map(|v| v as f32)
            .unwrap_or(base.ellipse_inner_radius_percent);
    let ellipse_completion_degrees = evaluate_clip_property_at(clip, "shape.ellipseCompletion", t)
        .map(|v| v as f32)
        .unwrap_or(base.ellipse_completion_degrees);

    Some(ResolvedShape::finalize(
        kind,
        width,
        height,
        corner_radius,
        rounding_strategy,
        fill,
        stroke_color,
        stroke_width,
        shadow,
        star_points,
        star_inner_radius_percent,
        arrow_shaft_width_percent,
        arrow_head_length_percent,
        cross_arm_thickness_percent,
        ellipse_inner_radius_percent,
        ellipse_completion_degrees,
    ))
}

fn parse_optional_fill(fill: Option<&str>) -> ColorRgba {
    match fill.map(str::trim).filter(|s| !s.is_empty()) {
        Some(hex) => ColorRgba::from_hex(hex).unwrap_or_else(default_fill_rgba),
        None => ColorRgba::TRANSPARENT,
    }
}

fn parse_optional_stroke(stroke: Option<&ShapeStroke>) -> Option<LayerStroke> {
    let s = stroke?;
    let width = if s.width.is_finite() {
        s.width.max(0.0)
    } else {
        0.0
    };
    if width <= 0.0 {
        return None;
    }
    let color = ColorRgba::from_hex(s.color.trim()).unwrap_or(ColorRgba::WHITE);
    Some(LayerStroke {
        color,
        width: width as f64,
    })
}

/// Build a transient single-layer [`MotionScene`] for a [`ShapeStripData`]
/// (legacy GPU SDF fallback; full 11-primitive rendering with rounding strategies
/// and drop shadows uses `anakot_gpu::vector_raster::VectorRasterCache`).
pub fn shape_to_motion_scene(
    layer_id: impl Into<String>,
    shape: &ShapeStripData,
    transform: &ClipTransform,
    canvas_width: u32,
    canvas_height: u32,
    fps: f64,
    blend_mode: BlendMode,
) -> MotionScene {
    let cw = canvas_width.max(2);
    let ch = canvas_height.max(2);
    let safe_fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        30.0
    };

    let w = if shape.width.is_finite() {
        (shape.width as f64).max(MIN_SHAPE_DIM as f64)
    } else {
        DEFAULT_SHAPE_WIDTH as f64
    };
    let h = if shape.height.is_finite() {
        (shape.height as f64).max(MIN_SHAPE_DIM as f64)
    } else {
        DEFAULT_SHAPE_HEIGHT as f64
    };

    let dx = if transform.x.is_finite() {
        transform.x
    } else {
        0.0
    };
    let dy = if transform.y.is_finite() {
        transform.y
    } else {
        0.0
    };
    let base_scale = if transform.scale.is_finite() {
        transform.scale.max(0.001)
    } else {
        1.0
    };
    let sx = transform
        .scale_x
        .filter(|v| v.is_finite())
        .unwrap_or(base_scale)
        .max(0.001);
    let sy = transform
        .scale_y
        .filter(|v| v.is_finite())
        .unwrap_or(base_scale)
        .max(0.001);
    let rotation = if transform.rotation.is_finite() {
        transform.rotation
    } else {
        0.0
    };
    let opacity = if transform.opacity.is_finite() {
        transform.opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let anchor_x = transform
        .origin_x
        .filter(|v| v.is_finite())
        .unwrap_or(0.5);
    let anchor_y = transform
        .origin_y
        .filter(|v| v.is_finite())
        .unwrap_or(0.5);

    let cx = cw as f64 * 0.5 + dx;
    let cy = ch as f64 * 0.5 + dy;

    let (kind, x, y, layer_w, layer_h, scale_x, scale_y, corner_radius) = match shape.kind {
        ShapeKind::Ellipse => {
            let base = w.max(h).max(MIN_SHAPE_DIM as f64);
            let lx = cx - base * anchor_x - w * (0.5 - anchor_x);
            let ly = cy - base * anchor_y - h * (0.5 - anchor_y);
            (
                LayerKind::Circle,
                lx,
                ly,
                base,
                base,
                (w / base) * sx,
                (h / base) * sy,
                0.0,
            )
        }
        _ => {
            let max_r = 0.5 * w.min(h);
            let r = if shape.corner_radius.is_finite() {
                (shape.corner_radius as f64).clamp(0.0, max_r)
            } else {
                0.0
            };
            let lk = if r > 0.0 {
                LayerKind::RoundedRect
            } else {
                LayerKind::Rect
            };
            (lk, cx - w * 0.5, cy - h * 0.5, w, h, sx, sy, r)
        }
    };

    let fill_rgba = parse_optional_fill(shape.fill.as_deref());
    let stroke = parse_optional_stroke(shape.stroke.as_ref());

    let layer_id_str = layer_id.into();
    MotionScene {
        version: "1.0".to_string(),
        id: Some(format!("__transient_shape_{layer_id_str}__")),
        name: None,
        width: cw,
        height: ch,
        fps: safe_fps,
        duration: 1.0,
        background: ColorRgba::TRANSPARENT,
        layers: vec![MotionLayer {
            id: layer_id_str,
            name: None,
            kind,
            start_time: 0.0,
            end_time: None,
            x,
            y,
            width: layer_w,
            height: layer_h,
            anchor_x,
            anchor_y,
            scale_x,
            scale_y,
            rotation,
            opacity,
            corner_radius,
            fill: Some(fill_rgba),
            stroke,
            gradient: None,
            text: None,
            image_path: None,
            shader: None,
            blend_mode,
            keyframes: BTreeMap::new(),
        }],
    }
}

/// Build a transient single-layer [`MotionScene`] for a [`Clip`] at `local_time_sec`.
pub fn build_shape_motion_scene(
    clip: &Clip,
    local_time_sec: f64,
    canvas_width: u32,
    canvas_height: u32,
    fps: f64,
) -> Option<MotionScene> {
    let shape = clip.shape.as_ref()?;
    let t = if local_time_sec.is_finite() {
        local_time_sec.max(0.0)
    } else {
        0.0
    };

    let base_scale = evaluate_clip_property_at(clip, "transform.scale", t)
        .unwrap_or(clip.transform.scale);
    let sx = evaluate_clip_property_at(clip, "transform.scaleX", t)
        .or_else(|| evaluate_clip_property_at(clip, "transform.scale_x", t))
        .or(clip.transform.scale_x)
        .unwrap_or(base_scale);
    let sy = evaluate_clip_property_at(clip, "transform.scaleY", t)
        .or_else(|| evaluate_clip_property_at(clip, "transform.scale_y", t))
        .or(clip.transform.scale_y)
        .unwrap_or(base_scale);

    let evaluated = ClipTransform {
        x: evaluate_clip_property_at(clip, "transform.x", t).unwrap_or(clip.transform.x),
        y: evaluate_clip_property_at(clip, "transform.y", t).unwrap_or(clip.transform.y),
        scale: base_scale,
        scale_x: Some(sx),
        scale_y: Some(sy),
        rotation: evaluate_clip_property_at(clip, "transform.rotation", t)
            .unwrap_or(clip.transform.rotation),
        opacity: evaluate_clip_property_at(clip, "transform.opacity", t)
            .unwrap_or(clip.transform.opacity),
        origin_x: clip.transform.origin_x,
        origin_y: clip.transform.origin_y,
        shear_x: clip.transform.shear_x,
        shear_y: clip.transform.shear_y,
    };

    let mut scene = shape_to_motion_scene(
        format!("shape-{}", clip.id),
        shape,
        &evaluated,
        canvas_width,
        canvas_height,
        fps,
        clip.blend_mode.unwrap_or(BlendMode::Normal),
    );
    scene.duration = clip.duration.max(t + 1.0).max(1.0);
    Some(scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifiers::{toggle_color_keyframe, toggle_step_keyframe};
    use crate::motion_scene::{evaluate_scene, EvaluatedPrimitiveKind};
    use crate::project::{EasingType, Keyframe, StripType, TrackKind};

    #[test]
    fn shape_strip_data_serialization_round_trip_and_legacy_aliases() {
        let rich = ShapeStripData {
            kind: ShapeKind::Star,
            width: 360.0,
            height: 360.0,
            corner_radius: 12.0,
            rounding_strategy: RoundingStrategy::Chamfer,
            fill: Some("#ff8800".to_string()),
            stroke: Some(ShapeStroke::new("#ffffff", 6.0)),
            shadow: Some(ShapeShadow {
                color: "#000000aa".to_string(),
                distance: 14.0,
                direction_degrees: 135.0,
                width: 4.0,
                blur: 18.0,
            }),
            star_points: 7,
            star_inner_radius_percent: 38.0,
            arrow_shaft_width_percent: 42.0,
            arrow_head_length_percent: 44.0,
            cross_arm_thickness_percent: 30.0,
            ellipse_inner_radius_percent: 25.0,
            ellipse_completion_degrees: 270.0,
        };
        let json = serde_json::to_string(&rich).unwrap();
        let parsed: ShapeStripData = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, rich);

        // Legacy manifests with "rectangle" or "rounded_rectangle" deserialize cleanly
        // into ShapeKind::Rect while preserving corner_radius and filling new defaults.
        let legacy_rect: ShapeStripData = serde_json::from_str(
            r##"{"kind":"rectangle","width":400,"height":200,"cornerRadius":0,"fill":"#ff0000"}"##,
        )
        .unwrap();
        assert_eq!(legacy_rect.kind, ShapeKind::Rect);
        assert_eq!(legacy_rect.width, 400.0);
        assert_eq!(legacy_rect.corner_radius, 0.0);
        assert_eq!(legacy_rect.rounding_strategy, RoundingStrategy::Continuous);
        assert_eq!(legacy_rect.star_points, 5);
        assert_eq!(legacy_rect.ellipse_completion_degrees, 360.0);

        let legacy_rrect: ShapeStripData = serde_json::from_str(
            r##"{"kind":"rounded_rectangle","width":480,"height":270,"cornerRadius":24,"fill":null}"##,
        )
        .unwrap();
        assert_eq!(legacy_rrect.kind, ShapeKind::Rect);
        assert_eq!(legacy_rrect.corner_radius, 24.0);
        assert_eq!(legacy_rrect.fill, None);

        // Partial JSON fills Shrimply 300x300 defaults.
        let partial: ShapeStripData = serde_json::from_str("{}").unwrap();
        assert_eq!(partial.kind, ShapeKind::Rect);
        assert_eq!(partial.width, 300.0);
        assert_eq!(partial.height, 300.0);
        assert_eq!(partial.corner_radius, 0.0);
        assert_eq!(partial.fill.as_deref(), Some(DEFAULT_SHAPE_FILL));
        assert_eq!(partial.stroke, None);
        assert_eq!(partial.shadow, None);

        // All 11 primitives round-trip cleanly via serde and wire helpers.
        assert_eq!(ShapeKind::ALL.len(), 11);
        for k in ShapeKind::ALL {
            let s = serde_json::to_string(&k).unwrap();
            let back: ShapeKind = serde_json::from_str(&s).unwrap();
            assert_eq!(back, k);
            assert_eq!(ShapeKind::from_wire(k.wire()), Some(k));
        }
    }

    #[test]
    fn default_for_canvas_uses_300x300_and_clamps_small_canvases() {
        let landscape = ShapeStripData::default_for_canvas(1920, 1080);
        assert_eq!(landscape.kind, ShapeKind::Rect);
        assert_eq!(landscape.width, 300.0);
        assert_eq!(landscape.height, 300.0);
        assert_eq!(landscape.corner_radius, 0.0);
        assert_eq!(landscape.fill.as_deref(), Some(DEFAULT_SHAPE_FILL));

        let portrait = ShapeStripData::default_for_canvas(1080, 1920);
        assert_eq!(portrait.width, 300.0);
        assert_eq!(portrait.height, 300.0);

        let small = ShapeStripData::default_for_canvas(160, 90);
        assert!(small.width <= 90.0 && small.width >= 16.0);
        assert_eq!(small.width, small.height);
    }

    #[test]
    fn resolve_shape_evaluates_numeric_color_step_keyframes_and_cache_hash() {
        let mut clip = Clip::new("c-shp", "t-v1", TrackKind::Video, "Star", 0.0, 4.0);
        clip.strip_type = Some(StripType::Shape);
        clip.shape = Some(ShapeStripData {
            kind: ShapeKind::Star,
            width: 300.0,
            height: 300.0,
            corner_radius: 8.0,
            rounding_strategy: RoundingStrategy::Continuous,
            fill: Some("#3584e4".into()),
            stroke: Some(ShapeStroke::new("#ffffff", 4.0)),
            shadow: Some(ShapeShadow {
                color: "#000000cc".into(),
                distance: 10.0,
                direction_degrees: 45.0,
                width: 2.0,
                blur: 12.0,
            }),
            ..ShapeStripData::default()
        });

        let mut kf = BTreeMap::new();
        kf.insert(
            "shape.width".to_string(),
            vec![
                Keyframe { id: "k1".into(), time: 0.0, value: 200.0, easing: EasingType::Linear },
                Keyframe { id: "k2".into(), time: 2.0, value: 400.0, easing: EasingType::Linear },
            ],
        );
        kf.insert(
            "shape.starPoints".to_string(),
            vec![
                Keyframe { id: "k3".into(), time: 0.0, value: 5.0, easing: EasingType::Linear },
                Keyframe { id: "k4".into(), time: 2.0, value: 9.0, easing: EasingType::Linear },
            ],
        );
        kf.insert(
            "shape.shadow.blur".to_string(),
            vec![
                Keyframe { id: "k5".into(), time: 0.0, value: 4.0, easing: EasingType::Linear },
                Keyframe { id: "k6".into(), time: 2.0, value: 24.0, easing: EasingType::Linear },
            ],
        );
        clip.keyframes = Some(kf);

        toggle_color_keyframe(&mut clip, "shape.fill", 0.0, [1.0, 0.0, 0.0, 1.0], EasingType::Linear);
        toggle_color_keyframe(&mut clip, "shape.fill", 2.0, [0.0, 0.0, 1.0, 1.0], EasingType::Linear);
        toggle_step_keyframe(&mut clip, "shape.roundingStrategy", 0.0, "circular");
        toggle_step_keyframe(&mut clip, "shape.roundingStrategy", 1.5, "chamfer");

        let r0 = resolve_shape_for_clip(&clip, 0.0).unwrap();
        let r1 = resolve_shape_for_clip(&clip, 1.0).unwrap();
        let r2 = resolve_shape_for_clip(&clip, 2.0).unwrap();

        assert!((r0.width - 200.0).abs() < 1e-3);
        assert!((r1.width - 300.0).abs() < 1e-3);
        assert!((r2.width - 400.0).abs() < 1e-3);
        assert_eq!(r0.star_points, 5);
        assert_eq!(r1.star_points, 7);
        assert_eq!(r2.star_points, 9);
        assert_eq!(r0.rounding_strategy, RoundingStrategy::Circular);
        assert_eq!(r1.rounding_strategy, RoundingStrategy::Circular);
        assert_eq!(r2.rounding_strategy, RoundingStrategy::Chamfer);

        let f1 = r1.fill.unwrap();
        assert!((f1[0] - 0.5).abs() < 0.02 && (f1[2] - 0.5).abs() < 0.02);

        // Outset grows when shadow blur grows, and cache hashes differ cleanly.
        assert!(r2.decoration_outset[0] > r0.decoration_outset[0]);
        assert!(r2.raster_width > r2.width as u32);
        assert_ne!(r0.cache_hash, r1.cache_hash);
        assert_ne!(r1.cache_hash, r2.cache_hash);

        // Determinism: resolving the same timestamp again yields identical hash.
        let r1_again = resolve_shape_for_clip(&clip, 1.0).unwrap();
        assert_eq!(r1.cache_hash, r1_again.cache_hash);
    }

    #[test]
    fn transient_motion_scene_for_rect_and_ellipse_and_transform_kf() {
        let mut rect_clip = Clip::new("c-rect", "t-v1", TrackKind::Video, "Rect", 0.0, 4.0);
        rect_clip.strip_type = Some(StripType::Shape);
        rect_clip.shape = Some(ShapeStripData {
            kind: ShapeKind::Rect,
            width: 400.0,
            height: 200.0,
            corner_radius: 28.0,
            fill: Some("#ff0000".to_string()),
            stroke: Some(ShapeStroke::new("#00ff00", 8.0)),
            ..ShapeStripData::default()
        });
        rect_clip.transform.x = 50.0;
        rect_clip.transform.y = -20.0;
        rect_clip.transform.rotation = 15.0;
        rect_clip.transform.opacity = 0.75;

        let rect_scene = build_shape_motion_scene(&rect_clip, 0.5, 1920, 1080, 30.0).unwrap();
        assert_eq!(rect_scene.layers[0].kind, LayerKind::RoundedRect);
        let rect_frame = evaluate_scene(&rect_scene, 0.0);
        let prim = &rect_frame.primitives[0];
        assert_eq!(prim.bounds, [810.0, 420.0, 400.0, 200.0]);
        assert!((prim.opacity - 0.75).abs() < 1e-5);
        match prim.kind {
            EvaluatedPrimitiveKind::Rect { corner_radius, border_width, .. } => {
                assert_eq!(corner_radius, 28.0);
                assert_eq!(border_width, 8.0);
            }
            ref other => panic!("expected Rect primitive, got {other:?}"),
        }

        let mut ell_clip = Clip::new("c-ell", "t-v1", TrackKind::Video, "Ellipse", 0.0, 4.0);
        ell_clip.shape = Some(ShapeStripData {
            kind: ShapeKind::Ellipse,
            width: 400.0,
            height: 200.0,
            fill: Some("#22aa44".to_string()),
            ..ShapeStripData::default()
        });
        ell_clip.transform.scale = 1.5;
        let ell_scene = build_shape_motion_scene(&ell_clip, 0.0, 1920, 1080, 30.0).unwrap();
        assert_eq!(ell_scene.layers[0].kind, LayerKind::Circle);
        let ell_frame = evaluate_scene(&ell_scene, 0.0);
        assert!((ell_frame.primitives[0].scale[0] - 1.5).abs() < 1e-5);
        assert!((ell_frame.primitives[0].scale[1] - 0.75).abs() < 1e-5);
    }
}
