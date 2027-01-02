//! Pen tool, Vector Edit Mode, Pencil smoothed freehand strokes, and Paint
//! cel-track integration (`VectorCelTrack` + onion-skin preview state).

use anakot_core::{VectorCelTrack, VectorNode, VectorNodeId};
use anakot_vector::{
    bezpath_to_network, sanitize_coord, sanitize_dim, sanitize_f32, smooth_stroke,
    FreehandStrokeOptions, HandleMirroring, VectorNetwork, VectorRegion, VectorSegment,
    VectorVertex, WindingRule,
};
use serde_json::{json, Value};

/// Active Pen path-building draft prior to committing a `Vector` node.
#[derive(Debug, Clone, Default)]
pub struct PenDraft {
    pub vertices: Vec<VectorVertex>,
    pub segments: Vec<VectorSegment>,
    pub closed: bool,
    pub dragging_handle: bool,
    pub last_cursor: Option<[f64; 2]>,
    pub ghost_midpoint: Option<(usize, [f64; 2])>,
}

#[allow(dead_code)]
impl PenDraft {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
        self.segments.clear();
        self.closed = false;
        self.dragging_handle = false;
        self.last_cursor = None;
        self.ghost_midpoint = None;
    }

    /// Add a new anchor at `pos` (closing the loop if clicking near vertex 0).
    /// Returns `true` when the path closed.
    pub fn click_anchor(&mut self, pos: [f64; 2], close_radius: f64) -> bool {
        let px = sanitize_coord(pos[0]);
        let py = sanitize_coord(pos[1]);
        let r = sanitize_dim(close_radius).max(4.0);

        if self.vertices.len() >= 3 && !self.closed {
            let v0 = self.vertices[0];
            if (px - v0.x).hypot(py - v0.y) <= r {
                let last = self.vertices.len() - 1;
                self.segments.push(VectorSegment::line(last, 0));
                self.closed = true;
                self.dragging_handle = false;
                return true;
            }
        }

        let new_idx = self.vertices.len();
        self.vertices.push(VectorVertex::new(px, py));
        if new_idx > 0 {
            self.segments.push(VectorSegment::line(new_idx - 1, new_idx));
        }
        self.dragging_handle = true;
        self.last_cursor = Some([px, py]);
        false
    }

    /// Update symmetric bezier handles on the most recently placed anchor.
    /// Holding `alt_break_mirror` breaks mirroring on that anchor.
    pub fn drag_handle(&mut self, cursor: [f64; 2], alt_break_mirror: bool) {
        let Some(last_idx) = self.vertices.len().checked_sub(1) else {
            return;
        };
        let cx = sanitize_coord(cursor[0]);
        let cy = sanitize_coord(cursor[1]);
        self.last_cursor = Some([cx, cy]);

        let anchor = self.vertices[last_idx];
        let tx = sanitize_coord(cx - anchor.x);
        let ty = sanitize_coord(cy - anchor.y);

        self.vertices[last_idx].handle_mirroring = if alt_break_mirror {
            HandleMirroring::None
        } else {
            HandleMirroring::AngleAndLength
        };

        // Incoming segment ends at `last_idx`, so its mirrored end tangent points opposite.
        if let Some(seg) = self.segments.iter_mut().find(|s| s.end == last_idx) {
            if alt_break_mirror {
                seg.tangent_end = [0.0, 0.0];
            } else {
                seg.tangent_end = [-tx, -ty];
            }
        }
        // If loop already closed from `last_idx` -> 0, update outgoing tangent.
        if let Some(seg) = self.segments.iter_mut().find(|s| s.start == last_idx) {
            seg.tangent_start = [tx, ty];
        }
    }

    /// Update hover ghost midpoint on the nearest segment within `hit_radius`.
    pub fn update_hover(&mut self, cursor: [f64; 2], hit_radius: f64) {
        self.last_cursor = Some([sanitize_coord(cursor[0]), sanitize_coord(cursor[1])]);
        self.ghost_midpoint = find_nearest_midpoint(
            &self.vertices,
            &self.segments,
            cursor,
            hit_radius.max(4.0),
        );
    }

    /// Split a segment at its hovered ghost midpoint, inserting a new vertex.
    pub fn insert_ghost_midpoint(&mut self) -> Option<usize> {
        let (seg_idx, mp) = self.ghost_midpoint.take()?;
        let seg = *self.segments.get(seg_idx)?;
        let new_idx = self.vertices.len();
        self.vertices.push(VectorVertex::new(mp[0], mp[1]));
        let s1 = VectorSegment {
            start: seg.start,
            end: new_idx,
            tangent_start: seg.tangent_start,
            tangent_end: [0.0, 0.0],
        };
        let s2 = VectorSegment {
            start: new_idx,
            end: seg.end,
            tangent_start: [0.0, 0.0],
            tangent_end: seg.tangent_end,
        };
        self.segments[seg_idx] = s1;
        self.segments.insert(seg_idx + 1, s2);
        Some(new_idx)
    }

    /// Convert the draft into a sanitized [`VectorNetwork`].
    pub fn to_vector_network(&self) -> VectorNetwork {
        let regions = if self.closed && !self.segments.is_empty() {
            vec![VectorRegion {
                winding_rule: WindingRule::NonZero,
                loops: vec![(0..self.segments.len()).collect()],
                fills: Vec::new(),
            }]
        } else {
            Vec::new()
        };
        let mut net = VectorNetwork {
            vertices: self.vertices.clone(),
            segments: self.segments.clone(),
            regions,
        };
        net.sanitize();
        net
    }

    /// Build a `vector.set_network` command payload to persist into `node_id`.
    pub fn to_set_network_command(&self, node_id: VectorNodeId) -> (&'static str, Value) {
        let net = self.to_vector_network();
        (
            "vector.set_network",
            json!({ "nodeId": node_id, "network": net }),
        )
    }
}

/// Active sub-element target inside Vector Edit Mode (double-click on a Vector node).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorDragTarget {
    Vertex(usize),
    HandleStart { segment_index: usize },
    HandleEnd { segment_index: usize },
}

/// Sub-path vertex/handle editor state entered by double-clicking a Vector node.
#[derive(Debug, Clone, Default)]
pub struct VectorEditState {
    pub node_id: Option<VectorNodeId>,
    pub selected_vertices: Vec<usize>,
    pub drag_target: Option<VectorDragTarget>,
}

#[allow(dead_code)]
impl VectorEditState {
    pub fn is_active(&self) -> bool {
        self.node_id.is_some()
    }

    pub fn enter(&mut self, node_id: VectorNodeId) {
        self.node_id = Some(node_id);
        self.selected_vertices.clear();
        self.drag_target = None;
    }

    pub fn exit(&mut self) {
        self.node_id = None;
        self.selected_vertices.clear();
        self.drag_target = None;
    }

    /// Hit-test control handles and vertices of `network` in node-local coordinates.
    pub fn hit_test_local(
        network: &VectorNetwork,
        local_pt: [f64; 2],
        hit_radius: f64,
    ) -> Option<VectorDragTarget> {
        let r2 = sanitize_dim(hit_radius).max(4.0).powi(2);

        // Handles take priority over vertices when visible.
        for (si, seg) in network.segments.iter().enumerate() {
            if let Some(v0) = network.vertices.get(seg.start) {
                let hx = v0.x + seg.tangent_start[0];
                let hy = v0.y + seg.tangent_start[1];
                if (seg.tangent_start[0].abs() > 1e-4 || seg.tangent_start[1].abs() > 1e-4)
                    && (local_pt[0] - hx).powi(2) + (local_pt[1] - hy).powi(2) <= r2
                {
                    return Some(VectorDragTarget::HandleStart { segment_index: si });
                }
            }
            if let Some(v1) = network.vertices.get(seg.end) {
                let hx = v1.x + seg.tangent_end[0];
                let hy = v1.y + seg.tangent_end[1];
                if (seg.tangent_end[0].abs() > 1e-4 || seg.tangent_end[1].abs() > 1e-4)
                    && (local_pt[0] - hx).powi(2) + (local_pt[1] - hy).powi(2) <= r2
                {
                    return Some(VectorDragTarget::HandleEnd { segment_index: si });
                }
            }
        }

        for (vi, v) in network.vertices.iter().enumerate() {
            if (local_pt[0] - v.x).powi(2) + (local_pt[1] - v.y).powi(2) <= r2 {
                return Some(VectorDragTarget::Vertex(vi));
            }
        }
        None
    }

    /// Translate the active vertex or handle drag into a `vector.*` command.
    pub fn build_drag_command(
        &self,
        node: &VectorNode,
        network: &VectorNetwork,
        local_pt: [f64; 2],
        alt_break_mirror: bool,
    ) -> Option<(&'static str, Value)> {
        let target = self.drag_target?;
        let lx = sanitize_coord(local_pt[0]);
        let ly = sanitize_coord(local_pt[1]);
        match target {
            VectorDragTarget::Vertex(vi) => Some((
                "vector.move_vertex",
                json!({
                    "nodeId": node.id,
                    "vertexIndex": vi,
                    "x": lx,
                    "y": ly,
                }),
            )),
            VectorDragTarget::HandleStart { segment_index } => {
                let seg = network.segments.get(segment_index)?;
                let v0 = network.vertices.get(seg.start)?;
                let mut params = json!({
                    "nodeId": node.id,
                    "segmentIndex": segment_index,
                    "tangentStart": [lx - v0.x, ly - v0.y],
                    "mirror": !alt_break_mirror,
                });
                if alt_break_mirror {
                    params["handleMirroring"] = json!(HandleMirroring::None);
                }
                Some(("vector.set_handles", params))
            }
            VectorDragTarget::HandleEnd { segment_index } => {
                let seg = network.segments.get(segment_index)?;
                let v1 = network.vertices.get(seg.end)?;
                let mut params = json!({
                    "nodeId": node.id,
                    "segmentIndex": segment_index,
                    "tangentEnd": [lx - v1.x, ly - v1.y],
                    "mirror": !alt_break_mirror,
                });
                if alt_break_mirror {
                    params["handleMirroring"] = json!(HandleMirroring::None);
                }
                Some(("vector.set_handles", params))
            }
        }
    }

    /// Build a `vector.delete_vertex` command for the first selected vertex.
    pub fn delete_selected_command(&self) -> Option<(&'static str, Value)> {
        let nid = self.node_id?;
        let vi = *self.selected_vertices.first()?;
        Some((
            "vector.delete_vertex",
            json!({ "nodeId": nid, "vertexIndex": vi }),
        ))
    }

    /// Build a `vector.close_path` command for the currently edited node.
    pub fn close_path_command(&self) -> Option<(&'static str, Value)> {
        let nid = self.node_id?;
        Some(("vector.close_path", json!({ "nodeId": nid })))
    }
}

/// Freehand Pencil sample buffer committed via `anakot_vector::geom::smooth_stroke`.
#[derive(Debug, Clone)]
pub struct PencilDraft {
    pub samples: Vec<(f64, f64, Option<f32>)>,
    pub options: FreehandStrokeOptions,
    pub base_width: f64,
}

impl Default for PencilDraft {
    fn default() -> Self {
        Self {
            samples: Vec::new(),
            options: FreehandStrokeOptions::default(),
            base_width: 6.0,
        }
    }
}

#[allow(dead_code)]
impl PencilDraft {
    pub fn begin(&mut self, pos: [f64; 2], pressure: Option<f32>) {
        self.samples.clear();
        self.push_sample(pos, pressure);
    }

    pub fn push_sample(&mut self, pos: [f64; 2], pressure: Option<f32>) {
        let x = sanitize_coord(pos[0]);
        let y = sanitize_coord(pos[1]);
        let p = pressure.filter(|v| v.is_finite()).map(|v| sanitize_f32(v, 0.5, 0.0, 1.0));
        if let Some(&(lx, ly, _)) = self.samples.last() {
            if (x - lx).hypot(y - ly) < 0.5 {
                return;
            }
        }
        self.samples.push((x, y, p));
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn finish_to_network(&mut self) -> Option<VectorNetwork> {
        if self.samples.is_empty() {
            return None;
        }
        let outline = smooth_stroke(&self.samples, &self.options, self.base_width);
        self.samples.clear();
        if outline.is_empty() {
            return None;
        }
        Some(bezpath_to_network(&outline))
    }
}

/// Cel-animated Paint brush and onion-skin preview state backed by `VectorCelTrack`.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PaintCelState {
    pub active_time_sec: f64,
    pub brush_width: f64,
    pub palette_slot: usize,
    pub show_prev_onion: bool,
    pub show_next_onion: bool,
    pub onion_prev_alpha: f32,
    pub onion_next_alpha: f32,
    pub active_stroke: Vec<(f64, f64, Option<f32>)>,
}

impl Default for PaintCelState {
    fn default() -> Self {
        Self {
            active_time_sec: 0.0,
            brush_width: 8.0,
            palette_slot: 0,
            show_prev_onion: true,
            show_next_onion: true,
            onion_prev_alpha: 0.34,
            onion_next_alpha: 0.34,
            active_stroke: Vec::new(),
        }
    }
}

#[allow(dead_code)]
impl PaintCelState {
    pub fn begin_stroke(&mut self, pos: [f64; 2], pressure: Option<f32>) {
        self.active_stroke.clear();
        self.push_sample(pos, pressure);
    }

    pub fn push_sample(&mut self, pos: [f64; 2], pressure: Option<f32>) {
        let x = sanitize_coord(pos[0]);
        let y = sanitize_coord(pos[1]);
        let p = pressure.filter(|v| v.is_finite()).map(|v| sanitize_f32(v, 0.5, 0.0, 1.0));
        self.active_stroke.push((x, y, p));
    }

    /// Resolve the active cel root node ID from `cel_track` at `active_time_sec`.
    pub fn resolve_active_cel(&self, cel_track: &VectorCelTrack) -> VectorNodeId {
        cel_track.resolve_at(self.active_time_sec).active_cel_id
    }

    /// Finalize the active stroke into a polyline [`VectorNetwork`] preserving pressure.
    pub fn finish_stroke_network(&mut self) -> Option<VectorNetwork> {
        if self.active_stroke.is_empty() {
            return None;
        }
        let pts = std::mem::take(&mut self.active_stroke);
        Some(VectorNetwork::from_polyline(&pts, false))
    }
}

fn find_nearest_midpoint(
    vertices: &[VectorVertex],
    segments: &[VectorSegment],
    cursor: [f64; 2],
    hit_radius: f64,
) -> Option<(usize, [f64; 2])> {
    let r2 = hit_radius * hit_radius;
    let mut best: Option<(f64, usize, [f64; 2])> = None;
    for (si, seg) in segments.iter().enumerate() {
        let (Some(v0), Some(v1)) = (vertices.get(seg.start), vertices.get(seg.end)) else {
            continue;
        };
        let mx = (v0.x + v1.x) * 0.5 + (seg.tangent_start[0] + seg.tangent_end[0]) * 0.25;
        let my = (v0.y + v1.y) * 0.5 + (seg.tangent_start[1] + seg.tangent_end[1]) * 0.25;
        let d2 = (cursor[0] - mx).powi(2) + (cursor[1] - my).powi(2);
        if d2 <= r2 && best.map(|(bd, _, _)| d2 < bd).unwrap_or(true) {
            best = Some((d2, si, [mx, my]));
        }
    }
    best.map(|(_, si, mp)| (si, mp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pen_draft_bezier_alt_break_midpoint_and_close_loop() {
        let mut pen = PenDraft::default();
        assert!(!pen.click_anchor([0.0, 0.0], 8.0));
        assert!(!pen.click_anchor([100.0, 0.0], 8.0));
        pen.drag_handle([120.0, -20.0], false);
        assert_eq!(pen.vertices[1].handle_mirroring, HandleMirroring::AngleAndLength);
        assert!((pen.segments[0].tangent_end[0] + 20.0).abs() < 1e-6);

        // Alt breaks mirroring.
        pen.drag_handle([125.0, -15.0], true);
        assert_eq!(pen.vertices[1].handle_mirroring, HandleMirroring::None);
        assert_eq!(pen.segments[0].tangent_end, [0.0, 0.0]);

        // Ghost midpoint insertion splits segment.
        pen.update_hover([50.0, 0.0], 10.0);
        assert!(pen.insert_ghost_midpoint().is_some());
        assert_eq!(pen.vertices.len(), 3);
        assert_eq!(pen.segments.len(), 2);

        // Closing near vertex 0 marks region closed.
        assert!(pen.click_anchor([2.0, 1.0], 8.0));
        let net = pen.to_vector_network();
        assert_eq!(net.regions.len(), 1);
    }

    #[test]
    fn pencil_and_paint_cel_produce_valid_networks() {
        let mut pencil = PencilDraft::default();
        pencil.begin([0.0, 0.0], Some(0.4));
        pencil.push_sample([20.0, 10.0], Some(0.8));
        pencil.push_sample([50.0, 0.0], Some(0.3));
        let net = pencil.finish_to_network().expect("smoothed outline");
        assert!(!net.vertices.is_empty());
        assert!(!net.regions.is_empty());

        let mut cel = PaintCelState::default();
        cel.begin_stroke([10.0, 10.0], Some(0.6));
        cel.push_sample([30.0, 15.0], Some(0.9));
        let stroke_net = cel.finish_stroke_network().expect("cel stroke");
        assert_eq!(stroke_net.vertices.len(), 2);
        assert_eq!(stroke_net.vertices[0].pressure, Some(0.6));
    }
}
