//! Shrimply-parity Paint strip data model, validation, pure editing operations
//! (pen stroke append, swept-circle erasing, planar gap-closing bucket fill,
//! vertex editing), and clip-local keyframe / onion-skin resolution.

use crate::modifiers::{evaluate_clip_color_at, evaluate_clip_property_at};
use crate::project::Clip;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

/// Default Paint palette colors: opaque black and opaque white.
pub const DEFAULT_PAINT_BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
pub const DEFAULT_PAINT_WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

pub const DEFAULT_STROKE_WIDTH: f32 = 16.0;
pub const DEFAULT_FILL_CLOSURE_TOLERANCE: f32 = 32.0;

const KEYFRAME_TIME_EPS: f64 = 0.02;

fn default_one_f32() -> f32 {
    1.0
}

fn default_half_f32() -> f32 {
    0.5
}

fn default_true() -> bool {
    true
}

fn default_stroke_width() -> f32 {
    DEFAULT_STROKE_WIDTH
}

fn default_taper_distance() -> f32 {
    24.0
}

fn default_closure_tolerance() -> f32 {
    DEFAULT_FILL_CLOSURE_TOLERANCE
}

fn sanitize_f32(v: f32, default: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

fn sanitize_color(c: [f32; 4], default: [f32; 4]) -> [f32; 4] {
    [
        sanitize_f32(c[0], default[0], 0.0, 1.0),
        sanitize_f32(c[1], default[1], 0.0, 1.0),
        sanitize_f32(c[2], default[2], 0.0, 1.0),
        sanitize_f32(c[3], default[3], 0.0, 1.0),
    ]
}

fn next_paint_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4().simple())
}

/// Single pressure-sensitive stroke sample in stage pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintPoint {
    pub x: f32,
    pub y: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f32>,
}

impl PaintPoint {
    pub fn new(x: f32, y: f32, pressure: Option<f32>) -> Self {
        Self {
            x,
            y,
            pressure: pressure.filter(|p| p.is_finite()).map(|p| p.clamp(0.0, 1.0)),
        }
    }

    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    pub fn pos(&self) -> [f32; 2] {
        [self.x, self.y]
    }
}

/// Hand-drawn vector stroke rendered via `perfect-freehand` outline generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintStroke {
    pub id: String,
    /// Optional correspondence tag for future cross-keyframe stroke morphing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correspondence_id: Option<String>,
    /// Per-stroke width multiplier applied on top of `PaintStrokeOptions.width`.
    #[serde(default = "default_one_f32")]
    pub width_scale: f32,
    #[serde(default)]
    pub color_index: usize,
    #[serde(default)]
    pub points: Vec<PaintPoint>,
}

impl PaintStroke {
    pub fn new(color_index: usize, width_scale: f32, points: Vec<PaintPoint>) -> Self {
        Self {
            id: next_paint_id("stroke"),
            correspondence_id: None,
            width_scale: sanitize_f32(width_scale, 1.0, 0.05, 16.0),
            color_index,
            points,
        }
    }
}

/// Closed even-odd vector fill region produced by planar gap-closing bucket fill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintFill {
    pub id: String,
    pub seed: [f32; 2],
    /// Closed polygon boundary loops evaluated under the even-odd rule (outer + holes).
    #[serde(default)]
    pub loops: Vec<Vec<[f32; 2]>>,
    #[serde(default)]
    pub color_index: usize,
}

impl PaintFill {
    pub fn new(seed: [f32; 2], loops: Vec<Vec<[f32; 2]>>, color_index: usize) -> Self {
        Self {
            id: next_paint_id("fill"),
            seed,
            loops,
            color_index,
        }
    }
}

/// Single paint cel containing vector fills (rendered beneath) and strokes (rendered on top).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintDrawing {
    #[serde(default)]
    pub strokes: Vec<PaintStroke>,
    #[serde(default)]
    pub fills: Vec<PaintFill>,
}

impl PaintDrawing {
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty() && self.fills.is_empty()
    }
}

/// Drawing keyframe interpolation mode. `Morph` is reserved for future topology morphing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaintInterpolation {
    #[default]
    Jump,
    Morph,
}

impl PaintInterpolation {
    pub const ALL: [Self; 2] = [Self::Jump, Self::Morph];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Jump => "Jump",
            Self::Morph => "Morph",
        }
    }
}

/// Timed drawing cel on a paint strip's animation track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintDrawingKeyframe {
    pub id: String,
    pub time: f64,
    #[serde(default)]
    pub drawing: PaintDrawing,
    #[serde(default)]
    pub interpolation: PaintInterpolation,
}

impl PaintDrawingKeyframe {
    pub fn new(time: f64, drawing: PaintDrawing) -> Self {
        Self {
            id: next_paint_id("pkf"),
            time: if time.is_finite() { time.max(0.0) } else { 0.0 },
            drawing,
            interpolation: PaintInterpolation::Jump,
        }
    }
}

/// Optional repeating rotated image texture attached to a palette entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintTextureOptions {
    pub asset_path: String,
    #[serde(default = "default_one_f32")]
    pub repeat_scale: f32,
    #[serde(default)]
    pub rotation_degrees: f32,
}

impl Default for PaintTextureOptions {
    fn default() -> Self {
        Self {
            asset_path: String::new(),
            repeat_scale: 1.0,
            rotation_degrees: 0.0,
        }
    }
}

/// Single swatch in a paint strip's palette (solid RGBA color and optional repeating texture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintPaletteEntry {
    pub color: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<PaintTextureOptions>,
}

impl PaintPaletteEntry {
    pub fn solid(color: [f32; 4]) -> Self {
        Self {
            color: sanitize_color(color, DEFAULT_PAINT_BLACK),
            texture: None,
        }
    }
}

/// End-tapering behavior for generated `perfect-freehand` stroke outlines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaintTaperMode {
    #[default]
    None,
    Full,
    Distance,
}

impl PaintTaperMode {
    pub const ALL: [Self; 3] = [Self::None, Self::Full, Self::Distance];

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Full => "Full",
            Self::Distance => "Distance",
        }
    }

    pub const fn wire(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Full => "full",
            Self::Distance => "distance",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "none" => Some(Self::None),
            "full" => Some(Self::Full),
            "distance" => Some(Self::Distance),
            _ => None,
        }
    }
}

/// Strip-wide stroke geometry and `perfect-freehand` outline shaping options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintStrokeOptions {
    #[serde(default = "default_stroke_width")]
    pub width: f32,
    #[serde(default = "default_half_f32")]
    pub thinning: f32,
    #[serde(default = "default_half_f32")]
    pub smoothing: f32,
    #[serde(default = "default_half_f32")]
    pub streamline: f32,
    #[serde(default = "default_half_f32")]
    pub simplification_tolerance: f32,
    #[serde(default)]
    pub max_subdivision_spacing: f32,
    #[serde(default = "default_true")]
    pub start_cap: bool,
    #[serde(default = "default_true")]
    pub end_cap: bool,
    #[serde(default)]
    pub taper_mode: PaintTaperMode,
    #[serde(default = "default_taper_distance")]
    pub taper_distance: f32,
}

impl Default for PaintStrokeOptions {
    fn default() -> Self {
        Self {
            width: DEFAULT_STROKE_WIDTH,
            thinning: 0.5,
            smoothing: 0.5,
            streamline: 0.5,
            simplification_tolerance: 0.5,
            max_subdivision_spacing: 0.0,
            start_cap: true,
            end_cap: true,
            taper_mode: PaintTaperMode::None,
            taper_distance: 24.0,
        }
    }
}

impl PaintStrokeOptions {
    pub fn sanitize(&mut self) {
        self.width = sanitize_f32(self.width, DEFAULT_STROKE_WIDTH, 0.5, 512.0);
        self.thinning = sanitize_f32(self.thinning, 0.5, -1.0, 1.0);
        self.smoothing = sanitize_f32(self.smoothing, 0.5, 0.0, 1.0);
        self.streamline = sanitize_f32(self.streamline, 0.5, 0.0, 1.0);
        self.simplification_tolerance =
            sanitize_f32(self.simplification_tolerance, 0.5, 0.0, 32.0);
        self.max_subdivision_spacing =
            sanitize_f32(self.max_subdivision_spacing, 0.0, 0.0, 256.0);
        self.taper_distance = sanitize_f32(self.taper_distance, 24.0, 0.0, 512.0);
    }
}

/// Bucket fill gap-closing options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintFillOptions {
    #[serde(default = "default_closure_tolerance")]
    pub closure_tolerance: f32,
}

impl Default for PaintFillOptions {
    fn default() -> Self {
        Self {
            closure_tolerance: DEFAULT_FILL_CLOSURE_TOLERANCE,
        }
    }
}

impl PaintFillOptions {
    pub fn sanitize(&mut self) {
        self.closure_tolerance =
            sanitize_f32(self.closure_tolerance, DEFAULT_FILL_CLOSURE_TOLERANCE, 0.0, 512.0);
    }
}

/// Local 2D transform applied to all strokes and fills inside the paint canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintTransform {
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default = "default_one_f32")]
    pub scale_x: f32,
    #[serde(default = "default_one_f32")]
    pub scale_y: f32,
    #[serde(default)]
    pub rotation_degrees: f32,
}

impl Default for PaintTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_degrees: 0.0,
        }
    }
}

impl PaintTransform {
    pub fn sanitize(&mut self) {
        self.x = sanitize_f32(self.x, 0.0, -100_000.0, 100_000.0);
        self.y = sanitize_f32(self.y, 0.0, -100_000.0, 100_000.0);
        self.scale_x = sanitize_f32(self.scale_x, 1.0, 0.01, 100.0);
        self.scale_y = sanitize_f32(self.scale_y, 1.0, 0.01, 100.0);
        self.rotation_degrees = sanitize_f32(self.rotation_degrees, 0.0, -36_000.0, 36_000.0);
    }
}

/// Complete persistent payload for a `StripType::Paint` clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintStripData {
    #[serde(default)]
    pub drawing: PaintDrawing,
    #[serde(default)]
    pub drawing_keyframes: Vec<PaintDrawingKeyframe>,
    #[serde(default = "default_paint_palette")]
    pub palette: Vec<PaintPaletteEntry>,
    #[serde(default)]
    pub stroke_options: PaintStrokeOptions,
    #[serde(default)]
    pub fill_options: PaintFillOptions,
    #[serde(default)]
    pub stroke_transform: PaintTransform,
    #[serde(default)]
    pub revision: u64,
}

pub fn default_paint_palette() -> Vec<PaintPaletteEntry> {
    vec![
        PaintPaletteEntry::solid(DEFAULT_PAINT_BLACK),
        PaintPaletteEntry::solid(DEFAULT_PAINT_WHITE),
    ]
}

impl Default for PaintStripData {
    fn default() -> Self {
        Self {
            drawing: PaintDrawing::default(),
            drawing_keyframes: Vec::new(),
            palette: default_paint_palette(),
            stroke_options: PaintStrokeOptions::default(),
            fill_options: PaintFillOptions::default(),
            stroke_transform: PaintTransform::default(),
            revision: 0,
        }
    }
}

impl PaintStripData {
    /// Increment the monotonic cache revision counter after any mutation.
    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// Validate and sanitize all fields in place:
    /// - guarantees at least 1 palette entry (restores black + white if empty)
    /// - clamps finite widths, scales, tolerances, colors, and point pressures
    /// - drops non-finite stroke points and invalid fills (< 3 points per loop)
    /// - clamps stroke/fill `color_index` into `palette.len()`
    /// - sorts `drawing_keyframes` by ascending `time`
    pub fn sanitize(&mut self) {
        if self.palette.is_empty() {
            self.palette = default_paint_palette();
        }
        for (idx, entry) in self.palette.iter_mut().enumerate() {
            let fallback = if idx == 1 {
                DEFAULT_PAINT_WHITE
            } else {
                DEFAULT_PAINT_BLACK
            };
            entry.color = sanitize_color(entry.color, fallback);
            if let Some(tex) = &mut entry.texture {
                tex.asset_path = tex.asset_path.trim().to_string();
                tex.repeat_scale = sanitize_f32(tex.repeat_scale, 1.0, 0.01, 64.0);
                tex.rotation_degrees = sanitize_f32(tex.rotation_degrees, 0.0, -3600.0, 3600.0);
            }
        }

        self.stroke_options.sanitize();
        self.fill_options.sanitize();
        self.stroke_transform.sanitize();

        let palette_len = self.palette.len();
        sanitize_drawing(&mut self.drawing, palette_len);

        for kf in &mut self.drawing_keyframes {
            if kf.id.trim().is_empty() {
                kf.id = next_paint_id("pkf");
            }
            kf.time = if kf.time.is_finite() {
                kf.time.max(0.0)
            } else {
                0.0
            };
            sanitize_drawing(&mut kf.drawing, palette_len);
        }
        self.drawing_keyframes
            .sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    /// Return the active drawing index in `drawing_keyframes` for clip-local `local_t`,
    /// or `None` when the base `self.drawing` is active.
    pub fn active_keyframe_index_at(&self, local_t: f64) -> Option<usize> {
        if self.drawing_keyframes.is_empty() || !local_t.is_finite() {
            return None;
        }
        let mut chosen: Option<usize> = None;
        for (idx, kf) in self.drawing_keyframes.iter().enumerate() {
            if kf.time <= local_t + 1e-6 {
                chosen = Some(idx);
            } else {
                break;
            }
        }
        chosen
    }

    /// Borrow the active drawing at clip-local `local_t`.
    pub fn active_drawing_at(&self, local_t: f64) -> &PaintDrawing {
        match self.active_keyframe_index_at(local_t) {
            Some(idx) => &self.drawing_keyframes[idx].drawing,
            None => &self.drawing,
        }
    }

    /// Mutably borrow the active drawing at clip-local `local_t`.
    pub fn active_drawing_mut_at(&mut self, local_t: f64) -> &mut PaintDrawing {
        match self.active_keyframe_index_at(local_t) {
            Some(idx) => &mut self.drawing_keyframes[idx].drawing,
            None => &mut self.drawing,
        }
    }

    /// Return whether a drawing keyframe exists within `KEYFRAME_TIME_EPS` of `local_t`.
    pub fn has_drawing_keyframe_at(&self, local_t: f64) -> bool {
        if !local_t.is_finite() {
            return false;
        }
        self.drawing_keyframes
            .iter()
            .any(|kf| (kf.time - local_t).abs() <= KEYFRAME_TIME_EPS)
    }

    /// Insert or replace a drawing keyframe at `local_t`, sorting keyframes and bumping `revision`.
    pub fn upsert_drawing_keyframe(&mut self, local_t: f64, drawing: PaintDrawing) -> String {
        let t = if local_t.is_finite() {
            local_t.max(0.0)
        } else {
            0.0
        };
        let id = if let Some(existing) = self
            .drawing_keyframes
            .iter_mut()
            .find(|kf| (kf.time - t).abs() <= KEYFRAME_TIME_EPS)
        {
            existing.drawing = drawing;
            existing.id.clone()
        } else {
            let kf = PaintDrawingKeyframe::new(t, drawing);
            let id = kf.id.clone();
            self.drawing_keyframes.push(kf);
            self.drawing_keyframes
                .sort_by(|a, b| a.time.total_cmp(&b.time));
            id
        };
        self.sanitize();
        self.bump_revision();
        id
    }

    /// Add a drawing keyframe at `local_t` (either blank or cloning the current active cel).
    pub fn add_drawing_keyframe_at(&mut self, local_t: f64, blank: bool) -> String {
        let drawing = if blank {
            PaintDrawing::default()
        } else {
            self.active_drawing_at(local_t).clone()
        };
        self.upsert_drawing_keyframe(local_t, drawing)
    }

    /// Delete the drawing keyframe at `local_t` (within `KEYFRAME_TIME_EPS`), bumping `revision`.
    pub fn delete_drawing_keyframe_at(&mut self, local_t: f64) -> bool {
        if !local_t.is_finite() {
            return false;
        }
        if let Some(pos) = self
            .drawing_keyframes
            .iter()
            .position(|kf| (kf.time - local_t).abs() <= KEYFRAME_TIME_EPS)
        {
            self.drawing_keyframes.remove(pos);
            self.bump_revision();
            true
        } else {
            false
        }
    }

    /// Return `(prev_drawing, next_drawing)` surrounding the active cel at `local_t`
    /// for preview onion-skinning.
    pub fn onion_skin_neighbors(
        &self,
        local_t: f64,
    ) -> (Option<&PaintDrawing>, Option<&PaintDrawing>) {
        if self.drawing_keyframes.is_empty() || !local_t.is_finite() {
            return (None, None);
        }
        match self.active_keyframe_index_at(local_t) {
            None => {
                // Before the first keyframe: base drawing is active, first keyframe is next.
                (None, self.drawing_keyframes.first().map(|kf| &kf.drawing))
            }
            Some(idx) => {
                let prev = if idx > 0 {
                    Some(&self.drawing_keyframes[idx - 1].drawing)
                } else if self.drawing_keyframes[0].time > KEYFRAME_TIME_EPS
                    && !self.drawing.is_empty()
                {
                    Some(&self.drawing)
                } else {
                    None
                };
                let next = self.drawing_keyframes.get(idx + 1).map(|kf| &kf.drawing);
                (prev, next)
            }
        }
    }
}

fn sanitize_drawing(drawing: &mut PaintDrawing, palette_len: usize) {
    let max_idx = palette_len.saturating_sub(1);

    drawing.strokes.retain_mut(|stroke| {
        if stroke.id.trim().is_empty() {
            stroke.id = next_paint_id("stroke");
        }
        stroke.width_scale = sanitize_f32(stroke.width_scale, 1.0, 0.05, 16.0);
        stroke.color_index = stroke.color_index.min(max_idx);
        stroke.points.retain_mut(|pt| {
            if !pt.is_finite() {
                return false;
            }
            pt.pressure = pt
                .pressure
                .filter(|p| p.is_finite())
                .map(|p| p.clamp(0.0, 1.0));
            true
        });
        !stroke.points.is_empty()
    });

    drawing.fills.retain_mut(|fill| {
        if fill.id.trim().is_empty() {
            fill.id = next_paint_id("fill");
        }
        if !fill.seed[0].is_finite() || !fill.seed[1].is_finite() {
            return false;
        }
        fill.color_index = fill.color_index.min(max_idx);
        fill.loops.retain_mut(|lp| {
            lp.retain(|p| p[0].is_finite() && p[1].is_finite());
            lp.len() >= 3
        });
        !fill.loops.is_empty()
    });
}

/// Reference to a single editable vertex in Adjust-Points mode.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaintVertexRef {
    StrokePoint {
        stroke_id: String,
        point_index: usize,
    },
    FillVertex {
        fill_id: String,
        loop_index: usize,
        vertex_index: usize,
    },
}

/// Evaluated paint state at a clip-local timestamp, ready for rasterization and caching.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedPaintFrame {
    pub drawing: PaintDrawing,
    pub prev_onion_drawing: Option<PaintDrawing>,
    pub next_onion_drawing: Option<PaintDrawing>,
    pub palette: Vec<PaintPaletteEntry>,
    pub stroke_options: PaintStrokeOptions,
    pub fill_options: PaintFillOptions,
    pub stroke_transform: PaintTransform,
    pub revision: u64,
    pub active_keyframe_index: Option<usize>,
}

impl ResolvedPaintFrame {
    /// Compute a deterministic 64-bit FNV-1a hash of the resolved keyframed parameters,
    /// active drawing keyframe index, and onion-skin presence (paired with `revision`
    /// to key the tiled vector raster cache).
    pub fn params_hash(&self) -> u64 {
        fn mix_u64(h: &mut u64, v: u64) {
            for b in v.to_le_bytes() {
                *h ^= b as u64;
                *h = h.wrapping_mul(0x100000001b3);
            }
        }
        fn mix_f32(h: &mut u64, v: f32) {
            let bits = if v == 0.0 { 0u32 } else { v.to_bits() };
            mix_u64(h, bits as u64);
        }
        fn mix_str(h: &mut u64, s: &str) {
            mix_u64(h, s.len() as u64);
            for b in s.as_bytes() {
                *h ^= *b as u64;
                *h = h.wrapping_mul(0x100000001b3);
            }
        }

        let mut h: u64 = 0xcbf29ce484222325;
        mix_u64(&mut h, self.revision);
        mix_u64(
            &mut h,
            self.active_keyframe_index
                .map(|i| i as u64 + 1)
                .unwrap_or(0),
        );
        mix_u64(&mut h, self.drawing.strokes.len() as u64);
        mix_u64(&mut h, self.drawing.fills.len() as u64);
        mix_u64(&mut h, self.prev_onion_drawing.is_some() as u64);
        mix_u64(&mut h, self.next_onion_drawing.is_some() as u64);

        mix_u64(&mut h, self.palette.len() as u64);
        for entry in &self.palette {
            for c in entry.color {
                mix_f32(&mut h, c);
            }
            if let Some(tex) = &entry.texture {
                mix_u64(&mut h, 1);
                mix_str(&mut h, &tex.asset_path);
                mix_f32(&mut h, tex.repeat_scale);
                mix_f32(&mut h, tex.rotation_degrees);
            } else {
                mix_u64(&mut h, 0);
            }
        }

        let so = &self.stroke_options;
        mix_f32(&mut h, so.width);
        mix_f32(&mut h, so.thinning);
        mix_f32(&mut h, so.smoothing);
        mix_f32(&mut h, so.streamline);
        mix_f32(&mut h, so.simplification_tolerance);
        mix_f32(&mut h, so.max_subdivision_spacing);
        mix_u64(&mut h, so.start_cap as u64);
        mix_u64(&mut h, so.end_cap as u64);
        mix_u64(&mut h, so.taper_mode as u64);
        mix_f32(&mut h, so.taper_distance);

        mix_f32(&mut h, self.fill_options.closure_tolerance);

        let tr = &self.stroke_transform;
        mix_f32(&mut h, tr.x);
        mix_f32(&mut h, tr.y);
        mix_f32(&mut h, tr.scale_x);
        mix_f32(&mut h, tr.scale_y);
        mix_f32(&mut h, tr.rotation_degrees);

        h
    }
}

/// Resolve a `PaintStripData` at clip-local `local_t`, evaluating Jump drawing keyframes,
/// onion-skin prev/next neighbors, keyframed palette colors (`paint.palette.{i}.color`),
/// stroke options (`paint.stroke.*`), fill options, and stroke transform (`paint.transform.*`).
pub fn resolve_paint_data_at(
    data: &PaintStripData,
    clip: Option<&Clip>,
    local_t: f64,
) -> ResolvedPaintFrame {
    let mut clean = data.clone();
    clean.sanitize();

    let t = if local_t.is_finite() {
        local_t.max(0.0)
    } else {
        0.0
    };

    let active_keyframe_index = clean.active_keyframe_index_at(t);
    let drawing = clean.active_drawing_at(t).clone();
    let (prev_ref, next_ref) = clean.onion_skin_neighbors(t);
    let prev_onion_drawing = prev_ref.cloned();
    let next_onion_drawing = next_ref.cloned();

    let mut palette = clean.palette;
    let mut stroke_options = clean.stroke_options;
    let mut fill_options = clean.fill_options;
    let mut stroke_transform = clean.stroke_transform;

    if let Some(clip) = clip {
        for (idx, entry) in palette.iter_mut().enumerate() {
            let key = format!("paint.palette.{idx}.color");
            if let Some(c) = evaluate_clip_color_at(clip, &key, t) {
                entry.color = sanitize_color(c, entry.color);
            }
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.stroke.width", t) {
            stroke_options.width = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.stroke.thinning", t) {
            stroke_options.thinning = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.stroke.smoothing", t) {
            stroke_options.smoothing = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.stroke.streamline", t) {
            stroke_options.streamline = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.stroke.simplificationTolerance", t)
        {
            stroke_options.simplification_tolerance = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.stroke.maxSubdivisionSpacing", t) {
            stroke_options.max_subdivision_spacing = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.stroke.taperDistance", t) {
            stroke_options.taper_distance = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.fill.closureTolerance", t) {
            fill_options.closure_tolerance = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.x", t) {
            stroke_transform.x = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.y", t) {
            stroke_transform.y = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.scaleX", t) {
            stroke_transform.scale_x = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.scaleY", t) {
            stroke_transform.scale_y = v as f32;
        }
        if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.rotation", t) {
            stroke_transform.rotation_degrees = v as f32;
        }
        stroke_options.sanitize();
        fill_options.sanitize();
        stroke_transform.sanitize();
    }

    ResolvedPaintFrame {
        drawing,
        prev_onion_drawing,
        next_onion_drawing,
        palette,
        stroke_options,
        fill_options,
        stroke_transform,
        revision: clean.revision,
        active_keyframe_index,
    }
}

/// Resolve a `StripType::Paint` clip at clip-local `local_t`, returning `None` for
/// non-paint clips or clips without paint data.
pub fn resolve_paint_at(clip: &Clip, local_t: f64) -> Option<ResolvedPaintFrame> {
    if let Some(data) = clip.paint.as_ref() {
        return Some(resolve_paint_data_at(data, Some(clip), local_t));
    }
    if crate::project::infer_strip_type(clip) == crate::project::StripType::Paint {
        let default_data = PaintStripData::default();
        return Some(resolve_paint_data_at(&default_data, Some(clip), local_t));
    }
    None
}

// ============================================================================
// Pure Editing Operations
// ============================================================================

/// Append a point to a stroke, rejecting non-finite coordinates, clamping pressure
/// to `0.0..=1.0`, and deduplicating near-duplicate consecutive samples within `min_dist`.
pub fn append_stroke_point(stroke: &mut PaintStroke, point: PaintPoint, min_dist: f32) -> bool {
    if !point.is_finite() {
        return false;
    }
    let clean = PaintPoint::new(point.x, point.y, point.pressure);
    let min_d = if min_dist.is_finite() {
        min_dist.max(0.0)
    } else {
        0.0
    };
    if let Some(last) = stroke.points.last() {
        let dist = (clean.x - last.x).hypot(clean.y - last.y);
        if dist < min_d && min_d > 0.0 {
            return false;
        }
        if dist <= 1e-5 {
            return false;
        }
    }
    stroke.points.push(clean);
    true
}

/// Squared distance from point `p` to line segment `a..b`, plus closest point parameter `t in 0..=1`.
fn point_to_segment_dist_sq(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-12 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return (dx * dx + dy * dy, 0.0);
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
    let qx = a[0] + abx * t;
    let qy = a[1] + aby * t;
    let dx = p[0] - qx;
    let dy = p[1] - qy;
    (dx * dx + dy * dy, t)
}

/// Intersect line segment `p0 + t*(p1-p0)` (`t in [0, 1]`) with a filled disk `(center, r)`.
fn segment_circle_interval(
    p0: [f32; 2],
    p1: [f32; 2],
    center: [f32; 2],
    r: f32,
) -> Option<(f32, f32)> {
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let fx = p0[0] - center[0];
    let fy = p0[1] - center[1];
    let a = dx * dx + dy * dy;
    let c = fx * fx + fy * fy - r * r;
    if a <= 1e-12 {
        return if c <= 0.0 { Some((0.0, 1.0)) } else { None };
    }
    let b = 2.0 * (fx * dx + fy * dy);
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }
    let sqrt_d = disc.sqrt();
    let inv = 0.5 / a;
    let t0 = ((-b - sqrt_d) * inv).max(0.0);
    let t1 = ((-b + sqrt_d) * inv).min(1.0);
    if t0 <= t1 {
        Some((t0, t1))
    } else {
        None
    }
}

/// Intersect a linear constraint `lo <= base + t * slope <= hi` with `[t_lo, t_hi]`.
fn clip_linear_interval(
    t_lo: f32,
    t_hi: f32,
    base: f32,
    slope: f32,
    lo: f32,
    hi: f32,
) -> Option<(f32, f32)> {
    if slope.abs() <= 1e-12 {
        if base >= lo && base <= hi {
            return Some((t_lo, t_hi));
        } else {
            return None;
        }
    }
    let mut a = (lo - base) / slope;
    let mut b = (hi - base) / slope;
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    let n_lo = t_lo.max(a);
    let n_hi = t_hi.min(b);
    if n_lo <= n_hi {
        Some((n_lo, n_hi))
    } else {
        None
    }
}

/// Exact parameter interval `[t_enter, t_exit] ⊆ [0, 1]` where segment `p0..p1` lies inside
/// the swept capsule `(from, to, radius)`.
fn segment_capsule_interval(
    p0: [f32; 2],
    p1: [f32; 2],
    from: [f32; 2],
    to: [f32; 2],
    radius: f32,
) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    let mut union_with = |interval: Option<(f32, f32)>| {
        if let Some((a, b)) = interval {
            best = Some(match best {
                None => (a, b),
                Some((ca, cb)) => (ca.min(a), cb.max(b)),
            });
        }
    };

    union_with(segment_circle_interval(p0, p1, from, radius));
    union_with(segment_circle_interval(p0, p1, to, radius));

    let abx = to[0] - from[0];
    let aby = to[1] - from[1];
    let len = abx.hypot(aby);
    if len > 1e-6 {
        let ux = abx / len;
        let uy = aby / len;
        let nx = -uy;
        let ny = ux;

        let fx = p0[0] - from[0];
        let fy = p0[1] - from[1];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];

        let s0 = fx * ux + fy * uy;
        let ds = dx * ux + dy * uy;
        let w0 = fx * nx + fy * ny;
        let dw = dx * nx + dy * ny;

        if let Some((t0, t1)) = clip_linear_interval(0.0, 1.0, s0, ds, 0.0, len) {
            union_with(clip_linear_interval(t0, t1, w0, dw, -radius, radius));
        }
    }

    best
}

fn lerp_point(a: PaintPoint, b: PaintPoint, t: f32) -> PaintPoint {
    let pressure = match (a.pressure, b.pressure) {
        (Some(pa), Some(pb)) => Some((pa + (pb - pa) * t).clamp(0.0, 1.0)),
        (Some(pa), None) => Some(pa),
        (None, Some(pb)) => Some(pb),
        (None, None) => None,
    };
    PaintPoint {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        pressure,
    }
}

/// Even-odd point-in-polygon test across one or more closed loops.
pub fn point_in_fill_even_odd(point: [f32; 2], loops: &[Vec<[f32; 2]>]) -> bool {
    if !point[0].is_finite() || !point[1].is_finite() {
        return false;
    }
    let px = point[0];
    let py = point[1];
    let mut inside = false;
    for lp in loops {
        let n = lp.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let yi = lp[i][1];
            let yj = lp[j][1];
            if (yi > py) != (yj > py) {
                let xi = lp[i][0];
                let xj = lp[j][0];
                let x_int = xi + (py - yi) * (xj - xi) / (yj - yi);
                if px < x_int {
                    inside = !inside;
                }
            }
            j = i;
        }
    }
    inside
}

/// Swept circular eraser from `from` to `to` with radius `radius`:
/// - Splits any intersecting strokes along exact erased intervals into surviving fragments.
/// - Removes whole fills whose interior or boundary intersects the swept capsule.
///
/// Returns `true` if the drawing was modified.
pub fn erase_swept_circle(
    drawing: &mut PaintDrawing,
    from: [f32; 2],
    to: [f32; 2],
    radius: f32,
) -> bool {
    if !from[0].is_finite()
        || !from[1].is_finite()
        || !to[0].is_finite()
        || !to[1].is_finite()
        || !radius.is_finite()
    {
        return false;
    }
    let r = radius.max(0.5);
    let r_sq = r * r;
    let mut changed = false;

    // 1. Split strokes along exact capsule intersections.
    let mut next_strokes: Vec<PaintStroke> = Vec::with_capacity(drawing.strokes.len());
    for stroke in drawing.strokes.drain(..) {
        if stroke.points.is_empty() {
            changed = true;
            continue;
        }
        if stroke.points.len() == 1 {
            let (d2, _) = point_to_segment_dist_sq(stroke.points[0].pos(), from, to);
            if d2 <= r_sq {
                changed = true;
            } else {
                next_strokes.push(stroke);
            }
            continue;
        }

        let mut stroke_hit = false;
        let mut fragments: Vec<Vec<PaintPoint>> = Vec::new();
        let mut current: Vec<PaintPoint> = Vec::new();

        let p0_in = point_to_segment_dist_sq(stroke.points[0].pos(), from, to).0 <= r_sq;
        if !p0_in {
            current.push(stroke.points[0]);
        } else {
            stroke_hit = true;
        }

        for pair in stroke.points.windows(2) {
            let a = pair[0];
            let b = pair[1];
            match segment_capsule_interval(a.pos(), b.pos(), from, to, r) {
                None => {
                    if current.is_empty() {
                        current.push(a);
                    }
                    push_dedup(&mut current, b);
                }
                Some((t_enter, t_exit)) => {
                    stroke_hit = true;
                    // Surviving prefix before t_enter.
                    if t_enter > 1e-4 {
                        if current.is_empty() {
                            current.push(a);
                        }
                        let cut = lerp_point(a, b, t_enter);
                        push_dedup(&mut current, cut);
                        if current.len() >= 2 {
                            fragments.push(std::mem::take(&mut current));
                        } else {
                            current.clear();
                        }
                    } else if !current.is_empty() {
                        if current.len() >= 2 {
                            fragments.push(std::mem::take(&mut current));
                        } else {
                            current.clear();
                        }
                    }

                    // Surviving suffix after t_exit.
                    if t_exit < 1.0 - 1e-4 {
                        let cut = lerp_point(a, b, t_exit);
                        current.push(cut);
                        push_dedup(&mut current, b);
                    }
                }
            }
        }
        if current.len() >= 2 || (!stroke_hit && !current.is_empty()) {
            fragments.push(current);
        }

        if !stroke_hit {
            next_strokes.push(stroke);
        } else {
            changed = true;
            for (frag_idx, pts) in fragments.into_iter().enumerate() {
                if pts.len() < 2 {
                    continue;
                }
                let id = if frag_idx == 0 {
                    stroke.id.clone()
                } else {
                    next_paint_id("stroke")
                };
                next_strokes.push(PaintStroke {
                    id,
                    correspondence_id: stroke.correspondence_id.clone(),
                    width_scale: stroke.width_scale,
                    color_index: stroke.color_index,
                    points: pts,
                });
            }
        }
    }
    drawing.strokes = next_strokes;

    // 2. Remove any fill intersected by the swept capsule (interior or boundary edge).
    let before_fills = drawing.fills.len();
    drawing.fills.retain(|fill| {
        if point_in_fill_even_odd(from, &fill.loops) || point_in_fill_even_odd(to, &fill.loops) {
            return false;
        }
        for lp in &fill.loops {
            let n = lp.len();
            if n < 3 {
                continue;
            }
            for i in 0..n {
                let a = lp[i];
                let b = lp[(i + 1) % n];
                if segment_capsule_interval(a, b, from, to, r).is_some() {
                    return false;
                }
            }
        }
        true
    });
    if drawing.fills.len() != before_fills {
        changed = true;
    }

    changed
}

fn push_dedup(pts: &mut Vec<PaintPoint>, p: PaintPoint) {
    if let Some(last) = pts.last() {
        if (last.x - p.x).hypot(last.y - p.y) <= 1e-3 {
            return;
        }
    }
    pts.push(p);
}

/// Outcome of a bucket-fill probe at a seed point.
#[derive(Debug, Clone, PartialEq)]
pub enum BucketFillOutcome {
    /// Seed landed inside an existing fill — toggle-remove that fill by ID.
    ToggleRemoved { fill_id: String },
    /// Extracted one or more closed even-odd boundary loops around the seed.
    Filled { loops: Vec<Vec<[f32; 2]>> },
    /// Seed is not enclosed by strokes (even after gap-closing within `closure_tolerance`).
    NoEnclosedRegion,
}

/// Planar gap-closing bucket-fill boundary loop extractor:
/// 1. If `seed` lies inside an existing fill (topmost first), returns `ToggleRemoved { fill_id }`.
/// 2. Otherwise bridges open stroke endpoint gaps up to `closure_tolerance`, flood-fills from
///    `seed` inside a bounded adaptive grid, traces directed boundary contours (outer + holes
///    for even-odd rendering), and simplifies each closed loop cleanly.
pub fn compute_bucket_fill_loops(
    drawing: &PaintDrawing,
    seed: [f32; 2],
    stroke_width: f32,
    closure_tolerance: f32,
    canvas_size: [f32; 2],
) -> BucketFillOutcome {
    if !seed[0].is_finite() || !seed[1].is_finite() {
        return BucketFillOutcome::NoEnclosedRegion;
    }

    // 1. Toggle-remove existing fill if clicking inside one (topmost fill wins).
    for fill in drawing.fills.iter().rev() {
        if point_in_fill_even_odd(seed, &fill.loops) {
            return BucketFillOutcome::ToggleRemoved {
                fill_id: fill.id.clone(),
            };
        }
    }

    if drawing.strokes.is_empty() {
        return BucketFillOutcome::NoEnclosedRegion;
    }

    let tol = sanitize_f32(closure_tolerance, DEFAULT_FILL_CLOSURE_TOLERANCE, 0.0, 512.0);
    let base_sw = sanitize_f32(stroke_width, DEFAULT_STROKE_WIDTH, 1.0, 256.0);

    // 2. Collect stroke segments + compute bounds.
    let mut segments: Vec<([f32; 2], [f32; 2], f32)> = Vec::new();
    let mut min_x = seed[0];
    let mut max_x = seed[0];
    let mut min_y = seed[1];
    let mut max_y = seed[1];

    for stroke in &drawing.strokes {
        let half_w = (base_sw * stroke.width_scale * 0.35).max(1.5);
        for pt in &stroke.points {
            min_x = min_x.min(pt.x);
            max_x = max_x.max(pt.x);
            min_y = min_y.min(pt.y);
            max_y = max_y.max(pt.y);
        }
        if stroke.points.len() == 1 {
            let p = stroke.points[0].pos();
            segments.push((p, p, half_w));
        } else {
            for pair in stroke.points.windows(2) {
                segments.push((pair[0].pos(), pair[1].pos(), half_w));
            }
        }
    }

    // 3. Planar gap-closing: for every open stroke endpoint, find the nearest point
    //    on any other stroke (or sufficiently far along the same stroke) within `tol`.
    if tol > 0.5 {
        let mut bridges: Vec<([f32; 2], [f32; 2], f32)> = Vec::new();
        for (si, stroke) in drawing.strokes.iter().enumerate() {
            if stroke.points.len() < 2 {
                continue;
            }
            let half_w = (base_sw * stroke.width_scale * 0.35).max(1.5);
            // Compute cumulative arc length along this stroke so we don't bridge an endpoint
            // back to its own immediate neighbor.
            let mut cum_len = vec![0.0f32; stroke.points.len()];
            for i in 1..stroke.points.len() {
                let d = (stroke.points[i].x - stroke.points[i - 1].x)
                    .hypot(stroke.points[i].y - stroke.points[i - 1].y);
                cum_len[i] = cum_len[i - 1] + d;
            }
            let total_len = *cum_len.last().unwrap_or(&0.0);

            for &(is_start, end_pt) in &[
                (true, stroke.points[0].pos()),
                (false, stroke.points[stroke.points.len() - 1].pos()),
            ] {
                let mut best_dist_sq = tol * tol;
                let mut best_target: Option<[f32; 2]> = None;

                for (sj, other) in drawing.strokes.iter().enumerate() {
                    if other.points.is_empty() {
                        continue;
                    }
                    if si == sj {
                        // Allow self-closure when stroke is long enough to enclose area.
                        if total_len < tol * 1.5 || other.points.len() < 3 {
                            continue;
                        }
                        let skip_arc = (tol * 1.1).min(total_len * 0.45);
                        for i in 0..other.points.len().saturating_sub(1) {
                            let mid_arc = 0.5 * (cum_len[i] + cum_len[i + 1]);
                            let arc_from_end = if is_start {
                                mid_arc
                            } else {
                                total_len - mid_arc
                            };
                            if arc_from_end <= skip_arc {
                                continue;
                            }
                            let a = other.points[i].pos();
                            let b = other.points[i + 1].pos();
                            let (d2, t) = point_to_segment_dist_sq(end_pt, a, b);
                            if d2 <= best_dist_sq && d2 > 1e-4 {
                                best_dist_sq = d2;
                                best_target = Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                            }
                        }
                    } else if other.points.len() == 1 {
                        let a = other.points[0].pos();
                        let d2 = (end_pt[0] - a[0]).powi(2) + (end_pt[1] - a[1]).powi(2);
                        if d2 <= best_dist_sq && d2 > 1e-4 {
                            best_dist_sq = d2;
                            best_target = Some(a);
                        }
                    } else {
                        for pair in other.points.windows(2) {
                            let a = pair[0].pos();
                            let b = pair[1].pos();
                            let (d2, t) = point_to_segment_dist_sq(end_pt, a, b);
                            if d2 <= best_dist_sq && d2 > 1e-4 {
                                best_dist_sq = d2;
                                best_target = Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                            }
                        }
                    }
                }

                if let Some(target) = best_target {
                    bridges.push((end_pt, target, half_w));
                }
            }
        }
        segments.extend(bridges);
    }

    // 4. Build an adaptive bounded raster grid with a 3-cell escape border around the artwork.
    let pad = (base_sw + 24.0).max(32.0);
    let max_canvas_w = if canvas_size[0].is_finite() && canvas_size[0] > 16.0 {
        canvas_size[0]
    } else {
        1920.0
    };
    let max_canvas_h = if canvas_size[1].is_finite() && canvas_size[1] > 16.0 {
        canvas_size[1]
    } else {
        1080.0
    };
    let bx0 = (min_x - pad).max(-pad);
    let by0 = (min_y - pad).max(-pad);
    let bx1 = (max_x + pad).min(max_canvas_w + pad);
    let by1 = (max_y + pad).min(max_canvas_h + pad);
    let bw = (bx1 - bx0).max(8.0);
    let bh = (by1 - by0).max(8.0);

    const MAX_DIM: usize = 256;
    let step = (bw.max(bh) / (MAX_DIM - 6) as f32).clamp(1.0, 16.0);
    let gw = ((bw / step).ceil() as usize + 4).clamp(16, MAX_DIM);
    let gh = ((bh / step).ceil() as usize + 4).clamp(16, MAX_DIM);
    let origin_x = bx0 - step * 2.0;
    let origin_y = by0 - step * 2.0;

    let mut barrier = vec![false; gw * gh];
    for &(a, b, half_w) in &segments {
        let r = half_w.max(step * 0.75);
        let r_sq = r * r;
        let sx0 = (((a[0].min(b[0]) - r - origin_x) / step).floor() as isize).clamp(0, gw as isize - 1) as usize;
        let sx1 = (((a[0].max(b[0]) + r - origin_x) / step).ceil() as isize).clamp(0, gw as isize - 1) as usize;
        let sy0 = (((a[1].min(b[1]) - r - origin_y) / step).floor() as isize).clamp(0, gh as isize - 1) as usize;
        let sy1 = (((a[1].max(b[1]) + r - origin_y) / step).ceil() as isize).clamp(0, gh as isize - 1) as usize;

        for y in sy0..=sy1 {
            let cy = origin_y + (y as f32 + 0.5) * step;
            let row = y * gw;
            for x in sx0..=sx1 {
                if barrier[row + x] {
                    continue;
                }
                let cx = origin_x + (x as f32 + 0.5) * step;
                if point_to_segment_dist_sq([cx, cy], a, b).0 <= r_sq {
                    barrier[row + x] = true;
                }
            }
        }
    }

    let seed_gx = ((seed[0] - origin_x) / step).floor() as isize;
    let seed_gy = ((seed[1] - origin_y) / step).floor() as isize;
    if seed_gx <= 0 || seed_gx >= gw as isize - 1 || seed_gy <= 0 || seed_gy >= gh as isize - 1 {
        return BucketFillOutcome::NoEnclosedRegion;
    }
    let seed_idx = seed_gy as usize * gw + seed_gx as usize;
    if barrier[seed_idx] {
        return BucketFillOutcome::NoEnclosedRegion;
    }

    // 5. 4-connected BFS flood fill from seed. If it touches the outer border, region is open.
    let mut filled = vec![false; gw * gh];
    let mut queue = VecDeque::new();
    filled[seed_idx] = true;
    queue.push_back((seed_gx as usize, seed_gy as usize));
    let mut filled_count = 0usize;

    while let Some((x, y)) = queue.pop_front() {
        if x == 0 || y == 0 || x == gw - 1 || y == gh - 1 {
            return BucketFillOutcome::NoEnclosedRegion;
        }
        filled_count += 1;
        for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
            let idx = ny * gw + nx;
            if !filled[idx] && !barrier[idx] {
                filled[idx] = true;
                queue.push_back((nx, ny));
            }
        }
    }

    if filled_count < 2 {
        return BucketFillOutcome::NoEnclosedRegion;
    }

    // 6. Dilate by 1 cell into barriers so the fill tucks neatly under stroke centerlines
    //    (still clamped strictly inside `1..gw-1, 1..gh-1`).
    let mut dilated = filled.clone();
    for y in 1..(gh - 1) {
        let row = y * gw;
        for x in 1..(gw - 1) {
            if filled[row + x] {
                continue;
            }
            if filled[row + x - 1]
                || filled[row + x + 1]
                || filled[row - gw + x]
                || filled[row + gw + x]
            {
                dilated[row + x] = true;
            }
        }
    }

    // 7. Directed pixel-edge contour extraction (handles arbitrary holes for even-odd fill!).
    let raw_loops = extract_binary_mask_loops(&dilated, gw, gh, origin_x, origin_y, step);
    let mut loops = Vec::new();
    for raw in raw_loops {
        let smoothed = smooth_closed_polyline(&raw);
        let simplified = rdp_simplify_closed(&smoothed, (step * 0.85).max(0.75));
        if simplified.len() >= 3 && polygon_abs_area(&simplified) > step * step * 0.25 {
            loops.push(simplified);
        }
    }

    if loops.is_empty() {
        BucketFillOutcome::NoEnclosedRegion
    } else {
        BucketFillOutcome::Filled { loops }
    }
}

/// Apply bucket fill directly to `drawing`: toggle-removes existing fill at `seed`
/// or inserts a new `PaintFill` with `color_index`. Returns `true` if `drawing` changed.
pub fn apply_bucket_fill(
    drawing: &mut PaintDrawing,
    seed: [f32; 2],
    color_index: usize,
    stroke_width: f32,
    closure_tolerance: f32,
    canvas_size: [f32; 2],
) -> bool {
    match compute_bucket_fill_loops(drawing, seed, stroke_width, closure_tolerance, canvas_size) {
        BucketFillOutcome::ToggleRemoved { fill_id } => {
            let before = drawing.fills.len();
            drawing.fills.retain(|f| f.id != fill_id);
            drawing.fills.len() != before
        }
        BucketFillOutcome::Filled { loops } => {
            drawing.fills.push(PaintFill::new(seed, loops, color_index));
            true
        }
        BucketFillOutcome::NoEnclosedRegion => false,
    }
}

fn extract_binary_mask_loops(
    mask: &[bool],
    gw: usize,
    gh: usize,
    origin_x: f32,
    origin_y: f32,
    step: f32,
) -> Vec<Vec<[f32; 2]>> {
    // Directed edges keyed by start grid vertex (vx, vy) -> outgoing end vertices.
    let mut adj: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();

    for y in 0..gh {
        for x in 0..gw {
            if !mask[y * gw + x] {
                continue;
            }
            // Top edge: (x, y) -> (x + 1, y)
            if y == 0 || !mask[(y - 1) * gw + x] {
                adj.entry((x, y)).or_default().push((x + 1, y));
            }
            // Right edge: (x + 1, y) -> (x + 1, y + 1)
            if x + 1 >= gw || !mask[y * gw + (x + 1)] {
                adj.entry((x + 1, y)).or_default().push((x + 1, y + 1));
            }
            // Bottom edge: (x + 1, y + 1) -> (x, y + 1)
            if y + 1 >= gh || !mask[(y + 1) * gw + x] {
                adj.entry((x + 1, y + 1)).or_default().push((x, y + 1));
            }
            // Left edge: (x, y + 1) -> (x, y)
            if x == 0 || !mask[y * gw + (x - 1)] {
                adj.entry((x, y + 1)).or_default().push((x, y));
            }
        }
    }

    let mut loops = Vec::new();
    let mut keys: Vec<(usize, usize)> = adj.keys().copied().collect();
    keys.sort_unstable();

    for start_v in keys {
        while let Some(next_v) = adj.get_mut(&start_v).and_then(|v| v.pop()) {
            let mut chain = vec![start_v];
            let mut prev = start_v;
            let mut curr = next_v;
            let max_steps = gw * gh * 4 + 16;
            let mut steps = 0;

            while curr != start_v && steps < max_steps {
                steps += 1;
                chain.push(curr);
                let Some(outs) = adj.get_mut(&curr) else {
                    break;
                };
                if outs.is_empty() {
                    break;
                }
                // At saddle vertices (degree 2), prefer turning right to avoid crossing loops.
                let pick_idx = if outs.len() == 1 {
                    0
                } else {
                    let dx = curr.0 as isize - prev.0 as isize;
                    let dy = curr.1 as isize - prev.1 as isize;
                    // Right turn in Y-down screen coords: (dx, dy) -> (-dy, dx)
                    let rx = -dy;
                    let ry = dx;
                    outs.iter()
                        .position(|&(nx, ny)| {
                            nx as isize - curr.0 as isize == rx
                                && ny as isize - curr.1 as isize == ry
                        })
                        .unwrap_or(0)
                };
                let nxt = outs.swap_remove(pick_idx);
                prev = curr;
                curr = nxt;
            }

            if chain.len() >= 4 {
                // Collapse collinear consecutive grid vertices first.
                let mut compact: Vec<[f32; 2]> = Vec::with_capacity(chain.len());
                let n = chain.len();
                for i in 0..n {
                    let p_prev = chain[(i + n - 1) % n];
                    let p_curr = chain[i];
                    let p_next = chain[(i + 1) % n];
                    let d1x = p_curr.0 as isize - p_prev.0 as isize;
                    let d1y = p_curr.1 as isize - p_prev.1 as isize;
                    let d2x = p_next.0 as isize - p_curr.0 as isize;
                    let d2y = p_next.1 as isize - p_curr.1 as isize;
                    if d1x * d2y - d1y * d2x != 0 {
                        compact.push([
                            origin_x + p_curr.0 as f32 * step,
                            origin_y + p_curr.1 as f32 * step,
                        ]);
                    }
                }
                if compact.len() >= 3 {
                    loops.push(compact);
                }
            }
        }
    }

    loops
}

fn smooth_closed_polyline(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let n = pts.len();
    if n < 4 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[(i + n - 1) % n];
        let b = pts[i];
        let c = pts[(i + 1) % n];
        out.push([
            0.2 * a[0] + 0.6 * b[0] + 0.2 * c[0],
            0.2 * a[1] + 0.6 * b[1] + 0.2 * c[1],
        ]);
    }
    out
}

fn rdp_simplify_closed(pts: &[[f32; 2]], epsilon: f32) -> Vec<[f32; 2]> {
    if pts.len() <= 4 || epsilon <= 0.0 {
        return pts.to_vec();
    }
    // Find vertex farthest from pts[0] to split the closed ring cleanly into two open chains.
    let mut far_idx = 1usize;
    let mut far_d2 = -1.0f32;
    for (i, p) in pts.iter().enumerate().skip(1) {
        let d2 = (p[0] - pts[0][0]).powi(2) + (p[1] - pts[0][1]).powi(2);
        if d2 > far_d2 {
            far_d2 = d2;
            far_idx = i;
        }
    }
    let chain_a = &pts[0..=far_idx];
    let mut chain_b = Vec::with_capacity(pts.len() - far_idx + 1);
    chain_b.extend_from_slice(&pts[far_idx..]);
    chain_b.push(pts[0]);

    let mut simp_a = rdp_open(chain_a, epsilon);
    let simp_b = rdp_open(&chain_b, epsilon);
    if simp_b.len() > 2 {
        simp_a.extend_from_slice(&simp_b[1..simp_b.len() - 1]);
    }
    simp_a
}

fn rdp_open(pts: &[[f32; 2]], epsilon: f32) -> Vec<[f32; 2]> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let mut max_d2 = 0.0f32;
    let mut max_idx = 0usize;
    for (i, &p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let (d2, _) = point_to_segment_dist_sq(p, a, b);
        if d2 > max_d2 {
            max_d2 = d2;
            max_idx = i;
        }
    }
    if max_d2 > epsilon * epsilon {
        let mut left = rdp_open(&pts[..=max_idx], epsilon);
        let right = rdp_open(&pts[max_idx..], epsilon);
        left.pop();
        left.extend_from_slice(&right);
        left
    } else {
        vec![a, b]
    }
}

fn polygon_abs_area(pts: &[[f32; 2]]) -> f32 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0f32;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    (sum * 0.5).abs()
}

/// Move a selected stroke sample or fill boundary vertex to `new_pos`.
pub fn move_selected_vertex(
    drawing: &mut PaintDrawing,
    vertex: &PaintVertexRef,
    new_pos: [f32; 2],
) -> bool {
    if !new_pos[0].is_finite() || !new_pos[1].is_finite() {
        return false;
    }
    match vertex {
        PaintVertexRef::StrokePoint {
            stroke_id,
            point_index,
        } => {
            if let Some(stroke) = drawing.strokes.iter_mut().find(|s| s.id == *stroke_id) {
                if let Some(pt) = stroke.points.get_mut(*point_index) {
                    pt.x = new_pos[0];
                    pt.y = new_pos[1];
                    return true;
                }
            }
            false
        }
        PaintVertexRef::FillVertex {
            fill_id,
            loop_index,
            vertex_index,
        } => {
            if let Some(fill) = drawing.fills.iter_mut().find(|f| f.id == *fill_id) {
                if let Some(lp) = fill.loops.get_mut(*loop_index) {
                    if let Some(v) = lp.get_mut(*vertex_index) {
                        *v = new_pos;
                        return true;
                    }
                }
            }
            false
        }
    }
}

/// Remove a selected stroke sample or fill boundary vertex, pruning degenerate strokes/loops.
pub fn remove_selected_vertex(drawing: &mut PaintDrawing, vertex: &PaintVertexRef) -> bool {
    match vertex {
        PaintVertexRef::StrokePoint {
            stroke_id,
            point_index,
        } => {
            let Some(pos) = drawing.strokes.iter().position(|s| s.id == *stroke_id) else {
                return false;
            };
            let stroke = &mut drawing.strokes[pos];
            if *point_index >= stroke.points.len() {
                return false;
            }
            stroke.points.remove(*point_index);
            if stroke.points.is_empty() {
                drawing.strokes.remove(pos);
            }
            true
        }
        PaintVertexRef::FillVertex {
            fill_id,
            loop_index,
            vertex_index,
        } => {
            let Some(pos) = drawing.fills.iter().position(|f| f.id == *fill_id) else {
                return false;
            };
            let fill = &mut drawing.fills[pos];
            if *loop_index >= fill.loops.len() || *vertex_index >= fill.loops[*loop_index].len() {
                return false;
            }
            fill.loops[*loop_index].remove(*vertex_index);
            if fill.loops[*loop_index].len() < 3 {
                fill.loops.remove(*loop_index);
            }
            if fill.loops.is_empty() {
                drawing.fills.remove(pos);
            }
            true
        }
    }
}

/// Find the closest stroke sample or fill vertex within `radius` pixels of `pos`.
pub fn hit_test_vertex(
    drawing: &PaintDrawing,
    pos: [f32; 2],
    radius: f32,
) -> Option<PaintVertexRef> {
    if !pos[0].is_finite() || !pos[1].is_finite() || !radius.is_finite() {
        return None;
    }
    let mut best_d2 = radius.max(1.0).powi(2);
    let mut best: Option<PaintVertexRef> = None;

    for stroke in &drawing.strokes {
        for (idx, pt) in stroke.points.iter().enumerate() {
            let d2 = (pt.x - pos[0]).powi(2) + (pt.y - pos[1]).powi(2);
            if d2 <= best_d2 {
                best_d2 = d2;
                best = Some(PaintVertexRef::StrokePoint {
                    stroke_id: stroke.id.clone(),
                    point_index: idx,
                });
            }
        }
    }

    for fill in &drawing.fills {
        for (li, lp) in fill.loops.iter().enumerate() {
            for (vi, v) in lp.iter().enumerate() {
                let d2 = (v[0] - pos[0]).powi(2) + (v[1] - pos[1]).powi(2);
                if d2 <= best_d2 {
                    best_d2 = d2;
                    best = Some(PaintVertexRef::FillVertex {
                        fill_id: fill.id.clone(),
                        loop_index: li,
                        vertex_index: vi,
                    });
                }
            }
        }
    }

    best
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifiers::toggle_color_keyframe;
    use crate::project::{EasingType, Keyframe, TrackKind};
    use std::collections::BTreeMap;

    #[test]
    fn paint_strip_data_serde_round_trip_and_defaults() {
        let mut data = PaintStripData::default();
        assert_eq!(data.palette.len(), 2);
        assert_eq!(data.palette[0].color, DEFAULT_PAINT_BLACK);
        assert_eq!(data.palette[1].color, DEFAULT_PAINT_WHITE);
        assert!((data.stroke_options.width - 16.0).abs() < 1e-5);
        assert!((data.fill_options.closure_tolerance - 32.0).abs() < 1e-5);

        data.palette[0].texture = Some(PaintTextureOptions {
            asset_path: "assets/paper.png".to_string(),
            repeat_scale: 2.0,
            rotation_degrees: 45.0,
        });
        data.drawing.strokes.push(PaintStroke {
            id: "s1".to_string(),
            correspondence_id: Some("hero-arm".to_string()),
            width_scale: 1.25,
            color_index: 0,
            points: vec![
                PaintPoint::new(10.0, 20.0, Some(0.5)),
                PaintPoint::new(50.0, 80.0, Some(0.9)),
            ],
        });
        data.upsert_drawing_keyframe(1.0, PaintDrawing::default());

        let json = serde_json::to_string(&data).unwrap();
        let decoded: PaintStripData = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, data);
    }

    #[test]
    fn sanitize_repairs_invalid_palette_pressures_indices_and_degenerate_fills() {
        let mut data = PaintStripData {
            drawing: PaintDrawing {
                strokes: vec![
                    PaintStroke {
                        id: "".into(),
                        correspondence_id: None,
                        width_scale: -4.0,
                        color_index: 99,
                        points: vec![
                            PaintPoint {
                                x: f32::NAN,
                                y: 10.0,
                                pressure: Some(0.5),
                            },
                            PaintPoint {
                                x: 20.0,
                                y: 30.0,
                                pressure: Some(5.0),
                            },
                            PaintPoint {
                                x: 40.0,
                                y: 50.0,
                                pressure: Some(f32::INFINITY),
                            },
                        ],
                    },
                    PaintStroke {
                        id: "empty-after-clean".into(),
                        correspondence_id: None,
                        width_scale: 1.0,
                        color_index: 0,
                        points: vec![PaintPoint {
                            x: f32::INFINITY,
                            y: 0.0,
                            pressure: None,
                        }],
                    },
                ],
                fills: vec![
                    PaintFill {
                        id: "bad-loop".into(),
                        seed: [50.0, 50.0],
                        loops: vec![vec![[0.0, 0.0], [10.0, 0.0]]], // only 2 vertices
                        color_index: 42,
                    },
                    PaintFill {
                        id: "good-fill".into(),
                        seed: [50.0, 50.0],
                        loops: vec![vec![[0.0, 0.0], [100.0, 0.0], [50.0, 100.0]]],
                        color_index: 42,
                    },
                ],
            },
            drawing_keyframes: vec![
                PaintDrawingKeyframe::new(2.0, PaintDrawing::default()),
                PaintDrawingKeyframe::new(0.5, PaintDrawing::default()),
            ],
            palette: Vec::new(),
            stroke_options: PaintStrokeOptions {
                width: f32::NAN,
                thinning: 9.0,
                smoothing: -2.0,
                streamline: 4.0,
                simplification_tolerance: -1.0,
                max_subdivision_spacing: f32::INFINITY,
                start_cap: true,
                end_cap: false,
                taper_mode: PaintTaperMode::Distance,
                taper_distance: -5.0,
            },
            fill_options: PaintFillOptions {
                closure_tolerance: f32::NAN,
            },
            stroke_transform: PaintTransform {
                x: f32::NAN,
                y: 12.0,
                scale_x: -3.0,
                scale_y: f32::INFINITY,
                rotation_degrees: 30.0,
            },
            revision: 7,
        };

        data.sanitize();

        assert!(!data.palette.is_empty());
        assert_eq!(data.drawing.strokes.len(), 1);
        let s = &data.drawing.strokes[0];
        assert!(!s.id.is_empty());
        assert_eq!(s.color_index, data.palette.len() - 1);
        assert!(s.width_scale >= 0.05);
        assert_eq!(s.points.len(), 2);
        assert_eq!(s.points[0].pressure, Some(1.0));
        assert_eq!(s.points[1].pressure, None);

        assert_eq!(data.drawing.fills.len(), 1);
        assert_eq!(data.drawing.fills[0].id, "good-fill");
        assert_eq!(data.drawing.fills[0].color_index, data.palette.len() - 1);

        assert!((data.stroke_options.width - DEFAULT_STROKE_WIDTH).abs() < 1e-5);
        assert!((data.stroke_options.thinning - 1.0).abs() < 1e-5);
        assert!((data.stroke_options.smoothing - 0.0).abs() < 1e-5);
        assert!((data.fill_options.closure_tolerance - DEFAULT_FILL_CLOSURE_TOLERANCE).abs() < 1e-5);
        assert!(data.stroke_transform.x.is_finite());
        assert!(data.stroke_transform.scale_x > 0.0);
        assert!(data.stroke_transform.scale_y > 0.0);
        assert!(data.drawing_keyframes[0].time <= data.drawing_keyframes[1].time);
    }

    #[test]
    fn append_stroke_point_dedupes_and_sanitizes() {
        let mut s = PaintStroke::new(0, 1.0, Vec::new());
        assert!(!append_stroke_point(
            &mut s,
            PaintPoint {
                x: f32::NAN,
                y: 0.0,
                pressure: Some(0.5)
            },
            2.0
        ));
        assert!(append_stroke_point(
            &mut s,
            PaintPoint {
                x: 10.0,
                y: 10.0,
                pressure: Some(1.8)
            },
            2.0
        ));
        assert_eq!(s.points[0].pressure, Some(1.0));
        // Too close (< 2.0)
        assert!(!append_stroke_point(
            &mut s,
            PaintPoint::new(11.0, 10.5, Some(0.5)),
            2.0
        ));
        // Far enough (>= 2.0)
        assert!(append_stroke_point(
            &mut s,
            PaintPoint::new(15.0, 10.0, Some(0.4)),
            2.0
        ));
        assert_eq!(s.points.len(), 2);
    }

    #[test]
    fn swept_circle_eraser_splits_stroke_into_fragments_and_removes_hit_fill() {
        let mut drawing = PaintDrawing {
            strokes: vec![PaintStroke {
                id: "line-1".into(),
                correspondence_id: Some("c1".into()),
                width_scale: 1.5,
                color_index: 1,
                points: vec![
                    PaintPoint::new(0.0, 100.0, Some(0.6)),
                    PaintPoint::new(100.0, 100.0, Some(0.6)),
                    PaintPoint::new(200.0, 100.0, Some(0.6)),
                ],
            }],
            fills: vec![PaintFill {
                id: "fill-1".into(),
                seed: [100.0, 100.0],
                loops: vec![vec![
                    [80.0, 80.0],
                    [120.0, 80.0],
                    [120.0, 120.0],
                    [80.0, 120.0],
                ]],
                color_index: 0,
            }],
        };

        // Sweep vertically through x=100 from y=60 to y=140 with radius 15.
        let modified = erase_swept_circle(&mut drawing, [100.0, 60.0], [100.0, 140.0], 15.0);
        assert!(modified);
        assert!(drawing.fills.is_empty(), "hit fill must be removed");
        assert_eq!(
            drawing.strokes.len(),
            2,
            "middle erase should split 1 stroke into 2 fragments"
        );
        // Left fragment should end near x = 85, right fragment should start near x = 115.
        let left_end_x = drawing.strokes[0].points.last().unwrap().x;
        let right_start_x = drawing.strokes[1].points.first().unwrap().x;
        assert!(
            (left_end_x - 85.0).abs() < 1.0,
            "expected left cut near 85, got {left_end_x}"
        );
        assert!(
            (right_start_x - 115.0).abs() < 1.0,
            "expected right cut near 115, got {right_start_x}"
        );
        assert_eq!(drawing.strokes[0].correspondence_id.as_deref(), Some("c1"));
        assert_eq!(drawing.strokes[1].correspondence_id.as_deref(), Some("c1"));
        assert_ne!(drawing.strokes[0].id, drawing.strokes[1].id);
    }

    #[test]
    fn bucket_fill_extracts_boundary_loop_bridges_small_gap_and_toggles_existing_fill() {
        // Draw a square [100..300] x [100..300] with an 18px gap on the top edge.
        let mut drawing = PaintDrawing {
            strokes: vec![PaintStroke::new(
                0,
                1.0,
                vec![
                    PaintPoint::new(118.0, 100.0, None),
                    PaintPoint::new(300.0, 100.0, None),
                    PaintPoint::new(300.0, 300.0, None),
                    PaintPoint::new(100.0, 300.0, None),
                    PaintPoint::new(100.0, 100.0, None),
                ],
            )],
            fills: Vec::new(),
        };

        // With closure_tolerance = 0 (too small to bridge 18px gap), region is open!
        let open = compute_bucket_fill_loops(&drawing, [200.0, 200.0], 8.0, 0.0, [640.0, 480.0]);
        assert_eq!(open, BucketFillOutcome::NoEnclosedRegion);

        // With closure_tolerance = 32 (bridges 18px gap), fills cleanly!
        let filled =
            compute_bucket_fill_loops(&drawing, [200.0, 200.0], 8.0, 32.0, [640.0, 480.0]);
        match &filled {
            BucketFillOutcome::Filled { loops } => {
                assert!(!loops.is_empty());
                assert!(loops[0].len() >= 3);
                assert!(point_in_fill_even_odd([200.0, 200.0], loops));
                assert!(!point_in_fill_even_odd([20.0, 20.0], loops));
            }
            other => panic!("expected Filled, got {other:?}"),
        }

        // Apply bucket fill once -> adds fill; apply again at same seed -> toggle-removes it!
        assert!(apply_bucket_fill(
            &mut drawing,
            [200.0, 200.0],
            1,
            8.0,
            32.0,
            [640.0, 480.0]
        ));
        assert_eq!(drawing.fills.len(), 1);
        assert!(apply_bucket_fill(
            &mut drawing,
            [200.0, 200.0],
            1,
            8.0,
            32.0,
            [640.0, 480.0]
        ));
        assert!(drawing.fills.is_empty(), "second click should toggle-remove existing fill");
    }

    #[test]
    fn move_and_remove_selected_vertex_works_for_strokes_and_fills() {
        let mut drawing = PaintDrawing {
            strokes: vec![PaintStroke {
                id: "s1".into(),
                correspondence_id: None,
                width_scale: 1.0,
                color_index: 0,
                points: vec![
                    PaintPoint::new(10.0, 10.0, None),
                    PaintPoint::new(50.0, 50.0, None),
                ],
            }],
            fills: vec![PaintFill {
                id: "f1".into(),
                seed: [100.0, 100.0],
                loops: vec![vec![
                    [80.0, 80.0],
                    [120.0, 80.0],
                    [120.0, 120.0],
                    [80.0, 120.0],
                ]],
                color_index: 0,
            }],
        };

        let hit = hit_test_vertex(&drawing, [51.0, 49.0], 8.0).unwrap();
        assert_eq!(
            hit,
            PaintVertexRef::StrokePoint {
                stroke_id: "s1".into(),
                point_index: 1
            }
        );
        assert!(move_selected_vertex(&mut drawing, &hit, [60.0, 70.0]));
        assert_eq!(drawing.strokes[0].points[1].pos(), [60.0, 70.0]);
        assert!(remove_selected_vertex(&mut drawing, &hit));
        assert_eq!(drawing.strokes[0].points.len(), 1);

        let f_ref = PaintVertexRef::FillVertex {
            fill_id: "f1".into(),
            loop_index: 0,
            vertex_index: 2,
        };
        assert!(move_selected_vertex(&mut drawing, &f_ref, [130.0, 130.0]));
        assert_eq!(drawing.fills[0].loops[0][2], [130.0, 130.0]);
        assert!(remove_selected_vertex(&mut drawing, &f_ref));
        assert_eq!(drawing.fills[0].loops[0].len(), 3);
        // Removing one more vertex drops loop (< 3 points) and prunes empty fill.
        assert!(remove_selected_vertex(
            &mut drawing,
            &PaintVertexRef::FillVertex {
                fill_id: "f1".into(),
                loop_index: 0,
                vertex_index: 0,
            }
        ));
        assert!(drawing.fills.is_empty());
    }

    #[test]
    fn resolve_paint_jump_keyframes_onion_skin_and_animated_properties() {
        let mut data = PaintStripData::default();
        let cel_a = PaintDrawing {
            strokes: vec![PaintStroke::new(
                0,
                1.0,
                vec![PaintPoint::new(0.0, 0.0, None), PaintPoint::new(10.0, 0.0, None)],
            )],
            fills: Vec::new(),
        };
        let cel_b = PaintDrawing {
            strokes: vec![PaintStroke::new(
                1,
                1.0,
                vec![PaintPoint::new(20.0, 0.0, None), PaintPoint::new(30.0, 0.0, None)],
            )],
            fills: Vec::new(),
        };
        let cel_c = PaintDrawing {
            strokes: vec![PaintStroke::new(
                0,
                1.0,
                vec![PaintPoint::new(40.0, 0.0, None), PaintPoint::new(50.0, 0.0, None)],
            )],
            fills: Vec::new(),
        };

        data.upsert_drawing_keyframe(0.0, cel_a.clone());
        data.upsert_drawing_keyframe(1.0, cel_b.clone());
        data.upsert_drawing_keyframe(2.0, cel_c.clone());

        let mut clip = Clip::new("c-paint", "v1", TrackKind::Video, "Paint", 0.0, 5.0);
        toggle_color_keyframe(
            &mut clip,
            "paint.palette.0.color",
            0.0,
            [0.0, 0.0, 0.0, 1.0],
            EasingType::Linear,
        );
        toggle_color_keyframe(
            &mut clip,
            "paint.palette.0.color",
            2.0,
            [1.0, 0.0, 0.0, 1.0],
            EasingType::Linear,
        );
        let mut kfs = BTreeMap::new();
        kfs.insert(
            "paint.stroke.width".to_string(),
            vec![
                Keyframe {
                    id: "k1".into(),
                    time: 0.0,
                    value: 10.0,
                    easing: EasingType::Linear,
                },
                Keyframe {
                    id: "k2".into(),
                    time: 2.0,
                    value: 30.0,
                    easing: EasingType::Linear,
                },
            ],
        );
        clip.keyframes = Some(kfs);

        let r0 = resolve_paint_data_at(&data, Some(&clip), 0.25);
        assert_eq!(r0.drawing, cel_a);
        assert!(r0.prev_onion_drawing.is_none());
        assert_eq!(r0.next_onion_drawing.as_ref(), Some(&cel_b));

        let r1 = resolve_paint_data_at(&data, Some(&clip), 1.0);
        assert_eq!(r1.drawing, cel_b);
        assert_eq!(r1.prev_onion_drawing.as_ref(), Some(&cel_a));
        assert_eq!(r1.next_onion_drawing.as_ref(), Some(&cel_c));
        assert!((r1.palette[0].color[0] - 0.5).abs() < 1e-4);
        assert!((r1.stroke_options.width - 20.0).abs() < 1e-4);

        let r2 = resolve_paint_data_at(&data, Some(&clip), 2.5);
        assert_eq!(r2.drawing, cel_c);
        assert_eq!(r2.prev_onion_drawing.as_ref(), Some(&cel_b));
        assert!(r2.next_onion_drawing.is_none());
        assert_ne!(r0.params_hash(), r1.params_hash());
    }
}
