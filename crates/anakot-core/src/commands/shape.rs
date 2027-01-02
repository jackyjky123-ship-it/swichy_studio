//! Shape geometry and CSG commands (`shape.*`): corners, ellipse arcs,
//! polygon sides, star geometry, boolean ops, flatten, and outline_stroke.

use crate::commands::{
    invalid_params, node_mut, node_ref, parse_params, CommandCategory, CommandError,
    CommandOutcome, CommandSpec, SceneSelection,
};
use crate::project::ProjectManifest;
use crate::scene::node::{BoolOpKind, NodeKind, ParametricShapeKind, VectorNode, VectorNodeId};
use anakot_vector::{
    geom, pathops::{self, BoolOp}, sanitize_dim, sanitize_f64, CornerRadii, CornerStyle, Corners,
    PathEl, StrokeProps,
};
use serde::Deserialize;
use serde_json::Value;

pub const SHAPE_COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "shape.set_corners",
        category: CommandCategory::Shape,
        summary: "Update corner radii, style, or smoothing on a cornered shape/frame.",
    },
    CommandSpec {
        id: "shape.set_ellipse_arc",
        category: CommandCategory::Shape,
        summary: "Update arc start/sweep angles and inner hole ratio on an Ellipse.",
    },
    CommandSpec {
        id: "shape.set_polygon_sides",
        category: CommandCategory::Shape,
        summary: "Set side count (3..=128) on a Polygon node.",
    },
    CommandSpec {
        id: "shape.set_star",
        category: CommandCategory::Shape,
        summary: "Set point count and inner radius ratio on a Star node.",
    },
    CommandSpec {
        id: "shape.boolean",
        category: CommandCategory::Shape,
        summary: "Wrap two or more sibling nodes in a BooleanOp container.",
    },
    CommandSpec {
        id: "shape.flatten",
        category: CommandCategory::Shape,
        summary: "Flatten a primitive or BooleanOp node into an editable Vector network.",
    },
    CommandSpec {
        id: "shape.outline_stroke",
        category: CommandCategory::Shape,
        summary: "Convert a node's stroke into a filled Vector contour.",
    },
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetCornersParams {
    node_id: VectorNodeId,
    #[serde(default)]
    corners: Option<Corners>,
    #[serde(default)]
    radii: Option<CornerRadii>,
    #[serde(default)]
    radius: Option<f64>,
    #[serde(default)]
    tl: Option<f64>,
    #[serde(default)]
    tr: Option<f64>,
    #[serde(default)]
    br: Option<f64>,
    #[serde(default)]
    bl: Option<f64>,
    #[serde(default)]
    style: Option<CornerStyle>,
    #[serde(default)]
    smoothing: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetEllipseArcParams {
    node_id: VectorNodeId,
    #[serde(default)]
    arc_start_deg: Option<f64>,
    #[serde(default)]
    arc_sweep_deg: Option<f64>,
    #[serde(default)]
    inner_radius_ratio: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetPolygonSidesParams {
    node_id: VectorNodeId,
    sides: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetStarParams {
    node_id: VectorNodeId,
    #[serde(default)]
    points: Option<u32>,
    #[serde(default)]
    inner_radius_ratio: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BooleanParams {
    node_ids: Vec<VectorNodeId>,
    op: BoolOpKind,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeIdParams {
    node_id: VectorNodeId,
}

fn map_bool_op(op: BoolOpKind) -> BoolOp {
    match op {
        BoolOpKind::Union => BoolOp::Union,
        BoolOpKind::Subtract => BoolOp::Subtract,
        BoolOpKind::Intersect => BoolOp::Intersect,
        BoolOpKind::Exclude => BoolOp::Exclude,
    }
}

fn build_node_bezpath(
    manifest: &ProjectManifest,
    node_id: VectorNodeId,
    cmd_id: &str,
    depth: usize,
) -> Result<geom::BezPath, CommandError> {
    if depth > manifest.scene.len() + 1 {
        return Err(invalid_params(cmd_id, "scene hierarchy depth exceeded"));
    }
    let node = node_ref(manifest, node_id)?;
    let w = sanitize_dim(node.transform.width);
    let h = sanitize_dim(node.transform.height);
    let path = match &node.kind {
        NodeKind::Frame { corners } | NodeKind::Rect { corners } => geom::rect_path(w, h, corners),
        NodeKind::Ellipse {
            arc_start_deg,
            arc_sweep_deg,
            inner_radius_ratio,
        } => geom::ellipse_arc_path(w, h, *arc_start_deg, *arc_sweep_deg, *inner_radius_ratio),
        NodeKind::Polygon { sides, corners } => geom::rounded_polygon_path(w, h, *sides, corners),
        NodeKind::Star {
            points,
            inner_radius_ratio,
            corners,
        } => geom::rounded_star_path(w, h, *points, *inner_radius_ratio, corners),
        NodeKind::Line => geom::line_path(w, h),
        NodeKind::Arrow => geom::arrow_path(w, h),
        NodeKind::ParametricShape { kind, corners } => match kind {
            ParametricShapeKind::Heart => {
                let raw = geom::heart_path(w, h);
                if corners.radii.is_zero() {
                    raw
                } else {
                    pathops::round_path_corners(&raw, corners)
                }
            }
            ParametricShapeKind::Diamond => geom::diamond_path(w, h, corners),
            ParametricShapeKind::Cross {
                arm_thickness_percent,
            } => geom::cross_path(w, h, *arm_thickness_percent, corners),
            ParametricShapeKind::BlockArrow {
                shaft_width_percent,
                head_length_percent,
            } => geom::block_arrow_path(w, h, *shaft_width_percent, *head_length_percent, corners),
        },
        NodeKind::Vector { network } => {
            if network.vertices.iter().any(|v| v.corner_radius > 0.0) {
                geom::round_network_vertex_corners(network, CornerStyle::Round, 0.0)
            } else {
                geom::network_to_bezpath(network)
            }
        }
        NodeKind::BooleanOp { op } => {
            let mut operand_paths = Vec::with_capacity(node.children.len());
            for &child_id in &node.children {
                let child = node_ref(manifest, child_id)?;
                if !child.visible {
                    continue;
                }
                let mut cp = build_node_bezpath(manifest, child_id, cmd_id, depth + 1)?;
                if !cp.elements().is_empty() {
                    cp.apply_affine(child.transform.to_affine());
                    operand_paths.push(cp);
                }
            }
            if operand_paths.is_empty() {
                return Err(invalid_params(
                    cmd_id,
                    "BooleanOp has no visible geometry children",
                ));
            }
            pathops::boolean_op_many(&operand_paths, map_bool_op(*op))
                .map_err(|e| invalid_params(cmd_id, format!("boolean operation failed: {e:?}")))?
        }
        NodeKind::Group | NodeKind::Section | NodeKind::Text { .. } | NodeKind::Slice => {
            return Err(invalid_params(
                cmd_id,
                "target node kind does not support path flattening or stroke outlining",
            ));
        }
    };
    Ok(pathops::sanitize_path(&path))
}

fn has_active_stroke(stroke: &StrokeProps) -> bool {
    if stroke.weight > 0.0 {
        return true;
    }
    if let Some(ps) = stroke.per_side {
        return ps.top > 0.0 || ps.right > 0.0 || ps.bottom > 0.0 || ps.left > 0.0;
    }
    false
}

fn remove_consumed_children(
    manifest: &mut ProjectManifest,
    parent_id: VectorNodeId,
    is_boolean: bool,
) -> Result<Vec<VectorNodeId>, CommandError> {
    if !is_boolean {
        return Ok(Vec::new());
    }
    let children = manifest
        .scene
        .get(parent_id)
        .map(|n| n.children.clone())
        .unwrap_or_default();
    let mut removed = Vec::new();
    for cid in children {
        removed.extend(manifest.scene.remove_subtree(cid)?);
    }
    Ok(removed)
}

fn corners_mut<'a>(kind: &'a mut NodeKind, id: &str) -> Result<&'a mut Corners, CommandError> {
    match kind {
        NodeKind::Frame { corners }
        | NodeKind::Rect { corners }
        | NodeKind::Polygon { corners, .. }
        | NodeKind::Star { corners, .. }
        | NodeKind::ParametricShape { corners, .. } => Ok(corners),
        _ => Err(invalid_params(id, "target node does not support corners")),
    }
}

pub(crate) fn dispatch_shape_command(
    manifest: &mut ProjectManifest,
    selection: &mut SceneSelection,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    let outcome = match id {
        "shape.set_corners" => {
            let p: SetCornersParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            let corners = corners_mut(&mut node.kind, id)?;
            if let Some(full) = p.corners {
                *corners = full;
            }
            if let Some(radii) = p.radii {
                corners.radii = radii;
            }
            if let Some(uniform) = p.radius {
                corners.radii = CornerRadii::uniform(sanitize_dim(uniform));
            }
            if let Some(tl) = p.tl {
                corners.radii.tl = sanitize_dim(tl);
            }
            if let Some(tr) = p.tr {
                corners.radii.tr = sanitize_dim(tr);
            }
            if let Some(br) = p.br {
                corners.radii.br = sanitize_dim(br);
            }
            if let Some(bl) = p.bl {
                corners.radii.bl = sanitize_dim(bl);
            }
            if let Some(style) = p.style {
                corners.style = style;
            }
            if let Some(smoothing) = p.smoothing {
                corners.smoothing = sanitize_f64(smoothing, corners.smoothing, 0.0, 1.0);
            }
            corners.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "shape.set_ellipse_arc" => {
            let p: SetEllipseArcParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            match &mut node.kind {
                NodeKind::Ellipse {
                    arc_start_deg,
                    arc_sweep_deg,
                    inner_radius_ratio,
                } => {
                    if let Some(s) = p.arc_start_deg {
                        *arc_start_deg = s;
                    }
                    if let Some(sw) = p.arc_sweep_deg {
                        *arc_sweep_deg = sw;
                    }
                    if let Some(ir) = p.inner_radius_ratio {
                        *inner_radius_ratio = ir;
                    }
                }
                _ => return Err(invalid_params(id, "target node is not an Ellipse")),
            }
            node.kind.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "shape.set_polygon_sides" => {
            let p: SetPolygonSidesParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            match &mut node.kind {
                NodeKind::Polygon { sides, .. } => {
                    *sides = p.sides.clamp(3, 128);
                }
                _ => return Err(invalid_params(id, "target node is not a Polygon")),
            }
            node.kind.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "shape.set_star" => {
            let p: SetStarParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            match &mut node.kind {
                NodeKind::Star {
                    points,
                    inner_radius_ratio,
                    ..
                } => {
                    if let Some(pts) = p.points {
                        *points = pts.clamp(3, 128);
                    }
                    if let Some(ir) = p.inner_radius_ratio {
                        *inner_radius_ratio = ir;
                    }
                }
                _ => return Err(invalid_params(id, "target node is not a Star")),
            }
            node.kind.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "shape.boolean" => {
            let p: BooleanParams = parse_params(id, params)?;
            if p.node_ids.len() < 2 {
                return Err(invalid_params(
                    id,
                    "shape.boolean requires at least 2 nodeIds",
                ));
            }
            let first_node = node_ref(manifest, p.node_ids[0])?.clone();
            for &nid in &p.node_ids[1..] {
                let _ = node_ref(manifest, nid)?;
            }
            let parent_id = first_node.parent;
            let insert_idx = parent_id.and_then(|pid| {
                manifest
                    .scene
                    .get(pid)?
                    .children
                    .iter()
                    .position(|&c| c == first_node.id)
            });

            let bool_id = manifest.scene.alloc_id();
            let mut bool_node = VectorNode::new(
                bool_id,
                p.name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Boolean".to_string()),
                NodeKind::BooleanOp { op: p.op },
            );
            bool_node.fills = first_node.fills;
            bool_node.strokes = first_node.strokes;
            bool_node.stroke = first_node.stroke;
            bool_node.sanitize();

            let created = match parent_id {
                Some(pid) => manifest.scene.insert_child(pid, bool_node, insert_idx)?,
                None => manifest.scene.insert_root(bool_node),
            };
            for &nid in &p.node_ids {
                manifest.scene.reparent(nid, Some(created), None)?;
            }
            selection.node_ids = vec![created];
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: vec![created],
                affected_ids: p.node_ids,
                removed_ids: Vec::new(),
            }
        }
        "shape.flatten" => {
            let p: NodeIdParams = parse_params(id, params)?;
            let is_boolean = matches!(node_ref(manifest, p.node_id)?.kind, NodeKind::BooleanOp { .. });
            let path = build_node_bezpath(manifest, p.node_id, id, 0)?;
            if path.elements().is_empty() {
                return Err(invalid_params(id, "target node produced empty geometry"));
            }
            let network = geom::bezpath_to_network(&path);
            let removed_ids = remove_consumed_children(manifest, p.node_id, is_boolean)?;
            let node = node_mut(manifest, p.node_id)?;
            node.kind = NodeKind::Vector { network };
            node.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids,
            }
        }
        "shape.outline_stroke" => {
            let p: NodeIdParams = parse_params(id, params)?;
            let (is_boolean, stroke_props) = {
                let node = node_ref(manifest, p.node_id)?;
                if node.strokes.is_empty() || !has_active_stroke(&node.stroke) {
                    return Err(invalid_params(id, "target node has no active stroke to outline"));
                }
                (
                    matches!(node.kind, NodeKind::BooleanOp { .. }),
                    node.stroke.clone(),
                )
            };
            let path = build_node_bezpath(manifest, p.node_id, id, 0)?;
            if path.elements().is_empty() {
                return Err(invalid_params(id, "target node produced empty geometry"));
            }
            let closed = path
                .elements()
                .iter()
                .any(|el| matches!(el, PathEl::ClosePath));
            let outlined = pathops::outline_stroke(&path, &stroke_props, closed);
            let network = geom::bezpath_to_network(&outlined);
            if network.is_empty() {
                return Err(invalid_params(
                    id,
                    "outlined stroke produced empty geometry",
                ));
            }
            let removed_ids = remove_consumed_children(manifest, p.node_id, is_boolean)?;
            let node = node_mut(manifest, p.node_id)?;
            let stroke_paints = std::mem::take(&mut node.strokes);
            node.fills = stroke_paints;
            node.stroke = StrokeProps {
                weight: 0.0,
                ..StrokeProps::default()
            };
            node.kind = NodeKind::Vector { network };
            node.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids,
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(outcome))
}
