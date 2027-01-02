//! Ordered 8-effect stack inspector panel (`effect.*`): add from all 8 types,
//! toggle visibility, reorder, remove, blend modes, and type-specific parameters.

use crate::ui_design::{
    all_blend_modes, blend_mode_label, clamp_finite_f32, clamp_finite_f64, draw_card_header,
    draw_labeled_scrubber, draw_mode_pills, draw_pill_toggle_row, draw_swatch_strip,
    DesignPanelAction, DesignPanelState,
};
use anakot_core::{VectorNode, VectorNodeId};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::{
    draw_icon_button, draw_text_button, theme, ButtonTone, HitMap, Icon, InputState, TextRenderer,
    TextStyle,
};
use anakot_vector::{BlurGradient, Color, EffectKind, VectorBlendMode};
use serde_json::json;
use std::collections::BTreeMap;

/// Menu tag for creating any of the 8 effect types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectTypeTag {
    DropShadow,
    InnerShadow,
    LayerBlur,
    BackgroundBlur,
    Noise,
    Texture,
    Glass,
    Shader,
}

impl EffectTypeTag {
    pub const ALL: &'static [Self] = &[
        Self::DropShadow,
        Self::InnerShadow,
        Self::LayerBlur,
        Self::BackgroundBlur,
        Self::Noise,
        Self::Texture,
        Self::Glass,
        Self::Shader,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DropShadow => "Drop",
            Self::InnerShadow => "Inner",
            Self::LayerBlur => "LBlur",
            Self::BackgroundBlur => "BBlur",
            Self::Noise => "Noise",
            Self::Texture => "Tex",
            Self::Glass => "Glass",
            Self::Shader => "Shader",
        }
    }

    pub fn default_kind(self) -> EffectKind {
        match self {
            Self::DropShadow => EffectKind::DropShadow {
                color: Color::from_rgba_f32(0.0, 0.0, 0.0, 0.45),
                offset_x: 0.0,
                offset_y: 8.0,
                blur: 16.0,
                spread: 0.0,
                show_behind_transparent: false,
            },
            Self::InnerShadow => EffectKind::InnerShadow {
                color: Color::from_rgba_f32(0.0, 0.0, 0.0, 0.4),
                offset_x: 0.0,
                offset_y: 4.0,
                blur: 8.0,
                spread: 0.0,
            },
            Self::LayerBlur => EffectKind::LayerBlur {
                radius: 12.0,
                progressive: None,
            },
            Self::BackgroundBlur => EffectKind::BackgroundBlur {
                radius: 16.0,
                progressive: None,
            },
            Self::Noise => EffectKind::Noise {
                intensity: 0.25,
                scale: 1.0,
                monochrome: true,
                seed: 1,
            },
            Self::Texture => EffectKind::Texture {
                strength: 0.3,
                scale: 1.5,
                angle_deg: 0.0,
                seed: 1,
            },
            Self::Glass => EffectKind::Glass {
                refraction: 0.4,
                dispersion: 0.15,
                depth: 0.5,
                frost: 0.35,
                specular: 0.6,
            },
            Self::Shader => EffectKind::Shader {
                shader_id: "stripes".into(),
                params: BTreeMap::from([("scale".into(), 12.0), ("intensity".into(), 0.5)]),
            },
        }
    }
}

fn effect_title(kind: &EffectKind) -> &'static str {
    match kind {
        EffectKind::DropShadow { .. } => "Drop Shadow",
        EffectKind::InnerShadow { .. } => "Inner Shadow",
        EffectKind::LayerBlur { .. } => "Layer Blur",
        EffectKind::BackgroundBlur { .. } => "Background Blur",
        EffectKind::Noise { .. } => "Noise",
        EffectKind::Texture { .. } => "Texture",
        EffectKind::Glass { .. } => "Glass",
        EffectKind::Shader { .. } => "Shader",
    }
}

pub fn action_add_effect(node_id: VectorNodeId, tag: EffectTypeTag) -> DesignPanelAction {
    DesignPanelAction::command(
        "effect.add",
        json!({ "nodeId": node_id, "kind": tag.default_kind() }),
    )
}

pub fn action_toggle_effect(node_id: VectorNodeId, index: usize, visible: bool) -> DesignPanelAction {
    DesignPanelAction::command(
        "effect.toggle",
        json!({ "nodeId": node_id, "index": index, "visible": visible }),
    )
}

pub fn action_reorder_effect(
    node_id: VectorNodeId,
    from_index: usize,
    to_index: usize,
) -> DesignPanelAction {
    DesignPanelAction::command(
        "effect.reorder",
        json!({ "nodeId": node_id, "fromIndex": from_index, "toIndex": to_index }),
    )
}

pub fn action_remove_effect(node_id: VectorNodeId, index: usize) -> DesignPanelAction {
    DesignPanelAction::command("effect.remove", json!({ "nodeId": node_id, "index": index }))
}

pub fn action_update_effect_kind(
    node_id: VectorNodeId,
    index: usize,
    mut kind: EffectKind,
) -> DesignPanelAction {
    kind.sanitize();
    DesignPanelAction::command(
        "effect.update",
        json!({ "nodeId": node_id, "index": index, "kind": kind }),
    )
}

pub fn action_update_effect_blend(
    node_id: VectorNodeId,
    index: usize,
    blend: VectorBlendMode,
) -> DesignPanelAction {
    DesignPanelAction::command(
        "effect.update",
        json!({ "nodeId": node_id, "index": index, "blend": blend }),
    )
}

/// Render the ordered Effects stack panel, returning `(next_y, emitted_action)`.
#[allow(clippy::too_many_arguments)]
pub fn render_effects_panel(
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
    let pal = theme::active_theme();

    y = draw_card_header(ui, text, x, y, w, Icon::Sparkles, "Effects");

    // Add effect palette (2 rows of 4 for all 8 effect types).
    let opts: Vec<(EffectTypeTag, &str)> =
        EffectTypeTag::ALL.iter().map(|&t| (t, t.label())).collect();
    let (add1, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:fx:add1", ix, y, iw, "Add Effect",
        &opts[..4], EffectTypeTag::DropShadow,
    );
    let (add2, ny2) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:fx:add2", ix, ny, iw, "",
        &opts[4..], EffectTypeTag::Noise,
    );
    y = ny2;
    if let Some(tag) = add1.or(add2) {
        action = action_add_effect(node.id, tag);
    }

    if !node.effects.is_empty() && ui_state.active_effect_index >= node.effects.len() {
        ui_state.active_effect_index = node.effects.len() - 1;
    }

    for (idx, eff) in node.effects.iter().enumerate() {
        let row_r = UiRect::new(ix, y, iw, 24.0);
        ui.push_rounded_rect(
            row_r,
            if idx == ui_state.active_effect_index {
                pal.bg_active_control
            } else {
                pal.bg_input
            },
            5.0,
            pal.border_subtle,
            1.0,
        );
        hits.register(format!("design:fx:row:{idx}"), row_r, 7);
        if in_scroll && row_r.contains(input.mouse_pos[0], input.mouse_pos[1]) && input.mouse_pressed
        {
            ui_state.active_effect_index = idx;
        }
        text.draw_label(
            ui,
            UiRect::new(ix + 6.0, y, (iw - 94.0).max(24.0), 24.0),
            effect_title(&eff.kind),
            TextStyle::ui(10.0, pal.text_primary),
        );

        let mut bx = ix + iw - 22.0;
        if draw_icon_button(
            ui, text, hits, input, &format!("design:fx:del:{idx}"),
            UiRect::new(bx, y + 2.0, 20.0, 20.0), Icon::Trash, ButtonTone::Subtle, 8,
        ).clicked && in_scroll {
            action = action_remove_effect(node.id, idx);
        }
        bx -= 22.0;
        if draw_icon_button(
            ui, text, hits, input, &format!("design:fx:vis:{idx}"),
            UiRect::new(bx, y + 2.0, 20.0, 20.0),
            if eff.visible { Icon::Eye } else { Icon::EyeOff }, ButtonTone::Subtle, 8,
        ).clicked && in_scroll {
            action = action_toggle_effect(node.id, idx, !eff.visible);
        }
        if node.effects.len() > 1 {
            bx -= 22.0;
            if draw_icon_button(
                ui, text, hits, input, &format!("design:fx:up:{idx}"),
                UiRect::new(bx, y + 2.0, 20.0, 20.0), Icon::ArrowUp, ButtonTone::Subtle, 8,
            ).clicked && in_scroll && idx > 0 {
                action = action_reorder_effect(node.id, idx, idx - 1);
            }
            bx -= 22.0;
            if draw_icon_button(
                ui, text, hits, input, &format!("design:fx:down:{idx}"),
                UiRect::new(bx, y + 2.0, 20.0, 20.0), Icon::ArrowDown, ButtonTone::Subtle, 8,
            ).clicked && in_scroll && idx + 1 < node.effects.len() {
                action = action_reorder_effect(node.id, idx, idx + 1);
            }
        }
        y += 28.0;
    }

    let Some(eff) = node.effects.get(ui_state.active_effect_index) else {
        return (y + 4.0, action);
    };
    let e_idx = ui_state.active_effect_index;

    let modes = all_blend_modes();
    let cur_m = modes.iter().position(|&m| m == eff.blend).unwrap_or(1);
    text.draw_label(
        ui,
        UiRect::new(ix, y, (iw - 96.0).max(32.0), 22.0),
        &format!("Blend: {}", blend_mode_label(eff.blend)),
        TextStyle::ui(10.5, pal.text_secondary),
    );
    if draw_text_button(
        ui, text, hits, input, "design:fx:blend_prev",
        UiRect::new(ix + iw - 92.0, y, 44.0, 22.0), "Prev", None, ButtonTone::Filled, 5.0, 8,
    ).clicked && in_scroll {
        action = action_update_effect_blend(node.id, e_idx, modes[(cur_m + modes.len() - 1) % modes.len()]);
    }
    if draw_text_button(
        ui, text, hits, input, "design:fx:blend_next",
        UiRect::new(ix + iw - 44.0, y, 44.0, 22.0), "Next", None, ButtonTone::Filled, 5.0, 8,
    ).clicked && in_scroll {
        action = action_update_effect_blend(node.id, e_idx, modes[(cur_m + 1) % modes.len()]);
    }
    y += 27.0;

    let mut next_kind = eff.kind.clone();
    let mut dirty = false;

    match &mut next_kind {
        EffectKind::DropShadow {
            color, offset_x, offset_y, blur, spread, show_behind_transparent,
        } => {
            let (co, ny) = draw_swatch_strip(ui, hits, input, in_scroll, "design:fx:ds_col", ix, y, iw, *color);
            y = ny;
            if let Some(c) = co { *color = c; dirty = true; }
            for (k, lbl, val, lo, hi) in [
                ("ox", "Offset X", offset_x, -100.0, 100.0),
                ("oy", "Offset Y", offset_y, -100.0, 100.0),
                ("bl", "Blur", blur, 0.0, 128.0),
                ("sp", "Spread", spread, -64.0, 64.0),
            ] {
                let (nv, ny) = draw_labeled_scrubber(
                    ui, text, hits, input, ui_state, in_scroll, &format!("design:fx:ds:{k}"),
                    ix, y, iw, lbl, &format!("{:.1}px", *val), *val, lo, hi,
                );
                y = ny;
                if let Some(v) = nv { *val = clamp_finite_f64(v, lo, hi, *val); dirty = true; }
            }
            let (sb, ny) = draw_pill_toggle_row(
                ui, text, hits, input, in_scroll, "design:fx:ds:behind",
                ix, y, iw, "Show Behind Transp.", *show_behind_transparent,
            );
            y = ny;
            if let Some(b) = sb { *show_behind_transparent = b; dirty = true; }
        }
        EffectKind::InnerShadow { color, offset_x, offset_y, blur, spread } => {
            let (co, ny) = draw_swatch_strip(ui, hits, input, in_scroll, "design:fx:is_col", ix, y, iw, *color);
            y = ny;
            if let Some(c) = co { *color = c; dirty = true; }
            for (k, lbl, val, lo, hi) in [
                ("ox", "Offset X", offset_x, -100.0, 100.0),
                ("oy", "Offset Y", offset_y, -100.0, 100.0),
                ("bl", "Blur", blur, 0.0, 128.0),
                ("sp", "Spread", spread, -64.0, 64.0),
            ] {
                let (nv, ny) = draw_labeled_scrubber(
                    ui, text, hits, input, ui_state, in_scroll, &format!("design:fx:is:{k}"),
                    ix, y, iw, lbl, &format!("{:.1}px", *val), *val, lo, hi,
                );
                y = ny;
                if let Some(v) = nv { *val = clamp_finite_f64(v, lo, hi, *val); dirty = true; }
            }
        }
        EffectKind::LayerBlur { radius, progressive }
        | EffectKind::BackgroundBlur { radius, progressive } => {
            let (nv, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:blur:r",
                ix, y, iw, "Radius", &format!("{:.1}px", *radius), *radius, 0.0, 128.0,
            );
            y = ny;
            if let Some(v) = nv { *radius = clamp_finite_f64(v, 0.0, 500.0, 0.0); dirty = true; }
            let (pg_tog, ny) = draw_pill_toggle_row(
                ui, text, hits, input, in_scroll, "design:fx:blur:prog",
                ix, y, iw, "Progressive Blur", progressive.is_some(),
            );
            y = ny;
            if let Some(enable) = pg_tog {
                *progressive = if enable {
                    Some(BlurGradient {
                        start: [0.0, 0.0],
                        end: [0.0, 1.0],
                        start_radius: 0.0,
                        end_radius: *radius,
                    })
                } else {
                    None
                };
                dirty = true;
            }
        }
        EffectKind::Noise { intensity, scale, monochrome, seed } => {
            let (ni, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:noise:i",
                ix, y, iw, "Intensity", &format!("{:.0}%", *intensity * 100.0), f64::from(*intensity), 0.0, 1.0,
            );
            y = ny;
            if let Some(v) = ni { *intensity = clamp_finite_f32(v as f32, 0.0, 1.0, 0.25); dirty = true; }
            let (ns, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:noise:s",
                ix, y, iw, "Scale", &format!("{:.2}", *scale), f64::from(*scale), 0.1, 16.0,
            );
            y = ny;
            if let Some(v) = ns { *scale = clamp_finite_f32(v as f32, 0.05, 100.0, 1.0); dirty = true; }
            let (nm, ny) = draw_pill_toggle_row(
                ui, text, hits, input, in_scroll, "design:fx:noise:mono",
                ix, y, iw, "Monochrome", *monochrome,
            );
            y = ny;
            if let Some(m) = nm { *monochrome = m; dirty = true; }
            let (nseed, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:noise:seed",
                ix, y, iw, "Seed", &format!("{seed}"), *seed as f64, 0.0, 100.0,
            );
            y = ny;
            if let Some(v) = nseed { *seed = v.round().max(0.0) as u64; dirty = true; }
        }
        EffectKind::Texture { strength, scale, angle_deg, seed } => {
            let (nst, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:tex:st",
                ix, y, iw, "Strength", &format!("{:.0}%", *strength * 100.0), f64::from(*strength), 0.0, 1.0,
            );
            y = ny;
            if let Some(v) = nst { *strength = clamp_finite_f32(v as f32, 0.0, 1.0, 0.3); dirty = true; }
            let (nsc, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:tex:sc",
                ix, y, iw, "Scale", &format!("{:.2}", *scale), f64::from(*scale), 0.1, 16.0,
            );
            y = ny;
            if let Some(v) = nsc { *scale = clamp_finite_f32(v as f32, 0.05, 100.0, 1.0); dirty = true; }
            let (na, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:tex:ang",
                ix, y, iw, "Angle", &format!("{:.0}°", *angle_deg), *angle_deg, -180.0, 180.0,
            );
            y = ny;
            if let Some(v) = na { *angle_deg = clamp_finite_f64(v, -360.0, 360.0, 0.0); dirty = true; }
            let (nseed, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:tex:seed",
                ix, y, iw, "Seed", &format!("{seed}"), *seed as f64, 0.0, 100.0,
            );
            y = ny;
            if let Some(v) = nseed { *seed = v.round().max(0.0) as u64; dirty = true; }
        }
        EffectKind::Glass { refraction, dispersion, depth, frost, specular } => {
            for (k, lbl, val) in [
                ("ref", "Refraction", refraction),
                ("dis", "Dispersion", dispersion),
                ("dep", "Depth", depth),
                ("fro", "Frost", frost),
                ("spc", "Specular", specular),
            ] {
                let (nv, ny) = draw_labeled_scrubber(
                    ui, text, hits, input, ui_state, in_scroll, &format!("design:fx:glass:{k}"),
                    ix, y, iw, lbl, &format!("{:.0}%", *val * 100.0), f64::from(*val), 0.0, 1.0,
                );
                y = ny;
                if let Some(v) = nv { *val = clamp_finite_f32(v as f32, 0.0, 1.0, 0.0); dirty = true; }
            }
        }
        EffectKind::Shader { shader_id, params } => {
            let cur = shader_id.as_str();
            let chosen_tag = match cur {
                "stripes" => 0u8,
                "checker" => 1,
                "dots" => 2,
                "waves" => 3,
                _ => 4,
            };
            let (pt, ny) = draw_mode_pills(
                ui, text, hits, input, in_scroll, "design:fx:shader:id", ix, y, iw, "Shader",
                &[(0u8, "Strip"), (1, "Check"), (2, "Dots"), (3, "Wave"), (4, "Vig")],
                chosen_tag,
            );
            y = ny;
            if let Some(t) = pt {
                *shader_id = match t {
                    0 => "stripes",
                    1 => "checker",
                    2 => "dots",
                    3 => "waves",
                    _ => "vignette",
                }
                .to_string();
                dirty = true;
            }
            let sc = params.get("scale").copied().unwrap_or(12.0);
            let (nsc, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:shader:scale",
                ix, y, iw, "Scale", &format!("{sc:.1}"), sc, 1.0, 128.0,
            );
            y = ny;
            if let Some(v) = nsc { params.insert("scale".into(), v); dirty = true; }
            let inten = params.get("intensity").copied().unwrap_or(0.5);
            let (ni, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:fx:shader:int",
                ix, y, iw, "Intensity", &format!("{inten:.2}"), inten, 0.0, 1.0,
            );
            y = ny;
            if let Some(v) = ni { params.insert("intensity".into(), v); dirty = true; }
        }
    }

    if dirty {
        action = action_update_effect_kind(node.id, e_idx, next_kind);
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
    fn all_eight_effects_and_stack_actions_dispatch_cleanly() {
        let mut m = make_manifest();
        let id = add_root_node(
            &mut m,
            "Card",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            200.0,
            120.0,
        );
        let mut sel = SceneSelection::single(id);

        for &tag in EffectTypeTag::ALL {
            exec_action(&mut m, &mut sel, action_add_effect(id, tag));
        }
        assert_eq!(m.scene.get(id).unwrap().effects.len(), 8);
        assert!(m.scene.get(id).unwrap().needs_stage_underlay);

        exec_action(&mut m, &mut sel, action_reorder_effect(id, 0, 2));
        exec_action(&mut m, &mut sel, action_toggle_effect(id, 0, false));
        exec_action(&mut m, &mut sel, action_update_effect_blend(id, 0, VectorBlendMode::Multiply));
        exec_action(
            &mut m,
            &mut sel,
            action_update_effect_kind(
                id,
                0,
                EffectKind::LayerBlur {
                    radius: 20.0,
                    progressive: Some(BlurGradient {
                        start: [0.0, 0.0],
                        end: [0.0, 1.0],
                        start_radius: 0.0,
                        end_radius: 20.0,
                    }),
                },
            ),
        );
        for _ in 0..8 {
            exec_action(&mut m, &mut sel, action_remove_effect(id, 0));
        }
        assert!(m.scene.get(id).unwrap().effects.is_empty());
        assert!(!m.scene.get(id).unwrap().needs_stage_underlay);
    }
}
