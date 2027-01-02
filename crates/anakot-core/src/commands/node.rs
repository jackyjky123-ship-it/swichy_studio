//! Core `node.*` scene commands (16 registered operations) with typed JSON
//! parameter structs and finite/clamped validation.

use crate::commands::{
    CommandCategory, CommandError, CommandOutcome, CommandServices, CommandSpec, SceneSelection,
};
use crate::project::ProjectManifest;
use crate::scene::node::{MaskType, NodeKind, VectorNode, VectorNodeId};
use anakot_vector::{
    sanitize_coord, sanitize_dim, sanitize_f32, sanitize_f64, Corners, VectorBlendMode,
};
use serde::Deserialize;
use serde_json::Value;

pub const NODE_COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "node.create",
        category: CommandCategory::Node,
        summary: "Create a vector node under a parent or clip root.",
    },
    CommandSpec {
        id: "node.delete",
        category: CommandCategory::Node,
        summary: "Delete one or more vector nodes and their subtrees.",
    },
    CommandSpec {
        id: "node.duplicate",
        category: CommandCategory::Node,
        summary: "Duplicate a vector node subtree next to the original.",
    },
    CommandSpec {
        id: "node.rename",
        category: CommandCategory::Node,
        summary: "Rename a vector node.",
    },
    CommandSpec {
        id: "node.reparent",
        category: CommandCategory::Node,
        summary: "Move a vector node under a new parent (cycle-checked).",
    },
    CommandSpec {
        id: "node.reorder",
        category: CommandCategory::Node,
        summary: "Reorder a vector node within its parent's children.",
    },
    CommandSpec {
        id: "node.set_transform",
        category: CommandCategory::Node,
        summary: "Update node position, rotation, and flip flags.",
    },
    CommandSpec {
        id: "node.resize",
        category: CommandCategory::Node,
        summary: "Resize a vector node's local width and height.",
    },
    CommandSpec {
        id: "node.set_opacity",
        category: CommandCategory::Node,
        summary: "Set node opacity in 0..=1.",
    },
    CommandSpec {
        id: "node.set_blend",
        category: CommandCategory::Node,
        summary: "Set node blend mode.",
    },
    CommandSpec {
        id: "node.set_visible",
        category: CommandCategory::Node,
        summary: "Toggle node visibility.",
    },
    CommandSpec {
        id: "node.set_locked",
        category: CommandCategory::Node,
        summary: "Toggle node locked state.",
    },
    CommandSpec {
        id: "node.set_clip",
        category: CommandCategory::Node,
        summary: "Toggle clipContent on a container node.",
    },
    CommandSpec {
        id: "node.set_mask",
        category: CommandCategory::Node,
        summary: "Configure sibling masking flags on a node.",
    },
    CommandSpec {
        id: "node.group",
        category: CommandCategory::Node,
        summary: "Wrap sibling nodes into a new Group node.",
    },
    CommandSpec {
        id: "node.ungroup",
        category: CommandCategory::Node,
        summary: "Lift children out of a Group node and remove the Group.",
    },
];

fn parse_params<T: for<'de> Deserialize<'de>>(id: &str, params: Value) -> Result<T, CommandError> {
    serde_json::from_value(params).map_err(|e| CommandError::InvalidParams {
        id: id.to_string(),
        message: e.to_string(),
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateParams {
    #[serde(default)]
    parent_id: Option<VectorNodeId>,
    #[serde(default)]
    clip_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "default_rect_kind")]
    kind: NodeKind,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default = "default_size")]
    width: f64,
    #[serde(default = "default_size")]
    height: f64,
    #[serde(default)]
    index: Option<usize>,
}

fn default_rect_kind() -> NodeKind {
    NodeKind::Rect {
        corners: Corners::default(),
    }
}

fn default_size() -> f64 {
    100.0
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteParams {
    node_ids: Vec<VectorNodeId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeIdParams {
    node_id: VectorNodeId,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameParams {
    node_id: VectorNodeId,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReparentParams {
    node_id: VectorNodeId,
    #[serde(default)]
    parent_id: Option<VectorNodeId>,
    #[serde(default)]
    index: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReorderParams {
    node_id: VectorNodeId,
    index: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetTransformParams {
    node_id: VectorNodeId,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    rotation_deg: Option<f64>,
    #[serde(default)]
    flip_x: Option<bool>,
    #[serde(default)]
    flip_y: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResizeParams {
    node_id: VectorNodeId,
    width: f64,
    height: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetOpacityParams {
    node_id: VectorNodeId,
    opacity: f32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetBlendParams {
    node_id: VectorNodeId,
    blend: VectorBlendMode,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetBoolParams {
    node_id: VectorNodeId,
    value: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetMaskParams {
    node_id: VectorNodeId,
    is_mask: bool,
    #[serde(default)]
    mask_type: Option<MaskType>,
    #[serde(default)]
    show_mask: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupParams {
    node_ids: Vec<VectorNodeId>,
    #[serde(default)]
    name: Option<String>,
}

pub(crate) fn dispatch_node_command(
    manifest: &mut ProjectManifest,
    selection: &mut SceneSelection,
    services: &mut CommandServices<'_>,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    let outcome = match id {
        "node.create" => {
            let p: CreateParams = parse_params(id, params)?;
            let new_id = manifest.scene.alloc_id();
            let name = p
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| p.kind.default_name().to_string());
            let mut node = VectorNode::new(new_id, name, p.kind);
            node.transform.x = sanitize_coord(p.x);
            node.transform.y = sanitize_coord(p.y);
            node.transform.width = sanitize_dim(p.width);
            node.transform.height = sanitize_dim(p.height);

            let effective_parent = if let Some(pid) = p.parent_id {
                Some(pid)
            } else if let Some(cid) = p.clip_id.as_deref() {
                let clip = manifest
                    .clips
                    .iter()
                    .find(|c| c.id == cid)
                    .ok_or_else(|| CommandError::ClipNotFound(cid.to_string()))?;
                clip.vector
            } else {
                None
            };

            let created = match effective_parent {
                Some(pid) => manifest.scene.insert_child(pid, node, p.index)?,
                None => {
                    let root_id = manifest.scene.insert_root(node);
                    if let Some(cid) = p.clip_id.as_deref() {
                        if let Some(clip) = manifest.clips.iter_mut().find(|c| c.id == cid) {
                            clip.vector = Some(root_id);
                        }
                    }
                    root_id
                }
            };
            selection.node_ids = vec![created];
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: vec![created],
                affected_ids: vec![created],
                removed_ids: Vec::new(),
            }
        }
        "node.delete" => {
            let p: DeleteParams = parse_params(id, params)?;
            let mut removed = Vec::new();
            let mut affected_parents = Vec::new();
            for nid in p.node_ids {
                if !manifest.scene.contains(nid) {
                    continue;
                }
                if let Some(pid) = manifest.scene.get(nid).and_then(|n| n.parent) {
                    affected_parents.push(pid);
                }
                let subtree = manifest.scene.remove_subtree(nid)?;
                for clip in &mut manifest.clips {
                    if clip.vector == Some(nid) {
                        clip.vector = None;
                        clip.vector_cels = None;
                    }
                }
                removed.extend(subtree);
            }
            for pid in affected_parents {
                if let Some(parent) = manifest.scene.get(pid) {
                    let own = parent.visible
                        && parent
                            .effects
                            .iter()
                            .any(anakot_vector::Effect::requires_underlay);
                    let child = parent.visible
                        && parent.children.iter().any(|cid| {
                            manifest
                                .scene
                                .get(*cid)
                                .map(|c| c.visible && c.needs_stage_underlay)
                                .unwrap_or(false)
                        });
                    let needed = own || child;
                    if parent.needs_stage_underlay != needed {
                        if let Some(arc) = manifest.scene.nodes.get_mut(&pid) {
                            std::sync::Arc::make_mut(arc).needs_stage_underlay = needed;
                        }
                    }
                    crate::commands::propagate_underlay_ancestors(&mut manifest.scene, pid);
                }
            }
            selection.node_ids.retain(|id| !removed.contains(id));
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: Vec::new(),
                removed_ids: removed,
            }
        }
        "node.duplicate" => {
            let p: NodeIdParams = parse_params(id, params)?;
            let new_id = manifest.scene.duplicate_subtree(p.node_id)?;
            selection.node_ids = vec![new_id];
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: vec![new_id],
                affected_ids: vec![new_id],
                removed_ids: Vec::new(),
            }
        }
        "node.rename" => {
            let p: RenameParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.name = p.name;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.reparent" => {
            let p: ReparentParams = parse_params(id, params)?;
            let old_parent = manifest.scene.get(p.node_id).and_then(|n| n.parent);
            manifest.scene.reparent(p.node_id, p.parent_id, p.index)?;
            if let Some(old_pid) = old_parent {
                if let Some(parent) = manifest.scene.get(old_pid) {
                    let own = parent.visible
                        && parent
                            .effects
                            .iter()
                            .any(anakot_vector::Effect::requires_underlay);
                    let child = parent.visible
                        && parent.children.iter().any(|cid| {
                            manifest
                                .scene
                                .get(*cid)
                                .map(|c| c.visible && c.needs_stage_underlay)
                                .unwrap_or(false)
                        });
                    if let Some(arc) = manifest.scene.nodes.get_mut(&old_pid) {
                        std::sync::Arc::make_mut(arc).needs_stage_underlay = own || child;
                    }
                }
                crate::commands::propagate_underlay_ancestors(&mut manifest.scene, old_pid);
            }
            crate::commands::propagate_underlay_ancestors(&mut manifest.scene, p.node_id);
            let _ = services
                .layout_runner
                .run_layout(&mut manifest.scene, p.parent_id.unwrap_or(p.node_id), services.text_measure);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.reorder" => {
            let p: ReorderParams = parse_params(id, params)?;
            manifest.scene.reorder(p.node_id, p.index)?;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.set_transform" => {
            let p: SetTransformParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            if let Some(x) = p.x {
                node.transform.x = sanitize_coord(x);
            }
            if let Some(y) = p.y {
                node.transform.y = sanitize_coord(y);
            }
            if let Some(rot) = p.rotation_deg {
                node.transform.rotation_deg = sanitize_f64(rot, 0.0, -36_000.0, 36_000.0);
            }
            if let Some(fx) = p.flip_x {
                node.transform.flip_x = fx;
            }
            if let Some(fy) = p.flip_y {
                node.transform.flip_y = fy;
            }
            node.transform.sanitize();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.resize" => {
            let p: ResizeParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.transform.width = sanitize_dim(p.width);
            node.transform.height = sanitize_dim(p.height);
            let _ = services
                .layout_runner
                .run_layout(&mut manifest.scene, p.node_id, services.text_measure);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.set_opacity" => {
            let p: SetOpacityParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.opacity = sanitize_f32(p.opacity, 1.0, 0.0, 1.0);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.set_blend" => {
            let p: SetBlendParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.blend = p.blend;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.set_visible" => {
            let p: SetBoolParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.visible = p.value;
            node.refresh_underlay_flag();
            crate::commands::propagate_underlay_ancestors(&mut manifest.scene, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.set_locked" => {
            let p: SetBoolParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.locked = p.value;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.set_clip" => {
            let p: SetBoolParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.clip_content = p.value;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.set_mask" => {
            let p: SetMaskParams = parse_params(id, params)?;
            let node = manifest
                .scene
                .get_mut(p.node_id)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(p.node_id)))?;
            node.is_mask = p.is_mask;
            if let Some(mt) = p.mask_type {
                node.mask_type = mt;
            }
            if let Some(sm) = p.show_mask {
                node.show_mask = sm;
            }
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "node.group" => {
            let p: GroupParams = parse_params(id, params)?;
            if p.node_ids.is_empty() {
                return Err(CommandError::InvalidParams {
                    id: id.to_string(),
                    message: "nodeIds cannot be empty".to_string(),
                });
            }
            let first = p.node_ids[0];
            let parent_id = manifest
                .scene
                .get(first)
                .ok_or(CommandError::Scene(crate::scene::node::SceneError::NodeNotFound(first)))?
                .parent;
            let insert_idx = parent_id.and_then(|pid| {
                manifest
                    .scene
                    .get(pid)?
                    .children
                    .iter()
                    .position(|&c| c == first)
            });

            let group_id = manifest.scene.alloc_id();
            let group = VectorNode::new(
                group_id,
                p.name.unwrap_or_else(|| "Group".to_string()),
                NodeKind::Group,
            );
            let gid = match parent_id {
                Some(pid) => manifest.scene.insert_child(pid, group, insert_idx)?,
                None => manifest.scene.insert_root(group),
            };
            for &nid in &p.node_ids {
                manifest.scene.reparent(nid, Some(gid), None)?;
                crate::commands::propagate_underlay_ancestors(&mut manifest.scene, nid);
            }
            selection.node_ids = vec![gid];
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: vec![gid],
                affected_ids: p.node_ids,
                removed_ids: Vec::new(),
            }
        }
        "node.ungroup" => {
            let p: NodeIdParams = parse_params(id, params)?;
            let (parent_id, children, insert_at) = {
                let g = manifest.scene.get(p.node_id).ok_or(CommandError::Scene(
                    crate::scene::node::SceneError::NodeNotFound(p.node_id),
                ))?;
                if !matches!(g.kind, NodeKind::Group) {
                    return Err(CommandError::InvalidParams {
                        id: id.to_string(),
                        message: "target node is not a Group".to_string(),
                    });
                }
                let idx = g.parent.and_then(|pid| {
                    manifest
                        .scene
                        .get(pid)?
                        .children
                        .iter()
                        .position(|&c| c == p.node_id)
                });
                (g.parent, g.children.clone(), idx)
            };
            for (offset, &child_id) in children.iter().enumerate() {
                let idx = insert_at.map(|i| i + offset);
                manifest.scene.reparent(child_id, parent_id, idx)?;
            }
            manifest.scene.remove_subtree(p.node_id)?;
            selection.node_ids = children.clone();
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: children,
                removed_ids: vec![p.node_id],
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(outcome))
}
