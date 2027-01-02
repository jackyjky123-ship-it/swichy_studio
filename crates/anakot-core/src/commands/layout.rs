//! Auto-layout, constraint, layout grid, align, distribute, and tidy commands (`layout.*`).

use crate::commands::{
    invalid_params, node_mut, node_ref, parse_params, CommandCategory, CommandError,
    CommandOutcome, CommandServices, CommandSpec,
};
use crate::project::ProjectManifest;
use crate::scene::layout_data::{
    AutoLayout, AxisSizing, ChildLayout, ConstraintAxis, ContentAlign, CrossAlign, GridTrack,
    LayoutGrid, LayoutMode, LayoutPadding, MainAlign,
};
use crate::scene::node::{NodeKind, VectorNodeId};
use anakot_vector::{sanitize_coord, sanitize_dim, sanitize_f64};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;

pub const LAYOUT_COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "layout.enable",
        category: CommandCategory::Layout,
        summary: "Enable auto-layout on a Frame or Section container.",
    },
    CommandSpec {
        id: "layout.disable",
        category: CommandCategory::Layout,
        summary: "Disable auto-layout on a container node.",
    },
    CommandSpec {
        id: "layout.set_props",
        category: CommandCategory::Layout,
        summary: "Replace or patch AutoLayout properties and run layout.",
    },
    CommandSpec {
        id: "layout.set_child",
        category: CommandCategory::Layout,
        summary: "Update ChildLayout overrides and run parent layout.",
    },
    CommandSpec {
        id: "layout.set_constraints",
        category: CommandCategory::Layout,
        summary: "Update horizontal and vertical resize constraints.",
    },
    CommandSpec {
        id: "layout.add_grid",
        category: CommandCategory::Layout,
        summary: "Add a visual LayoutGrid guide to a node.",
    },
    CommandSpec {
        id: "layout.align",
        category: CommandCategory::Layout,
        summary: "Align one node to its parent or multiple nodes to their shared bounds.",
    },
    CommandSpec {
        id: "layout.distribute",
        category: CommandCategory::Layout,
        summary: "Distribute nodes horizontally or vertically with equal spacing.",
    },
    CommandSpec {
        id: "layout.tidy",
        category: CommandCategory::Layout,
        summary: "Arrange nodes in a uniformly spaced row or column aligned on center.",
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
struct NodeIdParams {
    node_id: VectorNodeId,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnableLayoutParams {
    node_id: VectorNodeId,
    #[serde(default)]
    mode: Option<LayoutMode>,
    #[serde(default)]
    gap: Option<f64>,
    #[serde(default)]
    padding: Option<LayoutPadding>,
    #[serde(default)]
    main_align: Option<MainAlign>,
    #[serde(default)]
    cross_align: Option<CrossAlign>,
    #[serde(default)]
    sizing_h: Option<AxisSizing>,
    #[serde(default)]
    sizing_v: Option<AxisSizing>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetLayoutPropsParams {
    node_id: VectorNodeId,
    #[serde(default)]
    auto_layout: Option<AutoLayout>,
    #[serde(default)]
    mode: Option<LayoutMode>,
    #[serde(default)]
    sizing_h: Option<AxisSizing>,
    #[serde(default)]
    sizing_v: Option<AxisSizing>,
    #[serde(default)]
    main_align: Option<MainAlign>,
    #[serde(default)]
    cross_align: Option<CrossAlign>,
    #[serde(default)]
    content_align: Option<ContentAlign>,
    #[serde(default)]
    padding: Option<LayoutPadding>,
    #[serde(default)]
    gap: Option<f64>,
    #[serde(default)]
    cross_gap: Option<f64>,
    #[serde(default)]
    strokes_included_in_layout: Option<bool>,
    #[serde(default)]
    columns: Option<Vec<GridTrack>>,
    #[serde(default)]
    rows: Option<Vec<GridTrack>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetChildLayoutParams {
    node_id: VectorNodeId,
    #[serde(default)]
    child_layout: Option<ChildLayout>,
    #[serde(default)]
    absolute: Option<bool>,
    #[serde(default)]
    sizing_h: Option<AxisSizing>,
    #[serde(default)]
    sizing_v: Option<AxisSizing>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    min_width: Option<Option<f64>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    max_width: Option<Option<f64>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    min_height: Option<Option<f64>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    max_height: Option<Option<f64>>,
    #[serde(default)]
    col_span: Option<f64>,
    #[serde(default)]
    row_span: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetConstraintsParams {
    node_id: VectorNodeId,
    #[serde(default)]
    horizontal: Option<ConstraintAxis>,
    #[serde(default)]
    vertical: Option<ConstraintAxis>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddGridParams {
    node_id: VectorNodeId,
    grid: LayoutGrid,
    #[serde(default)]
    index: Option<usize>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AlignMode {
    Left,
    #[serde(alias = "horizontal_center")]
    CenterH,
    Right,
    Top,
    #[serde(alias = "vertical_center")]
    CenterV,
    Bottom,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlignParams {
    node_ids: Vec<VectorNodeId>,
    mode: AlignMode,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DistributeAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DistributeParams {
    node_ids: Vec<VectorNodeId>,
    axis: DistributeAxis,
    #[serde(default)]
    spacing: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TidyParams {
    node_ids: Vec<VectorNodeId>,
    #[serde(default)]
    axis: Option<DistributeAxis>,
    #[serde(default)]
    spacing: Option<f64>,
}

fn ensure_layout_container(kind: &NodeKind, id: &str) -> Result<(), CommandError> {
    if matches!(kind, NodeKind::Frame { .. } | NodeKind::Section) {
        Ok(())
    } else {
        Err(invalid_params(
            id,
            "auto-layout requires a Frame or Section node",
        ))
    }
}

fn dedup_valid_ids(
    manifest: &ProjectManifest,
    raw: &[VectorNodeId],
) -> Result<Vec<VectorNodeId>, CommandError> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for &nid in raw {
        if !seen.insert(nid) {
            continue;
        }
        let _ = node_ref(manifest, nid)?;
        out.push(nid);
    }
    Ok(out)
}

fn run_parent_layouts(
    manifest: &mut ProjectManifest,
    services: &mut CommandServices<'_>,
    node_ids: &[VectorNodeId],
) {
    let parents: BTreeSet<VectorNodeId> = node_ids
        .iter()
        .filter_map(|&nid| manifest.scene.get(nid).and_then(|n| n.parent))
        .collect();
    for pid in parents {
        let _ = services
            .layout_runner
            .run_layout(&mut manifest.scene, pid, services.text_measure);
    }
}

pub(crate) fn dispatch_layout_command(
    manifest: &mut ProjectManifest,
    services: &mut CommandServices<'_>,
    id: &str,
    params: Value,
) -> Result<Option<CommandOutcome>, CommandError> {
    let outcome = match id {
        "layout.enable" => {
            let p: EnableLayoutParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            ensure_layout_container(&node.kind, id)?;
            let mut layout = node.auto_layout.clone().unwrap_or_default();
            layout.mode = match p.mode {
                Some(LayoutMode::None) | None => LayoutMode::Horizontal,
                Some(m) => m,
            };
            if let Some(gap) = p.gap {
                layout.gap = gap;
            }
            if let Some(padding) = p.padding {
                layout.padding = padding;
            }
            if let Some(ma) = p.main_align {
                layout.main_align = ma;
            }
            if let Some(ca) = p.cross_align {
                layout.cross_align = ca;
            }
            if let Some(sh) = p.sizing_h {
                layout.sizing_h = sh;
            }
            if let Some(sv) = p.sizing_v {
                layout.sizing_v = sv;
            }
            layout.sanitize();
            node.auto_layout = Some(layout);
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
        "layout.disable" => {
            let p: NodeIdParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            node.auto_layout = None;
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "layout.set_props" => {
            let p: SetLayoutPropsParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            ensure_layout_container(&node.kind, id)?;
            let mut layout = p
                .auto_layout
                .unwrap_or_else(|| node.auto_layout.clone().unwrap_or_default());
            if let Some(v) = p.mode {
                layout.mode = v;
            }
            if let Some(v) = p.sizing_h {
                layout.sizing_h = v;
            }
            if let Some(v) = p.sizing_v {
                layout.sizing_v = v;
            }
            if let Some(v) = p.main_align {
                layout.main_align = v;
            }
            if let Some(v) = p.cross_align {
                layout.cross_align = v;
            }
            if let Some(v) = p.content_align {
                layout.content_align = v;
            }
            if let Some(v) = p.padding {
                layout.padding = v;
            }
            if let Some(v) = p.gap {
                layout.gap = v;
            }
            if let Some(v) = p.cross_gap {
                layout.cross_gap = v;
            }
            if let Some(v) = p.strokes_included_in_layout {
                layout.strokes_included_in_layout = v;
            }
            if let Some(v) = p.columns {
                layout.columns = v;
            }
            if let Some(v) = p.rows {
                layout.rows = v;
            }
            layout.sanitize();
            node.auto_layout = Some(layout);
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
        "layout.set_child" => {
            let p: SetChildLayoutParams = parse_params(id, params)?;
            let parent_id = {
                let node = node_mut(manifest, p.node_id)?;
                let mut child = p
                    .child_layout
                    .unwrap_or_else(|| node.child_layout.clone().unwrap_or_default());
                if let Some(v) = p.absolute {
                    child.absolute = v;
                }
                if let Some(v) = p.sizing_h {
                    child.sizing_h = v;
                }
                if let Some(v) = p.sizing_v {
                    child.sizing_v = v;
                }
                if let Some(v) = p.min_width {
                    child.min_width = v;
                }
                if let Some(v) = p.max_width {
                    child.max_width = v;
                }
                if let Some(v) = p.min_height {
                    child.min_height = v;
                }
                if let Some(v) = p.max_height {
                    child.max_height = v;
                }
                if let Some(v) = p.col_span {
                    child.col_span = v;
                }
                if let Some(v) = p.row_span {
                    child.row_span = v;
                }
                child.sanitize();
                node.child_layout = Some(child);
                node.parent
            };
            let _ = services.layout_runner.run_layout(
                &mut manifest.scene,
                parent_id.unwrap_or(p.node_id),
                services.text_measure,
            );
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "layout.set_constraints" => {
            let p: SetConstraintsParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            if let Some(h) = p.horizontal {
                node.constraints.horizontal = h;
            }
            if let Some(v) = p.vertical {
                node.constraints.vertical = v;
            }
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "layout.add_grid" => {
            let p: AddGridParams = parse_params(id, params)?;
            let node = node_mut(manifest, p.node_id)?;
            let mut grid = p.grid;
            grid.sanitize();
            let idx = p
                .index
                .unwrap_or(node.layout_grids.len())
                .min(node.layout_grids.len());
            node.layout_grids.insert(idx, grid);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: vec![p.node_id],
                removed_ids: Vec::new(),
            }
        }
        "layout.align" => {
            let p: AlignParams = parse_params(id, params)?;
            let ids = dedup_valid_ids(manifest, &p.node_ids)?;
            if ids.is_empty() {
                return Err(invalid_params(id, "nodeIds cannot be empty"));
            }

            let (min_x, max_x, min_y, max_y) = if ids.len() == 1 {
                let node = node_ref(manifest, ids[0])?;
                if let Some(pid) = node.parent {
                    let parent = node_ref(manifest, pid)?;
                    (
                        0.0,
                        sanitize_dim(parent.transform.width),
                        0.0,
                        sanitize_dim(parent.transform.height),
                    )
                } else {
                    (
                        node.transform.x,
                        node.transform.x + node.transform.width,
                        node.transform.y,
                        node.transform.y + node.transform.height,
                    )
                }
            } else {
                let mut bx0 = f64::INFINITY;
                let mut bx1 = f64::NEG_INFINITY;
                let mut by0 = f64::INFINITY;
                let mut by1 = f64::NEG_INFINITY;
                for &nid in &ids {
                    let t = &node_ref(manifest, nid)?.transform;
                    bx0 = bx0.min(t.x);
                    bx1 = bx1.max(t.x + t.width);
                    by0 = by0.min(t.y);
                    by1 = by1.max(t.y + t.height);
                }
                (bx0, bx1, by0, by1)
            };

            let cx = (min_x + max_x) * 0.5;
            let cy = (min_y + max_y) * 0.5;
            for &nid in &ids {
                let node = node_mut(manifest, nid)?;
                match p.mode {
                    AlignMode::Left => node.transform.x = sanitize_coord(min_x),
                    AlignMode::CenterH => {
                        node.transform.x = sanitize_coord(cx - node.transform.width * 0.5);
                    }
                    AlignMode::Right => {
                        node.transform.x = sanitize_coord(max_x - node.transform.width);
                    }
                    AlignMode::Top => node.transform.y = sanitize_coord(min_y),
                    AlignMode::CenterV => {
                        node.transform.y = sanitize_coord(cy - node.transform.height * 0.5);
                    }
                    AlignMode::Bottom => {
                        node.transform.y = sanitize_coord(max_y - node.transform.height);
                    }
                }
                node.transform.sanitize();
            }
            run_parent_layouts(manifest, services, &ids);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: ids,
                removed_ids: Vec::new(),
            }
        }
        "layout.distribute" => {
            let p: DistributeParams = parse_params(id, params)?;
            let ids = dedup_valid_ids(manifest, &p.node_ids)?;
            if ids.len() < 2 {
                return Err(invalid_params(id, "distribute requires at least 2 nodes"));
            }
            let mut items: Vec<(VectorNodeId, f64, f64)> = ids
                .iter()
                .map(|&nid| {
                    let t = &node_ref(manifest, nid).expect("validated").transform;
                    match p.axis {
                        DistributeAxis::Horizontal => (nid, t.x, t.width),
                        DistributeAxis::Vertical => (nid, t.y, t.height),
                    }
                })
                .collect();
            items.sort_by(|a, b| a.1.total_cmp(&b.1));

            let gap = if let Some(s) = p.spacing {
                sanitize_f64(s, 0.0, -10_000.0, 10_000.0)
            } else if items.len() >= 3 {
                let start = items.first().unwrap().1;
                let end = items.last().unwrap().1 + items.last().unwrap().2;
                let total_size: f64 = items.iter().map(|i| i.2).sum();
                (end - start - total_size) / ((items.len() - 1) as f64)
            } else {
                return Ok(Some(CommandOutcome {
                    command_id: id.to_string(),
                    created_ids: Vec::new(),
                    affected_ids: ids,
                    removed_ids: Vec::new(),
                }));
            };

            let mut cursor = items[0].1;
            for (idx, (nid, _pos, size)) in items.iter().enumerate() {
                if idx > 0 {
                    let node = node_mut(manifest, *nid)?;
                    match p.axis {
                        DistributeAxis::Horizontal => node.transform.x = sanitize_coord(cursor),
                        DistributeAxis::Vertical => node.transform.y = sanitize_coord(cursor),
                    }
                    node.transform.sanitize();
                }
                cursor += *size + gap;
            }
            run_parent_layouts(manifest, services, &ids);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: ids,
                removed_ids: Vec::new(),
            }
        }
        "layout.tidy" => {
            let p: TidyParams = parse_params(id, params)?;
            let ids = dedup_valid_ids(manifest, &p.node_ids)?;
            if ids.len() < 2 {
                return Err(invalid_params(id, "tidy requires at least 2 nodes"));
            }
            let axis = p.axis.unwrap_or_else(|| {
                let mut min_x = f64::INFINITY;
                let mut max_x = f64::NEG_INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_y = f64::NEG_INFINITY;
                for &nid in &ids {
                    let t = &node_ref(manifest, nid).expect("validated").transform;
                    min_x = min_x.min(t.x);
                    max_x = max_x.max(t.x + t.width);
                    min_y = min_y.min(t.y);
                    max_y = max_y.max(t.y + t.height);
                }
                if (max_x - min_x) >= (max_y - min_y) {
                    DistributeAxis::Horizontal
                } else {
                    DistributeAxis::Vertical
                }
            });

            let mut items: Vec<(VectorNodeId, f64, f64, f64, f64)> = ids
                .iter()
                .map(|&nid| {
                    let t = &node_ref(manifest, nid).expect("validated").transform;
                    match axis {
                        DistributeAxis::Horizontal => {
                            (nid, t.x, t.width, t.y + t.height * 0.5, t.height)
                        }
                        DistributeAxis::Vertical => {
                            (nid, t.y, t.height, t.x + t.width * 0.5, t.width)
                        }
                    }
                })
                .collect();
            items.sort_by(|a, b| a.1.total_cmp(&b.1));

            let avg_cross_center: f64 =
                items.iter().map(|i| i.3).sum::<f64>() / (items.len() as f64);
            let gap = if let Some(s) = p.spacing {
                sanitize_f64(s, 0.0, 0.0, 10_000.0)
            } else {
                let mut sum_gap = 0.0;
                for pair in items.windows(2) {
                    sum_gap += (pair[1].1 - (pair[0].1 + pair[0].2)).max(0.0);
                }
                (sum_gap / ((items.len() - 1) as f64)).max(0.0)
            };

            let mut cursor = items[0].1;
            for (nid, _pos, main_size, _cc, cross_size) in &items {
                let node = node_mut(manifest, *nid)?;
                match axis {
                    DistributeAxis::Horizontal => {
                        node.transform.x = sanitize_coord(cursor);
                        node.transform.y = sanitize_coord(avg_cross_center - cross_size * 0.5);
                    }
                    DistributeAxis::Vertical => {
                        node.transform.y = sanitize_coord(cursor);
                        node.transform.x = sanitize_coord(avg_cross_center - cross_size * 0.5);
                    }
                }
                node.transform.sanitize();
                cursor += *main_size + gap;
            }
            run_parent_layouts(manifest, services, &ids);
            CommandOutcome {
                command_id: id.to_string(),
                created_ids: Vec::new(),
                affected_ids: ids,
                removed_ids: Vec::new(),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(outcome))
}
