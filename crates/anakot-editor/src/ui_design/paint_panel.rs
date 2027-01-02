//! Fill and stroke paint stack panel (`paint.*`): multi-paint reorder/visibility/
//! opacity/17-mode blend, HSB/Hex/OKLCH color picker + Eyedropper, 4-type gradient
//! stop editor, Image mode + 7 tonal filters, and Pattern tiling controls.

use crate::ui_design::{
    all_blend_modes, blend_mode_label, clamp_finite_f32, clamp_finite_f64, draw_card_header,
    draw_labeled_scrubber, draw_mode_pills, draw_swatch_strip, ColorPickerMode, DesignPanelAction,
    DesignPanelState, PaintTarget,
};
use anakot_core::{VectorNode, VectorNodeId};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::{
    draw_icon_button, draw_text_button, draw_text_input, theme, ButtonTone, HitMap, Icon,
    InputState, TextRenderer, TextStyle,
};
use anakot_vector::{
    Color, GradientKind, GradientPaint, GradientStop, ImageFilters, ImagePaint, ImageScaleMode,
    Paint, PaintKind, PatternPaint, PatternTileType, VectorBlendMode,
};
use serde_json::json;

fn add_cmd_name(target: PaintTarget) -> &'static str {
    match target {
        PaintTarget::Fill => "paint.add_fill",
        PaintTarget::Stroke => "paint.add_stroke",
    }
}

fn update_cmd_name(target: PaintTarget) -> &'static str {
    match target {
        PaintTarget::Fill => "paint.update_fill",
        PaintTarget::Stroke => "paint.update_stroke",
    }
}

fn remove_cmd_name(target: PaintTarget) -> &'static str {
    match target {
        PaintTarget::Fill => "paint.remove_fill",
        PaintTarget::Stroke => "paint.remove_stroke",
    }
}

pub fn action_add_paint(node_id: VectorNodeId, target: PaintTarget, paint: Paint) -> DesignPanelAction {
    DesignPanelAction::command(add_cmd_name(target), json!({ "nodeId": node_id, "paint": paint }))
}

pub fn action_remove_paint(node_id: VectorNodeId, target: PaintTarget, index: usize) -> DesignPanelAction {
    DesignPanelAction::command(remove_cmd_name(target), json!({ "nodeId": node_id, "index": index }))
}

pub fn action_reorder_fill(node_id: VectorNodeId, from_index: usize, to_index: usize) -> DesignPanelAction {
    DesignPanelAction::command(
        "paint.reorder_fill",
        json!({ "nodeId": node_id, "fromIndex": from_index, "toIndex": to_index }),
    )
}

pub fn action_set_visible(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    visible: bool,
) -> DesignPanelAction {
    DesignPanelAction::command(
        update_cmd_name(target),
        json!({ "nodeId": node_id, "index": index, "visible": visible }),
    )
}

pub fn action_set_opacity(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    opacity: f32,
) -> DesignPanelAction {
    DesignPanelAction::command(
        update_cmd_name(target),
        json!({
            "nodeId": node_id,
            "index": index,
            "opacity": clamp_finite_f32(opacity, 0.0, 1.0, 1.0)
        }),
    )
}

pub fn action_set_blend(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    blend: VectorBlendMode,
) -> DesignPanelAction {
    DesignPanelAction::command(
        update_cmd_name(target),
        json!({ "nodeId": node_id, "index": index, "blend": blend }),
    )
}

pub fn action_set_solid_color(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    color: Color,
) -> DesignPanelAction {
    let clean = color.sanitized();
    DesignPanelAction::command(
        update_cmd_name(target),
        json!({ "nodeId": node_id, "index": index, "color": clean }),
    )
}

pub fn action_replace_paint(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    mut paint: Paint,
) -> DesignPanelAction {
    paint.sanitize();
    DesignPanelAction::command(
        update_cmd_name(target),
        json!({ "nodeId": node_id, "index": index, "paint": paint }),
    )
}

pub fn action_set_gradient_kind(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    mut paint: Paint,
    kind: GradientKind,
) -> DesignPanelAction {
    let mut grad = match paint.kind {
        PaintKind::Gradient(g) => g,
        _ => GradientPaint {
            kind,
            stops: vec![
                GradientStop {
                    position: 0.0,
                    color: Color::BLACK,
                },
                GradientStop {
                    position: 1.0,
                    color: Color::WHITE,
                },
            ],
            handles: Default::default(),
        },
    };
    grad.kind = kind;
    paint.kind = PaintKind::Gradient(grad);
    action_replace_paint(node_id, target, index, paint)
}

pub fn action_set_gradient_stop(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    mut paint: Paint,
    stop_index: usize,
    position: Option<f32>,
    color: Option<Color>,
) -> DesignPanelAction {
    if let PaintKind::Gradient(ref mut grad) = paint.kind {
        if let Some(stop) = grad.stops.get_mut(stop_index) {
            if let Some(pos) = position {
                stop.position = clamp_finite_f32(pos, 0.0, 1.0, stop.position);
            }
            if let Some(col) = color {
                stop.color = col.sanitized();
            }
        }
    }
    action_replace_paint(node_id, target, index, paint)
}

pub fn action_add_gradient_stop(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    mut paint: Paint,
    position: f32,
    color: Color,
) -> DesignPanelAction {
    if let PaintKind::Gradient(ref mut grad) = paint.kind {
        grad.stops.push(GradientStop {
            position: clamp_finite_f32(position, 0.0, 1.0, 0.5),
            color: color.sanitized(),
        });
    }
    action_replace_paint(node_id, target, index, paint)
}

pub fn action_remove_gradient_stop(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    mut paint: Paint,
    stop_index: usize,
) -> DesignPanelAction {
    if let PaintKind::Gradient(ref mut grad) = paint.kind {
        if grad.stops.len() > 2 && stop_index < grad.stops.len() {
            grad.stops.remove(stop_index);
        }
    }
    action_replace_paint(node_id, target, index, paint)
}

pub fn action_set_image_paint(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    mut paint: Paint,
    image: ImagePaint,
) -> DesignPanelAction {
    paint.kind = PaintKind::Image(image);
    action_replace_paint(node_id, target, index, paint)
}

pub fn action_set_pattern_paint(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    mut paint: Paint,
    pattern: PatternPaint,
) -> DesignPanelAction {
    paint.kind = PaintKind::Pattern(pattern);
    action_replace_paint(node_id, target, index, paint)
}

pub fn action_parse_hex_color(
    node_id: VectorNodeId,
    target: PaintTarget,
    index: usize,
    raw: &str,
) -> Option<DesignPanelAction> {
    let color = Color::parse_css(raw)?;
    Some(action_set_solid_color(node_id, target, index, color))
}

/// Render the Paint stack & active paint editor, returning `(next_y, emitted_action)`.
#[allow(clippy::too_many_arguments)]
pub fn render_paint_panel(
    node: &VectorNode,
    ui_state: &mut DesignPanelState,
    x: f32,
    mut y: f32,
    w: f32,
    scroll_view: UiRect,
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &mut InputState,
) -> (f32, DesignPanelAction) {
    let in_scroll = scroll_view.contains(input.mouse_pos[0], input.mouse_pos[1]);
    let mut action = DesignPanelAction::None;
    let ix = x + 6.0;
    let iw = (w - 12.0).max(60.0);

    y = draw_card_header(ui, text, x, y, w, Icon::Palette, "Paint");

    // Fill / Stroke stack switch + Add button.
    let (picked_target, ny) = draw_mode_pills(
        ui,
        text,
        hits,
        input,
        in_scroll,
        "design:paint:target",
        ix,
        y,
        iw - 28.0,
        "",
        &[
            (PaintTarget::Fill, "Fills"),
            (PaintTarget::Stroke, "Strokes"),
        ],
        ui_state.paint_target,
    );
    if let Some(t) = picked_target {
        ui_state.paint_target = t;
    }
    if draw_icon_button(
        ui,
        text,
        hits,
        input,
        "design:paint:add",
        UiRect::new(ix + iw - 24.0, y, 24.0, 22.0),
        Icon::Plus,
        ButtonTone::Filled,
        8,
    )
    .clicked
        && in_scroll
    {
        action = action_add_paint(node.id, ui_state.paint_target, Paint::solid(Color::WHITE));
    }
    y = ny;

    let target = ui_state.paint_target;
    let stack = match target {
        PaintTarget::Fill => &node.fills,
        PaintTarget::Stroke => &node.strokes,
    };
    let active_slot = match target {
        PaintTarget::Fill => &mut ui_state.active_fill_index,
        PaintTarget::Stroke => &mut ui_state.active_stroke_index,
    };
    if !stack.is_empty() && *active_slot >= stack.len() {
        *active_slot = stack.len() - 1;
    }
    let active_idx = *active_slot;

    let pal = theme::active_theme();
    for (idx, entry) in stack.iter().enumerate() {
        let row_r = UiRect::new(ix, y, iw, 24.0);
        let bg = if idx == active_idx {
            pal.bg_active_control
        } else {
            pal.bg_input
        };
        ui.push_rounded_rect(row_r, bg, 5.0, pal.border_subtle, 1.0);
        hits.register(format!("design:paint:row:{idx}"), row_r, 7);
        if in_scroll && row_r.contains(input.mouse_pos[0], input.mouse_pos[1]) && input.mouse_pressed
        {
            *active_slot = idx;
        }
        let kind_label = match &entry.kind {
            PaintKind::Solid { .. } => "Solid",
            PaintKind::Gradient(g) => match g.kind {
                GradientKind::Linear => "Linear",
                GradientKind::Radial => "Radial",
                GradientKind::Angular => "Angular",
                GradientKind::Diamond => "Diamond",
            },
            PaintKind::Image(_) => "Image",
            PaintKind::Pattern(_) => "Pattern",
        };
        text.draw_label(
            ui,
            UiRect::new(ix + 6.0, y, (iw - 102.0).max(24.0), 24.0),
            &format!("{kind_label} · {}%", (entry.opacity * 100.0).round() as i32),
            TextStyle::ui(10.0, pal.text_primary),
        );

        let mut bx = ix + iw - 22.0;
        if draw_icon_button(
            ui,
            text,
            hits,
            input,
            &format!("design:paint:del:{idx}"),
            UiRect::new(bx, y + 2.0, 20.0, 20.0),
            Icon::Trash,
            ButtonTone::Subtle,
            8,
        )
        .clicked
            && in_scroll
        {
            action = action_remove_paint(node.id, target, idx);
        }
        bx -= 22.0;
        if draw_icon_button(
            ui,
            text,
            hits,
            input,
            &format!("design:paint:vis:{idx}"),
            UiRect::new(bx, y + 2.0, 20.0, 20.0),
            if entry.visible { Icon::Eye } else { Icon::EyeOff },
            ButtonTone::Subtle,
            8,
        )
        .clicked
            && in_scroll
        {
            action = action_set_visible(node.id, target, idx, !entry.visible);
        }
        if target == PaintTarget::Fill && stack.len() > 1 {
            bx -= 22.0;
            if draw_icon_button(
                ui,
                text,
                hits,
                input,
                &format!("design:paint:up:{idx}"),
                UiRect::new(bx, y + 2.0, 20.0, 20.0),
                Icon::ArrowUp,
                ButtonTone::Subtle,
                8,
            )
            .clicked
                && in_scroll
                && idx > 0
            {
                action = action_reorder_fill(node.id, idx, idx - 1);
            }
            bx -= 22.0;
            if draw_icon_button(
                ui,
                text,
                hits,
                input,
                &format!("design:paint:down:{idx}"),
                UiRect::new(bx, y + 2.0, 20.0, 20.0),
                Icon::ArrowDown,
                ButtonTone::Subtle,
                8,
            )
            .clicked
                && in_scroll
                && idx + 1 < stack.len()
            {
                action = action_reorder_fill(node.id, idx, idx + 1);
            }
        }
        y += 28.0;
    }

    let Some(active) = stack.get(active_idx) else {
        return (y + 4.0, action);
    };

    // Opacity & Blend Mode (all 17 modes via compact cycle + preset pills).
    let (next_op, ny) = draw_labeled_scrubber(
        ui,
        text,
        hits,
        input,
        ui_state,
        in_scroll,
        "design:paint:opacity",
        ix,
        y,
        iw,
        "Opacity",
        &format!("{}%", (active.opacity * 100.0).round() as i32),
        f64::from(active.opacity),
        0.0,
        1.0,
    );
    y = ny;
    if let Some(op) = next_op {
        action = action_set_opacity(node.id, target, active_idx, op as f32);
    }

    let modes = all_blend_modes();
    let cur_mode_idx = modes.iter().position(|&m| m == active.blend).unwrap_or(1);
    text.draw_label(
        ui,
        UiRect::new(ix, y, (iw - 96.0).max(40.0), 22.0),
        &format!("Blend: {}", blend_mode_label(active.blend)),
        TextStyle::ui(10.5, pal.text_secondary),
    );
    if draw_text_button(
        ui,
        text,
        hits,
        input,
        "design:paint:blend_prev",
        UiRect::new(ix + iw - 92.0, y, 44.0, 22.0),
        "Prev",
        None,
        ButtonTone::Filled,
        5.0,
        8,
    )
    .clicked
        && in_scroll
    {
        let prev = (cur_mode_idx + modes.len() - 1) % modes.len();
        action = action_set_blend(node.id, target, active_idx, modes[prev]);
    }
    if draw_text_button(
        ui,
        text,
        hits,
        input,
        "design:paint:blend_next",
        UiRect::new(ix + iw - 44.0, y, 44.0, 22.0),
        "Next",
        None,
        ButtonTone::Filled,
        5.0,
        8,
    )
    .clicked
        && in_scroll
    {
        let next = (cur_mode_idx + 1) % modes.len();
        action = action_set_blend(node.id, target, active_idx, modes[next]);
    }
    y += 27.0;

    // Paint kind switcher.
    let cur_kind_tag = match active.kind {
        PaintKind::Solid { .. } => 0u8,
        PaintKind::Gradient(_) => 1,
        PaintKind::Image(_) => 2,
        PaintKind::Pattern(_) => 3,
    };
    let (picked_kind, ny) = draw_mode_pills(
        ui,
        text,
        hits,
        input,
        in_scroll,
        "design:paint:kind",
        ix,
        y,
        iw,
        "Type",
        &[(0u8, "Solid"), (1, "Grad"), (2, "Image"), (3, "Pat")],
        cur_kind_tag,
    );
    y = ny;
    if let Some(tag) = picked_kind {
        if tag != cur_kind_tag {
            let mut next_paint = active.clone();
            next_paint.kind = match tag {
                0 => PaintKind::Solid {
                    color: Color::WHITE,
                },
                1 => PaintKind::Gradient(GradientPaint {
                    kind: GradientKind::Linear,
                    stops: vec![
                        GradientStop {
                            position: 0.0,
                            color: Color::BLACK,
                        },
                        GradientStop {
                            position: 1.0,
                            color: Color::WHITE,
                        },
                    ],
                    handles: Default::default(),
                }),
                2 => PaintKind::Image(ImagePaint {
                    asset_path: String::new(),
                    scale_mode: ImageScaleMode::Fill,
                    tile_scale: 1.0,
                    rotation_deg: 0.0,
                    crop_rect: None,
                    filters: ImageFilters::default(),
                }),
                _ => PaintKind::Pattern(PatternPaint {
                    source_node_id: None,
                    asset_path: None,
                    tile_type: PatternTileType::Grid,
                    scale: 1.0,
                    spacing: [0.0, 0.0],
                    rotation_deg: 0.0,
                }),
            };
            action = action_replace_paint(node.id, target, active_idx, next_paint);
        }
    }

    match &active.kind {
        PaintKind::Solid { color } => {
            let (picker_mode, ny) = draw_mode_pills(
                ui,
                text,
                hits,
                input,
                in_scroll,
                "design:paint:color_mode",
                ix,
                y,
                iw - 30.0,
                "",
                &[
                    (ColorPickerMode::Hsb, "HSB"),
                    (ColorPickerMode::Hex, "Hex"),
                    (ColorPickerMode::Oklch, "OKLCH"),
                ],
                ui_state.color_mode,
            );
            if let Some(m) = picker_mode {
                ui_state.color_mode = m;
            }
            if draw_icon_button(
                ui,
                text,
                hits,
                input,
                "design:paint:eyedropper",
                UiRect::new(ix + iw - 24.0, y, 24.0, 22.0),
                Icon::SelectObject,
                ButtonTone::Filled,
                8,
            )
            .clicked
                && in_scroll
            {
                action = DesignPanelAction::PickEyedropper {
                    node_id: node.id,
                    target,
                    index: Some(active_idx),
                };
            }
            y = ny;

            match ui_state.color_mode {
                ColorPickerMode::Hsb => {
                    let [h, s, b] = color.to_hsb();
                    let (nh, ny1) = draw_labeled_scrubber(
                        ui, text, hits, input, ui_state, in_scroll, "design:paint:hsb_h",
                        ix, y, iw, "Hue", &format!("{h:.0}°"), f64::from(h), 0.0, 360.0,
                    );
                    let (ns, ny2) = draw_labeled_scrubber(
                        ui, text, hits, input, ui_state, in_scroll, "design:paint:hsb_s",
                        ix, ny1, iw, "Sat", &format!("{:.0}%", s * 100.0), f64::from(s), 0.0, 1.0,
                    );
                    let (nb, ny3) = draw_labeled_scrubber(
                        ui, text, hits, input, ui_state, in_scroll, "design:paint:hsb_b",
                        ix, ny2, iw, "Bri", &format!("{:.0}%", b * 100.0), f64::from(b), 0.0, 1.0,
                    );
                    y = ny3;
                    if nh.is_some() || ns.is_some() || nb.is_some() {
                        let next_c = Color::from_hsb(
                            nh.map(|v| v as f32).unwrap_or(h),
                            ns.map(|v| v as f32).unwrap_or(s),
                            nb.map(|v| v as f32).unwrap_or(b),
                            color.a,
                        );
                        action = action_set_solid_color(node.id, target, active_idx, next_c);
                    }
                }
                ColorPickerMode::Hex => {
                    if !input.is_focused("design:paint:hex") {
                        ui_state.hex_input.set_text(color.to_hex());
                    }
                    let res = draw_text_input(
                        ui,
                        text,
                        hits,
                        input,
                        "design:paint:hex",
                        UiRect::new(ix, y, iw, 24.0),
                        &mut ui_state.hex_input,
                        "#rrggbb",
                        false,
                        ui_state.time_sec,
                        8,
                    );
                    y += 29.0;
                    if res.submitted || res.changed {
                        if let Some(a) =
                            action_parse_hex_color(node.id, target, active_idx, &ui_state.hex_input.text)
                        {
                            action = a;
                        }
                    }
                }
                ColorPickerMode::Oklch => {
                    let [l, c, h] = color.to_oklch();
                    let (nl, ny1) = draw_labeled_scrubber(
                        ui, text, hits, input, ui_state, in_scroll, "design:paint:ok_l",
                        ix, y, iw, "Light", &format!("{l:.2}"), f64::from(l), 0.0, 1.0,
                    );
                    let (nc, ny2) = draw_labeled_scrubber(
                        ui, text, hits, input, ui_state, in_scroll, "design:paint:ok_c",
                        ix, ny1, iw, "Chroma", &format!("{c:.2}"), f64::from(c), 0.0, 0.4,
                    );
                    let (nh, ny3) = draw_labeled_scrubber(
                        ui, text, hits, input, ui_state, in_scroll, "design:paint:ok_h",
                        ix, ny2, iw, "Hue", &format!("{h:.0}°"), f64::from(h), 0.0, 360.0,
                    );
                    y = ny3;
                    if nl.is_some() || nc.is_some() || nh.is_some() {
                        let next_c = Color::from_oklch(
                            nl.map(|v| v as f32).unwrap_or(l),
                            nc.map(|v| v as f32).unwrap_or(c),
                            nh.map(|v| v as f32).unwrap_or(h),
                            color.a,
                        );
                        action = action_set_solid_color(node.id, target, active_idx, next_c);
                    }
                }
            }

            let (sw_pick, ny) = draw_swatch_strip(
                ui, hits, input, in_scroll, "design:paint:swatch", ix, y, iw, *color,
            );
            y = ny;
            if let Some(c) = sw_pick {
                action = action_set_solid_color(node.id, target, active_idx, c);
            }
        }
        PaintKind::Gradient(grad) => {
            let (gk, ny) = draw_mode_pills(
                ui,
                text,
                hits,
                input,
                in_scroll,
                "design:paint:grad_kind",
                ix,
                y,
                iw,
                "Gradient",
                &[
                    (GradientKind::Linear, "Lin"),
                    (GradientKind::Radial, "Rad"),
                    (GradientKind::Angular, "Ang"),
                    (GradientKind::Diamond, "Dia"),
                ],
                grad.kind,
            );
            y = ny;
            if let Some(kind) = gk {
                action = action_set_gradient_kind(node.id, target, active_idx, active.clone(), kind);
            }
            if !grad.stops.is_empty() {
                let s_idx = ui_state.selected_gradient_stop.min(grad.stops.len() - 1);
                let stop = grad.stops[s_idx];
                let (pos_opt, ny) = draw_labeled_scrubber(
                    ui,
                    text,
                    hits,
                    input,
                    ui_state,
                    in_scroll,
                    "design:paint:grad_stop_pos",
                    ix,
                    y,
                    iw,
                    &format!("Stop {}/{}", s_idx + 1, grad.stops.len()),
                    &format!("{:.0}%", stop.position * 100.0),
                    f64::from(stop.position),
                    0.0,
                    1.0,
                );
                y = ny;
                if let Some(pos) = pos_opt {
                    action = action_set_gradient_stop(
                        node.id,
                        target,
                        active_idx,
                        active.clone(),
                        s_idx,
                        Some(pos as f32),
                        None,
                    );
                }
                let (col_opt, ny) = draw_swatch_strip(
                    ui, hits, input, in_scroll, "design:paint:grad_stop_col", ix, y, iw, stop.color,
                );
                y = ny;
                if let Some(col) = col_opt {
                    action = action_set_gradient_stop(
                        node.id,
                        target,
                        active_idx,
                        active.clone(),
                        s_idx,
                        None,
                        Some(col),
                    );
                }
                let half = (iw - 4.0) * 0.5;
                if draw_text_button(
                    ui, text, hits, input, "design:paint:grad_add_stop",
                    UiRect::new(ix, y, half, 22.0), "+ Stop", None, ButtonTone::Filled, 5.0, 8,
                ).clicked && in_scroll {
                    action = action_add_gradient_stop(
                        node.id, target, active_idx, active.clone(), 0.5, stop.color,
                    );
                }
                if draw_text_button(
                    ui, text, hits, input, "design:paint:grad_rem_stop",
                    UiRect::new(ix + half + 4.0, y, half, 22.0), "- Stop", None, ButtonTone::Subtle, 5.0, 8,
                ).clicked && in_scroll {
                    action = action_remove_gradient_stop(
                        node.id, target, active_idx, active.clone(), s_idx,
                    );
                }
                y += 27.0;
            }
        }
        PaintKind::Image(img) => {
            if draw_text_button(
                ui, text, hits, input, "design:paint:img_pick",
                UiRect::new(ix, y, iw, 24.0),
                if img.asset_path.is_empty() { "Choose Image…" } else { &img.asset_path },
                Some(Icon::Image), ButtonTone::Filled, 5.0, 8,
            ).clicked && in_scroll {
                action = DesignPanelAction::PickImageAsset {
                    node_id: node.id,
                    target,
                    index: active_idx,
                };
            }
            y += 28.0;
            let (sm, ny) = draw_mode_pills(
                ui, text, hits, input, in_scroll, "design:paint:img_mode", ix, y, iw, "Scale Mode",
                &[
                    (ImageScaleMode::Fill, "Fill"),
                    (ImageScaleMode::Fit, "Fit"),
                    (ImageScaleMode::Crop, "Crop"),
                    (ImageScaleMode::Tile, "Tile"),
                ],
                img.scale_mode,
            );
            y = ny;
            let mut updated = img.clone();
            let mut dirty = false;
            if let Some(m) = sm {
                updated.scale_mode = m;
                dirty = true;
            }
            let (ts_opt, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:paint:img_scale",
                ix, y, iw, "Tile Scale", &format!("{:.2}x", updated.tile_scale), updated.tile_scale, 0.1, 10.0,
            );
            y = ny;
            if let Some(v) = ts_opt {
                updated.tile_scale = clamp_finite_f64(v, 0.01, 100.0, 1.0);
                dirty = true;
            }
            let (rot_opt, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:paint:img_rot",
                ix, y, iw, "Rotation", &format!("{:.0}°", updated.rotation_deg), updated.rotation_deg, -180.0, 180.0,
            );
            y = ny;
            if let Some(v) = rot_opt {
                updated.rotation_deg = clamp_finite_f64(v, -360.0, 360.0, 0.0);
                dirty = true;
            }
            for (idx_f, (lbl, val)) in [
                ("Exposure", &mut updated.filters.exposure),
                ("Contrast", &mut updated.filters.contrast),
                ("Saturation", &mut updated.filters.saturation),
                ("Temperature", &mut updated.filters.temperature),
                ("Tint", &mut updated.filters.tint),
                ("Highlights", &mut updated.filters.highlights),
                ("Shadows", &mut updated.filters.shadows),
            ]
            .into_iter()
            .enumerate()
            {
                let (nv, ny) = draw_labeled_scrubber(
                    ui, text, hits, input, ui_state, in_scroll,
                    &format!("design:paint:img_f:{idx_f}"),
                    ix, y, iw, lbl, &format!("{:+.2}", *val), f64::from(*val), -1.0, 1.0,
                );
                y = ny;
                if let Some(v) = nv {
                    *val = clamp_finite_f32(v as f32, -1.0, 1.0, 0.0);
                    dirty = true;
                }
            }
            if dirty {
                action = action_set_image_paint(node.id, target, active_idx, active.clone(), updated);
            }
        }
        PaintKind::Pattern(pat) => {
            let (tt, ny) = draw_mode_pills(
                ui, text, hits, input, in_scroll, "design:paint:pat_tile", ix, y, iw, "Tile Type",
                &[
                    (PatternTileType::Grid, "Grid"),
                    (PatternTileType::BrickHorizontal, "Brick H"),
                    (PatternTileType::BrickVertical, "Brick V"),
                ],
                pat.tile_type,
            );
            y = ny;
            let mut updated = pat.clone();
            let mut dirty = false;
            if let Some(t) = tt {
                updated.tile_type = t;
                dirty = true;
            }
            let (sc, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:paint:pat_scale",
                ix, y, iw, "Scale", &format!("{:.2}x", updated.scale), updated.scale, 0.1, 10.0,
            );
            y = ny;
            if let Some(v) = sc {
                updated.scale = clamp_finite_f64(v, 0.01, 100.0, 1.0);
                dirty = true;
            }
            let (sx, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:paint:pat_sx",
                ix, y, iw, "Spacing X", &format!("{:.0}px", updated.spacing[0]), updated.spacing[0], 0.0, 200.0,
            );
            y = ny;
            if let Some(v) = sx {
                updated.spacing[0] = clamp_finite_f64(v, 0.0, 2000.0, 0.0);
                dirty = true;
            }
            let (sy, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:paint:pat_sy",
                ix, y, iw, "Spacing Y", &format!("{:.0}px", updated.spacing[1]), updated.spacing[1], 0.0, 200.0,
            );
            y = ny;
            if let Some(v) = sy {
                updated.spacing[1] = clamp_finite_f64(v, 0.0, 2000.0, 0.0);
                dirty = true;
            }
            let (rot, ny) = draw_labeled_scrubber(
                ui, text, hits, input, ui_state, in_scroll, "design:paint:pat_rot",
                ix, y, iw, "Rotation", &format!("{:.0}°", updated.rotation_deg), updated.rotation_deg, -180.0, 180.0,
            );
            y = ny;
            if let Some(v) = rot {
                updated.rotation_deg = clamp_finite_f64(v, -360.0, 360.0, 0.0);
                dirty = true;
            }
            if dirty {
                action = action_set_pattern_paint(node.id, target, active_idx, active.clone(), updated);
            }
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
    fn every_paint_panel_action_dispatches_cleanly() {
        let mut m = make_manifest();
        let id = add_root_node(
            &mut m,
            "Rect",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            200.0,
            100.0,
        );
        let mut sel = SceneSelection::single(id);

        exec_action(&mut m, &mut sel, action_add_paint(id, PaintTarget::Fill, Paint::solid(Color::WHITE)));
        exec_action(&mut m, &mut sel, action_add_paint(id, PaintTarget::Fill, Paint::solid(Color::BLACK)));
        exec_action(&mut m, &mut sel, action_reorder_fill(id, 0, 1));
        exec_action(&mut m, &mut sel, action_set_visible(id, PaintTarget::Fill, 0, false));
        exec_action(&mut m, &mut sel, action_set_opacity(id, PaintTarget::Fill, 0, 0.65));
        for &blend in all_blend_modes() {
            exec_action(&mut m, &mut sel, action_set_blend(id, PaintTarget::Fill, 0, blend));
        }
        exec_action(&mut m, &mut sel, action_parse_hex_color(id, PaintTarget::Fill, 0, "#3584e4").unwrap());

        let base = m.scene.get(id).unwrap().fills[0].clone();
        for kind in [
            GradientKind::Linear,
            GradientKind::Radial,
            GradientKind::Angular,
            GradientKind::Diamond,
        ] {
            exec_action(&mut m, &mut sel, action_set_gradient_kind(id, PaintTarget::Fill, 0, base.clone(), kind));
        }
        let grad = m.scene.get(id).unwrap().fills[0].clone();
        exec_action(&mut m, &mut sel, action_add_gradient_stop(id, PaintTarget::Fill, 0, grad, 0.5, Color::WHITE));
        let grad2 = m.scene.get(id).unwrap().fills[0].clone();
        exec_action(&mut m, &mut sel, action_set_gradient_stop(id, PaintTarget::Fill, 0, grad2, 1, Some(0.4), None));
        let grad3 = m.scene.get(id).unwrap().fills[0].clone();
        exec_action(&mut m, &mut sel, action_remove_gradient_stop(id, PaintTarget::Fill, 0, grad3, 1));

        let img_base = m.scene.get(id).unwrap().fills[0].clone();
        exec_action(
            &mut m,
            &mut sel,
            action_set_image_paint(
                id,
                PaintTarget::Fill,
                0,
                img_base,
                ImagePaint {
                    asset_path: "assets/bg.png".into(),
                    scale_mode: ImageScaleMode::Tile,
                    tile_scale: 1.5,
                    rotation_deg: 15.0,
                    crop_rect: None,
                    filters: ImageFilters {
                        exposure: 0.2,
                        contrast: 0.1,
                        saturation: -0.3,
                        temperature: 0.1,
                        tint: -0.1,
                        highlights: 0.2,
                        shadows: -0.2,
                    },
                },
            ),
        );
        let pat_base = m.scene.get(id).unwrap().fills[0].clone();
        exec_action(
            &mut m,
            &mut sel,
            action_set_pattern_paint(
                id,
                PaintTarget::Fill,
                0,
                pat_base,
                PatternPaint {
                    source_node_id: None,
                    asset_path: Some("assets/tile.png".into()),
                    tile_type: PatternTileType::BrickHorizontal,
                    scale: 2.0,
                    spacing: [4.0, 6.0],
                    rotation_deg: 30.0,
                },
            ),
        );

        exec_action(&mut m, &mut sel, action_add_paint(id, PaintTarget::Stroke, Paint::solid(Color::BLACK)));
        exec_action(&mut m, &mut sel, action_set_visible(id, PaintTarget::Stroke, 0, false));
        exec_action(&mut m, &mut sel, action_set_opacity(id, PaintTarget::Stroke, 0, 0.8));
        exec_action(&mut m, &mut sel, action_set_blend(id, PaintTarget::Stroke, 0, VectorBlendMode::Multiply));
        exec_action(&mut m, &mut sel, action_remove_paint(id, PaintTarget::Stroke, 0));
        exec_action(&mut m, &mut sel, action_remove_paint(id, PaintTarget::Fill, 1));
        assert_eq!(m.scene.get(id).unwrap().fills.len(), 1);
        assert!(m.scene.get(id).unwrap().strokes.is_empty());
    }
}
