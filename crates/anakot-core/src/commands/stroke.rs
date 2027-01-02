//! Stroke geometry command (`stroke.set_props`).

use crate::commands::{
    node_mut, parse_params, CommandCategory, CommandError, CommandOutcome, CommandSpec,
};
use crate::project::ProjectManifest;
use crate::scene::node::VectorNodeId;
use anakot_vector::{
    DynamicStroke, FreehandStrokeOptions, PerSideWeight, StrokeAlign, StrokeCap, StrokeJoin,
    StrokeProps, WidthProfile,
};
use serde::Deserialize;
use serde_json::Value;

pub const STROKE_COMMAND_SPECS: &[CommandSpec] = &[CommandSpec {
    id: "stroke.set_props",
    category: CommandCategory::Stroke,
    summary: "Replace or patch stroke geometry properties on a vector node.",
}];

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetStrokePropsParams {
    node_id: VectorNodeId,
    #[serde(default)]
    props: Option<StrokeProps>,
    #[serde(default)]
    weight: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    per_side: Option<Option<PerSideWeight>>,
    #[serde(default)]
    align: Option<StrokeAlign>,
    #[serde(default)]
    start_cap: Option<StrokeCap>,
    #[serde(default)]
    end_cap: Option<StrokeCap>,
    #[serde(default)]
    join: Option<StrokeJoin>,
    #[serde(default)]
    miter_limit: Option<f64>,
    #[serde(default)]
    dashes: Option<Vec<f64>>,
    #[serde(default)]
    dash_offset: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    width_profile: Option<Option<WidthProfile>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    dynamic_stroke: Option<Option<DynamicStroke>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    freehand: Option<Option<FreehandStrokeOptions>>,
}

pub(crate) fn dispatch_stroke_command(
    manifest: &mut ProjectManifest,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    if id != "stroke.set_props" {
        return Ok(None);
    }
    let p: SetStrokePropsParams = parse_params(id, params)?;
    let node = node_mut(manifest, p.node_id)?;
    let mut stroke = p.props.unwrap_or_else(|| node.stroke.clone());
    if let Some(weight) = p.weight {
        stroke.weight = weight;
    }
    if let Some(per_side) = p.per_side {
        stroke.per_side = per_side;
    }
    if let Some(align) = p.align {
        stroke.align = align;
    }
    if let Some(start_cap) = p.start_cap {
        stroke.start_cap = start_cap;
    }
    if let Some(end_cap) = p.end_cap {
        stroke.end_cap = end_cap;
    }
    if let Some(join) = p.join {
        stroke.join = join;
    }
    if let Some(miter_limit) = p.miter_limit {
        stroke.miter_limit = miter_limit;
    }
    if let Some(dashes) = p.dashes {
        stroke.dashes = dashes;
    }
    if let Some(dash_offset) = p.dash_offset {
        stroke.dash_offset = dash_offset;
    }
    if let Some(width_profile) = p.width_profile {
        stroke.width_profile = width_profile;
    }
    if let Some(dynamic_stroke) = p.dynamic_stroke {
        stroke.dynamic_stroke = dynamic_stroke;
    }
    if let Some(freehand) = p.freehand {
        stroke.freehand = freehand;
    }
    stroke.sanitize();
    node.stroke = stroke;

    Ok(Some(CommandOutcome {
        command_id: id.to_string(),
        created_ids: Vec::new(),
        affected_ids: vec![p.node_id],
        removed_ids: Vec::new(),
    }))
}
