//! Ordered visual effect stack covering shadows, blurs, noise, texture, glass,
//! and procedural shader effects.

use crate::color::{Color, VectorBlendMode};
use crate::geom::{sanitize_coord, sanitize_f32, sanitize_f64};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_true() -> bool {
    true
}

/// Optional directional ramp for progressive layer/background blurs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlurGradient {
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub start_radius: f64,
    pub end_radius: f64,
}

impl BlurGradient {
    pub fn sanitize(&mut self) {
        self.start[0] = sanitize_f64(self.start[0], 0.0, -100.0, 100.0);
        self.start[1] = sanitize_f64(self.start[1], 0.0, -100.0, 100.0);
        self.end[0] = sanitize_f64(self.end[0], 0.0, -100.0, 100.0);
        self.end[1] = sanitize_f64(self.end[1], 1.0, -100.0, 100.0);
        self.start_radius = sanitize_f64(self.start_radius, 0.0, 0.0, 500.0);
        self.end_radius = sanitize_f64(self.end_radius, 0.0, 0.0, 500.0);
    }
}

/// All 8 supported vector effect kinds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectKind {
    DropShadow {
        color: Color,
        #[serde(default, rename = "offsetX")]
        offset_x: f64,
        #[serde(default, rename = "offsetY")]
        offset_y: f64,
        #[serde(default)]
        blur: f64,
        #[serde(default)]
        spread: f64,
        #[serde(default, rename = "showBehindTransparent")]
        show_behind_transparent: bool,
    },
    InnerShadow {
        color: Color,
        #[serde(default, rename = "offsetX")]
        offset_x: f64,
        #[serde(default, rename = "offsetY")]
        offset_y: f64,
        #[serde(default)]
        blur: f64,
        #[serde(default)]
        spread: f64,
    },
    LayerBlur {
        #[serde(default)]
        radius: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progressive: Option<BlurGradient>,
    },
    BackgroundBlur {
        #[serde(default)]
        radius: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progressive: Option<BlurGradient>,
    },
    Noise {
        #[serde(default)]
        intensity: f32,
        #[serde(default)]
        scale: f32,
        #[serde(default)]
        monochrome: bool,
        #[serde(default)]
        seed: u64,
    },
    Texture {
        #[serde(default)]
        strength: f32,
        #[serde(default)]
        scale: f32,
        #[serde(default, rename = "angleDeg")]
        angle_deg: f64,
        #[serde(default)]
        seed: u64,
    },
    Glass {
        #[serde(default)]
        refraction: f32,
        #[serde(default)]
        dispersion: f32,
        #[serde(default)]
        depth: f32,
        #[serde(default)]
        frost: f32,
        #[serde(default)]
        specular: f32,
    },
    Shader {
        #[serde(rename = "shaderId")]
        shader_id: String,
        #[serde(default)]
        params: BTreeMap<String, f64>,
    },
}

impl EffectKind {
    pub fn sanitize(&mut self) {
        match self {
            Self::DropShadow {
                color,
                offset_x,
                offset_y,
                blur,
                spread,
                ..
            } => {
                color.sanitize();
                *offset_x = sanitize_coord(*offset_x).clamp(-2000.0, 2000.0);
                *offset_y = sanitize_coord(*offset_y).clamp(-2000.0, 2000.0);
                *blur = sanitize_f64(*blur, 0.0, 0.0, 500.0);
                *spread = sanitize_f64(*spread, 0.0, -500.0, 500.0);
            }
            Self::InnerShadow {
                color,
                offset_x,
                offset_y,
                blur,
                spread,
            } => {
                color.sanitize();
                *offset_x = sanitize_coord(*offset_x).clamp(-2000.0, 2000.0);
                *offset_y = sanitize_coord(*offset_y).clamp(-2000.0, 2000.0);
                *blur = sanitize_f64(*blur, 0.0, 0.0, 500.0);
                *spread = sanitize_f64(*spread, 0.0, -500.0, 500.0);
            }
            Self::LayerBlur {
                radius,
                progressive,
            }
            | Self::BackgroundBlur {
                radius,
                progressive,
            } => {
                *radius = sanitize_f64(*radius, 0.0, 0.0, 500.0);
                if let Some(pg) = progressive {
                    pg.sanitize();
                }
            }
            Self::Noise {
                intensity, scale, ..
            } => {
                *intensity = sanitize_f32(*intensity, 0.0, 0.0, 1.0);
                *scale = sanitize_f32(*scale, 1.0, 0.05, 100.0);
            }
            Self::Texture {
                strength,
                scale,
                angle_deg,
                ..
            } => {
                *strength = sanitize_f32(*strength, 0.0, 0.0, 1.0);
                *scale = sanitize_f32(*scale, 1.0, 0.05, 100.0);
                *angle_deg = sanitize_f64(*angle_deg, 0.0, -36_000.0, 36_000.0) % 360.0;
            }
            Self::Glass {
                refraction,
                dispersion,
                depth,
                frost,
                specular,
            } => {
                *refraction = sanitize_f32(*refraction, 0.0, 0.0, 1.0);
                *dispersion = sanitize_f32(*dispersion, 0.0, 0.0, 1.0);
                *depth = sanitize_f32(*depth, 0.0, 0.0, 1.0);
                *frost = sanitize_f32(*frost, 0.0, 0.0, 1.0);
                *specular = sanitize_f32(*specular, 0.0, 0.0, 1.0);
            }
            Self::Shader { params, .. } => {
                for v in params.values_mut() {
                    *v = sanitize_f64(*v, 0.0, -1e6, 1e6);
                }
            }
        }
    }

    pub fn requires_underlay(&self) -> bool {
        matches!(self, Self::BackgroundBlur { .. } | Self::Glass { .. })
    }
}

/// Single entry in a node's ordered visual effect stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    pub id: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub blend: VectorBlendMode,
    pub kind: EffectKind,
}

impl Effect {
    pub fn new(id: impl Into<String>, kind: EffectKind) -> Self {
        let mut e = Self {
            id: id.into(),
            visible: true,
            blend: VectorBlendMode::Normal,
            kind,
        };
        e.sanitize();
        e
    }

    pub fn sanitize(&mut self) {
        self.kind.sanitize();
    }

    /// True when this visible effect samples pixels behind the node.
    pub fn requires_underlay(&self) -> bool {
        self.visible && self.kind.requires_underlay()
    }
}
