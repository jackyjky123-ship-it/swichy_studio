//! Ordered effect stack commands (`effect.*`): add, update, remove, reorder, toggle.

use crate::commands::{
    invalid_params, node_mut, parse_params, propagate_underlay_ancestors, CommandCategory,
    CommandError, CommandOutcome, CommandSpec,
};
use crate::project::ProjectManifest;
use crate::scene::node::VectorNodeId;
use anakot_vector::{Effect, EffectKind, VectorBlendMode};
use serde::Deserialize;
use serde_json::Value;

pub const EFFECT_COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "effect.add",
        category: CommandCategory::Effect,
        summary: "Add an effect entry to a vector node's effect stack.",
    },
    CommandSpec {
        id: "effect.update",
        category: CommandCategory::Effect,
        summary: "Update an existing effect entry by id or index.",
    },
    CommandSpec {
        id: "effect.remove",
        category: CommandCategory::Effect,
        summary: "Remove an effect entry by id or index.",
    },
    CommandSpec {
        id: "effect.reorder",
        category: CommandCategory::Effect,
        summary: "Reorder an effect entry within a node's effect stack.",
    },
    CommandSpec {
        id: "effect.toggle",
        category: CommandCategory::Effect,
        summary: "Toggle or explicitly set visibility on an effect entry.",
    },
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddEffectParams {
    node_id: VectorNodeId,
    #[serde(default)]
    effect: Option<Effect>,
    #[serde(default)]
    kind: Option<EffectKind>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    visible: Option<bool>,
    #[serde(default)]
    blend: Option<VectorBlendMode>,
    #[serde(default)]
    index: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateEffectParams {
    node_id: VectorNodeId,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    effect_id: Option<String>,
    #[serde(default)]
    effect: Option<Effect>,
    #[serde(default)]
    kind: Option<EffectKind>,
    #[serde(default)]
    visible: Option<bool>,
    #[serde(default)]
    blend: Option<VectorBlendMode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocateEffectParams {
    node_id: VectorNodeId,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    effect_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReorderEffectParams {
    node_id: VectorNodeId,
    from_index: usize,
    to_index: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToggleEffectParams {
    node_id: VectorNodeId,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    effect_id: Option<String>,
    #[serde(default)]
    visible: Option<bool>,
}

fn next_effect_id(existing: &[Effect]) -> String {
    let mut n = existing.len() + 1;
    loop {
        let candidate = format!("effect-{n}");
        if existing.iter().all(|e| e.id != candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn locate_effect_index(
    id: &str,
    effects: &[Effect],
    effect_id: Option<&str>,
    index: Option<usize>,
) -> Result<usize, CommandError> {
    if let Some(eid) = effect_id {
        effects
            .iter()
            .position(|e| e.id == eid)
            .ok_or_else(|| invalid_params(id, format!("effect `{eid}` not found")))
    } else if let Some(idx) = index {
        if idx < effects.len() {
            Ok(idx)
        } else {
            Err(invalid_params(
                id,
                format!("effect index {idx} out of bounds (len {})", effects.len()),
            ))
        }
    } else {
        Err(invalid_params(id, "provide either effectId or index"))
    }
}

pub(crate) fn dispatch_effect_command(
    manifest: &mut ProjectManifest,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    let outcome = match id {
        "effect.add" => {
            let p: AddEffectParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            let mut effect = match (p.effect, p.kind) {
                (Some(mut e), _) => {
                    if e.id.trim().is_empty() {
                        e.id = p
                            .id
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| next_effect_id(&node.effects));
                    }
                    e
                }
                (None, Some(kind)) => {
                    let eid = p
                        .id
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| next_effect_id(&node.effects));
                    Effect::new(eid, kind)
                }
                (None, None) => {
                    return Err(invalid_params(id, "provide either effect or kind"));
                }
            };
            if let Some(visible) = p.visible {
                effect.visible = visible;
            }
            if let Some(blend) = p.blend {
                effect.blend = blend;
            }
            effect.sanitize();
            let idx = p.index.unwrap_or(node.effects.len()).min(node.effects.len());
            node.effects.insert(idx, effect);
            node.refresh_underlay_flag();
            propagate_underlay_ancestors(&mut manifest.scene, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "effect.update" => {
            let p: UpdateEffectParams = parse_params(id, params)?;
            let node_id = p.node_id;
            let node = node_mut(manifest, node_id)?;
            let idx = locate_effect_index(id, &node.effects, p.effect_id.as_deref(), p.index)?;
            let existing = &mut node.effects[idx];
            if let Some(replacement) = p.effect {
                let prev_id = existing.id.clone();
                *existing = replacement;
                if existing.id.trim().is_empty() {
                    existing.id = prev_id;
                }
            }
            if let Some(kind) = p.kind {
                existing.kind = kind;
            }
            if let Some(visible) = p.visible {
                existing.visible = visible;
            }
            if let Some(blend) = p.blend {
                existing.blend = blend;
            }
            existing.sanitize();
            node.refresh_underlay_flag();
            propagate_underlay_ancestors(&mut manifest.scene, node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![node_id],
                removed_ids: Vec::new(),
            }
        }
        "effect.remove" => {
            let p: LocateEffectParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            let idx = locate_effect_index(id, &node.effects, p.effect_id.as_deref(), p.index)?;
            node.effects.remove(idx);
            node.refresh_underlay_flag();
            propagate_underlay_ancestors(&mut manifest.scene, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "effect.reorder" => {
            let p: ReorderEffectParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            if p.from_index >= node.effects.len() {
                return Err(invalid_params(
                    id,
                    format!(
                        "fromIndex {} out of bounds (len {})",
                        p.from_index,
                        node.effects.len()
                    ),
                ));
            }
            let target = p.to_index.min(node.effects.len() - 1);
            let moved = node.effects.remove(p.from_index);
            node.effects.insert(target, moved);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "effect.toggle" => {
            let p: ToggleEffectParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            let idx = locate_effect_index(id, &node.effects, p.effect_id.as_deref(), p.index)?;
            let entry = &mut node.effects[idx];
            entry.visible = p.visible.unwrap_or(!entry.visible);
            node.refresh_underlay_flag();
            propagate_underlay_ancestors(&mut manifest.scene, p.node_id);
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
