//! Fill and stroke paint stack types: solid, 4 gradient kinds, image fills
//! with tonal adjustments, and repeating pattern paints.

use crate::color::{Color, VectorBlendMode};
use crate::geom::{sanitize_coord, sanitize_f32, sanitize_f64};
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_one_f64() -> f64 {
    1.0
}

/// Supported gradient interpolation geometries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
    Angular,
    Diamond,
}

/// Color stop along a gradient ramp (`position` in `0.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradientStop {
    pub position: f32,
    pub color: Color,
}

impl GradientStop {
    pub fn sanitize(&mut self) {
        self.position = sanitize_f32(self.position, 0.0, 0.0, 1.0);
        self.color.sanitize();
    }
}

/// Three normalized handle positions in local node space `[0..1]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradientHandles {
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub width: [f64; 2],
}

impl Default for GradientHandles {
    fn default() -> Self {
        Self {
            start: [0.0, 0.5],
            end: [1.0, 0.5],
            width: [0.0, 1.0],
        }
    }
}

impl GradientHandles {
    pub fn sanitize(&mut self) {
        for p in [&mut self.start, &mut self.end, &mut self.width] {
            p[0] = sanitize_f64(p[0], 0.0, -100.0, 100.0);
            p[1] = sanitize_f64(p[1], 0.0, -100.0, 100.0);
        }
    }
}

/// Gradient paint payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradientPaint {
    #[serde(default)]
    pub kind: GradientKind,
    #[serde(default)]
    pub stops: Vec<GradientStop>,
    #[serde(default)]
    pub handles: GradientHandles,
}

impl GradientPaint {
    pub fn sanitize(&mut self) {
        for stop in &mut self.stops {
            stop.sanitize();
        }
        self.stops
            .sort_by(|a, b| a.position.total_cmp(&b.position));
        self.handles.sanitize();
    }
}

/// Image scaling mode within a node's fill bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageScaleMode {
    #[default]
    Fill,
    Fit,
    Crop,
    Tile,
}

/// Non-destructive image tonal adjustment parameters (`-1.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageFilters {
    #[serde(default)]
    pub exposure: f32,
    #[serde(default)]
    pub contrast: f32,
    #[serde(default)]
    pub saturation: f32,
    #[serde(default)]
    pub temperature: f32,
    #[serde(default)]
    pub tint: f32,
    #[serde(default)]
    pub highlights: f32,
    #[serde(default)]
    pub shadows: f32,
}

impl ImageFilters {
    pub fn sanitize(&mut self) {
        for v in [
            &mut self.exposure,
            &mut self.contrast,
            &mut self.saturation,
            &mut self.temperature,
            &mut self.tint,
            &mut self.highlights,
            &mut self.shadows,
        ] {
            *v = sanitize_f32(*v, 0.0, -1.0, 1.0);
        }
    }
}

/// Image fill paint referencing a project asset path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImagePaint {
    pub asset_path: String,
    #[serde(default)]
    pub scale_mode: ImageScaleMode,
    #[serde(default = "default_one_f64")]
    pub tile_scale: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_rect: Option<[f64; 4]>,
    #[serde(default)]
    pub filters: ImageFilters,
}

impl ImagePaint {
    pub fn sanitize(&mut self) {
        self.tile_scale = sanitize_f64(self.tile_scale, 1.0, 0.01, 100.0);
        self.rotation_deg = sanitize_f64(self.rotation_deg, 0.0, -36_000.0, 36_000.0) % 360.0;
        if let Some(crop) = &mut self.crop_rect {
            crop[0] = sanitize_f64(crop[0], 0.0, 0.0, 1.0);
            crop[1] = sanitize_f64(crop[1], 0.0, 0.0, 1.0);
            crop[2] = sanitize_f64(crop[2], 1.0, 0.0, 1.0);
            crop[3] = sanitize_f64(crop[3], 1.0, 0.0, 1.0);
        }
        self.filters.sanitize();
    }
}

/// Tiling layout for repeating pattern paints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternTileType {
    #[default]
    Grid,
    BrickHorizontal,
    BrickVertical,
}

/// Repeating pattern paint sourced from a scene node or image asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternPaint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_node_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_path: Option<String>,
    #[serde(default)]
    pub tile_type: PatternTileType,
    #[serde(default = "default_one_f64")]
    pub scale: f64,
    #[serde(default)]
    pub spacing: [f64; 2],
    #[serde(default)]
    pub rotation_deg: f64,
}

impl PatternPaint {
    pub fn sanitize(&mut self) {
        self.scale = sanitize_f64(self.scale, 1.0, 0.01, 100.0);
        self.spacing[0] = sanitize_coord(self.spacing[0]);
        self.spacing[1] = sanitize_coord(self.spacing[1]);
        self.rotation_deg = sanitize_f64(self.rotation_deg, 0.0, -36_000.0, 36_000.0) % 360.0;
    }
}

/// Discriminated paint content payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PaintKind {
    Solid { color: Color },
    Gradient(GradientPaint),
    Image(ImagePaint),
    Pattern(PatternPaint),
}

impl PaintKind {
    pub fn sanitize(&mut self) {
        match self {
            Self::Solid { color } => color.sanitize(),
            Self::Gradient(g) => g.sanitize(),
            Self::Image(img) => img.sanitize(),
            Self::Pattern(pat) => pat.sanitize(),
        }
    }
}

/// Single entry in a node's ordered fill or stroke paint stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paint {
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_one_f32")]
    pub opacity: f32,
    #[serde(default)]
    pub blend: VectorBlendMode,
    pub kind: PaintKind,
    /// Optional indexed palette slot binding for cel-animated Paint strips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_slot: Option<usize>,
}

impl Paint {
    pub fn solid(color: Color) -> Self {
        Self {
            visible: true,
            opacity: 1.0,
            blend: VectorBlendMode::Normal,
            kind: PaintKind::Solid {
                color: color.sanitized(),
            },
            palette_slot: None,
        }
    }

    pub fn solid_with_slot(color: Color, slot: usize) -> Self {
        let mut p = Self::solid(color);
        p.palette_slot = Some(slot);
        p
    }

    pub fn sanitize(&mut self) {
        self.opacity = sanitize_f32(self.opacity, 1.0, 0.0, 1.0);
        self.kind.sanitize();
    }
}
