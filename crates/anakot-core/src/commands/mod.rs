//! Shared string-ID command registry and pure dispatcher used by `anakot-editor`,
//! `anakot-mcp`, and headless tests.
//!
//! Commands mutate `&mut ProjectManifest` and `&mut SceneSelection` without
//! touching `HistoryStack`, so callers / gesture controllers own undo boundaries
//! and coalesce multi-frame drags into exactly one undo entry.

pub mod effect;
pub mod layout;
pub mod node;
pub mod paint;
pub mod shape;
pub mod stroke;
pub mod text;
pub mod vector;

use crate::project::ProjectManifest;
use crate::scene::node::{SceneError, SceneStore, VectorNode, VectorNodeId};
use crate::scene::services::{SceneLayoutRunner, SceneTextMeasure};
use anakot_vector::Effect;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use thiserror::Error;

/// Broad grouping for command palette display and filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandCategory {
    Node,
    Shape,
    Vector,
    Paint,
    Stroke,
    Text,
    Effect,
    Layout,
}

/// Static descriptor advertised by [`list_commands`] and MCP tooling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: &'static str,
    pub category: CommandCategory,
    pub summary: &'static str,
}

/// Injected layout and text measurement services keeping `anakot-core` acyclic.
pub struct CommandServices<'a> {
    pub text_measure: &'a dyn SceneTextMeasure,
    pub layout_runner: &'a dyn SceneLayoutRunner,
}

/// Active vector node selection mutated by commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneSelection {
    #[serde(default)]
    pub node_ids: Vec<VectorNodeId>,
}

impl SceneSelection {
    pub fn single(id: VectorNodeId) -> Self {
        Self { node_ids: vec![id] }
    }

    pub fn is_empty(&self) -> bool {
        self.node_ids.is_empty()
    }
}

/// Summary returned after a successful command execution.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOutcome {
    pub command_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_ids: Vec<VectorNodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub affected_ids: Vec<VectorNodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_ids: Vec<VectorNodeId>,
}

/// Errors produced by [`dispatch_command`].
#[derive(Debug, Error)]
pub enum CommandError {
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("invalid parameters for `{id}`: {message}")]
    InvalidParams { id: String, message: String },
    #[error("clip `{0}` not found")]
    ClipNotFound(String),
    #[error(transparent)]
    Scene(#[from] SceneError),
}

pub(crate) fn invalid_params(id: &str, message: impl Into<String>) -> CommandError {
    CommandError::InvalidParams {
        id: id.to_string(),
        message: message.into(),
    }
}

pub(crate) fn parse_params<T: for<'de> Deserialize<'de>>(
    id: &str,
    params: Value,
) -> Result<T, CommandError> {
    serde_json::from_value(params).map_err(|e| invalid_params(id, e.to_string()))
}

pub(crate) fn node_ref(
    manifest: &ProjectManifest,
    node_id: VectorNodeId,
) -> Result<&VectorNode, CommandError> {
    manifest
        .scene
        .get(node_id)
        .ok_or(CommandError::Scene(SceneError::NodeNotFound(node_id)))
}

pub(crate) fn node_mut(
    manifest: &mut ProjectManifest,
    node_id: VectorNodeId,
) -> Result<&mut VectorNode, CommandError> {
    manifest
        .scene
        .get_mut(node_id)
        .ok_or(CommandError::Scene(SceneError::NodeNotFound(node_id)))
}

/// Recompute `needs_stage_underlay` up the parent chain after effect/visibility edits.
pub(crate) fn propagate_underlay_ancestors(scene: &mut SceneStore, start_id: VectorNodeId) {
    let mut cursor = scene.get(start_id).and_then(|n| n.parent);
    let mut guard = 0usize;
    while let Some(pid) = cursor {
        guard += 1;
        if guard > scene.len() + 1 {
            break;
        }
        let Some(parent) = scene.get(pid) else {
            break;
        };
        let own_underlay = parent.visible && parent.effects.iter().any(Effect::requires_underlay);
        let child_underlay = parent.visible
            && parent.children.iter().any(|cid| {
                scene
                    .get(*cid)
                    .map(|c| c.visible && c.needs_stage_underlay)
                    .unwrap_or(false)
            });
        let needed = own_underlay || child_underlay;
        let next_parent = parent.parent;
        if parent.needs_stage_underlay != needed {
            if let Some(arc) = scene.nodes.get_mut(&pid) {
                Arc::make_mut(arc).needs_stage_underlay = needed;
            }
        }
        cursor = next_parent;
    }
}

/// Return all registered commands across `node`, `shape`, `vector`, `paint`,
/// `stroke`, `text`, `effect`, and `layout` categories (58 total).
pub fn list_commands() -> &'static [CommandSpec] {
    static ALL_SPECS: OnceLock<Vec<CommandSpec>> = OnceLock::new();
    ALL_SPECS
        .get_or_init(|| {
            let mut specs = Vec::with_capacity(
                node::NODE_COMMAND_SPECS.len()
                    + shape::SHAPE_COMMAND_SPECS.len()
                    + vector::VECTOR_COMMAND_SPECS.len()
                    + paint::PAINT_COMMAND_SPECS.len()
                    + stroke::STROKE_COMMAND_SPECS.len()
                    + text::TEXT_COMMAND_SPECS.len()
                    + effect::EFFECT_COMMAND_SPECS.len()
                    + layout::LAYOUT_COMMAND_SPECS.len(),
            );
            specs.extend_from_slice(node::NODE_COMMAND_SPECS);
            specs.extend_from_slice(shape::SHAPE_COMMAND_SPECS);
            specs.extend_from_slice(vector::VECTOR_COMMAND_SPECS);
            specs.extend_from_slice(paint::PAINT_COMMAND_SPECS);
            specs.extend_from_slice(stroke::STROKE_COMMAND_SPECS);
            specs.extend_from_slice(text::TEXT_COMMAND_SPECS);
            specs.extend_from_slice(effect::EFFECT_COMMAND_SPECS);
            specs.extend_from_slice(layout::LAYOUT_COMMAND_SPECS);
            specs
        })
        .as_slice()
}

/// Execute a registered command by string ID against `manifest` and `selection`.
pub fn dispatch_command(
    manifest: &mut ProjectManifest,
    selection: &mut SceneSelection,
    services: &mut CommandServices<'_>,
    id: &str,
    params: Value,
) -> Result<CommandOutcome, CommandError> {
    if let Some(outcome) = node::dispatch_node_command(manifest, selection, services, id, params.clone())? {
        return Ok(outcome);
    }
    if let Some(outcome) = shape::dispatch_shape_command(manifest, selection, id, params.clone())? {
        return Ok(outcome);
    }
    if let Some(outcome) = vector::dispatch_vector_command(manifest, id, params.clone())? {
        return Ok(outcome);
    }
    if let Some(outcome) = paint::dispatch_paint_command(manifest, selection, id, params.clone())? {
        return Ok(outcome);
    }
    if let Some(outcome) = stroke::dispatch_stroke_command(manifest, id, params.clone())? {
        return Ok(outcome);
    }
    if let Some(outcome) = text::dispatch_text_command(manifest, services, id, params.clone())? {
        return Ok(outcome);
    }
    if let Some(outcome) = effect::dispatch_effect_command(manifest, id, params.clone())? {
        return Ok(outcome);
    }
    if let Some(outcome) = layout::dispatch_layout_command(manifest, services, id, params)? {
        return Ok(outcome);
    }
    Err(CommandError::UnknownCommand(id.to_string()))
}

#[cfg(test)]
mod tests;
