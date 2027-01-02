//! Center GPU Preview Stage:
//! - Slim vertical left Preview Tool Rail (status check, live FPS, playback speed
//!   x0.5/x1/x2, safe-area guides toggle, Follow AI toggle pill ON by default).
//! - Live 16:9 `wgpu` `StageCompositor` viewport with crisp `cosmic-text` text
//!   layers, optional safe-area guides, and Follow-AI floating toast.
//! - Sleek minimalist Transport Bar underneath (`<< ▶/⏸ >>`, mauve scrubber
//!   slider, tabular `HH:MM:SS.FF / HH:MM:SS.FF`, fullscreen toggle `F`).

use crate::state::{ActiveDrag, EditorState, StageMediaStatus, StageObjectSelection};
use anakot_core::{
    channel_of_track, evaluate_clip_property_at, evaluate_scene, CollisionMode, EasingType,
    EvaluatedPrimitiveKind, TextAlign as CoreTextAlign, TextValign as CoreTextValign, TimelineTool,
};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::theme;
use anakot_ui::{
    draw_icon_button, draw_slider, ButtonTone, HitMap, Icon, InputState, StudioLayout, TextAlign,
    TextRenderer, TextStyle,
};

#[allow(clippy::too_many_arguments)]
pub fn render_preview_chrome(
    state: &mut EditorState,
    layout: &StudioLayout,
    ui: &mut UiBatchRenderer,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &mut InputState,
) {
    // Canvas backdrop
    ui.push_rect(layout.center_zone, theme::active_theme().bg_canvas);

    // Slim left Preview Tool Rail
    if layout.preview_rail.w >= 24.0 {
        render_preview_rail(state, layout.preview_rail, ui, text, hits, input);
    }

    // Relocated vertical tool strip on the right edge of the preview center zone.
    if layout.preview_tool_rail.w >= 24.0 {
        render_tool_rail(
            state,
            layout.preview_tool_rail,
            ui,
            overlay,
            text,
            hits,
            input,
        );
    }

    // Active Paint clip interactive canvas toolbar & pointer handling.
    let active_paint_clip_info: Option<(String, f64)> = if !state.select_object_mode
        && !state.show_ruler
    {
        state.primary_selected_clip().and_then(|c| {
            let st = c
                .strip_type
                .unwrap_or_else(|| anakot_core::infer_strip_type(c));
            if st != anakot_core::StripType::Paint && c.paint.is_none() {
                return None;
            }
            if c.muted == Some(true)
                || c.locked == Some(true)
                || state.playhead_sec < c.timeline_start
                || state.playhead_sec >= c.timeline_end()
            {
                return None;
            }
            let track = state.manifest.tracks.iter().find(|t| t.id == c.track_id);
            if track.is_some_and(|t| t.hidden || t.locked) {
                return None;
            }
            let local_t = (state.playhead_sec - c.timeline_start).clamp(0.0, c.duration);
            Some((c.id.clone(), local_t))
        })
    } else {
        None
    };

    let mut paint_consumed_stage = false;
    if let Some((paint_clip_id, paint_local_t)) = active_paint_clip_info {
        let mut paint_ui = std::mem::take(&mut state.paint_preview);
        let toolbar_r = crate::ui_paint::render_paint_preview_toolbar(
            state,
            &mut paint_ui,
            &paint_clip_id,
            paint_local_t,
            layout.preview_stage,
            overlay,
            text,
            hits,
            input,
        );
        paint_consumed_stage = crate::ui_paint::handle_paint_canvas_input(
            state,
            &mut paint_ui,
            &paint_clip_id,
            paint_local_t,
            layout.preview_stage,
            toolbar_r,
            overlay,
            input,
        );
        state.paint_preview = paint_ui;
    }

    // Double-click inline preview text editor (Slice 3).
    let mut inline_text_active = false;
    if !paint_consumed_stage {
        let mut inline = std::mem::take(&mut state.inline_text_edit);
        if !inline.is_active() {
            crate::ui_text_edit::try_begin_inline_text_edit_on_double_click(
                &mut inline,
                state,
                layout.preview_stage,
                text,
                input,
            );
        }
        inline_text_active = crate::ui_text_edit::render_inline_text_editor_overlay(
            &mut inline,
            state,
            layout.preview_stage,
            overlay,
            text,
            hits,
            input,
        );
        state.inline_text_edit = inline;
    }

    // Pointer (V) direct stage drag for text, media, and motion clips,
    // or active Phase 8 vector ToolController interaction + overlay rendering.
    let active_vector_tool = state.design_mode_active
        || state.tool_controller.active_tool != crate::tools::ToolId::Move;
    if !paint_consumed_stage && !inline_text_active {
        if active_vector_tool && !state.select_object_mode && !state.show_ruler {
            handle_stage_vector_tools(state, layout.preview_stage, overlay, text, input);
        } else {
            handle_stage_pointer_move(state, layout.preview_stage, text, input);
        }
    }
    // Object-selection drag interaction directly on the preview stage.
    handle_stage_object_selection(state, layout.preview_stage, text, hits, input);
    // Ruler & Measure drag interaction when Ruler mode is active.
    handle_stage_ruler_measure(state, layout.preview_stage, overlay, text, input);

    // Subtle elevation & crisp rim around the 16:9 stage viewport
    let stage = layout.preview_stage;
    let th = theme::active_theme();
    let shadow_spread = state.preview_shadow_size_px();
    if shadow_spread > 0.5 {
        ui.push_shadow(stage, 8.0, shadow_spread, th.shadow_popover);
    }
    ui.push_rounded_rect(
        UiRect::new(stage.x - 1.0, stage.y - 1.0, stage.w + 2.0, stage.h + 2.0),
        th.bg_canvas,
        9.0,
        th.border_subtle,
        th.border_width,
    );

    // Sleek minimalist Transport Bar underneath (hidden when preview_controls_visible is off)
    if layout.transport_bar.h >= 12.0 {
        render_transport_bar(state, layout.transport_bar, ui, text, hits, input);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_tool_rail(
    state: &mut EditorState,
    rail: UiRect,
    ui: &mut UiBatchRenderer,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &InputState,
) {
    ui.push_rect(rail, theme::active_theme().bg_window);
    ui.push_line(
        [rail.x + 0.5, rail.y],
        [rail.x + 0.5, rail.y + rail.h],
        1.0,
        theme::active_theme().border_subtle,
    );

    // Adaptive sizing guarantees all tools (incl. Design/Shape flyout) fit cleanly at 960×600!
    let top_pad = 6.0;
    let bot_pad = 6.0;
    let divider_extra = 15.0; // 3 subtle section dividers (5px each)
    let slot_count = 9.0;
    let avail_h = (rail.h - top_pad - bot_pad - divider_extra).max(120.0);
    let btn_s = ((avail_h - 16.0) / slot_count).clamp(16.0, 28.0).floor();
    let gap = ((avail_h - btn_s * slot_count) / (slot_count - 1.0))
        .clamp(2.0, 5.0)
        .floor();
    let bx = rail.x + (rail.w - btn_s) * 0.5;
    let mut y = rail.y + top_pad;

    let mut hovered_tooltip: Option<(UiRect, &'static str)> = None;

    // 1. Magnet (N)
    let r1 = UiRect::new(bx, y, btn_s, btn_s);
    let resp1 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:tool_magnet",
        r1,
        Icon::Magnet,
        if state.magnet_snap {
            ButtonTone::Active
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp1.hovered {
        hovered_tooltip = Some((r1, "Magnet Snap (N)"));
    }
    if resp1.clicked {
        state.magnet_snap = !state.magnet_snap;
    }
    y += btn_s + gap;

    // 2. Keyframes (Shift+K)
    let r2 = UiRect::new(bx, y, btn_s, btn_s);
    let resp2 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:tool_keyframes",
        r2,
        Icon::Keyframes,
        if state.show_keyframes {
            ButtonTone::Active
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp2.hovered {
        hovered_tooltip = Some((r2, "Show Keyframes (Shift+K)"));
    }
    if resp2.clicked {
        state.show_keyframes = !state.show_keyframes;
    }
    y += btn_s + gap + 2.0;

    ui.push_line(
        [rail.x + 8.0, y],
        [rail.x + rail.w - 8.0, y],
        1.0,
        theme::active_theme().border_subtle,
    );
    y += 3.0;

    // 3. Pointer (V)
    let r3 = UiRect::new(bx, y, btn_s, btn_s);
    let resp3 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:tool_pointer",
        r3,
        Icon::Pointer,
        if state.active_tool == TimelineTool::Pointer {
            ButtonTone::AccentOutline
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp3.hovered {
        hovered_tooltip = Some((r3, "Pointer Tool (V)"));
    }
    if resp3.clicked {
        state.active_tool = TimelineTool::Pointer;
        state.select_object_mode = false;
        state.show_ruler = false;
        state.ruler_measure = None;
    }
    y += btn_s + gap;

    // 3b. Select Object (Adobe-style, O) — drag directly on preview stage
    let r_sel = UiRect::new(bx, y, btn_s, btn_s);
    let resp_sel = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:tool_select_object",
        r_sel,
        Icon::SelectObject,
        if state.select_object_mode {
            ButtonTone::AccentOutline
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp_sel.hovered {
        hovered_tooltip = Some((r_sel, "Select Object Tool (O)"));
    }
    if resp_sel.clicked {
        state.select_object_mode = !state.select_object_mode;
        if state.select_object_mode {
            state.active_tool = TimelineTool::Pointer;
            state.show_ruler = false;
            state.ruler_measure = None;
            state.show_toast("Select Object — drag a region over the preview");
        }
    }
    y += btn_s + gap;

    // 4. Cut (C)
    let r4 = UiRect::new(bx, y, btn_s, btn_s);
    let resp4 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:tool_cut",
        r4,
        Icon::Cut,
        if state.active_tool == TimelineTool::Cut {
            ButtonTone::AccentOutline
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp4.hovered {
        hovered_tooltip = Some((r4, "Cut / Razor (C)"));
    }
    if resp4.clicked {
        state.active_tool = TimelineTool::Cut;
        state.select_object_mode = false;
        state.show_ruler = false;
        state.ruler_measure = None;
    }
    y += btn_s + gap + 2.0;

    ui.push_line(
        [rail.x + 8.0, y],
        [rail.x + rail.w - 8.0, y],
        1.0,
        theme::active_theme().border_subtle,
    );
    y += 3.0;

    // 5. Overwrite (Alt+O)
    let r5 = UiRect::new(bx, y, btn_s, btn_s);
    let resp5 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:mode_overwrite",
        r5,
        Icon::Overwrite,
        if state.collision_mode == CollisionMode::Overwrite {
            ButtonTone::Active
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp5.hovered {
        hovered_tooltip = Some((r5, "Overwrite Mode (Alt+O)"));
    }
    if resp5.clicked {
        state.collision_mode = CollisionMode::Overwrite;
        state.show_toast("Collision: Overwrite (Alt+O)");
    }
    y += btn_s + gap;

    // 6. Block (Alt+B)
    let r6 = UiRect::new(bx, y, btn_s, btn_s);
    let resp6 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:mode_block",
        r6,
        Icon::Block,
        if state.collision_mode == CollisionMode::Block {
            ButtonTone::Active
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp6.hovered {
        hovered_tooltip = Some((r6, "Block Mode — No Overlap (Alt+B)"));
    }
    if resp6.clicked {
        state.collision_mode = CollisionMode::Block;
        state.show_toast("Collision: Block (Alt+B)");
    }
    y += btn_s + gap;

    // 7. New Track (Alt+N)
    let r7 = UiRect::new(bx, y, btn_s, btn_s);
    let resp7 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "timeline:mode_new_track",
        r7,
        Icon::NewTrack,
        if state.collision_mode == CollisionMode::NewTrack {
            ButtonTone::Active
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp7.hovered {
        hovered_tooltip = Some((r7, "New Track Mode (Alt+N)"));
    }
    if resp7.clicked {
        state.collision_mode = CollisionMode::NewTrack;
        state.show_toast("Collision: New Track (Alt+N)");
    }
    y += btn_s + gap + 2.0;

    ui.push_line(
        [rail.x + 8.0, y],
        [rail.x + rail.w - 8.0, y],
        1.0,
        theme::active_theme().border_subtle,
    );
    y += 3.0;

    // 8. Design / Shape Flyout group (all 14 FIRST_SHIP tools)
    let r8 = UiRect::new(bx, y, btn_s, btn_s);
    let resp8 = draw_icon_button(
        ui,
        text,
        hits,
        input,
        "preview:tool_flyout",
        r8,
        Icon::Sparkles,
        if state.shape_flyout_open || state.design_mode_active {
            ButtonTone::AccentOutline
        } else {
            ButtonTone::Subtle
        },
        10,
    );
    if resp8.hovered {
        hovered_tooltip = Some((r8, "Vector & Shape Tools"));
    }
    if resp8.clicked {
        state.shape_flyout_open = !state.shape_flyout_open;
    }

    if state.shape_flyout_open {
        let cols = 2usize;
        let cell_w = 108.0_f32;
        let cell_h = 24.0_f32;
        let pad = 6.0_f32;
        let rows = crate::tools::ToolId::FIRST_SHIP.len().div_ceil(cols);
        let pop_w = cols as f32 * cell_w + pad * 2.0 + 4.0;
        let pop_h = rows as f32 * (cell_h + 3.0) + pad * 2.0;
        let pop_x = (rail.x - pop_w - 6.0).max(4.0);
        let pop_y = (r8.y + r8.h - pop_h).clamp(rail.y + 4.0, (rail.y + rail.h - pop_h - 4.0).max(4.0));
        let pop_r = UiRect::new(pop_x, pop_y, pop_w, pop_h);
        overlay.push_shadow(pop_r, 8.0, 12.0, theme::hex_alpha(0x000000, 0.55));
        overlay.push_rounded_rect(pop_r, theme::active_theme().bg_elevated, 8.0, theme::active_theme().border, 1.0);
        for (idx, &tool_id) in crate::tools::ToolId::FIRST_SHIP.iter().enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let tr = UiRect::new(
                pop_x + pad + col as f32 * (cell_w + 4.0),
                pop_y + pad + row as f32 * (cell_h + 3.0),
                cell_w,
                cell_h,
            );
            let label = match tool_id.shortcut_key() {
                Some(k) => format!("{} ({k})", tool_id.label()),
                None => tool_id.label().to_string(),
            };
            let is_active = state.design_mode_active && state.tool_controller.active_tool == tool_id;
            if anakot_ui::draw_text_button(
                overlay,
                text,
                hits,
                input,
                &format!("preview:design_tool:{idx}"),
                tr,
                &label,
                None,
                if is_active {
                    ButtonTone::Accent
                } else {
                    ButtonTone::Subtle
                },
                5.0,
                60,
            )
            .clicked
            {
                state.tool_controller.set_tool(tool_id);
                state.design_mode_active = true;
                state.shape_flyout_open = false;
                state.show_toast(format!("{} tool active", tool_id.label()));
            }
        }
    }

    // Crisp hover tooltip pill drawn on `overlay` right next to the tool rail
    if let Some((anchor, label)) = hovered_tooltip {
        let style = TextStyle::ui(11.0, theme::active_theme().text_primary);
        let (tw, _) = text.measure_line(label, style);
        let tip_w = (tw + 16.0).clamp(90.0, 220.0);
        let tip_h = 22.0;
        let tip_y = (anchor.y + (anchor.h - tip_h) * 0.5)
            .clamp(rail.y + 4.0, rail.y + rail.h - tip_h - 4.0);
        let tip_r = UiRect::new((rail.x - tip_w - 6.0).max(0.0), tip_y, tip_w, tip_h);
        overlay.push_shadow(tip_r, 6.0, 8.0, theme::hex_alpha(0x000000, 0.55));
        overlay.push_rounded_rect(tip_r, theme::active_theme().bg_elevated, 6.0, theme::active_theme().border, 1.0);
        text.draw_label(
            overlay,
            UiRect::new(tip_r.x + 8.0, tip_r.y, tip_r.w - 16.0, tip_r.h),
            label,
            style,
        );
    }
}


fn handle_stage_vector_tools(
    state: &mut EditorState,
    stage: UiRect,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    input: &InputState,
) {
    let mw = state.manifest.width.max(1) as f32;
    let mh = state.manifest.height.max(1) as f32;
    let scale = (stage.w / mw).min(stage.h / mh).max(1e-4);
    let mods = crate::tools::StageModifiers {
        shift: input.modifiers.shift,
        alt: input.modifiers.alt,
        primary: input.modifiers.primary(),
    };
    let to_stage = |pos: [f32; 2]| -> [f64; 2] {
        [
            f64::from((pos[0] - stage.x) / scale),
            f64::from((pos[1] - stage.y) / scale),
        ]
    };

    let inside = stage.contains(input.mouse_pos[0], input.mouse_pos[1]);
    let gesture_active = !matches!(
        state.tool_controller.gesture,
        crate::tools::pointer::GestureState::Idle
    );
    let phase = if state.shape_flyout_open {
        None
    } else if input.double_clicked && inside {
        Some(crate::tools::PointerPhase::DoubleClick)
    } else if input.mouse_pressed && inside {
        Some(crate::tools::PointerPhase::Down)
    } else if input.mouse_released && gesture_active {
        Some(crate::tools::PointerPhase::Up)
    } else if gesture_active || inside {
        Some(crate::tools::PointerPhase::Move)
    } else {
        None
    };

    if let Some(phase) = phase {
        let out = state.dispatch_stage_tool_pointer(crate::tools::StagePointerEvent {
            phase,
            stage_pos: to_stage(input.mouse_pos),
            pressure: None,
            modifiers: mods,
            button: 0,
        });
        if inside || gesture_active {
            state.cursor_kind = out.cursor.to_editor_cursor();
        }
    }

    if state.design_mode_active {
        crate::tools::render_tool_overlay(
            &state.tool_controller.overlay,
            stage,
            scale,
            overlay,
            text,
        );
    }
}

fn render_preview_rail(
    state: &mut EditorState,
    rail: UiRect,
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &mut InputState,
) {
    ui.push_rect(rail, theme::active_theme().bg_window);
    ui.push_line(
        [rail.x + rail.w - 0.5, rail.y],
        [rail.x + rail.w - 0.5, rail.y + rail.h],
        1.0,
        theme::active_theme().border_subtle,
    );

    let cx = rail.x + rail.w * 0.5;
    let btn_w = (rail.w - 10.0).clamp(28.0, 36.0);
    let bx = cx - btn_w * 0.5;
    let mut y = rail.y + 12.0;

    // 1. Live readiness check icon (or mauve AI indicator)
    let status_r = UiRect::new(bx, y, btn_w, 24.0);
    let icon_col = if state.chat.is_working() {
        theme::active_theme().accent_hover
    } else {
        theme::active_theme().status_ok
    };
    anakot_ui::draw_icon(
        ui,
        text,
        if state.chat.is_working() {
            Icon::Sparkles
        } else {
            Icon::Check
        },
        UiRect::new(cx - 7.0, status_r.y + 5.0, 14.0, 14.0),
        icon_col,
    );
    y += 30.0;

    // 2. Live FPS readout
    let fps_r = UiRect::new(rail.x + 2.0, y, rail.w - 4.0, 20.0);
    text.draw_label(
        ui,
        fps_r,
        &format!("{}", state.live_fps.round() as i32),
        TextStyle::mono(11.5, theme::active_theme().text_secondary).with_align(TextAlign::Center),
    );
    y += 28.0;

    // 3. Playback speed button (cycles x0.5 -> x1 -> x2; highlighted when non-1x)
    let speed_r = UiRect::new(bx, y, btn_w, 26.0);
    hits.register("preview:speed", speed_r, 8);
    let speed_hov = speed_r.contains(input.mouse_pos[0], input.mouse_pos[1]);
    let non_normal = (state.playback_speed - 1.0).abs() >= 0.05;
    let (speed_bg, speed_border, speed_bw, speed_fg) = if non_normal {
        (
            if speed_hov {
                theme::active_theme().accent_outline_fill_hover
            } else {
                theme::active_theme().accent_outline_fill
            },
            theme::active_theme().accent_outline_border,
            1.0,
            theme::active_theme().text_primary,
        )
    } else if speed_hov {
        (theme::active_theme().bg_input, theme::active_theme().border, 1.0, theme::active_theme().text_primary)
    } else {
        ([0.0; 4], [0.0; 4], 0.0, theme::active_theme().text_secondary)
    };
    ui.push_rounded_rect(speed_r, speed_bg, theme::active_theme().radius_control, speed_border, speed_bw);
    let speed_label = if (state.playback_speed - 0.5).abs() < 0.05 {
        "x0.5"
    } else if (state.playback_speed - 2.0).abs() < 0.05 {
        "x2"
    } else {
        "x1"
    };
    text.draw_label(
        ui,
        speed_r,
        speed_label,
        TextStyle::mono(11.0, speed_fg).with_align(TextAlign::Center),
    );
    if speed_hov && input.mouse_pressed {
        state.playback_speed = if (state.playback_speed - 1.0).abs() < 0.05 {
            2.0
        } else if (state.playback_speed - 2.0).abs() < 0.05 {
            0.5
        } else {
            1.0
        };
    }
    y += 32.0;

    // 4. Safe-area Guides toggle
    if draw_icon_button(
        ui,
        text,
        hits,
        input,
        "preview:guides",
        UiRect::new(bx, y, btn_w, btn_w),
        Icon::Guides,
        if state.show_guides {
            ButtonTone::Active
        } else {
            ButtonTone::Subtle
        },
        8,
    )
    .clicked
    {
        state.show_guides = !state.show_guides;
    }
    y += btn_w + 6.0;

    // 5. Ruler & Measure toggle (matches diagonal ruler icon in reference image 3)
    if draw_icon_button(
        ui,
        text,
        hits,
        input,
        "preview:ruler",
        UiRect::new(bx, y, btn_w, btn_w),
        Icon::Ruler,
        if state.show_ruler {
            ButtonTone::AccentOutline
        } else {
            ButtonTone::Subtle
        },
        8,
    )
    .clicked
    {
        state.show_ruler = !state.show_ruler;
        if !state.show_ruler {
            state.ruler_measure = None;
            state.show_toast("Ruler hidden");
        } else {
            state.select_object_mode = false;
            state.show_toast("Ruler ON (R) — drag on preview to measure px & angle");
        }
    }
    y += btn_w + 10.0;

    // 5. Follow AI toggle pill (ON by default — clean flat active surface)
    let follow_r = UiRect::new(bx, y, btn_w, 46.0);
    hits.register("preview:follow_ai", follow_r, 8);
    let follow_hov = follow_r.contains(input.mouse_pos[0], input.mouse_pos[1]);
    let (fill, border, fg) = if state.follow_ai {
        (
            if follow_hov {
                theme::active_theme().accent_outline_fill_hover
            } else {
                theme::active_theme().accent_outline_fill
            },
            theme::active_theme().accent_outline_border,
            theme::active_theme().text_primary,
        )
    } else if state.follow_ai_paused_by_user {
        (
            if follow_hov { theme::active_theme().bg_input } else { theme::active_theme().bg_elevated },
            theme::active_theme().status_warn,
            theme::active_theme().status_warn,
        )
    } else {
        (
            if follow_hov { theme::active_theme().bg_input } else { [0.0; 4] },
            theme::active_theme().border_subtle,
            theme::active_theme().text_muted,
        )
    };
    ui.push_rounded_rect(follow_r, fill, theme::active_theme().radius_control, border, 1.0);
    anakot_ui::draw_icon(
        ui,
        text,
        Icon::FollowAi,
        UiRect::new(cx - 7.5, follow_r.y + 7.0, 15.0, 15.0),
        fg,
    );
    text.draw_label(
        ui,
        UiRect::new(follow_r.x + 1.0, follow_r.y + 25.0, follow_r.w - 2.0, 16.0),
        if state.follow_ai { "AI" } else { "OFF" },
        TextStyle::ui_bold(9.5, fg).with_align(TextAlign::Center),
    );
    if follow_hov && input.mouse_pressed {
        state.toggle_follow_ai();
    }
}


#[allow(dead_code)]
struct TextClipStageLayout {
    box_r: UiRect,
    hit_r: UiRect,
    style: TextStyle,
    clip_op: f32,
    local_t: f64,
    is_locked: bool,
}

fn is_clip_or_track_locked(state: &EditorState, clip: &anakot_core::Clip) -> bool {
    clip.locked == Some(true)
        || state
            .manifest
            .tracks
            .iter()
            .find(|tr| tr.id == clip.track_id)
            .is_some_and(|tr| tr.locked)
}

fn eval_clip_scale_xy(clip: &anakot_core::Clip, local_t: f64) -> (f32, f32) {
    let base_scale = evaluate_clip_property_at(clip, "transform.scale", local_t)
        .unwrap_or(clip.transform.scale);
    let sx = evaluate_clip_property_at(clip, "transform.scaleX", local_t)
        .or_else(|| evaluate_clip_property_at(clip, "transform.scale_x", local_t))
        .or(clip.transform.scale_x)
        .unwrap_or(base_scale) as f32;
    let sy = evaluate_clip_property_at(clip, "transform.scaleY", local_t)
        .or_else(|| evaluate_clip_property_at(clip, "transform.scale_y", local_t))
        .or(clip.transform.scale_y)
        .unwrap_or(base_scale) as f32;
    (sx.max(0.05), sy.max(0.05))
}

fn compute_text_clip_stage_layout(
    state: &EditorState,
    clip: &anakot_core::Clip,
    stage: UiRect,
    text: &mut TextRenderer,
) -> Option<TextClipStageLayout> {
    let txt = clip.text.as_ref()?;
    if txt.text.trim().is_empty() || clip.muted == Some(true) {
        return None;
    }
    let t = state.playhead_sec;
    if t < clip.timeline_start || t > clip.timeline_end() {
        return None;
    }
    let track_visible = state
        .manifest
        .tracks
        .iter()
        .find(|tr| tr.id == clip.track_id)
        .is_none_or(|tr| !tr.hidden && !tr.muted);
    if !track_visible {
        return None;
    }
    let local_t = (t - clip.timeline_start).clamp(0.0, clip.duration);
    let base_op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
        .unwrap_or(clip.transform.opacity) as f32;
    let (trans_alpha, trans_dx, trans_dy) = match EditorState::compute_clip_transition(clip, local_t) {
        None => (1.0_f32, 0.0_f32, 0.0_f32),
        Some(tr) => tr
            .preset
            .evaluate_overlay_transform(tr.progress, stage.w, stage.h),
    };
    let clip_op = (base_op * trans_alpha).clamp(0.0, 1.0);
    if clip_op <= 0.01 {
        return None;
    }

    let sx_stage = stage.w / state.manifest.width.max(1) as f32;
    let sy_stage = stage.h / state.manifest.height.max(1) as f32;
    let dx = (evaluate_clip_property_at(clip, "transform.x", local_t)
        .unwrap_or(clip.transform.x) as f32)
        * sx_stage
        + trans_dx;
    let dy = (evaluate_clip_property_at(clip, "transform.y", local_t)
        .unwrap_or(clip.transform.y) as f32)
        * sy_stage
        + trans_dy;
    let (_, scale_y) = eval_clip_scale_xy(clip, local_t);
    let scaled_fs = (txt.size as f32 * sy_stage * scale_y).clamp(11.0, 140.0);
    let scaled_lh = (scaled_fs * state.text_line_height.clamp(0.8, 2.4)).max(scaled_fs + 2.0);
    let ui_align = match txt.align {
        CoreTextAlign::Left => TextAlign::Left,
        CoreTextAlign::Center => TextAlign::Center,
        CoreTextAlign::Right => TextAlign::Right,
    };
    let is_mono = txt
        .font_family
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("monospace"));
    let is_bold = txt.bold.unwrap_or(true);
    let mut fg = parse_hex_rgba(&txt.color, theme::active_theme().text_primary);
    fg[3] *= clip_op;

    let y_frac = match txt.valign {
        Some(CoreTextValign::Top) => 0.08,
        Some(CoreTextValign::Middle) => 0.42,
        Some(CoreTextValign::Bottom) | None => 0.72,
    };
    let box_w = (stage.w * 0.84).max(40.0);
    let box_h = (stage.h * 0.24).max(scaled_lh + 8.0);
    let box_r = UiRect::new(
        stage.x + stage.w * 0.08 + dx,
        stage.y + stage.h * y_frac + dy,
        box_w,
        box_h,
    );
    let style = TextStyle {
        font_size: scaled_fs,
        line_height: scaled_lh,
        color: fg,
        bold: is_bold,
        monospace: is_mono,
        align: ui_align,
    };

    // Tight interactive hit-box aligned to the rendered text lines so clicking
    // anywhere on the text grabs it accurately.
    let mut max_line_w = 0.0_f32;
    for line in txt.text.split('\n') {
        let (lw, _) = text.measure_line(line, style);
        max_line_w = max_line_w.max(lw);
    }
    let hit_w = (max_line_w + 24.0).clamp(72.0_f32.min(box_w), box_w);
    let measured_h = text.measure_wrapped_height(&txt.text, box_w, style);
    let hit_h = (measured_h + 18.0).clamp(32.0, box_h.max(40.0));
    let hit_x = match txt.align {
        CoreTextAlign::Left => box_r.x - 6.0,
        CoreTextAlign::Center => box_r.x + (box_r.w - hit_w) * 0.5,
        CoreTextAlign::Right => box_r.x + box_r.w - hit_w + 6.0,
    };
    let hit_r = UiRect::new(hit_x, box_r.y - 6.0, hit_w, hit_h);

    Some(TextClipStageLayout {
        box_r,
        hit_r,
        style,
        clip_op,
        local_t,
        is_locked: is_clip_or_track_locked(state, clip),
    })
}

fn upsert_keyframe_at_time(
    clip: &mut anakot_core::Clip,
    path: &str,
    local_t: f64,
    value: f64,
) {
    let clamped_t = local_t.clamp(0.0, clip.duration.max(0.0));
    if let Some(list) = clip.keyframes.as_mut().and_then(|m| m.get_mut(path)) {
        if !list.is_empty() {
            const EPS_TIME: f64 = 0.005;
            if let Some(existing) = list.iter_mut().find(|k| (k.time - clamped_t).abs() <= EPS_TIME) {
                existing.value = value;
            } else {
                let id = format!("kf-{path}-{}", uuid::Uuid::new_v4().simple());
                list.push(anakot_core::Keyframe {
                    id,
                    time: clamped_t,
                    value,
                    easing: EasingType::EaseInOut,
                });
                list.sort_by(|a, b| a.time.total_cmp(&b.time));
            }
        }
    }
}

/// Handle direct Pointer (`V`) click-and-drag positioning on the preview stage
/// for text layers, media clips, and MotionScenes.
fn handle_stage_pointer_move(
    state: &mut EditorState,
    stage: UiRect,
    text: &mut TextRenderer,
    input: &InputState,
) {
    if stage.w <= 2.0 || stage.h <= 2.0 {
        return;
    }

    // Update an active stage clip drag even if cursor leaves the stage slightly.
    if let Some(ActiveDrag::MoveStageClip {
        clip_id,
        start_mouse,
        initial_x,
        initial_y,
        local_t,
        ..
    }) = state.active_drag.clone()
    {
        if input.mouse_down {
            let proj_w = state.manifest.width.max(1) as f64;
            let proj_h = state.manifest.height.max(1) as f64;
            let dx_proj = (input.mouse_pos[0] - start_mouse[0]) as f64 * (proj_w / stage.w as f64);
            let dy_proj = (input.mouse_pos[1] - start_mouse[1]) as f64 * (proj_h / stage.h as f64);
            let next_x = (initial_x + dx_proj).clamp(-proj_w * 1.5, proj_w * 1.5);
            let next_y = (initial_y + dy_proj).clamp(-proj_h * 1.5, proj_h * 1.5);
            if let Some(c) = state.manifest.clips.iter_mut().find(|c| c.id == clip_id) {
                c.transform.x = next_x;
                c.transform.y = next_y;
                upsert_keyframe_at_time(c, "transform.x", local_t, next_x);
                upsert_keyframe_at_time(c, "transform.y", local_t, next_y);
            }
        }
        return;
    }

    if state.active_tool != TimelineTool::Pointer
        || state.select_object_mode
        || state.show_ruler
        || state.welcome_active
        || !input.mouse_pressed
        || state.active_drag.is_some()
        || !stage.contains(input.mouse_pos[0], input.mouse_pos[1])
    {
        return;
    }

    let mx = input.mouse_pos[0];
    let my = input.mouse_pos[1];

    // 1. Hit-test visible unlocked text clips (currently selected first, then highest channel).
    let primary_id = state.selected_clip_ids.first().cloned();
    let mut text_hits: Vec<(bool, i32, String, f64, f64, f64)> = Vec::new();
    for clip in &state.manifest.clips {
        let Some(layout) = compute_text_clip_stage_layout(state, clip, stage, text) else {
            continue;
        };
        if layout.is_locked || !layout.hit_r.contains(mx, my) {
            continue;
        }
        let ch = state
            .manifest
            .tracks
            .iter()
            .find(|tr| tr.id == clip.track_id)
            .map(|tr| channel_of_track(tr, &state.manifest.tracks))
            .unwrap_or(1);
        let init_x = evaluate_clip_property_at(clip, "transform.x", layout.local_t)
            .unwrap_or(clip.transform.x);
        let init_y = evaluate_clip_property_at(clip, "transform.y", layout.local_t)
            .unwrap_or(clip.transform.y);
        let is_selected = primary_id.as_deref() == Some(clip.id.as_str());
        text_hits.push((is_selected, ch, clip.id.clone(), init_x, init_y, layout.local_t));
    }
    text_hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    if let Some((_, _, clip_id, init_x, init_y, local_t)) = text_hits.pop() {
        if primary_id.as_deref() != Some(clip_id.as_str()) {
            state.select_single_clip(Some(clip_id.clone()));
        }
        state.active_drag = Some(ActiveDrag::MoveStageClip {
            clip_id,
            start_mouse: input.mouse_pos,
            initial_x: init_x,
            initial_y: init_y,
            local_t,
            initial_manifest: state.manifest.clone(),
        });
        return;
    }

    // 2. Fallback: allow dragging the active unlocked MotionScene or Media visual clip on stage.
    let active_target = state
        .active_stage_scene()
        .map(|(clip, _, local_t, _, _)| (clip.id.clone(), local_t))
        .or_else(|| {
            let t = state.playhead_sec;
            state
                .manifest
                .clips
                .iter()
                .filter(|c| {
                    c.kind == anakot_core::TrackKind::Video
                        && c.muted != Some(true)
                        && c.text.is_none()
                        && t >= c.timeline_start
                        && t <= c.timeline_end()
                        && c.source_path.as_deref().is_some_and(|s| !s.trim().is_empty())
                })
                .filter_map(|c| {
                    let tr = state.manifest.tracks.iter().find(|tr| tr.id == c.track_id)?;
                    if tr.hidden || tr.muted {
                        return None;
                    }
                    let ch = channel_of_track(tr, &state.manifest.tracks);
                    Some((ch, c.id.clone(), (t - c.timeline_start).clamp(0.0, c.duration)))
                })
                .max_by_key(|(ch, _, _)| *ch)
                .map(|(_, id, lt)| (id, lt))
        });

    if let Some((clip_id, local_t)) = active_target {
        let Some(clip) = state.manifest.clips.iter().find(|c| c.id == clip_id) else {
            return;
        };
        if is_clip_or_track_locked(state, clip) {
            return;
        }
        let init_x = evaluate_clip_property_at(clip, "transform.x", local_t)
            .unwrap_or(clip.transform.x);
        let init_y = evaluate_clip_property_at(clip, "transform.y", local_t)
            .unwrap_or(clip.transform.y);
        if primary_id.as_deref() != Some(clip_id.as_str()) {
            state.select_single_clip(Some(clip_id.clone()));
        }
        state.active_drag = Some(ActiveDrag::MoveStageClip {
            clip_id,
            start_mouse: input.mouse_pos,
            initial_x: init_x,
            initial_y: init_y,
            local_t,
            initial_manifest: state.manifest.clone(),
        });
    }
}

/// Handle click-drag object selection directly on the preview stage while the
/// Adobe-style Select Object tool is active.
fn handle_stage_object_selection(
    state: &mut EditorState,
    stage: UiRect,
    text: &mut TextRenderer,
    _hits: &mut HitMap,
    input: &mut InputState,
) {
    if stage.w <= 2.0 || stage.h <= 2.0 {
        return;
    }
    let inside_stage = stage.contains(input.mouse_pos[0], input.mouse_pos[1]);

    if state.select_object_mode
        && input.mouse_pressed
        && inside_stage
        && state.active_drag.is_none()
        && !state.welcome_active
    {
        state.active_drag = Some(ActiveDrag::StageObjectSelect {
            origin: input.mouse_pos,
        });
        state.stage_selection_rect = Some(UiRect::new(input.mouse_pos[0], input.mouse_pos[1], 1.0, 1.0));
    }

    let drag_origin = match &state.active_drag {
        Some(ActiveDrag::StageObjectSelect { origin }) => Some(*origin),
        _ => None,
    };
    if let Some(origin) = drag_origin {
        let drag_rect = selection_rect_from_drag(origin, input.mouse_pos, stage);
        state.stage_selection_rect = Some(drag_rect);
        if input.mouse_released {
            finish_stage_object_selection(state, stage, drag_rect, text);
            if matches!(state.active_drag, Some(ActiveDrag::StageObjectSelect { .. })) {
                state.active_drag = None;
            }
            state.stage_selection_rect = None;
        }
    }
}

fn selection_rect_from_drag(origin: [f32; 2], current: [f32; 2], stage: UiRect) -> UiRect {
    let cx0 = origin[0].clamp(stage.x, stage.x + stage.w);
    let cy0 = origin[1].clamp(stage.y, stage.y + stage.h);
    let cx1 = current[0].clamp(stage.x, stage.x + stage.w);
    let cy1 = current[1].clamp(stage.y, stage.y + stage.h);
    let dx = (cx1 - cx0).abs();
    let dy = (cy1 - cy0).abs();
    if dx < 4.0 && dy < 4.0 {
        // Treat a click/tiny drag as a 6px probe around the pointer.
        let r = 3.0;
        let x0 = (cx0 - r).clamp(stage.x, stage.x + stage.w);
        let y0 = (cy0 - r).clamp(stage.y, stage.y + stage.h);
        let x1 = (cx0 + r).clamp(stage.x, stage.x + stage.w);
        let y1 = (cy0 + r).clamp(stage.y, stage.y + stage.h);
        return UiRect::new(x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0));
    }
    let x0 = cx0.min(cx1);
    let y0 = cy0.min(cy1);
    UiRect::new(x0, y0, (cx1 - cx0).abs().max(1.0), (cy1 - cy0).abs().max(1.0))
}

/// Build selectable preview-stage objects mapped into screen-space rects.
fn stage_object_candidates(
    state: &EditorState,
    stage: UiRect,
    text: &mut TextRenderer,
) -> Vec<(StageObjectSelection, UiRect)> {
    let mut out = Vec::new();
    if stage.w <= 2.0 || stage.h <= 2.0 {
        return out;
    }

    if let Some((clip, scene, local_t, trans, _mods)) = state.active_stage_scene() {
        let frame = evaluate_scene(scene, local_t);
        let sx = stage.w / frame.width.max(1) as f32;
        let sy = stage.h / frame.height.max(1) as f32;
        let clip_opacity = evaluate_clip_property_at(clip, "transform.opacity", local_t)
            .unwrap_or(clip.transform.opacity) as f32;
        let clip_dx = (evaluate_clip_property_at(clip, "transform.x", local_t)
            .unwrap_or(clip.transform.x) as f32)
            * sx;
        let clip_dy = (evaluate_clip_property_at(clip, "transform.y", local_t)
            .unwrap_or(clip.transform.y) as f32)
            * sy;
        let (trans_alpha, trans_dx, trans_dy) = match trans {
            None => (1.0_f32, 0.0_f32, 0.0_f32),
            Some(tr) => tr
                .preset
                .evaluate_overlay_transform(tr.progress, stage.w, stage.h),
        };
        if trans_alpha > 0.01 && clip_opacity > 0.01 {
            for prim in &frame.primitives {
                if prim.opacity <= 0.01 {
                    continue;
                }
                let rx = stage.x + prim.bounds[0] * sx + trans_dx + clip_dx;
                let ry = stage.y + prim.bounds[1] * sy + trans_dy + clip_dy;
                let rw = (prim.bounds[2] * sx * prim.scale[0].abs().max(0.05)).max(1.0);
                let rh = (prim.bounds[3] * sy * prim.scale[1].abs().max(0.05)).max(1.0);
                let screen_rect = UiRect::new(rx, ry, rw, rh);
                let norm_bounds = [
                    ((rx - stage.x) / stage.w).clamp(0.0, 1.0),
                    ((ry - stage.y) / stage.h).clamp(0.0, 1.0),
                    (rw / stage.w).clamp(0.0, 1.0),
                    (rh / stage.h).clamp(0.0, 1.0),
                ];
                let layer_name = scene
                    .layers
                    .iter()
                    .find(|l| l.id == prim.layer_id)
                    .and_then(|l| l.name.clone())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| prim.layer_id.clone());
                let kind_label = match &prim.kind {
                    EvaluatedPrimitiveKind::Text { .. } => "Text",
                    EvaluatedPrimitiveKind::Image { .. } => "Image",
                    EvaluatedPrimitiveKind::ShaderQuad { .. } => "Effect",
                    _ => "Shape",
                };
                out.push((
                    StageObjectSelection {
                        clip_id: clip.id.clone(),
                        object_id: prim.layer_id.clone(),
                        name: layer_name,
                        kind_label: kind_label.to_string(),
                        norm_bounds,
                    },
                    screen_rect,
                ));
            }
        }
    }

    // Clip-level text overlays (caption/text strips rendered outside MotionScenes).
    for clip in &state.manifest.clips {
        let Some(layout) = compute_text_clip_stage_layout(state, clip, stage, text) else {
            continue;
        };
        let screen_rect = layout.hit_r;
        let norm_bounds = [
            ((screen_rect.x - stage.x) / stage.w).clamp(0.0, 1.0),
            ((screen_rect.y - stage.y) / stage.h).clamp(0.0, 1.0),
            (screen_rect.w / stage.w).clamp(0.0, 1.0),
            (screen_rect.h / stage.h).clamp(0.0, 1.0),
        ];
        out.push((
            StageObjectSelection {
                clip_id: clip.id.clone(),
                object_id: format!("text:{}", clip.id),
                name: clip.name.clone(),
                kind_label: "Text".to_string(),
                norm_bounds,
            },
            screen_rect,
        ));
    }

    out
}

fn finish_stage_object_selection(
    state: &mut EditorState,
    stage: UiRect,
    selection_rect: UiRect,
    text: &mut TextRenderer,
) {
    let candidates = stage_object_candidates(state, stage, text);
    let mut best: Option<(bool, f32, f32, StageObjectSelection)> = None;
    for (candidate, screen_rect) in candidates {
        let inter = screen_rect.intersect(selection_rect);
        let area = inter.w.max(0.0) * inter.h.max(0.0);
        if area <= 0.01 {
            continue;
        }
        let cand_area = (screen_rect.w * screen_rect.h).max(1.0);
        let coverage = area / cand_area;
        let is_foreground = candidate.norm_bounds[2] * candidate.norm_bounds[3] < 0.85;
        let replace = match &best {
            None => true,
            Some((best_fg, best_cov, best_area, _)) => {
                (is_foreground && !best_fg)
                    || (is_foreground == *best_fg
                        && (coverage > *best_cov + 1e-4
                            || ((coverage - *best_cov).abs() <= 1e-4 && area >= *best_area - 1e-4)))
            }
        };
        if replace {
            best = Some((is_foreground, coverage, area, candidate));
        }
    }
    match best {
        Some((_, _, _, selection)) => {
            state.select_stage_object(selection);
        }
        None => {
            state.clear_stage_selected_object();
            state.show_toast("No object in selection");
        }
    }
}

/// Draw selection marquee and selected object highlight on the preview stage overlay.
fn render_stage_selection_overlay(
    state: &EditorState,
    stage: UiRect,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
) {
    if let Some(rect) = state.stage_selection_rect {
        let clamped = UiRect::new(
            rect.x.clamp(stage.x, stage.x + stage.w),
            rect.y.clamp(stage.y, stage.y + stage.h),
            rect.w.min(stage.w).max(1.0),
            rect.h.min(stage.h).max(1.0),
        );
        overlay.push_rounded_rect(
            clamped,
            theme::hex_alpha(0xcba6f7, 0.16),
            2.0,
            theme::active_theme().accent_hover,
            1.5,
        );
        // Corner brackets
        let arm = 10.0_f32.min(clamped.w * 0.35).min(clamped.h * 0.35);
        let x0 = clamped.x;
        let y0 = clamped.y;
        let x1 = clamped.x + clamped.w;
        let y1 = clamped.y + clamped.h;
        for (a, b) in [
            ([x0, y0], [x0 + arm, y0]),
            ([x0, y0], [x0, y0 + arm]),
            ([x1, y0], [x1 - arm, y0]),
            ([x1, y0], [x1, y0 + arm]),
            ([x0, y1], [x0 + arm, y1]),
            ([x0, y1], [x0, y1 - arm]),
            ([x1, y1], [x1 - arm, y1]),
            ([x1, y1], [x1, y1 - arm]),
        ] {
            overlay.push_line(a, b, 2.0, theme::active_theme().accent_hover);
        }
    }

    if let Some(sel) = &state.stage_selected_object {
        let r = sel.screen_bounds(stage);
        if r.w > 1.0 && r.h > 1.0 {
            overlay.push_rounded_rect(
                r,
                theme::hex_alpha(0xcba6f7, 0.06),
                2.0,
                theme::with_alpha(theme::active_theme().accent_hover, 0.85),
                1.25,
            );
            let arm = 9.0_f32.min(r.w * 0.35).min(r.h * 0.35);
            let x0 = r.x;
            let y0 = r.y;
            let x1 = r.x + r.w;
            let y1 = r.y + r.h;
            for (a, b) in [
                ([x0, y0], [x0 + arm, y0]),
                ([x0, y0], [x0, y0 + arm]),
                ([x1, y0], [x1 - arm, y0]),
                ([x1, y0], [x1, y0 + arm]),
                ([x0, y1], [x0 + arm, y1]),
                ([x0, y1], [x0, y1 - arm]),
                ([x1, y1], [x1 - arm, y1]),
                ([x1, y1], [x1, y1 - arm]),
            ] {
                overlay.push_line(a, b, 2.0, theme::active_theme().accent_hover);
            }
            let label = format!("{} · {}", sel.kind_label, sel.name);
            let style = TextStyle::ui_bold(10.5, theme::active_theme().text_primary);
            let (tw, _) = text.measure_line(&label, style);
            let pill_w = (tw + 16.0).clamp(60.0, (stage.w - 12.0).max(60.0));
            let pill_h = 20.0;
            let pill_y = if r.y - pill_h - 4.0 >= stage.y {
                r.y - pill_h - 4.0
            } else {
                (r.y + 4.0).min(stage.y + stage.h - pill_h - 4.0)
            };
            let pill_x = r.x.clamp(stage.x + 4.0, (stage.x + stage.w - pill_w - 4.0).max(stage.x + 4.0));
            let pill_r = UiRect::new(pill_x, pill_y, pill_w, pill_h);
            overlay.push_rounded_rect(pill_r, theme::active_theme().bg_elevated, 5.0, theme::active_theme().accent, 1.0);
            text.draw_label(
                overlay,
                UiRect::new(pill_r.x + 8.0, pill_r.y, pill_r.w - 16.0, pill_r.h),
                &label,
                style,
            );
        }
    } else if state.select_object_mode && state.stage_selection_rect.is_none() {
        let hint = "Select Object — drag over an object on the stage";
        let style = TextStyle::ui(11.0, theme::active_theme().text_primary);
        let (tw, _) = text.measure_line(hint, style);
        let w = (tw + 20.0).min(stage.w - 16.0);
        let pill_r = UiRect::new(stage.x + (stage.w - w) * 0.5, stage.y + 10.0, w, 24.0);
        overlay.push_rounded_rect(
            pill_r,
            theme::with_alpha(theme::active_theme().bg_window, 0.90),
            12.0,
            theme::active_theme().accent,
            1.0,
        );
        text.draw_label(
            overlay,
            UiRect::new(pill_r.x + 8.0, pill_r.y, pill_r.w - 16.0, pill_r.h),
            hint,
            style,
        );
    }
}

fn render_transport_bar(
    state: &mut EditorState,
    bar: UiRect,
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &mut InputState,
) {
    ui.push_rect(bar, theme::active_theme().bg_window);
    ui.push_line([bar.x, bar.y + 0.5], [bar.x + bar.w, bar.y + 0.5], 1.0, theme::active_theme().border_subtle);

    let compact = bar.w < 420.0;
    let btn_s = if compact { 24.0 } else { 28.0 };
    let gap = if compact { 3.0 } else { 4.0 };
    let pad_x = if compact { 8.0 } else { 14.0 };
    let by = bar.y + (bar.h - btn_s) * 0.5;
    let mut lx = bar.x + pad_x;

    // << Rewind
    if draw_icon_button(
        ui,
        text,
        hits,
        input,
        "transport:rewind",
        UiRect::new(lx, by, btn_s, btn_s),
        Icon::Rewind,
        ButtonTone::Subtle,
        8,
    )
    .clicked
    {
        let target = (state.playhead_sec - 1.0).max(0.0);
        state.user_scrub_to(target);
    }
    lx += btn_s + gap;

    // Play / Pause
    if draw_icon_button(
        ui,
        text,
        hits,
        input,
        "transport:play_pause",
        UiRect::new(lx, by, btn_s + 4.0, btn_s),
        if state.is_playing { Icon::Pause } else { Icon::Play },
        if state.is_playing {
            ButtonTone::Accent
        } else {
            ButtonTone::Filled
        },
        8,
    )
    .clicked
    {
        state.is_playing = !state.is_playing;
    }
    lx += btn_s + 4.0 + gap;

    // >> FastForward
    if draw_icon_button(
        ui,
        text,
        hits,
        input,
        "transport:forward",
        UiRect::new(lx, by, btn_s, btn_s),
        Icon::FastForward,
        ButtonTone::Subtle,
        8,
    )
    .clicked
    {
        let target = (state.playhead_sec + 1.0).min(state.total_duration_sec());
        state.user_scrub_to(target);
    }
    lx += btn_s + if compact { 10.0 } else { 14.0 };

    // Right side: Fullscreen button + responsive tabular timecode readout
    let fs_r = UiRect::new(bar.x + bar.w - btn_s - pad_x, by, btn_s, btn_s);
    if draw_icon_button(
        ui,
        text,
        hits,
        input,
        "transport:fullscreen",
        fs_r,
        Icon::Fullscreen,
        if state.layout_cfg.fullscreen_preview {
            ButtonTone::Active
        } else {
            ButtonTone::Subtle
        },
        8,
    )
    .clicked
    {
        state.toggle_preview_workspace();
    }

    let tc_text = if compact {
        state.format_timecode(state.playhead_sec)
    } else {
        format!(
            "{} / {}",
            state.format_timecode(state.playhead_sec),
            state.format_timecode(state.total_duration_sec())
        )
    };
    let tc_style = TextStyle::mono(if compact { 11.0 } else { 12.0 }, theme::active_theme().text_primary)
        .with_align(TextAlign::Right);
    let (measured_tc_w, _) = text.measure_line(&tc_text, tc_style);
    let tc_w = (measured_tc_w + 8.0).min((fs_r.x - lx - 12.0).max(60.0));
    let tc_r = UiRect::new(fs_r.x - tc_w - 8.0, bar.y, tc_w, bar.h);
    text.draw_label(ui, tc_r, &tc_text, tc_style);

    // Center mauve scrubber slider: strictly bounded between `lx` and `tc_r.x` with knob clearance
    let slider_avail = tc_r.x - lx - 14.0;
    if slider_avail >= 24.0 {
        let slider_r = UiRect::new(lx, bar.y + (bar.h - 22.0) * 0.5, slider_avail, 22.0);
        let total = state.total_duration_sec().max(0.01);
        let norm = (state.playhead_sec / total).clamp(0.0, 1.0) as f32;
        let dragging = matches!(state.active_drag, Some(ActiveDrag::ScrubTransport));
        let (started, ptr_t) = draw_slider(
            ui,
            hits,
            input,
            "transport:scrubber",
            slider_r,
            norm,
            dragging,
            8,
        );
        if started {
            state.active_drag = Some(ActiveDrag::ScrubTransport);
            state.user_scrub_to(ptr_t as f64 * total);
        } else if dragging && input.mouse_down {
            let t = ((input.mouse_pos[0] - slider_r.x) / slider_r.w.max(1.0)).clamp(0.0, 1.0);
            state.user_scrub_to(t as f64 * total);
        }
    }
}

/// Render crisp `cosmic-text` MotionScene text layers, safe-area guides, and
/// Follow-AI toast overlays directly ON TOP of the blitted `StageCompositor` viewport.
pub fn render_preview_stage_overlay(
    state: &EditorState,
    stage: UiRect,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
) {
    overlay.push_clip(stage);

    let mut drew_stage_content = false;

    if let Some((clip, scene, local_t, trans, _mods)) = state.active_stage_scene() {
        drew_stage_content = true;
        let frame = evaluate_scene(scene, local_t);
        let sx = stage.w / frame.width.max(1) as f32;
        let sy = stage.h / frame.height.max(1) as f32;

        // Evaluate keyframed clip transform opacity & position offset.
        let clip_opacity = evaluate_clip_property_at(clip, "transform.opacity", local_t)
            .unwrap_or(clip.transform.opacity) as f32;
        let clip_dx = (evaluate_clip_property_at(clip, "transform.x", local_t)
            .unwrap_or(clip.transform.x) as f32)
            * sx;
        let clip_dy = (evaluate_clip_property_at(clip, "transform.y", local_t)
            .unwrap_or(clip.transform.y) as f32)
            * sy;

        // Match StageCompositor 29-preset transition opacity & slide offset for crisp text layers.
        let (trans_alpha, trans_dx, trans_dy) = match trans {
            None => (1.0_f32, 0.0_f32, 0.0_f32),
            Some(tr) => tr
                .preset
                .evaluate_overlay_transform(tr.progress, stage.w, stage.h),
        };

        for prim in &frame.primitives {
            if let EvaluatedPrimitiveKind::Text {
                content,
                font_size,
                color,
                font_weight,
                align,
                line_height,
            } = &prim.kind
            {
                let rx = stage.x + prim.bounds[0] * sx + trans_dx + clip_dx;
                let ry = stage.y + prim.bounds[1] * sy + trans_dy + clip_dy;
                let rw = (prim.bounds[2] * sx).max(20.0);
                let rh = (prim.bounds[3] * sy).max(16.0);
                let scaled_fs = (*font_size * sy * prim.scale[1]).clamp(8.0, 120.0);
                let scaled_lh = (scaled_fs * *line_height).max(scaled_fs + 2.0);
                let mut col = *color;
                col[3] *= prim.opacity * clip_opacity * trans_alpha;
                if col[3] <= 0.01 {
                    continue;
                }
                let ui_align = match align {
                    CoreTextAlign::Left => TextAlign::Left,
                    CoreTextAlign::Center => TextAlign::Center,
                    CoreTextAlign::Right => TextAlign::Right,
                };
                text.draw_stage_text(
                    overlay,
                    UiRect::new(rx, ry, rw, rh),
                    content,
                    TextStyle {
                        font_size: scaled_fs,
                        line_height: scaled_lh,
                        color: col,
                        bold: *font_weight >= 600,
                        monospace: false,
                        align: ui_align,
                    },
                );
            }
        }
    }

    // Check if any visible visual clip (Background, Color, Shape, Paint, Text, Motion, Movie, Image)
    // is active at the playhead so the empty-stage message never overlays GPU-composited content.
    if !drew_stage_content {
        let t = state.playhead_sec;
        drew_stage_content = state.manifest.clips.iter().any(|c| {
            if c.muted == Some(true) || t < c.timeline_start || t >= c.timeline_end() {
                return false;
            }
            let track = state.manifest.tracks.iter().find(|tr| tr.id == c.track_id);
            if track.is_some_and(|tr| tr.hidden) {
                return false;
            }
            let st = c
                .strip_type
                .unwrap_or_else(|| anakot_core::infer_strip_type(c));
            c.kind != anakot_core::TrackKind::Audio && st != anakot_core::StripType::Sound
        });
    }

    // Clip-level `TextStripData` glyphs are GPU-composited in ascending track channel order via
    // `StageCompositor::render_vector_layer_lod`. Here we only compute the selection frame for the
    // selected Text clip (when not actively inline-editing it on canvas).
    let primary_sel_id = state.selected_clip_ids.first().map(String::as_str);
    let mut selected_text_bounds: Option<(UiRect, f64, f64)> = None;
    if let Some(sel_id) = primary_sel_id {
        if !state.inline_text_edit.is_editing_clip(sel_id) {
            if let Some(clip) = state.manifest.clips.iter().find(|c| c.id == sel_id) {
                if clip.text.is_some() {
                    if let Some(tlayout) = compute_text_clip_stage_layout(state, clip, stage, text)
                    {
                        drew_stage_content = true;
                        let px = evaluate_clip_property_at(clip, "transform.x", tlayout.local_t)
                            .unwrap_or(clip.transform.x);
                        let py = evaluate_clip_property_at(clip, "transform.y", tlayout.local_t)
                            .unwrap_or(clip.transform.y);
                        selected_text_bounds = Some((tlayout.hit_r, px, py));
                    }
                }
            }
        }
    }

    // Draw interactive move frame around selected text layer in Pointer (V) mode.
    if state.active_tool == TimelineTool::Pointer
        && !state.select_object_mode
        && !state.show_ruler
    {
        if let Some((hr, px, py)) = selected_text_bounds {
            overlay.push_rounded_rect(
                hr,
                [0.0; 4],
                4.0,
                theme::with_alpha(theme::active_theme().accent_hover, 0.85),
                1.25,
            );
            for (cx, cy) in [
                (hr.x, hr.y),
                (hr.x + hr.w, hr.y),
                (hr.x, hr.y + hr.h),
                (hr.x + hr.w, hr.y + hr.h),
            ] {
                overlay.push_circle(cx, cy, 3.5, theme::active_theme().accent_hover, theme::hex(0x11111b), 1.0);
            }
            if matches!(state.active_drag, Some(ActiveDrag::MoveStageClip { .. })) {
                let badge_txt = format!("X: {px:.0} px · Y: {py:.0} px");
                let bstyle = TextStyle::mono(10.0, theme::active_theme().text_primary).with_align(TextAlign::Center);
                let (tw, _) = text.measure_line(&badge_txt, bstyle);
                let bw = (tw + 14.0).clamp(96.0, (stage.w - 16.0).max(96.0));
                let by = if hr.y - 24.0 >= stage.y + 4.0 {
                    hr.y - 24.0
                } else {
                    (hr.y + hr.h + 4.0).min(stage.y + stage.h - 24.0)
                };
                let bx = (hr.x + (hr.w - bw) * 0.5)
                    .clamp(stage.x + 4.0, (stage.x + stage.w - bw - 4.0).max(stage.x + 4.0));
                let br = UiRect::new(bx, by, bw, 20.0);
                overlay.push_rounded_rect(
                    br,
                    theme::hex_alpha(0x11111b, 0.92),
                    5.0,
                    theme::active_theme().accent,
                    1.0,
                );
                text.draw_label(overlay, br, &badge_txt, bstyle);
            }
        }
    }

    match &state.stage_media_status {
        Some(StageMediaStatus::Ready) => {
            drew_stage_content = true;
        }
        Some(StageMediaStatus::Loading) => {
            drew_stage_content = true;
            text.draw_label(
                overlay,
                stage,
                "Decoding video frame…",
                TextStyle::ui(12.5, theme::active_theme().text_muted).with_align(TextAlign::Center),
            );
        }
        Some(StageMediaStatus::Error(err)) => {
            drew_stage_content = true;
            let short = if err.chars().count() > 64 {
                let mut s: String = err.chars().take(61).collect();
                s.push_str("...");
                s
            } else {
                err.clone()
            };
            text.draw_label(
                overlay,
                UiRect::new(stage.x + 12.0, stage.y, (stage.w - 24.0).max(40.0), stage.h),
                &format!("Preview unavailable: {short}"),
                TextStyle::ui(12.0, theme::active_theme().text_muted).with_align(TextAlign::Center),
            );
        }
        None => {}
    }

    if !drew_stage_content {
        // Empty stage state
        text.draw_label(
            overlay,
            stage,
            "No active video clip at playhead",
            TextStyle::ui(13.0, theme::active_theme().text_muted).with_align(TextAlign::Center),
        );
    }

    // Optional safe-area guides (10% action safe, 20% title safe, center crosshair)
    if state.show_guides {
        let guide_col = theme::hex_alpha(0xb4befe, 0.45);
        let m1x = stage.w * 0.05;
        let m1y = stage.h * 0.05;
        overlay.push_rounded_rect(
            UiRect::new(stage.x + m1x, stage.y + m1y, stage.w - m1x * 2.0, stage.h - m1y * 2.0),
            [0.0; 4],
            0.0,
            guide_col,
            1.0,
        );
        let m2x = stage.w * 0.10;
        let m2y = stage.h * 0.10;
        overlay.push_rounded_rect(
            UiRect::new(stage.x + m2x, stage.y + m2y, stage.w - m2x * 2.0, stage.h - m2y * 2.0),
            [0.0; 4],
            0.0,
            theme::hex_alpha(0x89b4fa, 0.45),
            1.0,
        );
        let cx = stage.x + stage.w * 0.5;
        let cy = stage.y + stage.h * 0.5;
        overlay.push_line([cx - 10.0, cy], [cx + 10.0, cy], 1.0, guide_col);
        overlay.push_line([cx, cy - 10.0], [cx, cy + 10.0], 1.0, guide_col);
    }

    // Select Object marquee / selected object highlight overlay
    render_stage_selection_overlay(state, stage, overlay, text);

    // Optional interactive pixel Ruler & Measurement guides along top/left edges of stage
    if state.show_ruler {
        render_stage_ruler_overlay(state, stage, overlay, text);
    }

    // Floating Follow-AI status / toast badge at top-center of stage
    if let Some((msg, alpha_rem)) = &state.toast {
        let a = (*alpha_rem).clamp(0.0, 1.0);
        let (tw, _) = text.measure_line(msg, TextStyle::ui(11.5, theme::active_theme().text_primary));
        let pill_w = (tw + 26.0).clamp(110.0, stage.w - 24.0);
        let pill_r = UiRect::new(stage.x + (stage.w - pill_w) * 0.5, stage.y + 10.0, pill_w, 26.0);
        overlay.push_rounded_rect(
            pill_r,
            theme::with_alpha(theme::active_theme().bg_elevated, 0.94 * a),
            13.0,
            theme::with_alpha(theme::active_theme().accent, 0.85 * a),
            1.0,
        );
        text.draw_label(
            overlay,
            UiRect::new(pill_r.x + 10.0, pill_r.y, pill_r.w - 20.0, pill_r.h),
            msg,
            TextStyle::ui(11.5, theme::with_alpha(theme::active_theme().text_primary, a)).with_align(TextAlign::Center),
        );
    }

    overlay.pop_clip();
}

/// Interactive drag-to-measure ruler + live cursor coordinate ticks when Ruler mode is active.
fn handle_stage_ruler_measure(
    state: &mut EditorState,
    stage: UiRect,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    input: &InputState,
) {
    if !state.show_ruler || stage.w <= 20.0 || stage.h <= 20.0 {
        return;
    }

    let inside_stage = stage.contains(input.mouse_pos[0], input.mouse_pos[1]);
    if !state.select_object_mode
        && input.mouse_pressed
        && inside_stage
        && state.active_drag.is_none()
        && !state.welcome_active
    {
        let p = [
            input.mouse_pos[0].clamp(stage.x, stage.x + stage.w),
            input.mouse_pos[1].clamp(stage.y, stage.y + stage.h),
        ];
        state.active_drag = Some(ActiveDrag::MeasureRuler { origin: p });
        state.ruler_measure = Some((p, p));
    }

    if let Some(ActiveDrag::MeasureRuler { origin }) = state.active_drag {
        let cur = [
            input.mouse_pos[0].clamp(stage.x, stage.x + stage.w),
            input.mouse_pos[1].clamp(stage.y, stage.y + stage.h),
        ];
        state.ruler_measure = Some((origin, cur));
        if input.mouse_released {
            let dx = (cur[0] - origin[0]).abs();
            let dy = (cur[1] - origin[1]).abs();
            if dx < 3.0 && dy < 3.0 {
                state.ruler_measure = None;
            }
            state.active_drag = None;
        }
    }

    // Live crosshair cursor indicator inside stage
    if inside_stage {
        let ruler_h = 18.0;
        let ruler_w = 34.0;
        let proj_w = state.manifest.width.max(1) as f32;
        let proj_h = state.manifest.height.max(1) as f32;
        let mx = input.mouse_pos[0];
        let my = input.mouse_pos[1];
        let px_x = (((mx - stage.x) / stage.w) * proj_w).round() as i32;
        let px_y = (((my - stage.y) / stage.h) * proj_h).round() as i32;

        overlay.push_clip(stage);
        let hair = theme::hex_alpha(0x89dceb, 0.35);
        overlay.push_line([mx, stage.y + ruler_h], [mx, stage.y + stage.h], 1.0, hair);
        overlay.push_line([stage.x + ruler_w, my], [stage.x + stage.w, my], 1.0, hair);

        // Bright tick indicators on top & left rulers
        overlay.push_line([mx, stage.y], [mx, stage.y + ruler_h], 1.5, theme::active_theme().accent_hover);
        overlay.push_line([stage.x, my], [stage.x + ruler_w, my], 1.5, theme::active_theme().accent_hover);

        // Live coordinate badge in top-right corner of stage
        let coord_txt = format!("X: {px_x} px  ·  Y: {px_y} px");
        let style = TextStyle::mono(10.0, theme::active_theme().text_primary).with_align(TextAlign::Center);
        let (tw, _) = text.measure_line(&coord_txt, style);
        let bw = (tw + 14.0).min((stage.w - ruler_w - 16.0).max(80.0));
        let badge = UiRect::new(stage.x + stage.w - bw - 8.0, stage.y + ruler_h + 8.0, bw, 20.0);
        overlay.push_rounded_rect(
            badge,
            theme::hex_alpha(0x11111b, 0.88),
            5.0,
            theme::hex_alpha(0x89dceb, 0.65),
            1.0,
        );
        text.draw_label(overlay, badge, &coord_txt, style);
        overlay.pop_clip();
    }
}

/// Crisp L-shaped top/left pixel ruler bars + optional active distance/angle measurement line.
fn render_stage_ruler_overlay(
    state: &EditorState,
    stage: UiRect,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
) {
    let ruler_h = 18.0_f32;
    let ruler_w = 34.0_f32;
    let proj_w = state.manifest.width.max(1) as f32;
    let proj_h = state.manifest.height.max(1) as f32;

    let bg = theme::hex_alpha(0x11111b, 0.90);
    let tick_major = theme::hex_alpha(0xcdd6f4, 0.68);
    let tick_minor = theme::hex_alpha(0x7f849c, 0.45);
    let border_col = theme::hex_alpha(0x45475a, 0.85);

    // Top horizontal ruler bar
    let top_bar = UiRect::new(stage.x + ruler_w, stage.y, (stage.w - ruler_w).max(1.0), ruler_h);
    overlay.push_rect(top_bar, bg);
    overlay.push_line(
        [top_bar.x, top_bar.y + top_bar.h - 0.5],
        [top_bar.x + top_bar.w, top_bar.y + top_bar.h - 0.5],
        1.0,
        border_col,
    );

    // Left vertical ruler bar
    let left_bar = UiRect::new(stage.x, stage.y + ruler_h, ruler_w, (stage.h - ruler_h).max(1.0));
    overlay.push_rect(left_bar, bg);
    overlay.push_line(
        [left_bar.x + left_bar.w - 0.5, left_bar.y],
        [left_bar.x + left_bar.w - 0.5, left_bar.y + left_bar.h],
        1.0,
        border_col,
    );

    // Corner origin cell (`px`)
    let corner = UiRect::new(stage.x, stage.y, ruler_w, ruler_h);
    overlay.push_rect(corner, theme::hex_alpha(0x181825, 0.95));
    overlay.push_line([corner.x, corner.y + corner.h - 0.5], [corner.x + corner.w, corner.y + corner.h - 0.5], 1.0, border_col);
    overlay.push_line([corner.x + corner.w - 0.5, corner.y], [corner.x + corner.w - 0.5, corner.y + corner.h], 1.0, border_col);
    text.draw_label(
        overlay,
        corner,
        "px",
        TextStyle::mono(9.0, theme::ACCENT_SKY).with_align(TextAlign::Center),
    );

    // Choose clean pixel tick spacing
    let choose_step = |span_px: f32, screen_len: f32| -> f32 {
        let px_per_unit = (screen_len / span_px.max(1.0)).max(0.01);
        let raw = 60.0 / px_per_unit;
        for step in [50.0, 100.0, 200.0, 250.0, 400.0, 500.0, 1000.0] {
            if step >= raw {
                return step;
            }
        }
        1000.0
    };

    // Horizontal ticks
    let step_x = choose_step(proj_w, stage.w);
    let mut vx = 0.0_f32;
    while vx <= proj_w + 0.5 {
        let sx = stage.x + (vx / proj_w) * stage.w;
        if sx >= top_bar.x - 1.0 && sx <= top_bar.x + top_bar.w + 1.0 {
            overlay.push_line([sx, stage.y + ruler_h - 6.0], [sx, stage.y + ruler_h], 1.0, tick_major);
            if sx + 32.0 <= top_bar.x + top_bar.w {
                text.draw_label(
                    overlay,
                    UiRect::new(sx + 2.0, stage.y + 1.0, 38.0, 12.0),
                    &format!("{}", vx.round() as i32),
                    TextStyle::mono(8.5, theme::active_theme().text_secondary),
                );
            }
        }
        let mid_x = stage.x + ((vx + step_x * 0.5) / proj_w) * stage.w;
        if mid_x >= top_bar.x && mid_x <= top_bar.x + top_bar.w {
            overlay.push_line([mid_x, stage.y + ruler_h - 3.5], [mid_x, stage.y + ruler_h], 1.0, tick_minor);
        }
        vx += step_x;
    }

    // Vertical ticks
    let step_y = choose_step(proj_h, stage.h);
    let mut vy = 0.0_f32;
    while vy <= proj_h + 0.5 {
        let sy = stage.y + (vy / proj_h) * stage.h;
        if sy >= left_bar.y - 1.0 && sy <= left_bar.y + left_bar.h + 1.0 {
            overlay.push_line([stage.x + ruler_w - 6.0, sy], [stage.x + ruler_w, sy], 1.0, tick_major);
            if sy + 12.0 <= left_bar.y + left_bar.h {
                text.draw_label(
                    overlay,
                    UiRect::new(stage.x + 2.0, sy + 1.0, ruler_w - 8.0, 11.0),
                    &format!("{}", vy.round() as i32),
                    TextStyle::mono(8.0, theme::active_theme().text_secondary).with_align(TextAlign::Right),
                );
            }
        }
        let mid_y = stage.y + ((vy + step_y * 0.5) / proj_h) * stage.h;
        if mid_y >= left_bar.y && mid_y <= left_bar.y + left_bar.h {
            overlay.push_line([stage.x + ruler_w - 3.5, mid_y], [stage.x + ruler_w, mid_y], 1.0, tick_minor);
        }
        vy += step_y;
    }

    // Active drag measurement line (distance in px, ΔX, ΔY, and angle °)
    if let Some((p0, p1)) = state.ruler_measure {
        let dx_screen = p1[0] - p0[0];
        let dy_screen = p1[1] - p0[1];
        if dx_screen.hypot(dy_screen) > 4.0 {
            let dx_px = (dx_screen / stage.w) * proj_w;
            let dy_px = (dy_screen / stage.h) * proj_h;
            let dist_px = dx_px.hypot(dy_px);
            let angle_deg = (-dy_px).atan2(dx_px).to_degrees();

            // Subtle orthogonal guide legs
            let leg_col = theme::hex_alpha(0x89dceb, 0.35);
            overlay.push_line(p0, [p1[0], p0[1]], 1.0, leg_col);
            overlay.push_line([p1[0], p0[1]], p1, 1.0, leg_col);

            // Primary bright measurement vector
            overlay.push_line(p0, p1, 2.0, theme::ACCENT_SKY);
            overlay.push_circle(p0[0], p0[1], 4.0, theme::ACCENT_SKY, theme::hex(0x11111b), 1.0);
            overlay.push_circle(p1[0], p1[1], 4.0, theme::active_theme().accent_hover, theme::hex(0x11111b), 1.0);

            // Midpoint pill readout
            let readout = format!(
                "{:.0} px  (ΔX {:.0}, ΔY {:.0}, {:.1}°)",
                dist_px, dx_px, dy_px, angle_deg
            );
            let style = TextStyle::mono(10.0, theme::active_theme().text_primary).with_align(TextAlign::Center);
            let (tw, _) = text.measure_line(&readout, style);
            let pw = (tw + 14.0).clamp(110.0, (stage.w - 20.0).max(110.0));
            let ph = 20.0;
            let mx = ((p0[0] + p1[0]) * 0.5 - pw * 0.5)
                .clamp(stage.x + ruler_w + 4.0, (stage.x + stage.w - pw - 4.0).max(stage.x + ruler_w + 4.0));
            let my = ((p0[1] + p1[1]) * 0.5 - ph - 8.0)
                .clamp(stage.y + ruler_h + 4.0, (stage.y + stage.h - ph - 4.0).max(stage.y + ruler_h + 4.0));
            let pr = UiRect::new(mx, my, pw, ph);
            overlay.push_rounded_rect(pr, theme::hex_alpha(0x11111b, 0.92), 6.0, theme::ACCENT_SKY, 1.0);
            text.draw_label(overlay, pr, &readout, style);
        }
    }
}

/// Parse `#RRGGBB` or `#RRGGBBAA` hex color strings into normalized RGBA floats.
fn parse_hex_rgba(raw: &str, fallback: [f32; 4]) -> [f32; 4] {
    let hex = raw.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            if let Ok(rgb) = u32::from_str_radix(hex, 16) {
                return theme::hex(rgb);
            }
        }
        8 => {
            if let Ok(rgba) = u32::from_str_radix(hex, 16) {
                let r = ((rgba >> 24) & 0xFF) as f32 / 255.0;
                let g = ((rgba >> 16) & 0xFF) as f32 / 255.0;
                let b = ((rgba >> 8) & 0xFF) as f32 / 255.0;
                let a = (rgba & 0xFF) as f32 / 255.0;
                return [r, g, b, a];
            }
        }
        _ => {}
    }
    fallback
}
