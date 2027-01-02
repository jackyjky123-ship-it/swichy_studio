//! Paint stack commands (`paint.*`): fills, strokes, reordering, and eyedropper sampling.

use crate::commands::{
    invalid_params, node_mut, node_ref, parse_params, CommandCategory, CommandOutcome,
    CommandSpec, SceneSelection,
};
use crate::commands::CommandError;
use crate::project::ProjectManifest;
use crate::scene::node::{NodeKind, VectorNode, VectorNodeId};
use anakot_vector::{
    sanitize_coord, sanitize_f32, Color, Paint, PaintKind, Point, VectorBlendMode,
};
use serde::Deserialize;
use serde_json::Value;

pub const PAINT_COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "paint.add_fill",
        category: CommandCategory::Paint,
        summary: "Append or insert a fill paint entry on a vector node.",
    },
    CommandSpec {
        id: "paint.update_fill",
        category: CommandCategory::Paint,
        summary: "Update a fill paint entry by index.",
    },
    CommandSpec {
        id: "paint.remove_fill",
        category: CommandCategory::Paint,
        summary: "Remove a fill paint entry by index.",
    },
    CommandSpec {
        id: "paint.reorder_fill",
        category: CommandCategory::Paint,
        summary: "Reorder a fill paint entry within a node's fill stack.",
    },
    CommandSpec {
        id: "paint.add_stroke",
        category: CommandCategory::Paint,
        summary: "Append or insert a stroke paint entry on a vector node.",
    },
    CommandSpec {
        id: "paint.update_stroke",
        category: CommandCategory::Paint,
        summary: "Update a stroke paint entry by index.",
    },
    CommandSpec {
        id: "paint.remove_stroke",
        category: CommandCategory::Paint,
        summary: "Remove a stroke paint entry by index.",
    },
    CommandSpec {
        id: "paint.sample_eyedropper",
        category: CommandCategory::Paint,
        summary: "Sample a color from an explicit value, source node, or scene coordinates.",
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
struct AddPaintParams {
    node_id: VectorNodeId,
    #[serde(default)]
    paint: Option<Paint>,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    index: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdatePaintParams {
    node_id: VectorNodeId,
    index: usize,
    #[serde(default)]
    paint: Option<Paint>,
    #[serde(default)]
    visible: Option<bool>,
    #[serde(default)]
    opacity: Option<f32>,
    #[serde(default)]
    blend: Option<VectorBlendMode>,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    palette_slot: Option<Option<usize>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemovePaintParams {
    node_id: VectorNodeId,
    index: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReorderPaintParams {
    node_id: VectorNodeId,
    from_index: usize,
    to_index: usize,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EyedropperTarget {
    #[default]
    Fill,
    Stroke,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleEyedropperParams {
    #[serde(default)]
    node_id: Option<VectorNodeId>,
    #[serde(default)]
    source_node_id: Option<VectorNodeId>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    color: Option<Color>,
    #[serde(default)]
    css: Option<String>,
    #[serde(default)]
    target: EyedropperTarget,
    #[serde(default)]
    index: Option<usize>,
}

fn build_new_paint(paint: Option<Paint>, color: Option<Color>) -> Paint {
    let mut out = match (paint, color) {
        (Some(p), _) => p,
        (None, Some(c)) => Paint::solid(c),
        (None, None) => Paint::solid(Color::WHITE),
    };
    out.sanitize();
    out
}

fn apply_paint_update(
    id: &str,
    stack: &mut [Paint],
    params: UpdatePaintParams,
) -> Result<(), CommandError> {
    let len = stack.len();
    let entry = stack.get_mut(params.index).ok_or_else(|| {
        invalid_params(
            id,
            format!(
                "paint index {} out of bounds (len {len})",
                params.index,
            ),
        )
    })?;
    if let Some(replacement) = params.paint {
        *entry = replacement;
    }
    if let Some(visible) = params.visible {
        entry.visible = visible;
    }
    if let Some(opacity) = params.opacity {
        entry.opacity = sanitize_f32(opacity, entry.opacity, 0.0, 1.0);
    }
    if let Some(blend) = params.blend {
        entry.blend = blend;
    }
    if let Some(color) = params.color {
        entry.kind = PaintKind::Solid {
            color: color.sanitized(),
        };
    }
    if let Some(slot) = params.palette_slot {
        entry.palette_slot = slot;
    }
    entry.sanitize();
    Ok(())
}

fn sample_color_from_paint(paint: &Paint) -> Option<Color> {
    if !paint.visible {
        return None;
    }
    let alpha_scale = sanitize_f32(paint.opacity, 1.0, 0.0, 1.0);
    match &paint.kind {
        PaintKind::Solid { color } => {
            let mut c = color.sanitized();
            c.a = sanitize_f32(c.a * alpha_scale, 1.0, 0.0, 1.0);
            Some(c)
        }
        PaintKind::Gradient(g) => g.stops.first().map(|s| {
            let mut c = s.color.sanitized();
            c.a = sanitize_f32(c.a * alpha_scale, 1.0, 0.0, 1.0);
            c
        }),
        PaintKind::Image(_) | PaintKind::Pattern(_) => None,
    }
}

fn sample_color_from_node(node: &VectorNode) -> Option<Color> {
    if let Some(c) = node.fills.iter().rev().find_map(sample_color_from_paint) {
        return Some(c);
    }
    if let NodeKind::Text { data } = &node.kind {
        if let Some(c) = data
            .base_style
            .fills
            .iter()
            .rev()
            .find_map(sample_color_from_paint)
        {
            return Some(c);
        }
    }
    node.strokes.iter().rev().find_map(sample_color_from_paint)
}

fn sample_at_point_recursive(
    manifest: &ProjectManifest,
    node_id: VectorNodeId,
    parent_point: Point,
    depth: usize,
) -> Option<Color> {
    if depth > manifest.scene.len() + 1 {
        return None;
    }
    let node = manifest.scene.get(node_id)?;
    if !node.visible {
        return None;
    }
    let affine = node.transform.to_affine();
    if affine.determinant().abs() <= 1e-12 {
        return None;
    }
    let local_pt = affine.inverse() * parent_point;
    let bounds = node.transform.local_bounds();
    if node.clip_content && !bounds.contains(local_pt) {
        return None;
    }
    for &child_id in node.children.iter().rev() {
        if let Some(c) = sample_at_point_recursive(manifest, child_id, local_pt, depth + 1) {
            return Some(c);
        }
    }
    if bounds.contains(local_pt) {
        sample_color_from_node(node)
    } else {
        None
    }
}

fn sample_at_scene_point(manifest: &ProjectManifest, x: f64, y: f64) -> Option<Color> {
    let pt = Point::new(sanitize_coord(x), sanitize_coord(y));
    let mut roots: Vec<VectorNodeId> = manifest
        .scene
        .nodes
        .iter()
        .filter(|(_, n)| n.parent.is_none())
        .map(|(id, _)| *id)
        .collect();
    roots.reverse();
    for root_id in roots {
        if let Some(c) = sample_at_point_recursive(manifest, root_id, pt, 0) {
            return Some(c);
        }
    }
    None
}

fn apply_sampled_color(
    id: &str,
    node: &mut VectorNode,
    target: EyedropperTarget,
    index: Option<usize>,
    sampled: Color,
) -> Result<(), CommandError> {
    let stack = match target {
        EyedropperTarget::Fill => &mut node.fills,
        EyedropperTarget::Stroke => &mut node.strokes,
    };
    if let Some(idx) = index {
        let len = stack.len();
        let entry = stack.get_mut(idx).ok_or_else(|| {
            invalid_params(
                id,
                format!("paint index {idx} out of bounds (len {len})"),
            )
        })?;
        entry.kind = PaintKind::Solid { color: sampled };
        entry.sanitize();
    } else if let Some(last) = stack.last_mut() {
        last.kind = PaintKind::Solid { color: sampled };
        last.sanitize();
    } else {
        stack.push(Paint::solid(sampled));
    }
    Ok(())
}

pub(crate) fn dispatch_paint_command(
    manifest: &mut ProjectManifest,
    selection: &mut SceneSelection,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    let outcome = match id {
        "paint.add_fill" => {
            let p: AddPaintParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            let paint = build_new_paint(p.paint, p.color);
            let idx = p.index.unwrap_or(node.fills.len()).min(node.fills.len());
            node.fills.insert(idx, paint);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "paint.update_fill" => {
            let p: UpdatePaintParams = parse_params(id, params)?;
            let node_id = p.node_id;
            let node = node_mut(manifest, node_id)?;
            apply_paint_update(id, &mut node.fills, p)?;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![node_id],
                removed_ids: Vec::new(),
            }
        }
        "paint.remove_fill" => {
            let p: RemovePaintParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            if p.index >= node.fills.len() {
                return Err(invalid_params(
                    id,
                    format!(
                        "fill index {} out of bounds (len {})",
                        p.index,
                        node.fills.len()
                    ),
                ));
            }
            node.fills.remove(p.index);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "paint.reorder_fill" => {
            let p: ReorderPaintParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            if p.from_index >= node.fills.len() {
                return Err(invalid_params(
                    id,
                    format!(
                        "fromIndex {} out of bounds (len {})",
                        p.from_index,
                        node.fills.len()
                    ),
                ));
            }
            let target = p.to_index.min(node.fills.len() - 1);
            let moved = node.fills.remove(p.from_index);
            node.fills.insert(target, moved);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "paint.add_stroke" => {
            let p: AddPaintParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            let paint = build_new_paint(p.paint, p.color);
            let idx = p
                .index
                .unwrap_or(node.strokes.len())
                .min(node.strokes.len());
            node.strokes.insert(idx, paint);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "paint.update_stroke" => {
            let p: UpdatePaintParams = parse_params(id, params)?;
            let node_id = p.node_id;
            let node = node_mut(manifest, node_id)?;
            apply_paint_update(id, &mut node.strokes, p)?;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![node_id],
                removed_ids: Vec::new(),
            }
        }
        "paint.remove_stroke" => {
            let p: RemovePaintParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            if p.index >= node.strokes.len() {
                return Err(invalid_params(
                    id,
                    format!(
                        "stroke index {} out of bounds (len {})",
                        p.index,
                        node.strokes.len()
                    ),
                ));
            }
            node.strokes.remove(p.index);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "paint.sample_eyedropper" => {
            let p: SampleEyedropperParams = parse_params(id, params)?;
            let sampled = if let Some(color) = p.color {
                color.sanitized()
            } else if let Some(css) = p.css.as_deref() {
                Color::parse_css(css)
                    .ok_or_else(|| invalid_params(id, format!("invalid css color `{css}`")))?
            } else if let Some(src_id) = p.source_node_id {
                let src = node_ref(manifest, src_id)?;
                sample_color_from_node(src).ok_or_else(|| {
                    invalid_params(id, format!("source node {src_id:?} has no solid/gradient paint"))
                })?
            } else if let (Some(x), Some(y)) = (p.x, p.y) {
                sample_at_scene_point(manifest, x, y).ok_or_else(|| {
                    invalid_params(id, "no visible sampleable paint at requested coordinates")
                })?
            } else {
                return Err(invalid_params(
                    id,
                    "provide one of color, css, sourceNodeId, or (x, y)",
                ));
            };

            let target_ids: Vec<VectorNodeId> = match p.node_id {
                Some(nid) => vec![nid],
                None if !selection.node_ids.is_empty() => selection.node_ids.clone(),
                None => {
                    return Err(invalid_params(
                        id,
                        "provide nodeId or select at least one target node",
                    ));
                }
            };
            for &tid in &target_ids {
                let node = node_mut(manifest, tid)?;
                apply_sampled_color(id, node, p.target, p.index, sampled)?;
            }
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: target_ids,
                removed_ids: Vec::new(),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(outcome))
}
