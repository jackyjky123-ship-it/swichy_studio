//! Stroke geometry properties including alignment, caps/arrowheads, joins,
//! dashes, variable width profiles, dynamic wobble, and freehand options.

use crate::geom::{sanitize_dim, sanitize_f64};
use serde::{Deserialize, Serialize};

fn default_one_f64() -> f64 {
    1.0
}

fn default_half_f64() -> f64 {
    0.5
}

fn default_true() -> bool {
    true
}

fn default_miter_limit() -> f64 {
    4.0
}

fn default_taper_distance() -> f64 {
    24.0
}

/// Stroke placement relative to the node contour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeAlign {
    Inside,
    #[default]
    Center,
    Outside,
}

/// Endpoint cap and arrowhead marker styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeCap {
    #[default]
    None,
    Round,
    Square,
    ArrowLines,
    ArrowEquilateral,
    ArrowTriangle,
    Diamond,
    Circle,
}

/// Segment corner join geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeJoin {
    #[default]
    Miter,
    Bevel,
    Round,
}

/// Per-side rectangle stroke weights.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerSideWeight {
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub bottom: f64,
    #[serde(default)]
    pub left: f64,
}

impl PerSideWeight {
    pub fn sanitize(&mut self) {
        self.top = sanitize_dim(self.top);
        self.right = sanitize_dim(self.right);
        self.bottom = sanitize_dim(self.bottom);
        self.left = sanitize_dim(self.left);
    }
}

/// Sample point along a variable-width stroke profile (`t` in `0.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidthStop {
    pub t: f64,
    pub width_ratio: f64,
}

impl WidthStop {
    pub fn sanitize(&mut self) {
        self.t = sanitize_f64(self.t, 0.0, 0.0, 1.0);
        self.width_ratio = sanitize_f64(self.width_ratio, 1.0, 0.0, 16.0);
    }
}

/// Variable-width stroke taper profile.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidthProfile {
    #[serde(default)]
    pub stops: Vec<WidthStop>,
}

impl WidthProfile {
    pub fn sanitize(&mut self) {
        for stop in &mut self.stops {
            stop.sanitize();
        }
        self.stops.sort_by(|a, b| a.t.total_cmp(&b.t));
    }
}

/// Deterministic procedural wobble parameters for organic strokes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicStroke {
    #[serde(default)]
    pub frequency: f64,
    #[serde(default)]
    pub amplitude: f64,
    #[serde(default)]
    pub seed: u64,
}

impl DynamicStroke {
    pub fn sanitize(&mut self) {
        self.frequency = sanitize_f64(self.frequency, 0.0, 0.0, 100.0);
        self.amplitude = sanitize_f64(self.amplitude, 0.0, 0.0, 256.0);
    }
}

/// End-tapering mode for freehand pressure-sensitive strokes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreehandTaperMode {
    #[default]
    None,
    Full,
    Distance,
}

/// Preserved shaping options for pressure-sensitive freehand Paint strokes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreehandStrokeOptions {
    #[serde(default = "default_one_f64")]
    pub width_scale: f64,
    #[serde(default = "default_half_f64")]
    pub thinning: f64,
    #[serde(default = "default_half_f64")]
    pub smoothing: f64,
    #[serde(default = "default_half_f64")]
    pub streamline: f64,
    #[serde(default = "default_half_f64")]
    pub simplification_tolerance: f64,
    #[serde(default)]
    pub max_subdivision_spacing: f64,
    #[serde(default = "default_true")]
    pub start_cap: bool,
    #[serde(default = "default_true")]
    pub end_cap: bool,
    #[serde(default)]
    pub taper_mode: FreehandTaperMode,
    #[serde(default = "default_taper_distance")]
    pub taper_distance: f64,
}

impl Default for FreehandStrokeOptions {
    fn default() -> Self {
        Self {
            width_scale: 1.0,
            thinning: 0.5,
            smoothing: 0.5,
            streamline: 0.5,
            simplification_tolerance: 0.5,
            max_subdivision_spacing: 0.0,
            start_cap: true,
            end_cap: true,
            taper_mode: FreehandTaperMode::None,
            taper_distance: 24.0,
        }
    }
}

impl FreehandStrokeOptions {
    pub fn sanitize(&mut self) {
        self.width_scale = sanitize_f64(self.width_scale, 1.0, 0.05, 16.0);
        self.thinning = sanitize_f64(self.thinning, 0.5, -1.0, 1.0);
        self.smoothing = sanitize_f64(self.smoothing, 0.5, 0.0, 1.0);
        self.streamline = sanitize_f64(self.streamline, 0.5, 0.0, 1.0);
        self.simplification_tolerance =
            sanitize_f64(self.simplification_tolerance, 0.5, 0.0, 32.0);
        self.max_subdivision_spacing = sanitize_f64(self.max_subdivision_spacing, 0.0, 0.0, 256.0);
        self.taper_distance = sanitize_f64(self.taper_distance, 24.0, 0.0, 512.0);
    }
}

/// Complete stroke geometry configuration for a vector node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrokeProps {
    #[serde(default = "default_one_f64")]
    pub weight: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_side: Option<PerSideWeight>,
    #[serde(default)]
    pub align: StrokeAlign,
    #[serde(default)]
    pub start_cap: StrokeCap,
    #[serde(default)]
    pub end_cap: StrokeCap,
    #[serde(default)]
    pub join: StrokeJoin,
    #[serde(default = "default_miter_limit")]
    pub miter_limit: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dashes: Vec<f64>,
    #[serde(default)]
    pub dash_offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_profile: Option<WidthProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_stroke: Option<DynamicStroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freehand: Option<FreehandStrokeOptions>,
}

impl Default for StrokeProps {
    fn default() -> Self {
        Self {
            weight: 1.0,
            per_side: None,
            align: StrokeAlign::Center,
            start_cap: StrokeCap::None,
            end_cap: StrokeCap::None,
            join: StrokeJoin::Miter,
            miter_limit: 4.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
            width_profile: None,
            dynamic_stroke: None,
            freehand: None,
        }
    }
}

impl StrokeProps {
    pub fn sanitize(&mut self) {
        self.weight = sanitize_f64(self.weight, 1.0, 0.0, 1024.0);
        if let Some(ps) = &mut self.per_side {
            ps.sanitize();
        }
        self.miter_limit = sanitize_f64(self.miter_limit, 4.0, 1.0, 100.0);
        for d in &mut self.dashes {
            *d = sanitize_f64(*d, 0.0, 0.0, 10_000.0);
        }
        self.dash_offset = sanitize_f64(self.dash_offset, 0.0, -10_000.0, 10_000.0);
        if let Some(wp) = &mut self.width_profile {
            wp.sanitize();
        }
        if let Some(ds) = &mut self.dynamic_stroke {
            ds.sanitize();
        }
        if let Some(fh) = &mut self.freehand {
            fh.sanitize();
        }
    }
}
