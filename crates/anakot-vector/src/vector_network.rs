//! Editable vector network topology (vertices, cubic segments, and filled regions)
//! supporting both Bezier paths and pressure-sensitive freehand Paint centerlines.

use crate::geom::{sanitize_coord, sanitize_dim, sanitize_f32};
use crate::paint::Paint;
use serde::{Deserialize, Serialize};

/// Control-handle coupling behavior at a [`VectorVertex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandleMirroring {
    #[default]
    None,
    Angle,
    AngleAndLength,
}

/// Fill rule for closed [`VectorRegion`] loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindingRule {
    #[default]
    NonZero,
    EvenOdd,
}

/// Vertex in a [`VectorNetwork`], optionally carrying freehand pen pressure.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorVertex {
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub corner_radius: f64,
    #[serde(default)]
    pub handle_mirroring: HandleMirroring,
    /// Optional stylus pressure in `0.0..=1.0` for freehand Paint strokes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f32>,
}

impl VectorVertex {
    pub fn new(x: f64, y: f64) -> Self {
        Self {
            x: sanitize_coord(x),
            y: sanitize_coord(y),
            corner_radius: 0.0,
            handle_mirroring: HandleMirroring::None,
            pressure: None,
        }
    }

    pub fn with_pressure(x: f64, y: f64, pressure: Option<f32>) -> Self {
        Self {
            x: sanitize_coord(x),
            y: sanitize_coord(y),
            corner_radius: 0.0,
            handle_mirroring: HandleMirroring::None,
            pressure: pressure
                .filter(|p| p.is_finite())
                .map(|p| sanitize_f32(p, 0.5, 0.0, 1.0)),
        }
    }

    pub fn sanitize(&mut self) {
        self.x = sanitize_coord(self.x);
        self.y = sanitize_coord(self.y);
        self.corner_radius = sanitize_dim(self.corner_radius);
        self.pressure = self
            .pressure
            .filter(|p| p.is_finite())
            .map(|p| sanitize_f32(p, 0.5, 0.0, 1.0));
    }
}

/// Edge connecting two vertex indices with relative cubic tangent offsets.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorSegment {
    pub start: usize,
    pub end: usize,
    #[serde(default)]
    pub tangent_start: [f64; 2],
    #[serde(default)]
    pub tangent_end: [f64; 2],
}

impl VectorSegment {
    pub fn line(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            tangent_start: [0.0, 0.0],
            tangent_end: [0.0, 0.0],
        }
    }

    pub fn sanitize(&mut self) {
        self.tangent_start[0] = sanitize_coord(self.tangent_start[0]);
        self.tangent_start[1] = sanitize_coord(self.tangent_start[1]);
        self.tangent_end[0] = sanitize_coord(self.tangent_end[0]);
        self.tangent_end[1] = sanitize_coord(self.tangent_end[1]);
    }
}

/// Filled region defined by one or more closed loops of segment indices.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorRegion {
    #[serde(default)]
    pub winding_rule: WindingRule,
    #[serde(default)]
    pub loops: Vec<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<Paint>,
}

impl VectorRegion {
    pub fn sanitize(&mut self, segment_count: usize) {
        for lp in &mut self.loops {
            lp.retain(|&idx| idx < segment_count);
        }
        self.loops.retain(|lp| !lp.is_empty());
        for fill in &mut self.fills {
            fill.sanitize();
        }
    }
}

/// Complete editable vector network graph.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorNetwork {
    #[serde(default)]
    pub vertices: Vec<VectorVertex>,
    #[serde(default)]
    pub segments: Vec<VectorSegment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<VectorRegion>,
}

impl VectorNetwork {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() && self.segments.is_empty() && self.regions.is_empty()
    }

    /// Build an open or closed polyline network from `(x, y, pressure)` samples.
    pub fn from_polyline(points: &[(f64, f64, Option<f32>)], closed: bool) -> Self {
        let vertices: Vec<VectorVertex> = points
            .iter()
            .map(|&(x, y, p)| VectorVertex::with_pressure(x, y, p))
            .collect();
        let mut segments = Vec::new();
        if vertices.len() >= 2 {
            for i in 0..(vertices.len() - 1) {
                segments.push(VectorSegment::line(i, i + 1));
            }
            if closed && vertices.len() >= 3 {
                segments.push(VectorSegment::line(vertices.len() - 1, 0));
            }
        }
        Self {
            vertices,
            segments,
            regions: Vec::new(),
        }
    }

    /// Build a multi-loop closed polygon region (e.g., even-odd Paint bucket fills).
    pub fn from_polygon_loops(
        loops: &[Vec<[f64; 2]>],
        winding_rule: WindingRule,
        fills: Vec<Paint>,
    ) -> Self {
        let mut vertices = Vec::new();
        let mut segments = Vec::new();
        let mut region_loops = Vec::new();

        for poly in loops {
            if poly.len() < 3 {
                continue;
            }
            let base_v = vertices.len();
            let mut seg_loop = Vec::with_capacity(poly.len());
            for &[x, y] in poly {
                vertices.push(VectorVertex::new(x, y));
            }
            for i in 0..poly.len() {
                let seg_idx = segments.len();
                let next = (i + 1) % poly.len();
                segments.push(VectorSegment::line(base_v + i, base_v + next));
                seg_loop.push(seg_idx);
            }
            region_loops.push(seg_loop);
        }

        let regions = if region_loops.is_empty() {
            Vec::new()
        } else {
            vec![VectorRegion {
                winding_rule,
                loops: region_loops,
                fills,
            }]
        };

        let mut net = Self {
            vertices,
            segments,
            regions,
        };
        net.sanitize();
        net
    }

    /// Sanitize all numeric fields and prune segments/regions with out-of-range indices.
    pub fn sanitize(&mut self) {
        for v in &mut self.vertices {
            v.sanitize();
        }
        let v_len = self.vertices.len();
        self.segments
            .retain(|s| s.start < v_len && s.end < v_len);
        for s in &mut self.segments {
            s.sanitize();
        }
        let s_len = self.segments.len();
        for r in &mut self.regions {
            r.sanitize(s_len);
        }
        self.regions.retain(|r| !r.loops.is_empty());
    }
}
