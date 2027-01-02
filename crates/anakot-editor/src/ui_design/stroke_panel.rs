//! Stroke geometry inspector panel (`stroke.set_props`): weight, per-side toggle,
//! align, all 8 caps/arrowheads, joins/miter limit, dashes/offset, width presets,
//! and dynamic wobble.

use crate::ui_design::{
    clamp_finite_f64, draw_card_header, draw_labeled_scrubber, draw_mode_pills,
    draw_pill_toggle_row, DesignPanelAction, DesignPanelState,
};
use anakot_core::{VectorNode, VectorNodeId};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::{HitMap, Icon, InputState, TextRenderer};
use anakot_vector::{
    DynamicStroke, PerSideWeight, StrokeAlign, StrokeCap, StrokeJoin, WidthProfile, WidthStop,
};
use serde_json::json;

/// Built-in variable-width stroke presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidthPreset {
    Uniform,
    TaperEnd,
    TaperBoth,
    Pinch,
}

impl WidthPreset {
    pub fn to_profile(self) -> Option<WidthProfile> {
        match self {
            Self::Uniform => None,
            Self::TaperEnd => Some(WidthProfile {
                stops: vec![
                    WidthStop { t: 0.0, width_ratio: 1.0 },
                    WidthStop { t: 1.0, width_ratio: 0.05 },
                ],
            }),
            Self::TaperBoth => Some(WidthProfile {
                stops: vec![
                    WidthStop { t: 0.0, width_ratio: 0.05 },
                    WidthStop { t: 0.5, width_ratio: 1.0 },
                    WidthStop { t: 1.0, width_ratio: 0.05 },
                ],
            }),
            Self::Pinch => Some(WidthProfile {
                stops: vec![
                    WidthStop { t: 0.0, width_ratio: 1.0 },
                    WidthStop { t: 0.5, width_ratio: 0.3 },
                    WidthStop { t: 1.0, width_ratio: 1.0 },
                ],
            }),
        }
    }
}

pub const ALL_STROKE_CAPS: &[StrokeCap] = &[
    StrokeCap::None,
    StrokeCap::Round,
    StrokeCap::Square,
    StrokeCap::ArrowLines,
    StrokeCap::ArrowEquilateral,
    StrokeCap::ArrowTriangle,
    StrokeCap::Diamond,
    StrokeCap::Circle,
];

fn cap_label(cap: StrokeCap) -> &'static str {
    match cap {
        StrokeCap::None => "None",
        StrokeCap::Round => "Rnd",
        StrokeCap::Square => "Sq",
        StrokeCap::ArrowLines => "ArrL",
        StrokeCap::ArrowEquilateral => "ArrE",
        StrokeCap::ArrowTriangle => "ArrT",
        StrokeCap::Diamond => "Dia",
        StrokeCap::Circle => "Cir",
    }
}

pub fn action_set_weight(node_id: VectorNodeId, weight: f64) -> DesignPanelAction {
    DesignPanelAction::command(
        "stroke.set_props",
        json!({ "nodeId": node_id, "weight": clamp_finite_f64(weight, 0.0, 1024.0, 1.0) }),
    )
}

pub fn action_set_per_side(node_id: VectorNodeId, per_side: Option<PerSideWeight>) -> DesignPanelAction {
    let val = per_side.map(|mut ps| {
        ps.sanitize();
        ps
    });
    DesignPanelAction::command("stroke.set_props", json!({ "nodeId": node_id, "perSide": val }))
}

pub fn action_set_align(node_id: VectorNodeId, align: StrokeAlign) -> DesignPanelAction {
    DesignPanelAction::command("stroke.set_props", json!({ "nodeId": node_id, "align": align }))
}

pub fn action_set_caps(
    node_id: VectorNodeId,
    start_cap: Option<StrokeCap>,
    end_cap: Option<StrokeCap>,
) -> DesignPanelAction {
    let mut map = serde_json::Map::new();
    map.insert("nodeId".into(), json!(node_id));
    if let Some(s) = start_cap {
        map.insert("startCap".into(), json!(s));
    }
    if let Some(e) = end_cap {
        map.insert("endCap".into(), json!(e));
    }
    DesignPanelAction::command("stroke.set_props", serde_json::Value::Object(map))
}

pub fn action_set_join(node_id: VectorNodeId, join: StrokeJoin) -> DesignPanelAction {
    DesignPanelAction::command("stroke.set_props", json!({ "nodeId": node_id, "join": join }))
}

pub fn action_set_miter_limit(node_id: VectorNodeId, miter_limit: f64) -> DesignPanelAction {
    DesignPanelAction::command(
        "stroke.set_props",
        json!({ "nodeId": node_id, "miterLimit": clamp_finite_f64(miter_limit, 1.0, 100.0, 4.0) }),
    )
}

pub fn action_set_dashes(
    node_id: VectorNodeId,
    dashes: Vec<f64>,
    dash_offset: f64,
) -> DesignPanelAction {
    let clean: Vec<f64> = dashes
        .into_iter()
        .map(|d| clamp_finite_f64(d, 0.0, 10_000.0, 0.0))
        .collect();
    DesignPanelAction::command(
        "stroke.set_props",
        json!({
            "nodeId": node_id,
            "dashes": clean,
            "dashOffset": clamp_finite_f64(dash_offset, -10_000.0, 10_000.0, 0.0)
        }),
    )
}

pub fn action_set_width_preset(node_id: VectorNodeId, preset: WidthPreset) -> DesignPanelAction {
    DesignPanelAction::command(
        "stroke.set_props",
        json!({ "nodeId": node_id, "widthProfile": preset.to_profile() }),
    )
}

pub fn action_set_dynamic_stroke(
    node_id: VectorNodeId,
    dynamic: Option<DynamicStroke>,
) -> DesignPanelAction {
    let clean = dynamic.map(|mut d| {
        d.sanitize();
        d
    });
    DesignPanelAction::command(
        "stroke.set_props",
        json!({ "nodeId": node_id, "dynamicStroke": clean }),
    )
}

/// Render the Stroke Geometry panel, returning `(next_y, emitted_action)`.
#[allow(clippy::too_many_arguments)]
pub fn render_stroke_panel(
    node: &VectorNode,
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
    let st = &node.stroke;

    y = draw_card_header(ui, text, x, y, w, Icon::Sliders, "Stroke");

    let (wt, ny) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:stroke:weight",
        ix, y, iw, "Weight", &format!("{:.1}px", st.weight), st.weight, 0.0, 128.0,
    );
    y = ny;
    if let Some(v) = wt {
        action = action_set_weight(node.id, v);
    }

    let per_side_on = st.per_side.is_some();
    let (ps_tog, ny) = draw_pill_toggle_row(
        ui, text, hits, input, in_scroll, "design:stroke:per_side_tog",
        ix, y, iw, "Per-Side Weights", per_side_on,
    );
    y = ny;
    if let Some(enable) = ps_tog {
        ui_state.per_side_stroke_open = enable;
        action = if enable {
            let w0 = st.weight;
            action_set_per_side(
                node.id,
                Some(PerSideWeight {
                    top: w0,
                    right: w0,
                    bottom: w0,
                    left: w0,
                }),
            )
        } else {
            action_set_per_side(node.id, None)
        };
    }

    if let Some(mut ps) = st.per_side {
        let mut changed = false;
        for (idx, (lbl, side)) in [
            ("Top", &mut ps.top),
            ("Right", &mut ps.right),
            ("Bottom", &mut ps.bottom),
            ("Left", &mut ps.left),
        ]
        .into_iter()
        .enumerate()
        {
            let (nv, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, &format!("design:stroke:ps:{idx}"),
                ix, y, iw, lbl, &format!("{:.1}px", *side), *side, 0.0, 128.0,
            );
            y = ny;
            if let Some(v) = nv {
                *side = v;
                changed = true;
            }
        }
        if changed {
            action = action_set_per_side(node.id, Some(ps));
        }
    }

    let (al, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:stroke:align", ix, y, iw, "Align",
        &[
            (StrokeAlign::Inside, "Inside"),
            (StrokeAlign::Center, "Center"),
            (StrokeAlign::Outside, "Outside"),
        ],
        st.align,
    );
    y = ny;
    if let Some(a) = al {
        action = action_set_align(node.id, a);
    }

    let cap_opts: Vec<(StrokeCap, &str)> = ALL_STROKE_CAPS.iter().map(|&c| (c, cap_label(c))).collect();
    let (sc, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:stroke:start_cap", ix, y, iw, "Start Cap",
        &cap_opts[..4], st.start_cap,
    );
    let (sc2, ny2) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:stroke:start_cap2", ix, ny, iw, "",
        &cap_opts[4..], st.start_cap,
    );
    y = ny2;
    if let Some(c) = sc.or(sc2) {
        action = action_set_caps(node.id, Some(c), None);
    }

    let (ec, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:stroke:end_cap", ix, y, iw, "End Cap",
        &cap_opts[..4], st.end_cap,
    );
    let (ec2, ny2) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:stroke:end_cap2", ix, ny, iw, "",
        &cap_opts[4..], st.end_cap,
    );
    y = ny2;
    if let Some(c) = ec.or(ec2) {
        action = action_set_caps(node.id, None, Some(c));
    }

    let (jn, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:stroke:join", ix, y, iw, "Join",
        &[
            (StrokeJoin::Miter, "Miter"),
            (StrokeJoin::Bevel, "Bevel"),
            (StrokeJoin::Round, "Round"),
        ],
        st.join,
    );
    y = ny;
    if let Some(j) = jn {
        action = action_set_join(node.id, j);
    }

    if st.join == StrokeJoin::Miter {
        let (ml, ny) = draw_labeled_scrubber(
            ui, text, hits, input, ui_state, in_scroll, "design:stroke:miter",
            ix, y, iw, "Miter Limit", &format!("{:.1}", st.miter_limit), st.miter_limit, 1.0, 20.0,
        );
        y = ny;
        if let Some(v) = ml {
            action = action_set_miter_limit(node.id, v);
        }
    }

    let dash = st.dashes.first().copied().unwrap_or(0.0);
    let gap = st.dashes.get(1).copied().unwrap_or(dash);
    let (nd, ny1) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:stroke:dash",
        ix, y, iw, "Dash", &format!("{dash:.0}px"), dash, 0.0, 128.0,
    );
    let (ng, ny2) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:stroke:gap",
        ix, ny1, iw, "Gap", &format!("{gap:.0}px"), gap, 0.0, 128.0,
    );
    let (noff, ny3) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:stroke:dash_offset",
        ix, ny2, iw, "Dash Offset", &format!("{:.0}px", st.dash_offset), st.dash_offset, -128.0, 128.0,
    );
    y = ny3;
    if nd.is_some() || ng.is_some() || noff.is_some() {
        let d_val = nd.unwrap_or(dash);
        let g_val = ng.unwrap_or(gap);
        let dashes = if d_val <= 0.0 && g_val <= 0.0 {
            Vec::new()
        } else {
            vec![d_val, g_val]
        };
        action = action_set_dashes(node.id, dashes, noff.unwrap_or(st.dash_offset));
    }

    let cur_preset = match st.width_profile.as_ref().map(|p| p.stops.len()).unwrap_or(0) {
        0 => WidthPreset::Uniform,
        2 => WidthPreset::TaperEnd,
        _ => WidthPreset::TaperBoth,
    };
    let (wp, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:stroke:width_preset", ix, y, iw, "Width Profile",
        &[
            (WidthPreset::Uniform, "Flat"),
            (WidthPreset::TaperEnd, "End"),
            (WidthPreset::TaperBoth, "Both"),
            (WidthPreset::Pinch, "Pinch"),
        ],
        cur_preset,
    );
    y = ny;
    if let Some(p) = wp {
        action = action_set_width_preset(node.id, p);
    }

    let dyn_on = st.dynamic_stroke.is_some();
    let (dyn_tog, ny) = draw_pill_toggle_row(
        ui, text, hits, input, in_scroll, "design:stroke:dyn_tog",
        ix, y, iw, "Dynamic Wobble", dyn_on,
    );
    y = ny;
    if let Some(enable) = dyn_tog {
        action = action_set_dynamic_stroke(
            node.id,
            if enable {
                Some(DynamicStroke {
                    frequency: 0.4,
                    amplitude: 3.0,
                    seed: 1,
                })
            } else {
                None
            },
        );
    }
    if let Some(mut dyn_st) = st.dynamic_stroke {
        let (nf, ny1) = draw_labeled_scrubber(
            ui, text, hits, input, ui_state, in_scroll, "design:stroke:dyn_freq",
            ix, y, iw, "Frequency", &format!("{:.2}", dyn_st.frequency), dyn_st.frequency, 0.0, 20.0,
        );
        let (na, ny2) = draw_labeled_scrubber(
            ui, text, hits, input, ui_state, in_scroll, "design:stroke:dyn_amp",
            ix, ny1, iw, "Amplitude", &format!("{:.1}px", dyn_st.amplitude), dyn_st.amplitude, 0.0, 64.0,
        );
        y = ny2;
        if nf.is_some() || na.is_some() {
            if let Some(f) = nf {
                dyn_st.frequency = f;
            }
            if let Some(a) = na {
                dyn_st.amplitude = a;
            }
            action = action_set_dynamic_stroke(node.id, Some(dyn_st));
        }
    }

    (y + 4.0, action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_design::test_util::{add_root_node, exec_action, make_manifest};
    use anakot_core::{NodeKind, SceneSelection};
    use anakot_vector::Corners;

    #[test]
    fn every_stroke_panel_action_dispatches_cleanly() {
        let mut m = make_manifest();
        let id = add_root_node(
            &mut m,
            "Box",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            100.0,
            60.0,
        );
        let mut sel = SceneSelection::single(id);

        exec_action(&mut m, &mut sel, action_set_weight(id, 4.5));
        exec_action(
            &mut m,
            &mut sel,
            action_set_per_side(
                id,
                Some(PerSideWeight {
                    top: 1.0,
                    right: 2.0,
                    bottom: 3.0,
                    left: 4.0,
                }),
            ),
        );
        assert!(m.scene.get(id).unwrap().stroke.per_side.is_some());
        exec_action(&mut m, &mut sel, action_set_per_side(id, None));
        assert!(m.scene.get(id).unwrap().stroke.per_side.is_none());

        for align in [StrokeAlign::Inside, StrokeAlign::Center, StrokeAlign::Outside] {
            exec_action(&mut m, &mut sel, action_set_align(id, align));
        }
        for &cap in ALL_STROKE_CAPS {
            exec_action(&mut m, &mut sel, action_set_caps(id, Some(cap), Some(cap)));
        }
        for join in [StrokeJoin::Miter, StrokeJoin::Bevel, StrokeJoin::Round] {
            exec_action(&mut m, &mut sel, action_set_join(id, join));
        }
        exec_action(&mut m, &mut sel, action_set_miter_limit(id, 8.0));
        exec_action(&mut m, &mut sel, action_set_dashes(id, vec![6.0, 3.0], 1.5));
        for preset in [
            WidthPreset::TaperEnd,
            WidthPreset::TaperBoth,
            WidthPreset::Pinch,
            WidthPreset::Uniform,
        ] {
            exec_action(&mut m, &mut sel, action_set_width_preset(id, preset));
        }
        exec_action(
            &mut m,
            &mut sel,
            action_set_dynamic_stroke(
                id,
                Some(DynamicStroke {
                    frequency: 0.5,
                    amplitude: 4.0,
                    seed: 7,
                }),
            ),
        );
        exec_action(&mut m, &mut sel, action_set_dynamic_stroke(id, None));
        assert!(m.scene.get(id).unwrap().stroke.dynamic_stroke.is_none());
    }
}
