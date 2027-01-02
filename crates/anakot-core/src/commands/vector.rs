//! Editable `VectorNetwork` commands (`vector.*`).

use crate::commands::{
    invalid_params, node_mut, parse_params, CommandCategory, CommandError, CommandOutcome,
    CommandSpec,
};
use crate::project::ProjectManifest;
use crate::scene::node::{NodeKind, VectorNodeId};
use anakot_vector::{
    sanitize_coord, sanitize_dim, HandleMirroring, VectorNetwork, VectorSegment, VectorVertex,
};
use serde::Deserialize;
use serde_json::Value;

pub const VECTOR_COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "vector.set_network",
        category: CommandCategory::Vector,
        summary: "Replace a Vector node's VectorNetwork topology.",
    },
    CommandSpec {
        id: "vector.add_vertex",
        category: CommandCategory::Vector,
        summary: "Append a vertex to a Vector node and optionally connect it.",
    },
    CommandSpec {
        id: "vector.move_vertex",
        category: CommandCategory::Vector,
        summary: "Move a vertex or update its radius/mirroring/pressure.",
    },
    CommandSpec {
        id: "vector.set_handles",
        category: CommandCategory::Vector,
        summary: "Set cubic tangent handles on a segment with optional mirroring.",
    },
    CommandSpec {
        id: "vector.delete_vertex",
        category: CommandCategory::Vector,
        summary: "Delete a vertex and remap surviving segment/region indices.",
    },
    CommandSpec {
        id: "vector.close_path",
        category: CommandCategory::Vector,
        summary: "Close an open vector contour by connecting its endpoints.",
    },
];

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetNetworkParams {
    node_id: VectorNodeId,
    network: VectorNetwork,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddVertexParams {
    node_id: VectorNodeId,
    x: f64,
    y: f64,
    #[serde(default)]
    pressure: Option<f32>,
    #[serde(default)]
    corner_radius: Option<f64>,
    #[serde(default)]
    handle_mirroring: Option<HandleMirroring>,
    #[serde(default)]
    connect_from: Option<usize>,
    #[serde(default)]
    tangent_start: Option<[f64; 2]>,
    #[serde(default)]
    tangent_end: Option<[f64; 2]>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveVertexParams {
    node_id: VectorNodeId,
    vertex_index: usize,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    dx: Option<f64>,
    #[serde(default)]
    dy: Option<f64>,
    #[serde(default)]
    corner_radius: Option<f64>,
    #[serde(default)]
    handle_mirroring: Option<HandleMirroring>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pressure: Option<Option<f32>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetHandlesParams {
    node_id: VectorNodeId,
    segment_index: usize,
    #[serde(default)]
    tangent_start: Option<[f64; 2]>,
    #[serde(default)]
    tangent_end: Option<[f64; 2]>,
    #[serde(default = "default_true")]
    mirror: bool,
    #[serde(default)]
    handle_mirroring: Option<HandleMirroring>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteVertexParams {
    node_id: VectorNodeId,
    vertex_index: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClosePathParams {
    node_id: VectorNodeId,
    #[serde(default)]
    start_vertex: Option<usize>,
    #[serde(default)]
    end_vertex: Option<usize>,
}

fn network_mut<'a>(
    manifest: &'a mut ProjectManifest,
    id: &str,
    node_id: VectorNodeId,
) -> Result<&'a mut VectorNetwork, CommandError> {
    let node = node_mut(manifest, node_id)?;
    match &mut node.kind {
        NodeKind::Vector { network } => Ok(network),
        _ => Err(invalid_params(id, "target node is not a Vector node")),
    }
}

fn mirror_opposite_tangent(
    network: &mut VectorNetwork,
    vertex_idx: usize,
    source_seg_idx: usize,
    source_tangent: [f64; 2],
) {
    let Some(vertex) = network.vertices.get(vertex_idx) else {
        return;
    };
    let mode = vertex.handle_mirroring;
    if mode == HandleMirroring::None {
        return;
    }
    let src_len = (source_tangent[0] * source_tangent[0] + source_tangent[1] * source_tangent[1])
        .sqrt();
    if src_len <= 1e-9 || !src_len.is_finite() {
        return;
    }
    let dir_x = -source_tangent[0] / src_len;
    let dir_y = -source_tangent[1] / src_len;

    for (seg_idx, seg) in network.segments.iter_mut().enumerate() {
        if seg_idx == source_seg_idx {
            continue;
        }
        if seg.start == vertex_idx {
            let len = match mode {
                HandleMirroring::AngleAndLength => src_len,
                HandleMirroring::Angle => (seg.tangent_start[0] * seg.tangent_start[0]
                    + seg.tangent_start[1] * seg.tangent_start[1])
                    .sqrt(),
                HandleMirroring::None => continue,
            };
            seg.tangent_start = [sanitize_coord(dir_x * len), sanitize_coord(dir_y * len)];
        } else if seg.end == vertex_idx {
            let len = match mode {
                HandleMirroring::AngleAndLength => src_len,
                HandleMirroring::Angle => (seg.tangent_end[0] * seg.tangent_end[0]
                    + seg.tangent_end[1] * seg.tangent_end[1])
                    .sqrt(),
                HandleMirroring::None => continue,
            };
            seg.tangent_end = [sanitize_coord(dir_x * len), sanitize_coord(dir_y * len)];
        }
    }
}

pub(crate) fn dispatch_vector_command(
    manifest: &mut ProjectManifest,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    let outcome = match id {
        "vector.set_network" => {
            let p: SetNetworkParams = parse_params(id, params)?;
            let network = network_mut(manifest, id, p.node_id)?;
            let mut next = p.network;
            next.sanitize();
            *network = next;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "vector.add_vertex" => {
            let p: AddVertexParams = parse_params(id, params)?;
            let network = network_mut(manifest, id, p.node_id)?;
            if let Some(prev) = p.connect_from {
                if prev >= network.vertices.len() {
                    return Err(invalid_params(
                        id,
                        format!(
                            "connectFrom vertex {prev} out of bounds (len {})",
                            network.vertices.len()
                        ),
                    ));
                }
            }
            let mut vertex = VectorVertex::with_pressure(p.x, p.y, p.pressure);
            if let Some(r) = p.corner_radius {
                vertex.corner_radius = sanitize_dim(r);
            }
            if let Some(m) = p.handle_mirroring {
                vertex.handle_mirroring = m;
            }
            vertex.sanitize();
            let new_idx = network.vertices.len();
            network.vertices.push(vertex);
            if let Some(prev) = p.connect_from {
                let mut seg = VectorSegment {
                    start: prev,
                    end: new_idx,
                    tangent_start: p.tangent_start.unwrap_or([0.0, 0.0]),
                    tangent_end: p.tangent_end.unwrap_or([0.0, 0.0]),
                };
                seg.sanitize();
                network.segments.push(seg);
            }
            network.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "vector.move_vertex" => {
            let p: MoveVertexParams = parse_params(id, params)?;
            let network = network_mut(manifest, id, p.node_id)?;
            let vertex_len = network.vertices.len();
            let vertex = network.vertices.get_mut(p.vertex_index).ok_or_else(|| {
                invalid_params(
                    id,
                    format!(
                        "vertexIndex {} out of bounds (len {vertex_len})",
                        p.vertex_index
                    ),
                )
            })?;
            if let Some(x) = p.x {
                vertex.x = sanitize_coord(x);
            } else if let Some(dx) = p.dx {
                vertex.x = sanitize_coord(vertex.x + sanitize_coord(dx));
            }
            if let Some(y) = p.y {
                vertex.y = sanitize_coord(y);
            } else if let Some(dy) = p.dy {
                vertex.y = sanitize_coord(vertex.y + sanitize_coord(dy));
            }
            if let Some(r) = p.corner_radius {
                vertex.corner_radius = sanitize_dim(r);
            }
            if let Some(m) = p.handle_mirroring {
                vertex.handle_mirroring = m;
            }
            if let Some(pressure) = p.pressure {
                vertex.pressure = pressure;
            }
            vertex.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "vector.set_handles" => {
            let p: SetHandlesParams = parse_params(id, params)?;
            let network = network_mut(manifest, id, p.node_id)?;
            if p.segment_index >= network.segments.len() {
                return Err(invalid_params(
                    id,
                    format!(
                        "segmentIndex {} out of bounds (len {})",
                        p.segment_index,
                        network.segments.len()
                    ),
                ));
            }
            let (start_v, end_v) = (
                network.segments[p.segment_index].start,
                network.segments[p.segment_index].end,
            );
            if let Some(mode) = p.handle_mirroring {
                if p.tangent_start.is_some() {
                    if let Some(v) = network.vertices.get_mut(start_v) {
                        v.handle_mirroring = mode;
                    }
                }
                if p.tangent_end.is_some() {
                    if let Some(v) = network.vertices.get_mut(end_v) {
                        v.handle_mirroring = mode;
                    }
                }
                if p.tangent_start.is_none() && p.tangent_end.is_none() {
                    if let Some(v) = network.vertices.get_mut(start_v) {
                        v.handle_mirroring = mode;
                    }
                }
            }
            if let Some(ts) = p.tangent_start {
                let clean = [sanitize_coord(ts[0]), sanitize_coord(ts[1])];
                network.segments[p.segment_index].tangent_start = clean;
                if p.mirror {
                    mirror_opposite_tangent(network, start_v, p.segment_index, clean);
                }
            }
            if let Some(te) = p.tangent_end {
                let clean = [sanitize_coord(te[0]), sanitize_coord(te[1])];
                network.segments[p.segment_index].tangent_end = clean;
                if p.mirror {
                    mirror_opposite_tangent(network, end_v, p.segment_index, clean);
                }
            }
            network.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "vector.delete_vertex" => {
            let p: DeleteVertexParams = parse_params(id, params)?;
            let network = network_mut(manifest, id, p.node_id)?;
            if p.vertex_index >= network.vertices.len() {
                return Err(invalid_params(
                    id,
                    format!(
                        "vertexIndex {} out of bounds (len {})",
                        p.vertex_index,
                        network.vertices.len()
                    ),
                ));
            }
            let target = p.vertex_index;
            network.vertices.remove(target);

            let mut seg_remap: Vec<Option<usize>> = Vec::with_capacity(network.segments.len());
            let mut kept_segments = Vec::with_capacity(network.segments.len());
            for mut seg in network.segments.drain(..) {
                if seg.start == target || seg.end == target {
                    seg_remap.push(None);
                    continue;
                }
                if seg.start > target {
                    seg.start -= 1;
                }
                if seg.end > target {
                    seg.end -= 1;
                }
                seg_remap.push(Some(kept_segments.len()));
                kept_segments.push(seg);
            }
            network.segments = kept_segments;

            for region in &mut network.regions {
                for lp in &mut region.loops {
                    *lp = lp
                        .iter()
                        .filter_map(|&idx| seg_remap.get(idx).copied().flatten())
                        .collect();
                }
                region.loops.retain(|lp| !lp.is_empty());
            }
            network.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "vector.close_path" => {
            let p: ClosePathParams = parse_params(id, params)?;
            let network = network_mut(manifest, id, p.node_id)?;
            if network.vertices.len() < 2 {
                return Err(invalid_params(
                    id,
                    "cannot close a path with fewer than 2 vertices",
                ));
            }
            let (start_v, end_v) = match (p.start_vertex, p.end_vertex) {
                (Some(s), Some(e)) => {
                    if s >= network.vertices.len() || e >= network.vertices.len() || s == e {
                        return Err(invalid_params(id, "invalid startVertex/endVertex indices"));
                    }
                    (s, e)
                }
                (Some(_), None) | (None, Some(_)) => {
                    return Err(invalid_params(
                        id,
                        "provide both startVertex and endVertex or omit both",
                    ));
                }
                (None, None) => {
                    let mut degree = vec![0usize; network.vertices.len()];
                    for seg in &network.segments {
                        if let Some(d) = degree.get_mut(seg.start) {
                            *d += 1;
                        }
                        if let Some(d) = degree.get_mut(seg.end) {
                            *d += 1;
                        }
                    }
                    let endpoints: Vec<usize> = degree
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &d)| if d == 1 { Some(i) } else { None })
                        .collect();
                    if endpoints.len() >= 2 {
                        (*endpoints.last().unwrap(), endpoints[0])
                    } else {
                        // Already closed (all vertices degree >= 2) or isolated vertices.
                        return Ok(Some(CommandOutcome {
                            command_id: id.to_string(),
                            created_ids: Vec::new(),
                            affected_ids: vec![p.node_id],
                            removed_ids: Vec::new(),
                        }));
                    }
                }
            };

            let already_connected = network.segments.iter().any(|s| {
                (s.start == start_v && s.end == end_v) || (s.start == end_v && s.end == start_v)
            });
            if !already_connected {
                network.segments.push(VectorSegment::line(start_v, end_v));
            }
            network.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(outcome))
}
