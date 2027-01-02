//! Cel-animated Paint track bridging timed drawing cels, indexed palettes
//! (with optional repeating textures), and onion-skinning into `SceneStore`.

use crate::paint::{
    PaintFillOptions, PaintInterpolation, PaintStrokeOptions, PaintTextureOptions, PaintTransform,
};
use crate::scene::node::VectorNodeId;
use anakot_vector::Color;
use serde::{Deserialize, Serialize};

const KEYFRAME_TIME_EPS: f64 = 0.02;

/// Cross-cel interpolation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorCelInterpolation {
    #[default]
    Jump,
    Morph,
}

impl From<PaintInterpolation> for VectorCelInterpolation {
    fn from(v: PaintInterpolation) -> Self {
        match v {
            PaintInterpolation::Jump => Self::Jump,
            PaintInterpolation::Morph => Self::Morph,
        }
    }
}

/// Single timed cel pointing to a `NodeKind::Group` node in `SceneStore`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorCelEntry {
    pub id: String,
    pub time: f64,
    pub root_node_id: VectorNodeId,
    #[serde(default)]
    pub interpolation: VectorCelInterpolation,
}

impl VectorCelEntry {
    pub fn sanitize(&mut self) {
        self.time = if self.time.is_finite() {
            self.time.max(0.0)
        } else {
            0.0
        };
    }
}

/// Palette swatch shared by freehand strokes and bucket fills across cels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorPaletteSwatch {
    pub color: Color,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<PaintTextureOptions>,
}

impl VectorPaletteSwatch {
    pub fn sanitize(&mut self) {
        self.color.sanitize();
    }
}

/// Resolved cel selection plus optional previous/next onion-skin cel IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedVectorCel {
    pub active_cel_id: VectorNodeId,
    pub active_keyframe_index: Option<usize>,
    pub prev_onion_cel_id: Option<VectorNodeId>,
    pub next_onion_cel_id: Option<VectorNodeId>,
}

/// Persistent cel-animation metadata attached to Paint clips alongside `clip.vector`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorCelTrack {
    pub base_cel_id: VectorNodeId,
    #[serde(default)]
    pub cels: Vec<VectorCelEntry>,
    #[serde(default)]
    pub palette: Vec<VectorPaletteSwatch>,
    #[serde(default)]
    pub stroke_options: PaintStrokeOptions,
    #[serde(default)]
    pub fill_options: PaintFillOptions,
    #[serde(default)]
    pub stroke_transform: PaintTransform,
    #[serde(default)]
    pub revision: u64,
}

impl VectorCelTrack {
    /// Sanitize numeric options and sort timed cels chronologically.
    pub fn sanitize(&mut self) {
        for cel in &mut self.cels {
            cel.sanitize();
        }
        self.cels.sort_by(|a, b| a.time.total_cmp(&b.time));
        for swatch in &mut self.palette {
            swatch.sanitize();
        }
        self.stroke_options.sanitize();
        self.fill_options.sanitize();
        self.stroke_transform.sanitize();
    }

    /// Resolve active cel and adjacent onion-skin cel IDs at clip-local time `local_t`.
    /// Matches legacy `paint.rs` timing semantics (`KEYFRAME_TIME_EPS = 0.02`).
    pub fn resolve_at(&self, local_t: f64) -> ResolvedVectorCel {
        let t = if local_t.is_finite() {
            local_t.max(0.0)
        } else {
            0.0
        };
        if self.cels.is_empty() {
            return ResolvedVectorCel {
                active_cel_id: self.base_cel_id,
                active_keyframe_index: None,
                prev_onion_cel_id: None,
                next_onion_cel_id: None,
            };
        }

        let mut active_idx: Option<usize> = None;
        for (i, kf) in self.cels.iter().enumerate() {
            if kf.time <= t + KEYFRAME_TIME_EPS {
                active_idx = Some(i);
            } else {
                break;
            }
        }

        let (active_cel_id, prev_onion_cel_id, next_onion_cel_id) = match active_idx {
            None => (self.base_cel_id, None, self.cels.first().map(|c| c.root_node_id)),
            Some(i) => {
                let prev = if i == 0 {
                    Some(self.base_cel_id)
                } else {
                    Some(self.cels[i - 1].root_node_id)
                };
                let next = self.cels.get(i + 1).map(|c| c.root_node_id);
                (self.cels[i].root_node_id, prev, next)
            }
        };

        ResolvedVectorCel {
            active_cel_id,
            active_keyframe_index: active_idx,
            prev_onion_cel_id,
            next_onion_cel_id,
        }
    }
}
