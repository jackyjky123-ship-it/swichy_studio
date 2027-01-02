//! Shape geometry & CSG inspector panel (`shape.*`): 4 corner radii + link
//! toggle + style + smoothing, ellipse arc/ring, polygon sides, star
//! points/ratio, boolean op toolbar, Flatten, and Outline Stroke.

use crate::ui_design::{
    clamp_finite_f64, draw_card_header, draw_labeled_scrubber, draw_mode_pills,
    draw_pill_toggle_row, DesignPanelAction, DesignPanelState,
};
use anakot_core::{BoolOpKind, NodeKind, VectorNode, VectorNodeId};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::{draw_text_button, ButtonTone, HitMap, Icon, InputState, TextRenderer};
use anakot_vector::CornerStyle;
use serde_json::{json, Map};

pub fn action_set_corners_uniform(node_id: VectorNodeId, radius: f64) -> DesignPanelAction {
    DesignPanelAction::command(
        "shape.set_corners",
        json!({ "nodeId": node_id, "radius": clamp_finite_f64(radius, 0.0, 1e9, 0.0) }),
    )
}

pub fn action_set_corner_single(node_id: VectorNodeId, key: &str, radius: f64) -> DesignPanelAction {
    let mut map = Map::new();
    map.insert("nodeId".into(), json!(node_id));
    map.insert(key.into(), json!(clamp_finite_f64(radius, 0.0, 1e9, 0.0)));
    DesignPanelAction::command("shape.set_corners", serde_json::Value::Object(map))
}

pub fn action_set_corner_style(node_id: VectorNodeId, style: CornerStyle) -> DesignPanelAction {
    DesignPanelAction::command("shape.set_corners", json!({ "nodeId": node_id, "style": style }))
}

pub fn action_set_corner_smoothing(node_id: VectorNodeId, smoothing: f64) -> DesignPanelAction {
    DesignPanelAction::command(
        "shape.set_corners",
        json!({ "nodeId": node_id, "smoothing": clamp_finite_f64(smoothing, 0.0, 1.0, 0.0) }),
    )
}

pub fn action_set_ellipse_arc(
    node_id: VectorNodeId,
    arc_start_deg: Option<f64>,
    arc_sweep_deg: Option<f64>,
    inner_radius_ratio: Option<f64>,
) -> DesignPanelAction {
    let mut map = Map::new();
    map.insert("nodeId".into(), json!(node_id));
    if let Some(s) = arc_start_deg {
        map.insert("arcStartDeg".into(), json!(clamp_finite_f64(s, -36_000.0, 36_000.0, 0.0)));
    }
    if let Some(sw) = arc_sweep_deg {
        map.insert("arcSweepDeg".into(), json!(clamp_finite_f64(sw, 0.0, 360.0, 360.0)));
    }
    if let Some(ir) = inner_radius_ratio {
        map.insert("innerRadiusRatio".into(), json!(clamp_finite_f64(ir, 0.0, 0.99, 0.0)));
    }
    DesignPanelAction::command("shape.set_ellipse_arc", serde_json::Value::Object(map))
}

pub fn action_set_polygon_sides(node_id: VectorNodeId, sides: u32) -> DesignPanelAction {
    DesignPanelAction::command(
        "shape.set_polygon_sides",
        json!({ "nodeId": node_id, "sides": sides.clamp(3, 128) }),
    )
}

pub fn action_set_star(
    node_id: VectorNodeId,
    points: Option<u32>,
    inner_radius_ratio: Option<f64>,
) -> DesignPanelAction {
    let mut map = Map::new();
    map.insert("nodeId".into(), json!(node_id));
    if let Some(p) = points {
        map.insert("points".into(), json!(p.clamp(3, 128)));
    }
    if let Some(ir) = inner_radius_ratio {
        map.insert("innerRadiusRatio".into(), json!(clamp_finite_f64(ir, 0.01, 0.99, 0.45)));
    }
    DesignPanelAction::command("shape.set_star", serde_json::Value::Object(map))
}

pub fn action_boolean(node_ids: &[VectorNodeId], op: BoolOpKind) -> DesignPanelAction {
    DesignPanelAction::command("shape.boolean", json!({ "nodeIds": node_ids, "op": op }))
}

pub fn action_flatten(node_id: VectorNodeId) -> DesignPanelAction {
    DesignPanelAction::command("shape.flatten", json!({ "nodeId": node_id }))
}

pub fn action_outline_stroke(node_id: VectorNodeId) -> DesignPanelAction {
    DesignPanelAction::command("shape.outline_stroke", json!({ "nodeId": node_id }))
}

/// Render the Shape Geometry & CSG panel, returning `(next_y, emitted_action)`.
#[allow(clippy::too_many_arguments)]
pub fn render_shape_panel(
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

    y = draw_card_header(ui, text, x, y, w, Icon::Shapes, "Shape");

    match &node.kind {
        NodeKind::Frame { corners }
        | NodeKind::Rect { corners }
        | NodeKind::Polygon { corners, .. }
        | NodeKind::Star { corners, .. }
        | NodeKind::ParametricShape { corners, .. } => {
            let (lnk, ny) = draw_pill_toggle_row(
                ui, text, hits, input, in_scroll, "design:shape:link",
                ix, y, iw, "Link Corner Radii", ui_state.corners_linked,
            );
            y = ny;
            if let Some(v) = lnk {
                ui_state.corners_linked = v;
            }
            if ui_state.corners_linked {
                let (nr, ny) = draw_labeled_scrubber(
                    ui, text, hits, input, ui_state, in_scroll, "design:shape:radius",
                    ix, y, iw, "Radius", &format!("{:.1}px", corners.radii.tl),
                    corners.radii.tl, 0.0, 200.0,
                );
                y = ny;
                if let Some(r) = nr {
                    action = action_set_corners_uniform(node.id, r);
                }
            } else {
                for (key, lbl, val) in [
                    ("tl", "Top Left", corners.radii.tl),
                    ("tr", "Top Right", corners.radii.tr),
                    ("br", "Bottom Right", corners.radii.br),
                    ("bl", "Bottom Left", corners.radii.bl),
                ] {
                    let (nr, ny) = draw_labeled_scrubber(
                        ui, text, hits, input, ui_state, in_scroll,
                        &format!("design:shape:r:{key}"),
                        ix, y, iw, lbl, &format!("{val:.1}px"), val, 0.0, 200.0,
                    );
                    y = ny;
                    if let Some(r) = nr {
                        action = action_set_corner_single(node.id, key, r);
                    }
                }
            }
            let (st, ny) = draw_mode_pills(
                ui, text, hits, input, in_scroll, "design:shape:corner_style", ix, y, iw, "Corner Style",
                &[
                    (CornerStyle::Round, "Round"),
                    (CornerStyle::Chamfer, "Chamf"),
                    (CornerStyle::Concave, "Conc"),
                    (CornerStyle::Notch, "Notch"),
                ],
                corners.style,
            );
            y = ny;
            if let Some(s) = st {
                action = action_set_corner_style(node.id, s);
            }
            let (sm, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:shape:smoothing",
                ix, y, iw, "Smoothing", &format!("{:.0}%", corners.smoothing * 100.0),
                corners.smoothing, 0.0, 1.0,
            );
            y = ny;
            if let Some(s) = sm {
                action = action_set_corner_smoothing(node.id, s);
            }
        }
        _ => {}
    }

    match node.kind {
        NodeKind::Ellipse {
            arc_start_deg,
            arc_sweep_deg,
            inner_radius_ratio,
        } => {
            let (st, ny1) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:shape:arc_start",
                ix, y, iw, "Arc Start", &format!("{arc_start_deg:.0}°"), arc_start_deg, 0.0, 360.0,
            );
            let (sw, ny2) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:shape:arc_sweep",
                ix, ny1, iw, "Arc Sweep", &format!("{arc_sweep_deg:.0}°"), arc_sweep_deg, 0.0, 360.0,
            );
            let (ir, ny3) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:shape:inner_ratio",
                ix, ny2, iw, "Inner Ratio", &format!("{:.0}%", inner_radius_ratio * 100.0), inner_radius_ratio, 0.0, 0.99,
            );
            y = ny3;
            if st.is_some() || sw.is_some() || ir.is_some() {
                action = action_set_ellipse_arc(node.id, st, sw, ir);
            }
        }
        NodeKind::Polygon { sides, .. } => {
            let (ns, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:shape:poly_sides",
                ix, y, iw, "Sides", &format!("{sides}"), f64::from(sides), 3.0, 32.0,
            );
            y = ny;
            if let Some(s) = ns {
                action = action_set_polygon_sides(node.id, s.round().clamp(3.0, 128.0) as u32);
            }
        }
        NodeKind::Star {
            points,
            inner_radius_ratio,
            ..
        } => {
            let (np, ny1) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:shape:star_pts",
                ix, y, iw, "Points", &format!("{points}"), f64::from(points), 3.0, 32.0,
            );
            let (ir, ny2) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:shape:star_ratio",
                ix, ny1, iw, "Inner Ratio", &format!("{:.0}%", inner_radius_ratio * 100.0), inner_radius_ratio, 0.01, 0.99,
            );
            y = ny2;
            if np.is_some() || ir.is_some() {
                action = action_set_star(
                    node.id,
                    np.map(|p| p.round().clamp(3.0, 128.0) as u32),
                    ir,
                );
            }
        }
        _ => {}
    }

    // Boolean op toolbar (enabled when 2+ nodes selected).
    if selected_ids.len() >= 2 {
        let (bo, ny) = draw_mode_pills(
            ui, text, hits, input, in_scroll, "design:shape:bool", ix, y, iw, "Boolean",
            &[
                (BoolOpKind::Union, "Union"),
                (BoolOpKind::Subtract, "Sub"),
                (BoolOpKind::Intersect, "Int"),
                (BoolOpKind::Exclude, "Xor"),
            ],
            BoolOpKind::Union,
        );
        y = ny;
        if let Some(op) = bo {
            action = action_boolean(selected_ids, op);
        }
    }

    // Flatten & Outline Stroke buttons.
    let half = (iw - 4.0) * 0.5;
    if draw_text_button(
        ui, text, hits, input, "design:shape:flatten",
        UiRect::new(ix, y, half, 24.0), "Flatten", None, ButtonTone::Filled, 5.0, 8,
    ).clicked && in_scroll {
        action = action_flatten(node.id);
    }
    if draw_text_button(
        ui, text, hits, input, "design:shape:outline_stroke",
        UiRect::new(ix + half + 4.0, y, half, 24.0), "Outline", None, ButtonTone::Filled, 5.0, 8,
    ).clicked && in_scroll {
        action = action_outline_stroke(node.id);
    }

    (y + 28.0, action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_design::test_util::{add_root_node, exec_action, make_manifest};
    use anakot_core::SceneSelection;
    use anakot_vector::{Color, Corners, Paint};

    #[test]
    fn every_shape_panel_action_dispatches_cleanly() {
        let mut m = make_manifest();
        let rect = add_root_node(&mut m, "R", NodeKind::Rect { corners: Corners::default() }, 120.0, 80.0);
        let ellipse = add_root_node(
            &mut m,
            "E",
            NodeKind::Ellipse {
                arc_start_deg: 0.0,
                arc_sweep_deg: 360.0,
                inner_radius_ratio: 0.0,
            },
            100.0,
            100.0,
        );
        let poly = add_root_node(
            &mut m,
            "P",
            NodeKind::Polygon {
                sides: 6,
                corners: Corners::default(),
            },
            80.0,
            80.0,
        );
        let star = add_root_node(
            &mut m,
            "S",
            NodeKind::Star {
                points: 5,
                inner_radius_ratio: 0.45,
                corners: Corners::default(),
            },
            80.0,
            80.0,
        );
        let mut sel = SceneSelection::single(rect);

        exec_action(&mut m, &mut sel, action_set_corners_uniform(rect, 10.0));
        exec_action(&mut m, &mut sel, action_set_corner_single(rect, "tl", 20.0));
        exec_action(&mut m, &mut sel, action_set_corner_style(rect, CornerStyle::Notch));
        exec_action(&mut m, &mut sel, action_set_corner_smoothing(rect, 0.6));
        exec_action(&mut m, &mut sel, action_set_ellipse_arc(ellipse, Some(45.0), Some(270.0), Some(0.5)));
        exec_action(&mut m, &mut sel, action_set_polygon_sides(poly, 8));
        exec_action(&mut m, &mut sel, action_set_star(star, Some(7), Some(0.35)));

        // Boolean union + flatten.
        exec_action(&mut m, &mut sel, action_boolean(&[rect, ellipse], BoolOpKind::Union));
        let bool_id = sel.node_ids[0];
        exec_action(&mut m, &mut sel, action_flatten(bool_id));
        assert!(matches!(m.scene.get(bool_id).unwrap().kind, NodeKind::Vector { .. }));

        // Outline stroke on polygon.
        m.scene.get_mut(poly).unwrap().strokes = vec![Paint::solid(Color::WHITE)];
        m.scene.get_mut(poly).unwrap().stroke.weight = 4.0;
        exec_action(&mut m, &mut sel, action_outline_stroke(poly));
        assert!(matches!(m.scene.get(poly).unwrap().kind, NodeKind::Vector { .. }));
    }
}
