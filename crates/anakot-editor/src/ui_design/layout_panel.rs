//! Auto-layout, child sizing, constraints, layout grid, and align/distribute/tidy
//! panel (`layout.*`).

use crate::ui_design::{
    clamp_finite_f64, draw_card_header, draw_labeled_scrubber, draw_mode_pills,
    draw_pill_toggle_row, DesignPanelAction, DesignPanelState,
};
use anakot_core::{
    AxisSizing, ConstraintAxis, CrossAlign, LayoutGrid, LayoutGridKind, LayoutMode, LayoutPadding,
    MainAlign, NodeKind, VectorNode, VectorNodeId,
};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::{draw_text_button, theme, ButtonTone, HitMap, Icon, InputState, TextRenderer};
use anakot_vector::Color;
use serde_json::{json, Map, Value};

pub fn action_enable(node_id: VectorNodeId, mode: LayoutMode) -> DesignPanelAction {
    DesignPanelAction::command("layout.enable", json!({ "nodeId": node_id, "mode": mode }))
}

pub fn action_disable(node_id: VectorNodeId) -> DesignPanelAction {
    DesignPanelAction::command("layout.disable", json!({ "nodeId": node_id }))
}

pub fn action_set_props(node_id: VectorNodeId, mut fields: Map<String, Value>) -> DesignPanelAction {
    fields.insert("nodeId".into(), json!(node_id));
    DesignPanelAction::command("layout.set_props", Value::Object(fields))
}

pub fn action_set_child(node_id: VectorNodeId, mut fields: Map<String, Value>) -> DesignPanelAction {
    fields.insert("nodeId".into(), json!(node_id));
    DesignPanelAction::command("layout.set_child", Value::Object(fields))
}

pub fn action_set_constraints(
    node_id: VectorNodeId,
    horizontal: Option<ConstraintAxis>,
    vertical: Option<ConstraintAxis>,
) -> DesignPanelAction {
    let mut map = Map::new();
    map.insert("nodeId".into(), json!(node_id));
    if let Some(h) = horizontal {
        map.insert("horizontal".into(), json!(h));
    }
    if let Some(v) = vertical {
        map.insert("vertical".into(), json!(v));
    }
    DesignPanelAction::command("layout.set_constraints", Value::Object(map))
}

pub fn action_add_grid(node_id: VectorNodeId, kind: LayoutGridKind) -> DesignPanelAction {
    let mut grid = LayoutGrid {
        visible: true,
        kind,
        color: Color::from_rgba_f32(1.0, 0.25, 0.35, 0.12),
        size: 8.0,
        count: match kind {
            LayoutGridKind::Grid => 0,
            LayoutGridKind::Columns => 12,
            LayoutGridKind::Rows => 6,
        },
        gutter: 16.0,
        margin: 24.0,
        offset: 0.0,
    };
    grid.sanitize();
    DesignPanelAction::command("layout.add_grid", json!({ "nodeId": node_id, "grid": grid }))
}

pub fn action_align(node_ids: &[VectorNodeId], mode: &str) -> DesignPanelAction {
    DesignPanelAction::command("layout.align", json!({ "nodeIds": node_ids, "mode": mode }))
}

pub fn action_distribute(node_ids: &[VectorNodeId], axis: &str) -> DesignPanelAction {
    DesignPanelAction::command("layout.distribute", json!({ "nodeIds": node_ids, "axis": axis }))
}

pub fn action_tidy(node_ids: &[VectorNodeId]) -> DesignPanelAction {
    DesignPanelAction::command("layout.tidy", json!({ "nodeIds": node_ids }))
}

/// Render the Layout panel, returning `(next_y, emitted_action)`.
#[allow(clippy::too_many_arguments)]
pub fn render_layout_panel(
    node: &VectorNode,
    selected_ids: &[VectorNodeId],
    ui_state: &mut DesignPanelState,
    x: f32,
    mut y: f32,
    w: f32,
    scroll_view: UiRect,
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &InputState,
) -> (f32, DesignPanelAction) {
    let in_scroll = scroll_view.contains(input.mouse_pos[0], input.mouse_pos[1]);
    let mut action = DesignPanelAction::None;
    let ix = x + 6.0;
    let iw = (w - 12.0).max(60.0);
    let pal = theme::active_theme();

    y = draw_card_header(ui, text, x, y, w, Icon::Layout, "Layout");

    // Quick align / distribute / tidy bar.
    let align_ids: Vec<VectorNodeId> = if selected_ids.is_empty() {
        vec![node.id]
    } else {
        selected_ids.to_vec()
    };
    let cell_w = (iw - 10.0) / 6.0;
    for (idx, (lbl, mode)) in [
        ("L", "left"),
        ("CH", "center_h"),
        ("R", "right"),
        ("T", "top"),
        ("CV", "center_v"),
        ("B", "bottom"),
    ]
    .into_iter()
    .enumerate()
    {
        if draw_text_button(
            ui, text, hits, input, &format!("design:layout:al:{mode}"),
            UiRect::new(ix + idx as f32 * (cell_w + 2.0), y, cell_w, 22.0),
            lbl, None, ButtonTone::Filled, 4.0, 8,
        ).clicked && in_scroll {
            action = action_align(&align_ids, mode);
        }
    }
    y += 26.0;

    if align_ids.len() >= 2 {
        let third = (iw - 8.0) / 3.0;
        for (idx, (lbl, act)) in [
            ("Dist H", action_distribute(&align_ids, "horizontal")),
            ("Dist V", action_distribute(&align_ids, "vertical")),
            ("Tidy", action_tidy(&align_ids)),
        ]
        .into_iter()
        .enumerate()
        {
            if draw_text_button(
                ui, text, hits, input, &format!("design:layout:arr:{idx}"),
                UiRect::new(ix + idx as f32 * (third + 4.0), y, third, 22.0),
                lbl, None, ButtonTone::Subtle, 4.0, 8,
            ).clicked && in_scroll {
                action = act;
            }
        }
        y += 26.0;
    }

    // Auto-layout container section.
    let is_container = matches!(node.kind, NodeKind::Frame { .. } | NodeKind::Section);
    if is_container {
        let enabled = node.auto_layout.is_some();
        let (tog, ny) = draw_pill_toggle_row(
            ui, text, hits, input, in_scroll, "design:layout:enable",
            ix, y, iw, "Auto Layout", enabled,
        );
        y = ny;
        if let Some(on) = tog {
            action = if on {
                action_enable(node.id, LayoutMode::Horizontal)
            } else {
                action_disable(node.id)
            };
        }

        if let Some(al) = &node.auto_layout {
            let (mode, ny) = draw_mode_pills(
                ui, text, hits, input, in_scroll, "design:layout:mode", ix, y, iw, "Flow",
                &[
                    (LayoutMode::Horizontal, "Row"),
                    (LayoutMode::Vertical, "Col"),
                    (LayoutMode::Wrap, "Wrap"),
                    (LayoutMode::Grid, "Grid"),
                ],
                al.mode,
            );
            y = ny;
            if let Some(m) = mode {
                let mut f = Map::new();
                f.insert("mode".into(), json!(m));
                action = action_set_props(node.id, f);
            }

            let (sh, ny) = draw_mode_pills(
                ui, text, hits, input, in_scroll, "design:layout:sizing_h", ix, y, iw, "Width",
                &[(AxisSizing::Fixed, "Fixed"), (AxisSizing::Hug, "Hug")],
                al.sizing_h,
            );
            y = ny;
            if let Some(s) = sh {
                let mut f = Map::new();
                f.insert("sizingH".into(), json!(s));
                action = action_set_props(node.id, f);
            }

            let (sv, ny) = draw_mode_pills(
                ui, text, hits, input, in_scroll, "design:layout:sizing_v", ix, y, iw, "Height",
                &[(AxisSizing::Fixed, "Fixed"), (AxisSizing::Hug, "Hug")],
                al.sizing_v,
            );
            y = ny;
            if let Some(s) = sv {
                let mut f = Map::new();
                f.insert("sizingV".into(), json!(s));
                action = action_set_props(node.id, f);
            }

            let (gap, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:layout:gap",
                ix, y, iw, "Gap", &format!("{:.0}px", al.gap), al.gap, -32.0, 128.0,
            );
            y = ny;
            if let Some(v) = gap {
                let mut f = Map::new();
                f.insert("gap".into(), json!(clamp_finite_f64(v, -10_000.0, 10_000.0, 0.0)));
                action = action_set_props(node.id, f);
            }

            let mut pad: LayoutPadding = al.padding;
            let mut pad_dirty = false;
            for (idx, (lbl, side)) in [
                ("Pad Top", &mut pad.top),
                ("Pad Right", &mut pad.right),
                ("Pad Bottom", &mut pad.bottom),
                ("Pad Left", &mut pad.left),
            ]
            .into_iter()
            .enumerate()
            {
                let (nv, ny) = draw_labeled_scrubber(
                    ui, text, hits, input, ui_state, in_scroll,
                    &format!("design:layout:pad:{idx}"),
                    ix, y, iw, lbl, &format!("{:.0}px", *side), *side, 0.0, 128.0,
                );
                y = ny;
                if let Some(v) = nv {
                    *side = clamp_finite_f64(v, 0.0, 10_000.0, 0.0);
                    pad_dirty = true;
                }
            }
            if pad_dirty {
                let mut f = Map::new();
                f.insert("padding".into(), json!(pad));
                action = action_set_props(node.id, f);
            }

            // 3×3 alignment matrix.
            let mat_size = 22.0;
            let mat_gap = 3.0;
            let mat_x = ix;
            for row in 0..3usize {
                for col in 0..3usize {
                    let ma = match col {
                        0 => MainAlign::Start,
                        1 => MainAlign::Center,
                        _ => MainAlign::End,
                    };
                    let ca = match row {
                        0 => CrossAlign::Start,
                        1 => CrossAlign::Center,
                        _ => CrossAlign::End,
                    };
                    let active = al.main_align == ma && al.cross_align == ca;
                    let r = UiRect::new(
                        mat_x + col as f32 * (mat_size + mat_gap),
                        y + row as f32 * (mat_size + mat_gap),
                        mat_size,
                        mat_size,
                    );
                    ui.push_rounded_rect(
                        r,
                        if active { pal.accent } else { pal.bg_input },
                        4.0,
                        pal.border_subtle,
                        1.0,
                    );
                    hits.register(format!("design:layout:mat:{row}:{col}"), r, 8);
                    if in_scroll && r.contains(input.mouse_pos[0], input.mouse_pos[1]) && input.mouse_pressed {
                        let mut f = Map::new();
                        f.insert("mainAlign".into(), json!(ma));
                        f.insert("crossAlign".into(), json!(ca));
                        action = action_set_props(node.id, f);
                    }
                }
            }
            let sb_active = al.main_align == MainAlign::SpaceBetween;
            if draw_text_button(
                ui, text, hits, input, "design:layout:space_between",
                UiRect::new(ix + 82.0, y + 24.0, (iw - 82.0).max(48.0), 24.0),
                "Space Between", None,
                if sb_active { ButtonTone::Active } else { ButtonTone::Subtle },
                5.0, 8,
            ).clicked && in_scroll {
                let mut f = Map::new();
                f.insert("mainAlign".into(), json!(if sb_active { MainAlign::Start } else { MainAlign::SpaceBetween }));
                action = action_set_props(node.id, f);
            }
            y += 78.0;

            let (inc, ny) = draw_pill_toggle_row(
                ui, text, hits, input, in_scroll, "design:layout:inc_strokes",
                ix, y, iw, "Strokes in Layout", al.strokes_included_in_layout,
            );
            y = ny;
            if let Some(b) = inc {
                let mut f = Map::new();
                f.insert("strokesIncludedInLayout".into(), json!(b));
                action = action_set_props(node.id, f);
            }
        }

        // Visual Layout Grids list + Add buttons.
        let (add_g, ny) = draw_mode_pills(
            ui, text, hits, input, in_scroll, "design:layout:add_grid", ix, y, iw,
            &format!("Layout Grids ({})", node.layout_grids.len()),
            &[
                (LayoutGridKind::Grid, "+Grid"),
                (LayoutGridKind::Columns, "+Cols"),
                (LayoutGridKind::Rows, "+Rows"),
            ],
            LayoutGridKind::Grid,
        );
        y = ny;
        if let Some(k) = add_g {
            action = action_add_grid(node.id, k);
        }
    }

    // Child layout overrides.
    let cl = node.child_layout.clone().unwrap_or_default();
    let (abs_tog, ny) = draw_pill_toggle_row(
        ui, text, hits, input, in_scroll, "design:layout:child_abs",
        ix, y, iw, "Absolute Position", cl.absolute,
    );
    y = ny;
    if let Some(a) = abs_tog {
        let mut f = Map::new();
        f.insert("absolute".into(), json!(a));
        action = action_set_child(node.id, f);
    }
    let (ch, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:layout:child_h", ix, y, iw, "Child H",
        &[
            (AxisSizing::Fixed, "Fixed"),
            (AxisSizing::Hug, "Hug"),
            (AxisSizing::Fill, "Fill"),
        ],
        cl.sizing_h,
    );
    y = ny;
    if let Some(s) = ch {
        let mut f = Map::new();
        f.insert("sizingH".into(), json!(s));
        action = action_set_child(node.id, f);
    }
    let (cv, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:layout:child_v", ix, y, iw, "Child V",
        &[
            (AxisSizing::Fixed, "Fixed"),
            (AxisSizing::Hug, "Hug"),
            (AxisSizing::Fill, "Fill"),
        ],
        cl.sizing_v,
    );
    y = ny;
    if let Some(s) = cv {
        let mut f = Map::new();
        f.insert("sizingV".into(), json!(s));
        action = action_set_child(node.id, f);
    }

    // Resize constraints.
    let axis_opts = &[
        (ConstraintAxis::Min, "Min"),
        (ConstraintAxis::Max, "Max"),
        (ConstraintAxis::MinMax, "Str"),
        (ConstraintAxis::Center, "Ctr"),
        (ConstraintAxis::Scale, "Scl"),
    ];
    let (chc, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:layout:cons_h", ix, y, iw, "Constraint H",
        axis_opts, node.constraints.horizontal,
    );
    let (cvc, ny2) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:layout:cons_v", ix, ny, iw, "Constraint V",
        axis_opts, node.constraints.vertical,
    );
    y = ny2;
    if chc.is_some() || cvc.is_some() {
        action = action_set_constraints(node.id, chc, cvc);
    }

    (y + 4.0, action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_design::test_util::{add_root_node, exec_action, make_manifest};
    use anakot_vector::Corners;
    use anakot_core::SceneSelection;

    #[test]
    fn every_layout_panel_action_dispatches_cleanly() {
        let mut m = make_manifest();
        let frame = add_root_node(
            &mut m,
            "Frame",
            NodeKind::Frame {
                corners: Corners::default(),
            },
            400.0,
            240.0,
        );
        let a = m.scene.alloc_id();
        let mut na = anakot_core::VectorNode::new(a, "A", NodeKind::Rect { corners: Corners::default() });
        na.transform.width = 40.0;
        na.transform.height = 40.0;
        m.scene.insert_child(frame, na, None).unwrap();
        let b = m.scene.alloc_id();
        let mut nb = anakot_core::VectorNode::new(b, "B", NodeKind::Rect { corners: Corners::default() });
        nb.transform.x = 120.0;
        nb.transform.width = 40.0;
        nb.transform.height = 40.0;
        m.scene.insert_child(frame, nb, None).unwrap();
        let mut sel = SceneSelection::single(frame);

        exec_action(&mut m, &mut sel, action_enable(frame, LayoutMode::Horizontal));
        let mut props = Map::new();
        props.insert("mode".into(), json!(LayoutMode::Wrap));
        props.insert("gap".into(), json!(12.0));
        props.insert("mainAlign".into(), json!(MainAlign::SpaceBetween));
        props.insert("crossAlign".into(), json!(CrossAlign::Center));
        props.insert("strokesIncludedInLayout".into(), json!(true));
        exec_action(&mut m, &mut sel, action_set_props(frame, props));

        let mut cp = Map::new();
        cp.insert("sizingH".into(), json!(AxisSizing::Fill));
        cp.insert("absolute".into(), json!(true));
        exec_action(&mut m, &mut sel, action_set_child(a, cp));
        exec_action(&mut m, &mut sel, action_set_constraints(a, Some(ConstraintAxis::MinMax), Some(ConstraintAxis::Scale)));
        exec_action(&mut m, &mut sel, action_add_grid(frame, LayoutGridKind::Columns));
        exec_action(&mut m, &mut sel, action_align(&[a, b], "top"));
        exec_action(&mut m, &mut sel, action_distribute(&[a, b], "horizontal"));
        exec_action(&mut m, &mut sel, action_tidy(&[a, b]));
        exec_action(&mut m, &mut sel, action_disable(frame));
        assert!(m.scene.get(frame).unwrap().auto_layout.is_none());
        assert_eq!(m.scene.get(frame).unwrap().layout_grids.len(), 1);
    }
}
