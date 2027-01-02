//! Rich-text vector commands (`text.*`) with UTF-8 char-boundary safety,
//! style-run splitting/coalescing, and injected `SceneTextMeasure` reflow.

use crate::commands::{
    invalid_params, node_mut, parse_params, CommandCategory, CommandError, CommandOutcome,
    CommandServices, CommandSpec,
};
use crate::project::ProjectManifest;
use crate::scene::node::{NodeKind, VectorNodeId};
use crate::scene::text_data::{
    ParagraphStyle, RunStyle, StyleRun, TextAutoResize, TextCase, TextDecoration,
    TextHorizontalAlign, TextListStyle, TextVerticalAlign, TextWrapStyle, VectorTextData,
    VectorTextDirection,
};
use crate::text_style::TextFontStyle;
use anakot_vector::{sanitize_dim, sanitize_f32, sanitize_f64, Paint};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub const TEXT_COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "text.set_characters",
        category: CommandCategory::Text,
        summary: "Replace text characters on a Text node and reflow bounds.",
    },
    CommandSpec {
        id: "text.set_run_style",
        category: CommandCategory::Text,
        summary: "Set or patch base or byte-range rich text run styling.",
    },
    CommandSpec {
        id: "text.set_paragraph",
        category: CommandCategory::Text,
        summary: "Replace or patch paragraph alignment/wrapping/list properties.",
    },
    CommandSpec {
        id: "text.set_auto_resize",
        category: CommandCategory::Text,
        summary: "Set TextAutoResize behavior and reflow bounds.",
    },
    CommandSpec {
        id: "text.insert_range",
        category: CommandCategory::Text,
        summary: "Insert UTF-8 text at a byte offset, shifting style runs.",
    },
    CommandSpec {
        id: "text.delete_range",
        category: CommandCategory::Text,
        summary: "Delete a UTF-8 byte range, adjusting style runs.",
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
struct SetCharactersParams {
    node_id: VectorNodeId,
    characters: String,
    #[serde(default)]
    clear_runs: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunStylePatch {
    #[serde(default)]
    font_family: Option<String>,
    #[serde(default)]
    fallback_families: Option<Vec<String>>,
    #[serde(default)]
    font_size: Option<f64>,
    #[serde(default)]
    font_weight: Option<u16>,
    #[serde(default)]
    font_style: Option<TextFontStyle>,
    #[serde(default)]
    tracking: Option<f64>,
    #[serde(default)]
    line_height: Option<f64>,
    #[serde(default)]
    decoration: Option<TextDecoration>,
    #[serde(default)]
    text_case: Option<TextCase>,
    #[serde(default)]
    fills: Option<Vec<Paint>>,
    #[serde(default)]
    variable_axes: Option<BTreeMap<String, f32>>,
    #[serde(default)]
    opentype_features: Option<BTreeMap<String, bool>>,
}

impl RunStylePatch {
    fn apply_to(&self, style: &mut RunStyle) {
        if let Some(f) = &self.font_family {
            style.font_family = f.clone();
        }
        if let Some(fb) = &self.fallback_families {
            style.fallback_families = fb.clone();
        }
        if let Some(sz) = self.font_size {
            style.font_size = sanitize_f64(sz, style.font_size, 1.0, 512.0);
        }
        if let Some(w) = self.font_weight {
            style.font_weight = w.clamp(100, 900);
        }
        if let Some(fs) = self.font_style {
            style.font_style = fs;
        }
        if let Some(t) = self.tracking {
            style.tracking = sanitize_f64(t, style.tracking, -200.0, 400.0);
        }
        if let Some(lh) = self.line_height {
            style.line_height = sanitize_f64(lh, style.line_height, 0.5, 5.0);
        }
        if let Some(d) = self.decoration {
            style.decoration = d;
        }
        if let Some(c) = self.text_case {
            style.text_case = c;
        }
        if let Some(fills) = &self.fills {
            style.fills = fills.clone();
        }
        if let Some(axes) = &self.variable_axes {
            style.variable_axes = axes
                .iter()
                .map(|(k, v)| (k.clone(), sanitize_f32(*v, 0.0, -10_000.0, 10_000.0)))
                .collect();
        }
        if let Some(feats) = &self.opentype_features {
            style.opentype_features = feats.clone();
        }
        style.sanitize();
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetRunStyleParams {
    node_id: VectorNodeId,
    #[serde(default)]
    start: Option<usize>,
    #[serde(default)]
    end: Option<usize>,
    #[serde(default)]
    style: Option<RunStyle>,
    #[serde(flatten)]
    patch: RunStylePatch,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetParagraphParams {
    node_id: VectorNodeId,
    #[serde(default)]
    paragraph: Option<ParagraphStyle>,
    #[serde(default)]
    align: Option<TextHorizontalAlign>,
    #[serde(default)]
    valign: Option<TextVerticalAlign>,
    #[serde(default)]
    direction: Option<VectorTextDirection>,
    #[serde(default)]
    wrap_style: Option<TextWrapStyle>,
    #[serde(default)]
    list_style: Option<TextListStyle>,
    #[serde(default)]
    spacing: Option<f64>,
    #[serde(default)]
    indent: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    max_lines: Option<Option<u32>>,
    #[serde(default)]
    ellipsis: Option<bool>,
    #[serde(default)]
    paragraph_scale: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetAutoResizeParams {
    node_id: VectorNodeId,
    auto_resize: TextAutoResize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InsertRangeParams {
    node_id: VectorNodeId,
    index: usize,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteRangeParams {
    node_id: VectorNodeId,
    start: usize,
    end: usize,
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn text_data_mut<'a>(
    manifest: &'a mut ProjectManifest,
    id: &str,
    node_id: VectorNodeId,
) -> Result<&'a mut VectorTextData, CommandError> {
    let node = node_mut(manifest, node_id)?;
    match &mut node.kind {
        NodeKind::Text { data } => Ok(data),
        _ => Err(invalid_params(id, "target node is not a Text node")),
    }
}

fn coalesce_runs(runs: &mut Vec<StyleRun>) {
    runs.retain(|r| r.end > r.start);
    runs.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<StyleRun> = Vec::with_capacity(runs.len());
    for run in runs.drain(..) {
        if let Some(prev) = merged.last_mut() {
            if prev.end == run.start && prev.style == run.style {
                prev.end = run.end;
                continue;
            }
        }
        merged.push(run);
    }
    *runs = merged;
}

fn apply_style_range(
    data: &mut VectorTextData,
    start: usize,
    end: usize,
    full_style: Option<&RunStyle>,
    patch: &RunStylePatch,
) {
    if end <= start {
        return;
    }
    let mut next_runs = Vec::new();
    let mut covered: Vec<(usize, usize)> = Vec::new();

    for run in data.runs.drain(..) {
        if run.end <= start || run.start >= end {
            next_runs.push(run);
            continue;
        }
        if run.start < start {
            next_runs.push(StyleRun {
                start: run.start,
                end: start,
                style: run.style.clone(),
            });
        }
        let mid_start = run.start.max(start);
        let mid_end = run.end.min(end);
        let mut mid_style = full_style.cloned().unwrap_or_else(|| run.style.clone());
        patch.apply_to(&mut mid_style);
        next_runs.push(StyleRun {
            start: mid_start,
            end: mid_end,
            style: mid_style,
        });
        covered.push((mid_start, mid_end));
        if run.end > end {
            next_runs.push(StyleRun {
                start: end,
                end: run.end,
                style: run.style,
            });
        }
    }

    covered.sort_by_key(|&(s, e)| (s, e));
    let mut cursor = start;
    for (cs, ce) in covered {
        if cs > cursor {
            let mut gap_style = full_style
                .cloned()
                .unwrap_or_else(|| data.base_style.clone());
            patch.apply_to(&mut gap_style);
            next_runs.push(StyleRun {
                start: cursor,
                end: cs,
                style: gap_style,
            });
        }
        cursor = cursor.max(ce);
    }
    if cursor < end {
        let mut gap_style = full_style
            .cloned()
            .unwrap_or_else(|| data.base_style.clone());
        patch.apply_to(&mut gap_style);
        next_runs.push(StyleRun {
            start: cursor,
            end,
            style: gap_style,
        });
    }

    data.runs = next_runs;
    coalesce_runs(&mut data.runs);
    data.sanitize();
}

fn adjust_runs_on_insert(runs: &mut [StyleRun], pos: usize, insert_len: usize) {
    if insert_len == 0 {
        return;
    }
    for run in runs {
        if run.end <= pos {
            continue;
        }
        if run.start >= pos {
            run.start = run.start.saturating_add(insert_len);
            run.end = run.end.saturating_add(insert_len);
        } else {
            run.end = run.end.saturating_add(insert_len);
        }
    }
}

fn adjust_runs_on_delete(runs: &mut Vec<StyleRun>, start: usize, end: usize) {
    if end <= start {
        return;
    }
    let del = end - start;
    for run in runs.iter_mut() {
        if run.end <= start {
            continue;
        }
        if run.start >= end {
            run.start -= del;
            run.end -= del;
        } else if run.start >= start && run.end <= end {
            run.end = run.start;
        } else if run.start < start && run.end <= end {
            run.end = start;
        } else if run.start >= start && run.end > end {
            run.start = start;
            run.end -= del;
        } else {
            run.end -= del;
        }
    }
    coalesce_runs(runs);
}

fn reflow_text_node(
    manifest: &mut ProjectManifest,
    services: &mut CommandServices<'_>,
    node_id: VectorNodeId,
) {
    let measure = {
        let Some(node) = manifest.scene.get(node_id) else {
            return;
        };
        let NodeKind::Text { data } = &node.kind else {
            return;
        };
        match data.auto_resize {
            TextAutoResize::WidthAndHeight => {
                let res = services.text_measure.measure_text(data, None, None);
                Some((Some(res.width), Some(res.height)))
            }
            TextAutoResize::Height => {
                let max_w = node.transform.width.max(1.0);
                let res = services.text_measure.measure_text(data, Some(max_w), None);
                Some((None, Some(res.height)))
            }
            TextAutoResize::None => None,
        }
    };
    let parent_id = manifest.scene.get(node_id).and_then(|n| n.parent);
    if let Some((w_opt, h_opt)) = measure {
        if let Some(node) = manifest.scene.get_mut(node_id) {
            if let Some(w) = w_opt {
                node.transform.width = sanitize_dim(w);
            }
            if let Some(h) = h_opt {
                node.transform.height = sanitize_dim(h);
            }
        }
    }
    let _ = services.layout_runner.run_layout(
        &mut manifest.scene,
        parent_id.unwrap_or(node_id),
        services.text_measure,
    );
}

pub(crate) fn dispatch_text_command(
    manifest: &mut ProjectManifest,
    services: &mut CommandServices<'_>,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    let outcome = match id {
        "text.set_characters" => {
            let p: SetCharactersParams = parse_params(id, params)?;
            let data = text_data_mut(manifest, id, p.node_id)?;
            data.characters = p.characters;
            if p.clear_runs {
                data.runs.clear();
            } else {
                let chars = data.characters.clone();
                for run in &mut data.runs {
                    run.start = clamp_char_boundary(&chars, run.start);
                    run.end = clamp_char_boundary(&chars, run.end);
                }
            }
            data.sanitize();
            coalesce_runs(&mut data.runs);
            reflow_text_node(manifest, services, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "text.set_run_style" => {
            let p: SetRunStyleParams = parse_params(id, params)?;
            let data = text_data_mut(manifest, id, p.node_id)?;
            match (p.start, p.end) {
                (None, None) => {
                    if let Some(full) = p.style {
                        data.base_style = full;
                    }
                    p.patch.apply_to(&mut data.base_style);
                    data.sanitize();
                }
                (Some(raw_start), Some(raw_end)) => {
                    if raw_start > raw_end {
                        return Err(invalid_params(id, "start must be <= end"));
                    }
                    let start = clamp_char_boundary(&data.characters, raw_start);
                    let end = clamp_char_boundary(&data.characters, raw_end);
                    apply_style_range(data, start, end, p.style.as_ref(), &p.patch);
                }
                _ => {
                    return Err(invalid_params(
                        id,
                        "provide both start and end or omit both to style baseStyle",
                    ));
                }
            }
            reflow_text_node(manifest, services, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "text.set_paragraph" => {
            let p: SetParagraphParams = parse_params(id, params)?;
            let data = text_data_mut(manifest, id, p.node_id)?;
            let mut para = p.paragraph.unwrap_or_else(|| data.paragraph.clone());
            if let Some(v) = p.align {
                para.align = v;
            }
            if let Some(v) = p.valign {
                para.valign = v;
            }
            if let Some(v) = p.direction {
                para.direction = v;
            }
            if let Some(v) = p.wrap_style {
                para.wrap_style = v;
            }
            if let Some(v) = p.list_style {
                para.list_style = v;
            }
            if let Some(v) = p.spacing {
                para.spacing = sanitize_f64(v, para.spacing, 0.0, 1000.0);
            }
            if let Some(v) = p.indent {
                para.indent = sanitize_f64(v, para.indent, 0.0, 1000.0);
            }
            if let Some(v) = p.max_lines {
                para.max_lines = v.map(|m| m.max(1));
            }
            if let Some(v) = p.ellipsis {
                para.ellipsis = v;
            }
            if let Some(v) = p.paragraph_scale {
                para.paragraph_scale = sanitize_f64(v, para.paragraph_scale, 0.1, 10.0);
            }
            para.sanitize();
            data.paragraph = para;
            reflow_text_node(manifest, services, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "text.set_auto_resize" => {
            let p: SetAutoResizeParams = parse_params(id, params)?;
            let data = text_data_mut(manifest, id, p.node_id)?;
            data.auto_resize = p.auto_resize;
            reflow_text_node(manifest, services, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "text.insert_range" => {
            let p: InsertRangeParams = parse_params(id, params)?;
            let data = text_data_mut(manifest, id, p.node_id)?;
            let pos = clamp_char_boundary(&data.characters, p.index);
            data.characters.insert_str(pos, &p.text);
            adjust_runs_on_insert(&mut data.runs, pos, p.text.len());
            data.sanitize();
            reflow_text_node(manifest, services, p.node_id);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "text.delete_range" => {
            let p: DeleteRangeParams = parse_params(id, params)?;
            if p.start > p.end {
                return Err(invalid_params(id, "start must be <= end"));
            }
            let data = text_data_mut(manifest, id, p.node_id)?;
            let start = clamp_char_boundary(&data.characters, p.start);
            let end = clamp_char_boundary(&data.characters, p.end);
            if end > start {
                data.characters.drain(start..end);
                adjust_runs_on_delete(&mut data.runs, start, end);
            }
            data.sanitize();
            reflow_text_node(manifest, services, p.node_id);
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
