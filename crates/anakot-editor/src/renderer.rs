//! Studio frame renderer coordinating `UiBatchRenderer` (`ui_base` + `ui_overlay`),
//! `StageCompositor`, `WaveformRenderer`, `TextRenderer`, split-pane resizers,
//! modals (Export / Shortcuts), and headless `--snapshot <out.png>` PNG capture.

use crate::state::{ActiveDrag, AppMode, CursorKind, EditorState, StageMediaStatus};
use crate::{
    ui_chat, ui_header, ui_hub, ui_inspector, ui_mcp, ui_preview, ui_settings, ui_timeline,
    ui_updater,
};
use anakot_gpu::{
    GpuContext, OffscreenTarget, StageCompositor, UiBatchRenderer, UiRect, WaveformRenderer,
};
use anakot_media::{PreviewFrameLookup, PreviewMediaDecoder, DEFAULT_PREVIEW_MAX_DIM};
use anakot_ui::theme;
use anakot_ui::{
    ai_width_bounds, compute_studio_layout_with_options, draw_icon_button, draw_splitter, draw_text_button,
    draw_text_input, inspector_width_bounds, timeline_height_bounds, ButtonTone, HitMap, Icon,
    InputState, SplitterOrientation, StudioLayout, TextRenderer, TextStyle,
    AI_COLLAPSE_THRESHOLD, INSPECTOR_COLLAPSE_THRESHOLD, TIMELINE_COLLAPSE_THRESHOLD,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const STAGE_MEDIA_TEX_KEY: &str = "__stage_media__";

/// Full GPU rendering stack for Anakot Studio (shared by live window & headless snapshot).
pub struct StudioRenderer {
    pub ui_base: UiBatchRenderer,
    pub ui_overlay: UiBatchRenderer,
    pub ui_popover: UiBatchRenderer,
    pub compositor: StageCompositor,
    pub waveform: WaveformRenderer,
    pub text: TextRenderer,
    pub hits: HitMap,
    media_decoder: PreviewMediaDecoder,
    uploaded_stage_media: HashMap<String, (PathBuf, u64)>,
    base_atlas_ver: u64,
    overlay_atlas_ver: u64,
    popover_atlas_ver: u64,
    stage_target: OffscreenTarget,
}

impl StudioRenderer {
    pub fn new(ctx: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let stage_target = ctx.create_offscreen_target(960, 540);
        // StageCompositor ALWAYS renders into `stage_target` (Rgba8Unorm),
        // even when the window swapchain `target_format` is Bgra8Unorm!
        let compositor = StageCompositor::new(ctx, stage_target.format);
        Self {
            ui_base: UiBatchRenderer::new(ctx, target_format),
            ui_overlay: UiBatchRenderer::new(ctx, target_format),
            ui_popover: UiBatchRenderer::new(ctx, target_format),
            compositor,
            waveform: WaveformRenderer::new(ctx, target_format),
            text: TextRenderer::new(),
            hits: HitMap::new(),
            media_decoder: PreviewMediaDecoder::new(),
            uploaded_stage_media: HashMap::new(),
            base_atlas_ver: 0,
            overlay_atlas_ver: 0,
            popover_atlas_ver: 0,
            stage_target,
        }
    }

    pub fn set_media_sync_mode(&mut self, enabled: bool) {
        self.media_decoder.set_sync_mode(enabled);
    }

    pub fn has_pending_media_decode(&self) -> bool {
        self.media_decoder.is_decoding_pending()
    }

    pub fn poll_media_decode(&mut self) -> bool {
        self.media_decoder.poll_results()
    }

    /// Render one complete studio frame into `target_view` inside a single
    /// `CommandEncoder` & `queue.submit()`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame(
        &mut self,
        ctx: &GpuContext,
        target_view: &wgpu::TextureView,
        state: &mut EditorState,
        input: &mut InputState,
        logical_w: f32,
        logical_h: f32,
        scale_factor: f32,
    ) -> StudioLayout {
        self.hits.clear();
        state.cursor_kind = CursorKind::Default;
        let layout = compute_studio_layout_with_options(
            logical_w,
            logical_h,
            &state.layout_cfg,
            state.stage_aspect(),
            state.preview_layout_options(),
        );

        self.text.set_scale_factor(scale_factor);
        self.text.begin_frame();
        if state.available_font_families.is_empty() {
            state.available_font_families = self.compositor.available_font_families().to_vec();
        }
        if state.gpu_adapter_summary.is_none() {
            state.set_gpu_adapter_info(&ctx.adapter_info());
        }

        self.ui_base
            .begin_frame(logical_w, logical_h, scale_factor, state.time_sec);
        self.ui_overlay
            .begin_frame(logical_w, logical_h, scale_factor, state.time_sec);
        self.ui_popover
            .begin_frame(logical_w, logical_h, scale_factor, state.time_sec);
        self.waveform
            .begin_frame(logical_w, logical_h, scale_factor, state.time_sec);

        // Pack (or re-pack after an atlas reset) the embedded brand logo into
        // the shared UI atlas so every screen can draw it as a crisp textured quad.
        let brand_logo_uv = crate::branding::logo_rgba().and_then(|(w, h, rgba)| {
            self.text
                .register_rgba_image("anakot-brand-logo", w, h, rgba)
        });

        // Projects Hub dashboard: full-window startup screen before entering Studio.
        if state.app_mode() == AppMode::Hub {
            let t = state.time_sec;
            let hub_modal = state.is_modal_open();
            let mut hub_masked_input = input.clone();
            if hub_modal {
                hub_masked_input.mouse_pressed = false;
                hub_masked_input.mouse_down = false;
                hub_masked_input.right_pressed = false;
                hub_masked_input.double_clicked = false;
                hub_masked_input.wheel_delta = [0.0, 0.0];
                hub_masked_input.keys_pressed.clear();
            } else {
                // Intercept per-row overflow popover BEFORE hub list receives clicks.
                if ui_hub::render_hub_overflow_popover(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    input,
                ) {
                    input.mouse_pressed = false;
                    input.mouse_down = false;
                    input.wheel_delta = [0.0, 0.0];
                }
            }
            {
                let hub_input: &mut InputState = if hub_modal {
                    &mut hub_masked_input
                } else {
                    input
                };
                ui_hub::render_hub(
                    state,
                    layout.window,
                    &mut self.ui_base,
                    &mut self.text,
                    &mut self.hits,
                    hub_input,
                    brand_logo_uv,
                    t,
                );
            }
            let mut fresh_hub_modal_input = input.clone();
            fresh_hub_modal_input.mouse_pressed = false;
            fresh_hub_modal_input.mouse_down = false;
            let mut modal_input = if hub_modal {
                input.clone()
            } else {
                fresh_hub_modal_input
            };
            match state.active_modal() {
                crate::state::ActiveModal::Updater => {
                    ui_updater::render_update_modal(
                        &mut state.updater,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        &mut modal_input,
                    );
                    if !state.updater.modal_open
                        && state.active_modal == crate::state::ActiveModal::Updater
                    {
                        state.active_modal = crate::state::ActiveModal::None;
                    }
                }
                crate::state::ActiveModal::Settings => {
                    ui_settings::render_settings_modal(
                        state,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        &mut modal_input,
                    );
                    input.focused_field = modal_input.focused_field;
                }
                crate::state::ActiveModal::Shortcuts => {
                    crate::shortcuts::render_shortcuts_modal(
                        state,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        &mut modal_input,
                    );
                    input.focused_field = modal_input.focused_field;
                }
                crate::state::ActiveModal::About => {
                    crate::ui_about::render_about_modal(
                        state,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        &modal_input,
                        brand_logo_uv,
                    );
                }
                crate::state::ActiveModal::Mcp => {
                    ui_mcp::render_mcp_modal(
                        state,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        &modal_input,
                    );
                }
                crate::state::ActiveModal::NewProject
                | crate::state::ActiveModal::OpenProjectPath => {
                    ui_hub::render_hub_modals(
                        state,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        &mut modal_input,
                    );
                    input.focused_field = modal_input.focused_field;
                    if !state.hub.new_modal.open
                        && state.active_modal == crate::state::ActiveModal::NewProject
                    {
                        state.active_modal = crate::state::ActiveModal::None;
                    }
                    if !state.hub.open_path_modal_open
                        && state.active_modal == crate::state::ActiveModal::OpenProjectPath
                    {
                        state.active_modal = crate::state::ActiveModal::None;
                    }
                }
                crate::state::ActiveModal::ConfirmUnsaved => {
                    crate::ui_project_modals::render_confirm_unsaved_modal(
                        state,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        &modal_input,
                    );
                }
                _ => {}
            }
            self.text
                .sync_atlas(ctx, &mut self.ui_base, &mut self.base_atlas_ver);
            self.text
                .sync_atlas(ctx, &mut self.ui_overlay, &mut self.overlay_atlas_ver);
            self.text
                .sync_atlas(ctx, &mut self.ui_popover, &mut self.popover_atlas_ver);
            state.last_draw_primitives = self.ui_base.primitive_count()
                + self.ui_overlay.primitive_count()
                + self.ui_popover.primitive_count();
            let mut encoder = ctx
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("anakot-hub-frame"),
                });
            self.ui_base
                .render(ctx, &mut encoder, target_view, Some(theme::clear_color()));
            self.ui_overlay.render(ctx, &mut encoder, target_view, None);
            self.ui_popover.render(ctx, &mut encoder, target_view, None);
            ctx.queue().submit(Some(encoder.finish()));
            return layout;
        }

        // Modal & floating dropdown input interception (BEFORE underlying panels!).
        let modal_open = state.is_modal_open();

        let mut masked_input = input.clone();
        if modal_open {
            masked_input.mouse_pressed = false;
            masked_input.mouse_down = false;
            masked_input.right_pressed = false;
            masked_input.double_clicked = false;
            masked_input.wheel_delta = [0.0, 0.0];
            masked_input.keys_pressed.clear();
        } else {
            // Render & handle any open floating dropdown/popover on `ui_popover` BEFORE underlying
            // panels so option selection & outside-click dismissal never click through, while
            // rendering on top of stage overlays, playheads, and splitters in the final pass.
            let mut popover_consumed = ui_header::render_header_menu_popover(
                state,
                layout.header,
                layout.window,
                &mut self.ui_popover,
                &mut self.text,
                &mut self.hits,
                input,
            );
            if !popover_consumed {
                popover_consumed = ui_header::render_workspace_menu_popover(
                    state,
                    layout.header,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    input,
                );
            }
            if !popover_consumed {
                popover_consumed = ui_timeline::render_track_add_menu_popover(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    input,
                );
            }
            if !popover_consumed {
                if let Some(insp_rect) = layout.inspector {
                    if ui_inspector::render_inspector_popovers(
                        state,
                        insp_rect,
                        layout.window,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        input,
                    ) {
                        popover_consumed = true;
                    }
                }
            }
            if !popover_consumed {
                if let Some(ai_rect) = layout.ai_panel {
                    if ui_chat::render_chat_dropdown_popovers(
                        state,
                        ai_rect,
                        &mut self.ui_popover,
                        &mut self.text,
                        &mut self.hits,
                        input,
                    ) {
                        popover_consumed = true;
                    }
                }
            }
            if popover_consumed {
                input.mouse_pressed = false;
                input.mouse_down = false;
                input.right_pressed = false;
                input.wheel_delta = [0.0, 0.0];
            }
        }

        let panel_input: &mut InputState = if modal_open { &mut masked_input } else { input };

        // Handle split-pane resize drags cleanly before panels render.
        let splitter_consumed = handle_splitters(state, &layout, panel_input);
        if splitter_consumed {
            panel_input.mouse_pressed = false;
            panel_input.double_clicked = false;
        }

        // 1. Top 40px minimal header
        ui_header::render_header(
            state,
            layout.header,
            layout.window,
            &mut self.ui_base,
            &mut self.ui_overlay,
            &mut self.text,
            &mut self.hits,
            panel_input,
            brand_logo_uv,
        );

        // 2. Left Contextual Inspector / Media Bin
        if let Some(insp_rect) = layout.inspector {
            ui_inspector::render_inspector(
                state,
                insp_rect,
                &mut self.ui_base,
                &mut self.text,
                &mut self.hits,
                panel_input,
            );
        }

        // 3. Center GPU Preview chrome & Transport Bar
        ui_preview::render_preview_chrome(
            state,
            &layout,
            &mut self.ui_base,
            &mut self.ui_overlay,
            &mut self.text,
            &mut self.hits,
            panel_input,
        );

        // 4. Right Native AI Co-Editor Panel
        if let Some(ai_rect) = layout.ai_panel {
            ui_chat::render_ai_panel(
                state,
                ai_rect,
                &mut self.ui_base,
                &mut self.text,
                &mut self.hits,
                panel_input,
            );
        }

        // 5. Bottom Minimalist GPU Timeline
        ui_timeline::render_timeline(
            state,
            &layout,
            &mut self.ui_base,
            &mut self.ui_overlay,
            &mut self.waveform,
            &mut self.text,
            &mut self.hits,
            panel_input,
        );

        // Draw subtle 1 px splitters with accent highlight on hover / active drag.
        render_splitters(state, &layout, &mut self.ui_overlay, &mut self.hits, panel_input);

        // Collect ALL visible visual clips active at `playhead_sec` in ascending channel order
        // so live preview matches `pipe_export` 1:1 (Background, Color, Motion, Movie, Image, Shape, Paint).
        let playhead_t = state.playhead_sec;
        let mut active_visual_clips: Vec<(i32, usize)> = state
            .manifest
            .clips
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.muted != Some(true)
                    && playhead_t >= c.timeline_start
                    && playhead_t < c.timeline_end()
            })
            .filter_map(|(idx, c)| {
                let track = state.manifest.tracks.iter().find(|tr| tr.id == c.track_id);
                if track.is_some_and(|tr| tr.hidden) {
                    return None;
                }
                let st = c
                    .strip_type
                    .unwrap_or_else(|| anakot_core::infer_strip_type(c));
                if c.kind == anakot_core::TrackKind::Audio || st == anakot_core::StripType::Sound {
                    return None;
                }
                let ch = track
                    .map(|tr| anakot_core::channel_of_track(tr, &state.manifest.tracks))
                    .unwrap_or(1);
                Some((ch, idx))
            })
            .collect();
        active_visual_clips.sort_by(|a, b| {
            let ca = &state.manifest.clips[a.1];
            let cb = &state.manifest.clips[b.1];
            a.0.cmp(&b.0)
                .then_with(|| ca.timeline_start.total_cmp(&cb.timeline_start))
                .then_with(|| ca.id.cmp(&cb.id))
        });

        // Pre-decode any active Movie/Image media frames BEFORE stage overlay so status
        // renders accurately on the exact same frame.
        let mut ready_media_frames: HashMap<String, (String, u32, u32)> = HashMap::new();
        let mut next_media_status = None;
        let mut saw_any_media = false;
        for &(_ch, idx) in &active_visual_clips {
            let clip = &state.manifest.clips[idx];
            let st = clip
                .strip_type
                .unwrap_or_else(|| anakot_core::infer_strip_type(clip));
            if !matches!(st, anakot_core::StripType::Movie | anakot_core::StripType::Image) {
                continue;
            }
            let Some(src) = clip
                .source_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            else {
                continue;
            };
            saw_any_media = true;
            let resolved_path = state.resolve_media_path(src);
            let is_image = st == anakot_core::StripType::Image
                || resolved_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "tif" | "tiff" | "avif"
                        )
                    });
            let local_t = (playhead_t - clip.timeline_start).clamp(0.0, clip.duration);
            let mut source_time_sec = (clip.source_in + local_t).max(0.0);
            if let Some(src_dur) = clip.source_duration {
                if src_dur.is_finite() && src_dur > 0.0 {
                    source_time_sec = source_time_sec.min(src_dur);
                }
            }
            let lookup = self.media_decoder.request_frame(
                &resolved_path,
                source_time_sec,
                is_image,
                state.is_playing,
                DEFAULT_PREVIEW_MAX_DIM,
            );
            match lookup {
                PreviewFrameLookup::Ready {
                    frame, revision, ..
                } => {
                    let tex_key = format!("{STAGE_MEDIA_TEX_KEY}_{}", clip.id);
                    let rev_key = (resolved_path.clone(), revision);
                    if self.uploaded_stage_media.get(&tex_key) != Some(&rev_key) {
                        self.compositor.upload_media_frame(
                            ctx,
                            &tex_key,
                            frame.width,
                            frame.height,
                            &frame.rgba,
                        );
                        self.uploaded_stage_media.insert(tex_key.clone(), rev_key);
                    }
                    next_media_status = Some(StageMediaStatus::Ready);
                    ready_media_frames
                        .insert(clip.id.clone(), (tex_key, frame.width, frame.height));
                }
                PreviewFrameLookup::Loading => {
                    next_media_status = Some(StageMediaStatus::Loading);
                }
                PreviewFrameLookup::Error(msg) => {
                    next_media_status = Some(StageMediaStatus::Error(msg));
                }
            }
        }
        if !saw_any_media {
            self.media_decoder.set_idle();
        }
        state.stage_media_status = next_media_status;

        // 6. Stage text layers, safe-area guides, and Follow-AI floating toast on overlay
        ui_preview::render_preview_stage_overlay(
            state,
            layout.preview_stage,
            &mut self.ui_overlay,
            &mut self.text,
        );

        // 7. Topmost Update / Export / Keyboard Shortcuts modals (rendered on `ui_overlay`).
        // If a modal was freshly opened by a button click during THIS frame (`!modal_open`),
        // suppress `mouse_pressed` so the opening click cannot immediately trigger backdrop dismiss.
        let mut fresh_modal_input = input.clone();
        fresh_modal_input.mouse_pressed = false;
        fresh_modal_input.mouse_down = false;
        let modal_input: &mut InputState = if modal_open {
            input
        } else {
            &mut fresh_modal_input
        };
        match state.active_modal() {
            crate::state::ActiveModal::Updater => {
                ui_updater::render_update_modal(
                    &mut state.updater,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
                if !state.updater.modal_open
                    && state.active_modal == crate::state::ActiveModal::Updater
                {
                    state.active_modal = crate::state::ActiveModal::None;
                }
            }
            crate::state::ActiveModal::Export => {
                render_export_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            crate::state::ActiveModal::Shortcuts => {
                crate::shortcuts::render_shortcuts_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            crate::state::ActiveModal::About => {
                crate::ui_about::render_about_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                    brand_logo_uv,
                );
            }
            crate::state::ActiveModal::Settings => {
                ui_settings::render_settings_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            crate::state::ActiveModal::Mcp => {
                ui_mcp::render_mcp_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            crate::state::ActiveModal::NewProject
            | crate::state::ActiveModal::OpenProjectPath => {
                ui_hub::render_hub_modals(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            crate::state::ActiveModal::SaveAs => {
                crate::ui_project_modals::render_save_as_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            crate::state::ActiveModal::MissingMedia => {
                crate::ui_project_modals::render_missing_media_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            crate::state::ActiveModal::ConfirmUnsaved => {
                crate::ui_project_modals::render_confirm_unsaved_modal(
                    state,
                    layout.window,
                    &mut self.ui_popover,
                    &mut self.text,
                    &mut self.hits,
                    modal_input,
                );
            }
            _ => {}
        }
        if !modal_open {
            input.focused_field = fresh_modal_input.focused_field;
        }

        // Commit Inspector text fields cleanly when they lose focus (blur).
        if let Some(prev) = state.prev_focused_field.clone() {
            if input.focused_field.as_deref() != Some(prev.as_str()) {
                ui_inspector::commit_blurred_inspector_field(state, &prev);
            }
        }
        state.prev_focused_field = input.focused_field.clone();

        // Finalize any drag on mouse release
        if input.mouse_released {
            finalize_drag(state);
        }

        // Sync glyph atlas to base, overlay, and topmost popover renderers if new glyphs rasterized.
        self.text
            .sync_atlas(ctx, &mut self.ui_base, &mut self.base_atlas_ver);
        self.text
            .sync_atlas(ctx, &mut self.ui_overlay, &mut self.overlay_atlas_ver);
        self.text
            .sync_atlas(ctx, &mut self.ui_popover, &mut self.popover_atlas_ver);

        // Resize offscreen stage target if viewport grew significantly.
        let desired_sw = ((layout.preview_stage.w * scale_factor).round() as u32).clamp(160, 1920);
        let desired_sh = ((layout.preview_stage.h * scale_factor).round() as u32).clamp(90, 1080);
        if self.stage_target.width != desired_sw || self.stage_target.height != desired_sh {
            self.stage_target = ctx.create_offscreen_target(desired_sw, desired_sh);
        }

        // Record UI primitive telemetry for the Inspector Performance tab.
        state.last_draw_primitives = self.ui_base.primitive_count()
            + self.ui_overlay.primitive_count()
            + self.ui_popover.primitive_count();

        // Single command encoder for the entire frame (zero CPU readback!).
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("anakot-studio-frame"),
            });

        // Pass A: Unified ascending channel-order GPU compositing across ALL visual clip types
        // (Background, Color, Motion, Movie, Image, Shape, Paint) with full transforms,
        // blend modes, transitions, and live visual modifiers.
        self.compositor.begin_frame();
        self.compositor
            .clear_stage(&mut encoder, &self.stage_target, [0.0667, 0.0667, 0.1059, 1.0]);

        for &(_ch, idx) in &active_visual_clips {
            let clip = &state.manifest.clips[idx];
            let local_t = (playhead_t - clip.timeline_start).clamp(0.0, clip.duration);
            let trans = EditorState::compute_clip_transition(clip, local_t);
            let mut mods = anakot_core::evaluate_visual_modifiers_at(clip, local_t);
            mods.extend(anakot_core::evaluate_motion_blur_modifiers(
                clip,
                local_t,
                state.manifest.fps,
            ));
            let blend_mode = clip.blend_mode.unwrap_or(anakot_core::BlendMode::Normal);
            let st = clip
                .strip_type
                .unwrap_or_else(|| anakot_core::infer_strip_type(clip));

            let clip_dx = anakot_core::evaluate_clip_property_at(clip, "transform.x", local_t)
                .unwrap_or(clip.transform.x);
            let clip_dy = anakot_core::evaluate_clip_property_at(clip, "transform.y", local_t)
                .unwrap_or(clip.transform.y);
            let base_scale =
                anakot_core::evaluate_clip_property_at(clip, "transform.scale", local_t)
                    .unwrap_or(clip.transform.scale);
            let clip_sx = anakot_core::evaluate_clip_property_at(clip, "transform.scaleX", local_t)
                .or_else(|| {
                    anakot_core::evaluate_clip_property_at(clip, "transform.scale_x", local_t)
                })
                .or(clip.transform.scale_x)
                .unwrap_or(base_scale);
            let clip_sy = anakot_core::evaluate_clip_property_at(clip, "transform.scaleY", local_t)
                .or_else(|| {
                    anakot_core::evaluate_clip_property_at(clip, "transform.scale_y", local_t)
                })
                .or(clip.transform.scale_y)
                .unwrap_or(base_scale);
            let clip_rot =
                anakot_core::evaluate_clip_property_at(clip, "transform.rotation", local_t)
                    .unwrap_or(clip.transform.rotation);
            let clip_op =
                anakot_core::evaluate_clip_property_at(clip, "transform.opacity", local_t)
                    .unwrap_or(clip.transform.opacity)
                    .clamp(0.0, 1.0);

            match st {
                anakot_core::StripType::Background | anakot_core::StripType::Color => {
                    if let Some(resolved_bg) = anakot_core::resolve_background_for_clip(clip, local_t) {
                        self.compositor.render_background_layer(
                            ctx,
                            &mut encoder,
                            &self.stage_target,
                            &resolved_bg,
                            state.manifest.width,
                            state.manifest.height,
                            [clip_dx as f32, clip_dy as f32],
                            [clip_sx as f32, clip_sy as f32],
                            clip_rot as f32,
                            clip_op as f32,
                            blend_mode,
                            trans,
                            &mods,
                        );
                    }
                }
                anakot_core::StripType::Motion => {
                    if let Some(scene) = clip.motion_path().and_then(|p| state.motion_scenes.get(p)) {
                        self.compositor.render_scene_layer_with_blend(
                            ctx,
                            &mut encoder,
                            &self.stage_target,
                            scene,
                            local_t,
                            [clip_dx as f32, clip_dy as f32],
                            [clip_sx as f32, clip_sy as f32],
                            clip_op as f32,
                            blend_mode,
                            trans,
                            &mods,
                            false,
                        );
                    }
                }
                anakot_core::StripType::Movie | anakot_core::StripType::Image => {
                    if let Some((tex_key, fw, fh)) = ready_media_frames.get(&clip.id) {
                        let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                        let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                        self.compositor.render_media_layer_with_blend(
                            ctx,
                            &mut encoder,
                            &self.stage_target,
                            tex_key,
                            *fw,
                            *fh,
                            state.manifest.width,
                            state.manifest.height,
                            local_t,
                            [clip_dx, clip_dy],
                            [clip_sx * flip_x, clip_sy * flip_y],
                            clip_rot,
                            clip_op,
                            blend_mode,
                            trans,
                            &mods,
                            false,
                        );
                    }
                }
                anakot_core::StripType::Shape => {
                    let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                    let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                    let interactive_lod = state.is_playing
                        || state.active_drag.is_some()
                        || !matches!(
                            state.tool_controller.gesture,
                            crate::tools::pointer::GestureState::Idle
                        )
                        || input.mouse_down;
                    let render_scale = if !interactive_lod {
                        1.0
                    } else if state.manifest.width > 1920 || state.manifest.height > 1080 {
                        0.25
                    } else {
                        0.5
                    };
                    if clip.vector.is_some() {
                        if let Some(evaluated) = anakot_core::evaluate_vector_clip_at(
                            clip,
                            &state.manifest.scene,
                            local_t,
                        ) {
                            let underlay_buf = if anakot_gpu::vector_raster::effects::evaluated_needs_stage_underlay(
                                &state.manifest.scene,
                                &evaluated,
                            ) {
                                ctx.queue().submit([encoder.finish()]);
                                encoder = ctx.device().create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("anakot-studio-frame"),
                                    },
                                );
                                ctx.readback_rgba8(&self.stage_target).ok()
                            } else {
                                None
                            };
                            let stage_underlay = underlay_buf
                                .as_deref()
                                .map(|buf| (buf, self.stage_target.width, self.stage_target.height));
                            self.compositor.render_vector_layer_lod(
                                ctx,
                                &mut encoder,
                                &self.stage_target,
                                &clip.id,
                                clip,
                                &state.manifest.scene,
                                &evaluated,
                                state.manifest.width,
                                state.manifest.height,
                                local_t,
                                [clip_dx, clip_dy],
                                [clip_sx * flip_x, clip_sy * flip_y],
                                clip_rot,
                                clip_op,
                                blend_mode,
                                trans,
                                &mods,
                                anakot_gpu::PaintOnionSkinFlags::NONE,
                                state.project_root.as_deref(),
                                stage_underlay,
                                render_scale,
                            );
                        }
                    } else if clip.shape.is_some() {
                        let mut tmp_scene = anakot_core::SceneStore::default();
                        let mut tmp_clip = clip.clone();
                        if let Some(root_id) =
                            anakot_core::migrate_shape_clip(&tmp_clip, &mut tmp_scene)
                        {
                            tmp_clip.vector = Some(root_id);
                            if let Some(evaluated) =
                                anakot_core::evaluate_vector_clip_at(&tmp_clip, &tmp_scene, local_t)
                            {
                                self.compositor.render_vector_layer_lod(
                                    ctx,
                                    &mut encoder,
                                    &self.stage_target,
                                    &clip.id,
                                    &tmp_clip,
                                    &tmp_scene,
                                    &evaluated,
                                    state.manifest.width,
                                    state.manifest.height,
                                    local_t,
                                    [clip_dx, clip_dy],
                                    [clip_sx * flip_x, clip_sy * flip_y],
                                    clip_rot,
                                    clip_op,
                                    blend_mode,
                                    trans,
                                    &mods,
                                    anakot_gpu::PaintOnionSkinFlags::NONE,
                                    state.project_root.as_deref(),
                                    None,
                                    render_scale,
                                );
                            }
                        }
                    }
                }
                anakot_core::StripType::Text => {
                    if !state.inline_text_edit.is_editing_clip(&clip.id) {
                        let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                        let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                        let interactive_lod = state.is_playing
                            || state.active_drag.is_some()
                            || !matches!(
                                state.tool_controller.gesture,
                                crate::tools::pointer::GestureState::Idle
                            )
                            || input.mouse_down;
                        let render_scale = if !interactive_lod {
                            1.0
                        } else if state.manifest.width > 1920 || state.manifest.height > 1080 {
                            0.25
                        } else {
                            0.5
                        };
                        if clip.vector.is_some() {
                            if let Some(evaluated) = anakot_core::evaluate_vector_clip_at(
                                clip,
                                &state.manifest.scene,
                                local_t,
                            ) {
                                let underlay_buf = if anakot_gpu::vector_raster::effects::evaluated_needs_stage_underlay(
                                    &state.manifest.scene,
                                    &evaluated,
                                ) {
                                    ctx.queue().submit([encoder.finish()]);
                                    encoder = ctx.device().create_command_encoder(
                                        &wgpu::CommandEncoderDescriptor {
                                            label: Some("anakot-studio-frame"),
                                        },
                                    );
                                    ctx.readback_rgba8(&self.stage_target).ok()
                                } else {
                                    None
                                };
                                let stage_underlay = underlay_buf.as_deref().map(|buf| {
                                    (buf, self.stage_target.width, self.stage_target.height)
                                });
                                self.compositor.render_vector_layer_lod(
                                    ctx,
                                    &mut encoder,
                                    &self.stage_target,
                                    &clip.id,
                                    clip,
                                    &state.manifest.scene,
                                    &evaluated,
                                    state.manifest.width,
                                    state.manifest.height,
                                    local_t,
                                    [clip_dx, clip_dy],
                                    [clip_sx * flip_x, clip_sy * flip_y],
                                    clip_rot,
                                    clip_op,
                                    blend_mode,
                                    trans,
                                    &mods,
                                    anakot_gpu::PaintOnionSkinFlags::NONE,
                                    state.project_root.as_deref(),
                                    stage_underlay,
                                    render_scale,
                                );
                            }
                        } else if clip.text.is_some() {
                            let mut tmp_scene = anakot_core::SceneStore::default();
                            let mut tmp_clip = clip.clone();
                            if let Some(root_id) = anakot_core::migrate_text_clip(
                                &tmp_clip,
                                &mut tmp_scene,
                                state.resolved_default_font_family(),
                            ) {
                                tmp_clip.vector = Some(root_id);
                                if let Some(evaluated) = anakot_core::evaluate_vector_clip_at(
                                    &tmp_clip, &tmp_scene, local_t,
                                ) {
                                    self.compositor.render_vector_layer_lod(
                                        ctx,
                                        &mut encoder,
                                        &self.stage_target,
                                        &clip.id,
                                        &tmp_clip,
                                        &tmp_scene,
                                        &evaluated,
                                        state.manifest.width,
                                        state.manifest.height,
                                        local_t,
                                        [clip_dx, clip_dy],
                                        [clip_sx * flip_x, clip_sy * flip_y],
                                        clip_rot,
                                        clip_op,
                                        blend_mode,
                                        trans,
                                        &mods,
                                        anakot_gpu::PaintOnionSkinFlags::NONE,
                                        state.project_root.as_deref(),
                                        None,
                                        render_scale,
                                    );
                                }
                            }
                        }
                    }
                }
                anakot_core::StripType::Paint => {
                    let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                    let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                    let is_selected = state
                        .selected_clip_ids
                        .first()
                        .is_some_and(|id| id == &clip.id);
                    let onion = if is_selected {
                        state.paint_preview.onion_flags()
                    } else {
                        anakot_gpu::PaintOnionSkinFlags::NONE
                    };
                    let interactive_lod = state.is_playing
                        || state.active_drag.is_some()
                        || !matches!(
                            state.tool_controller.gesture,
                            crate::tools::pointer::GestureState::Idle
                        )
                        || input.mouse_down;
                    let render_scale = if !interactive_lod {
                        1.0
                    } else if state.manifest.width > 1920 || state.manifest.height > 1080 {
                        0.25
                    } else {
                        0.5
                    };
                    if clip.vector.is_some() {
                        if let Some(evaluated) = anakot_core::evaluate_vector_clip_at(
                            clip,
                            &state.manifest.scene,
                            local_t,
                        ) {
                            let underlay_buf = if anakot_gpu::vector_raster::effects::evaluated_needs_stage_underlay(
                                &state.manifest.scene,
                                &evaluated,
                            ) {
                                ctx.queue().submit([encoder.finish()]);
                                encoder = ctx.device().create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("anakot-studio-frame"),
                                    },
                                );
                                ctx.readback_rgba8(&self.stage_target).ok()
                            } else {
                                None
                            };
                            let stage_underlay = underlay_buf
                                .as_deref()
                                .map(|buf| (buf, self.stage_target.width, self.stage_target.height));
                            self.compositor.render_vector_layer_lod(
                                ctx,
                                &mut encoder,
                                &self.stage_target,
                                &clip.id,
                                clip,
                                &state.manifest.scene,
                                &evaluated,
                                state.manifest.width,
                                state.manifest.height,
                                local_t,
                                [clip_dx, clip_dy],
                                [clip_sx * flip_x, clip_sy * flip_y],
                                clip_rot,
                                clip_op,
                                blend_mode,
                                trans,
                                &mods,
                                onion,
                                state.project_root.as_deref(),
                                stage_underlay,
                                render_scale,
                            );
                        }
                    } else if clip.paint.is_some() {
                        let mut tmp_scene = anakot_core::SceneStore::default();
                        let mut tmp_clip = clip.clone();
                        if let Some((root_id, cels)) = anakot_core::migrate_paint_clip(
                            &tmp_clip,
                            &mut tmp_scene,
                            state.manifest.width,
                            state.manifest.height,
                        ) {
                            tmp_clip.vector = Some(root_id);
                            tmp_clip.vector_cels = Some(cels);
                            if let Some(evaluated) =
                                anakot_core::evaluate_vector_clip_at(&tmp_clip, &tmp_scene, local_t)
                            {
                                self.compositor.render_vector_layer_lod(
                                    ctx,
                                    &mut encoder,
                                    &self.stage_target,
                                    &clip.id,
                                    &tmp_clip,
                                    &tmp_scene,
                                    &evaluated,
                                    state.manifest.width,
                                    state.manifest.height,
                                    local_t,
                                    [clip_dx, clip_dy],
                                    [clip_sx * flip_x, clip_sy * flip_y],
                                    clip_rot,
                                    clip_op,
                                    blend_mode,
                                    trans,
                                    &mods,
                                    onion,
                                    state.project_root.as_deref(),
                                    None,
                                    render_scale,
                                );
                            }
                        }
                    }
                }
                _ => {}
            }

            // Also support non-Text clips carrying attached `clip.text` caption payload.
            if st != anakot_core::StripType::Text
                && clip.text.is_some()
                && !state.inline_text_edit.is_editing_clip(&clip.id)
            {
                let mut tmp_scene = anakot_core::SceneStore::default();
                let mut tmp_clip = clip.clone();
                if let Some(root_id) = anakot_core::migrate_text_clip(
                    &tmp_clip,
                    &mut tmp_scene,
                    state.resolved_default_font_family(),
                ) {
                    tmp_clip.vector = Some(root_id);
                    if let Some(evaluated) =
                        anakot_core::evaluate_vector_clip_at(&tmp_clip, &tmp_scene, local_t)
                    {
                        self.compositor.render_vector_layer_lod(
                            ctx,
                            &mut encoder,
                            &self.stage_target,
                            &format!("{}-caption", clip.id),
                            &tmp_clip,
                            &tmp_scene,
                            &evaluated,
                            state.manifest.width,
                            state.manifest.height,
                            local_t,
                            [clip_dx, clip_dy],
                            [clip_sx, clip_sy],
                            clip_rot,
                            clip_op,
                            blend_mode,
                            trans,
                            &mods,
                            anakot_gpu::PaintOnionSkinFlags::NONE,
                            state.project_root.as_deref(),
                            None,
                            1.0,
                        );
                    }
                }
            }
        }

        // Pass B: Base UI chrome & panels
        self.ui_base
            .render(ctx, &mut encoder, target_view, Some(theme::clear_color()));

        // Pass C: GPU audio waveforms & right-edge vertical stereo dB meter
        self.waveform.render(ctx, &mut encoder, target_view);

        // Pass D: Zero-readback GPU blit of MotionScene into the rounded preview stage rect
        self.ui_base.draw_offscreen_target(
            ctx,
            &mut encoder,
            target_view,
            &self.stage_target,
            layout.preview_stage,
            8.0,
        );

        // Pass E: Crisp cosmic-text stage overlays, guides, playhead, snap guides & splitters
        self.ui_overlay.render(ctx, &mut encoder, target_view, None);

        // Pass F: Topmost opaque floating popovers & modals (always above playhead & splitters)
        self.ui_popover.render(ctx, &mut encoder, target_view, None);

        ctx.queue().submit(Some(encoder.finish()));

        layout
    }

    /// Headlessly render the full Anakot Studio UI to an offscreen RGBA8 PNG
    /// file (`--snapshot <out.png>`) for automated & visual inspection.
    pub fn render_snapshot_png(
        state: &mut EditorState,
        width: u32,
        height: u32,
        out_path: &Path,
    ) -> Result<(), String> {
        let ctx = GpuContext::new_headless_with_power(state.gpu_wgpu_power_preference())
            .map_err(|e| e.to_string())?;
        let target = ctx.create_offscreen_target(width, height);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        renderer.set_media_sync_mode(true);
        let mut input = InputState::new();
        // Pass 1: warm up glyphs + auto-scroll layout heights, then Pass 2 captures final crisp frame.
        renderer.render_frame(
            &ctx,
            &target.view,
            state,
            &mut input,
            width as f32,
            height as f32,
            1.0,
        );
        renderer.render_frame(
            &ctx,
            &target.view,
            state,
            &mut input,
            width as f32,
            height as f32,
            1.0,
        );
        let rgba = ctx.readback_rgba8(&target).map_err(|e| e.to_string())?;
        write_rgba8_png(out_path, width, height, &rgba)
    }
}

fn handle_splitters(state: &mut EditorState, layout: &StudioLayout, input: &InputState) -> bool {
    let left_hov = layout
        .left_splitter
        .is_some_and(|r| r.contains(input.mouse_pos[0], input.mouse_pos[1]));
    let right_hov = layout
        .right_splitter
        .is_some_and(|r| r.contains(input.mouse_pos[0], input.mouse_pos[1]));
    let tl_hov = layout
        .timeline_splitter
        .is_some_and(|r| r.contains(input.mouse_pos[0], input.mouse_pos[1]));

    let dragging_v = matches!(
        state.active_drag,
        Some(ActiveDrag::ResizeLeftPane { .. } | ActiveDrag::ResizeRightPane { .. })
    );
    let dragging_h = matches!(state.active_drag, Some(ActiveDrag::ResizeTimeline { .. }));

    if dragging_v || left_hov || right_hov {
        state.cursor_kind = CursorKind::ColResize;
    } else if dragging_h || tl_hov {
        state.cursor_kind = CursorKind::RowResize;
    }

    // Double-click resets the hovered splitter to the current preset's default dimension.
    if input.double_clicked {
        if left_hov {
            state.active_drag = None;
            state.reset_inspector_width();
            state.show_toast("Reset left panel width");
            return true;
        }
        if right_hov {
            state.active_drag = None;
            state.reset_ai_width();
            state.show_toast("Reset AI panel width");
            return true;
        }
        if tl_hov {
            state.active_drag = None;
            state.reset_timeline_height();
            state.show_toast("Reset timeline height");
            return true;
        }
    }

    let mut consumed = false;
    if state.active_drag.is_none() && input.mouse_pressed {
        if left_hov {
            state.active_drag = Some(ActiveDrag::ResizeLeftPane {
                start_x: input.mouse_pos[0],
                initial_w: layout
                    .inspector
                    .map(|r| r.w)
                    .unwrap_or(state.layout_cfg.inspector_width),
            });
            consumed = true;
        } else if right_hov {
            state.active_drag = Some(ActiveDrag::ResizeRightPane {
                start_x: input.mouse_pos[0],
                initial_w: layout
                    .ai_panel
                    .map(|r| r.w)
                    .unwrap_or(state.layout_cfg.ai_panel_width),
            });
            consumed = true;
        } else if tl_hov {
            state.active_drag = Some(ActiveDrag::ResizeTimeline {
                start_y: input.mouse_pos[1],
                initial_h: layout
                    .timeline
                    .map(|r| r.h)
                    .unwrap_or(state.layout_cfg.timeline_height),
            });
            consumed = true;
        }
    }

    if input.mouse_down {
        let win_w = layout.window.w;
        let win_h = layout.window.h;
        let active_ai_w = layout.ai_panel.map(|r| r.w).unwrap_or(0.0);
        let active_insp_w = layout.inspector.map(|r| r.w).unwrap_or(0.0);

        match state.active_drag {
            Some(ActiveDrag::ResizeLeftPane { start_x, initial_w }) => {
                let raw_w = initial_w + (input.mouse_pos[0] - start_x);
                if raw_w < INSPECTOR_COLLAPSE_THRESHOLD {
                    // Explicit reversible collapse: remember last open width so restoring feels natural.
                    state.layout_cfg.inspector_width = initial_w;
                    state.layout_cfg.show_inspector = false;
                    state.active_drag = None;
                    state.persist_workspace_preferences();
                    state.show_toast("Inspector collapsed (Ctrl+1 to restore)");
                } else {
                    let (min_w, max_w) = inspector_width_bounds(win_w, active_ai_w);
                    state.layout_cfg.inspector_width = raw_w.clamp(min_w, max_w);
                }
            }
            Some(ActiveDrag::ResizeRightPane { start_x, initial_w }) => {
                let raw_w = initial_w - (input.mouse_pos[0] - start_x);
                if raw_w < AI_COLLAPSE_THRESHOLD {
                    state.layout_cfg.ai_panel_width = initial_w;
                    state.layout_cfg.show_ai_panel = false;
                    state.active_drag = None;
                    state.persist_workspace_preferences();
                    state.show_toast("AI panel collapsed (Ctrl+3 to restore)");
                } else {
                    let (min_w, max_w) = ai_width_bounds(win_w, active_insp_w);
                    state.layout_cfg.ai_panel_width = raw_w.clamp(min_w, max_w);
                }
            }
            Some(ActiveDrag::ResizeTimeline { start_y, initial_h }) => {
                let raw_h = initial_h - (input.mouse_pos[1] - start_y);
                if raw_h < TIMELINE_COLLAPSE_THRESHOLD {
                    state.layout_cfg.timeline_height = initial_h;
                    state.layout_cfg.show_timeline = false;
                    state.active_drag = None;
                    state.persist_workspace_preferences();
                    state.show_toast("Timeline collapsed (Ctrl+2 to restore)");
                } else {
                    let (min_h, max_h) = timeline_height_bounds(win_h);
                    state.layout_cfg.timeline_height = raw_h.clamp(min_h, max_h);
                }
            }
            _ => {}
        }
    }

    consumed
}

fn render_splitters(
    state: &EditorState,
    layout: &StudioLayout,
    overlay: &mut UiBatchRenderer,
    hits: &mut HitMap,
    input: &InputState,
) {
    if let Some(r) = layout.left_splitter {
        draw_splitter(
            overlay,
            hits,
            input,
            "splitter:left",
            r,
            SplitterOrientation::Vertical,
            matches!(state.active_drag, Some(ActiveDrag::ResizeLeftPane { .. })),
            25,
        );
    }
    if let Some(r) = layout.right_splitter {
        draw_splitter(
            overlay,
            hits,
            input,
            "splitter:right",
            r,
            SplitterOrientation::Vertical,
            matches!(state.active_drag, Some(ActiveDrag::ResizeRightPane { .. })),
            25,
        );
    }
    if let Some(r) = layout.timeline_splitter {
        draw_splitter(
            overlay,
            hits,
            input,
            "splitter:timeline",
            r,
            SplitterOrientation::Horizontal,
            matches!(state.active_drag, Some(ActiveDrag::ResizeTimeline { .. })),
            25,
        );
    }
}

fn finalize_drag(state: &mut EditorState) {
    let Some(drag) = state.active_drag.take() else {
        return;
    };
    state.active_snap_guide = None;
    state.marquee_rect = None;

    match drag {
        ActiveDrag::ResizeLeftPane { .. }
        | ActiveDrag::ResizeRightPane { .. }
        | ActiveDrag::ResizeTimeline { .. } => {
            state.persist_workspace_preferences();
        }
        ActiveDrag::MoveClips { initial_manifest, .. }
        | ActiveDrag::MoveStageClip { initial_manifest, .. }
        | ActiveDrag::TrimClip { initial_manifest, .. }
        | ActiveDrag::TransitionHandle { initial_manifest, .. }
        | ActiveDrag::InspectorClipFloat { initial_manifest, .. }
        | ActiveDrag::InspectorScrubFloat { initial_manifest, .. }
        | ActiveDrag::MoveKeyframe { initial_manifest, .. }
        | ActiveDrag::InspectorVisualModParam { initial_manifest, .. }
        | ActiveDrag::InspectorAudioModParam { initial_manifest, .. }
            if state.manifest != initial_manifest =>
        {
            let committed = state.manifest.clone();
            // Restore baseline momentarily so HistoryStack records initial -> committed cleanly.
            state.history.replace_current(initial_manifest);
            state.commit_manifest(committed);
        }
        _ => {}
    }
}

fn render_export_modal(
    state: &mut EditorState,
    win: UiRect,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &mut InputState,
) {
    overlay.push_rect(win, theme::active_theme().scrim);
    let mw = 400.0_f32.min(win.w - 40.0);
    let mh = 216.0;
    let mr = UiRect::new((win.w - mw) * 0.5, (win.h - mh) * 0.5, mw, mh);
    hits.register("modal:export_backdrop", win, 55);
    hits.register("modal:export_card", mr, 58);
    if input.mouse_pressed && !mr.contains(input.mouse_pos[0], input.mouse_pos[1]) {
        state.close_modal();
        return;
    }
    overlay.push_shadow(mr, theme::active_theme().radius_card, theme::active_theme().shadow_modal_blur, theme::active_theme().shadow_modal);
    overlay.push_rounded_rect(mr, theme::active_theme().bg_panel, theme::active_theme().radius_card, theme::active_theme().border, 1.0);

    text.draw_label(
        overlay,
        UiRect::new(mr.x + 16.0, mr.y + 12.0, mr.w - 50.0, 22.0),
        "Export Video (Offscreen wgpu → FFmpeg)",
        TextStyle::ui_bold(13.5, theme::active_theme().text_primary),
    );
    if draw_icon_button(
        overlay,
        text,
        hits,
        input,
        "modal:close_export",
        UiRect::new(mr.x + mr.w - 34.0, mr.y + 10.0, 24.0, 24.0),
        Icon::Close,
        ButtonTone::Subtle,
        60,
    )
    .clicked
    {
        state.close_modal();
        return;
    }

    text.draw_label(
        overlay,
        UiRect::new(mr.x + 16.0, mr.y + 44.0, mr.w - 32.0, 18.0),
        &format!(
            "Target: {} × {} @ {}fps · Duration {}",
            state.manifest.width,
            state.manifest.height,
            state.manifest.fps.round() as i32,
            state.format_timecode(state.total_duration_sec())
        ),
        TextStyle::mono(11.5, theme::active_theme().text_secondary),
    );

    let _ = draw_text_input(
        overlay,
        text,
        hits,
        input,
        "modal:export_path",
        UiRect::new(mr.x + 16.0, mr.y + 74.0, mr.w - 32.0, 32.0),
        &mut state.export_path_edit,
        "out/anakot-export.mp4",
        false,
        state.time_sec,
        60,
    );

    if let Some(status) = &state.export_status {
        let col = if status.starts_with("Export failed") {
            theme::active_theme().status_err
        } else {
            theme::active_theme().status_ok
        };
        text.draw_label(
            overlay,
            UiRect::new(mr.x + 16.0, mr.y + 114.0, mr.w - 32.0, 20.0),
            status,
            TextStyle::ui(11.5, col),
        );
    }

    if draw_text_button(
        overlay,
        text,
        hits,
        input,
        "modal:export_start",
        UiRect::new(mr.x + mr.w - 146.0, mr.y + mr.h - 46.0, 130.0, 32.0),
        if state.export_loading {
            "Exporting…"
        } else {
            "Start Export"
        },
        Some(Icon::Export),
        ButtonTone::Accent,
        theme::active_theme().radius_control,
        60,
    )
    .clicked
    {
        state.trigger_export();
    }
}

/// Write tightly-packed RGBA8 bytes to a PNG file on disk.
pub fn write_rgba8_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let writer = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().map_err(|e| e.to_string())?;
    png_writer
        .write_image_data(rgba)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Resolve the channel of the active highest-channel visible base visual
/// (`MotionScene` or `Movie`/`Image`) at `playhead_sec`, matching
/// `EditorState::active_stage_visual()` and excluding `StripType::Shape`.
#[cfg(test)]
fn active_base_visual_channel(
    manifest: &anakot_core::ProjectManifest,
    motion_scenes: &std::collections::BTreeMap<String, anakot_core::MotionScene>,
    playhead_sec: f64,
) -> Option<i32> {
    let mut best_channel: Option<i32> = None;
    for clip in &manifest.clips {
        if clip.kind != anakot_core::TrackKind::Video || clip.muted == Some(true) {
            continue;
        }
        if playhead_sec < clip.timeline_start || playhead_sec > clip.timeline_end() {
            continue;
        }
        let st = clip
            .strip_type
            .unwrap_or_else(|| anakot_core::infer_strip_type(clip));
        if matches!(
            st,
            anakot_core::StripType::Shape
                | anakot_core::StripType::Text
                | anakot_core::StripType::Sound
        ) {
            continue;
        }
        let Some(track) = manifest.tracks.iter().find(|tr| tr.id == clip.track_id) else {
            continue;
        };
        if track.hidden || track.muted {
            continue;
        }
        let has_scene = clip
            .motion_path()
            .is_some_and(|p| motion_scenes.contains_key(p));
        let has_media = clip
            .source_path
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        if !has_scene && !has_media {
            continue;
        }
        let ch = anakot_core::channel_of_track(track, &manifest.tracks);
        best_channel = Some(best_channel.map_or(ch, |prev| prev.max(ch)));
    }
    best_channel
}

/// Collect active visible `StripType::Shape` clips at `playhead_sec` whose
/// channel sits above `base_visual_channel` (or all active visible Shapes when
/// `base_visual_channel` is `None`), sorted in ascending channel order so
/// higher-channel shapes draw later / on top.
#[cfg(test)]
fn active_shape_overlays<'a>(
    manifest: &'a anakot_core::ProjectManifest,
    playhead_sec: f64,
    base_visual_channel: Option<i32>,
) -> Vec<(i32, &'a anakot_core::Clip)> {
    let mut shapes: Vec<(i32, &'a anakot_core::Clip)> = manifest
        .clips
        .iter()
        .filter(|clip| {
            clip.muted != Some(true)
                && playhead_sec >= clip.timeline_start
                && playhead_sec <= clip.timeline_end()
                && clip.shape.is_some()
                && clip
                    .strip_type
                    .unwrap_or_else(|| anakot_core::infer_strip_type(clip))
                    == anakot_core::StripType::Shape
        })
        .filter_map(|clip| {
            let track = manifest.tracks.iter().find(|tr| tr.id == clip.track_id)?;
            if track.hidden || track.muted {
                return None;
            }
            let ch = anakot_core::channel_of_track(track, &manifest.tracks);
            if base_visual_channel.is_some_and(|base_ch| ch <= base_ch) {
                return None;
            }
            Some((ch, clip))
        })
        .collect();
    shapes.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.timeline_start.total_cmp(&b.1.timeline_start))
            .then_with(|| a.1.id.cmp(&b.1.id))
    });
    shapes
}

/// Render all eligible active Shape overlays into `target` using the shared
/// transient `anakot_core::build_shape_motion_scene` helper with
/// `clear_background = false`.
///
/// Submits `encoder` before each shape pass so `StageCompositor`'s shared uniform
/// and storage buffers (`globals_buffer` / `layers_buffer`) are never clobbered
/// across consecutive `StageCompositor` passes (e.g. base visual -> shape 1 -> shape 2).
#[cfg(test)]
fn render_shape_overlays(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    target: &OffscreenTarget,
    compositor: &mut StageCompositor,
    manifest: &anakot_core::ProjectManifest,
    playhead_sec: f64,
    base_visual_channel: Option<i32>,
) {
    let shapes = active_shape_overlays(manifest, playhead_sec, base_visual_channel);
    for (_, clip) in shapes {
        let local_t = (playhead_sec - clip.timeline_start).clamp(0.0, clip.duration);
        if let Some(scene) = anakot_core::build_shape_motion_scene(
            clip,
            local_t,
            manifest.width,
            manifest.height,
            manifest.fps,
        ) {
            let prev = std::mem::replace(
                encoder,
                ctx.device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("anakot-studio-shape-pass"),
                    }),
            );
            ctx.queue().submit(Some(prev.finish()));

            compositor.render_scene_with_transform_preset_and_modifiers(
                ctx,
                encoder,
                target,
                &scene,
                0.0,
                [0.0, 0.0],
                [1.0, 1.0],
                1.0,
                None,
                &[],
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::{
        BlendMode, Clip, ColorRgba, LayerKind, MotionLayer, MotionScene, ProjectManifest,
        ShapeKind, ShapeStripData, ShapeStroke, StripType, Track, TrackKind,
    };
    use std::collections::BTreeMap;

    fn test_manifest(width: u32, height: u32) -> ProjectManifest {
        let mut m = anakot_core::create_demo_project().manifest;
        m.name = "Shape Preview Test".into();
        m.width = width;
        m.height = height;
        m.fps = 30.0;
        m.clips.clear();
        m.tracks = vec![
            Track {
                id: "track-v3".into(),
                kind: TrackKind::Video,
                name: "V3".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: Some(3),
            },
            Track {
                id: "track-v2".into(),
                kind: TrackKind::Video,
                name: "V2".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 1,
                channel: Some(2),
            },
            Track {
                id: "track-v1".into(),
                kind: TrackKind::Video,
                name: "V1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 2,
                channel: Some(1),
            },
        ];
        m
    }

    fn px_at(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * width + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    fn make_shape_clip(
        id: &str,
        track_id: &str,
        kind: ShapeKind,
        w: f32,
        h: f32,
        fill: Option<&str>,
        stroke: Option<ShapeStroke>,
    ) -> Clip {
        let mut c = Clip::new(id, track_id, TrackKind::Video, id, 0.0, 4.0);
        c.strip_type = Some(StripType::Shape);
        c.shape = Some(ShapeStripData {
            kind,
            width: w,
            height: h,
            corner_radius: 16.0,
            fill: fill.map(str::to_string),
            stroke,
            ..ShapeStripData::default()
        });
        c
    }

    #[test]
    fn preview_shape_overlays_render_standalone_composited_and_channel_ordered() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let w = 160u32;
        let h = 90u32;
        let target = ctx.create_offscreen_target(w, h);
        let mut compositor = StageCompositor::new(&ctx, target.format);

        // 1. Standalone shapes-only (stage cleared first, then RoundedRectangle + stroke-only Ellipse).
        let mut manifest = test_manifest(w, h);
        let mut red_box = make_shape_clip(
            "shape-red",
            "track-v1",
            ShapeKind::RoundedRectangle,
            60.0,
            40.0,
            Some("#e02020"),
            None,
        );
        red_box.transform.x = -35.0;

        let mut stroke_ellipse = make_shape_clip(
            "shape-ring",
            "track-v2",
            ShapeKind::Ellipse,
            60.0,
            36.0,
            None,
            Some(ShapeStroke::new("#20e020", 6.0)),
        );
        stroke_ellipse.transform.x = 35.0;

        manifest.clips = vec![red_box, stroke_ellipse];
        let scenes = BTreeMap::new();
        let base_ch = active_base_visual_channel(&manifest, &scenes, 1.0);
        assert_eq!(base_ch, None, "shapes-only timeline has no base visual");

        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test-shapes-only"),
            });
        {
            let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stage-empty-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0667,
                            g: 0.0667,
                            b: 0.1059,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }
        render_shape_overlays(&ctx, &mut encoder, &target, &mut compositor, &manifest, 1.0, base_ch);
        ctx.queue().submit(Some(encoder.finish()));
        let rgba = ctx.readback_rgba8(&target).unwrap();

        // Corner stays dark stage clear color.
        let corner = px_at(&rgba, w as usize, 4, 4);
        assert!(corner[0] < 35 && corner[1] < 35 && corner[2] < 45, "corner={corner:?}");
        // Left shape center (80 - 35 = 45, 45) is bright red.
        let left_c = px_at(&rgba, w as usize, 45, 45);
        assert!(left_c[0] > 200 && left_c[1] < 60 && left_c[3] > 240, "left={left_c:?}");
        // Right stroke-only ellipse interior (80 + 35 = 115, 45) remains dark background,
        // while top edge of ellipse (115, 45 - 16 = 29) renders bright green stroke!
        let ring_interior = px_at(&rgba, w as usize, 115, 45);
        let ring_edge = px_at(&rgba, w as usize, 115, 29);
        assert!(
            ring_interior[1] < 45,
            "stroke-only ellipse interior must stay transparent, got {ring_interior:?}"
        );
        assert!(
            ring_edge[1] > 180 && ring_edge[0] < 60,
            "stroke-only ellipse ring must render visible green stroke, got {ring_edge:?}"
        );

        // 2. Composited over a solid green MotionScene base visual on V1 + higher-channel
        //    shape ordering (V2 red under V3 blue) + hidden track skip.
        let mut manifest2 = test_manifest(w, h);
        let base_scene = MotionScene {
            version: "1.0".into(),
            id: Some("base-green".into()),
            name: None,
            width: w,
            height: h,
            fps: 30.0,
            duration: 4.0,
            background: ColorRgba::from_hex("#10b020").unwrap(),
            layers: vec![MotionLayer {
                id: "bg".into(),
                name: None,
                kind: LayerKind::Rect,
                start_time: 0.0,
                end_time: None,
                x: 0.0,
                y: 0.0,
                width: w as f64,
                height: h as f64,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 0.0,
                fill: Some(ColorRgba::from_hex("#10b020").unwrap()),
                stroke: None,
                gradient: None,
                text: None,
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            }],
        };
        let mut scenes2 = BTreeMap::new();
        scenes2.insert("motion/base.motion.json".to_string(), base_scene.clone());

        let mut base_clip = Clip::new("base", "track-v1", TrackKind::Video, "Base", 0.0, 4.0);
        base_clip.strip_type = Some(StripType::Motion);
        base_clip.motion_scene = Some("motion/base.motion.json".into());

        // Put V3 BEFORE V2 in `manifest.clips` to prove sorting is by ascending channel!
        let top_blue = make_shape_clip(
            "shape-blue-v3",
            "track-v3",
            ShapeKind::Rectangle,
            40.0,
            40.0,
            Some("#2040f0"),
            None,
        );
        let mid_red = make_shape_clip(
            "shape-red-v2",
            "track-v2",
            ShapeKind::Rectangle,
            80.0,
            60.0,
            Some("#f02020"),
            None,
        );
        manifest2.clips = vec![base_clip, top_blue, mid_red];

        let base_ch2 = active_base_visual_channel(&manifest2, &scenes2, 1.0);
        assert_eq!(base_ch2, Some(1));

        let mut enc2 = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test-composited-shapes"),
            });
        compositor.render_scene_with_transform_preset_and_modifiers(
            &ctx,
            &mut enc2,
            &target,
            &base_scene,
            1.0,
            [0.0, 0.0],
            [1.0, 1.0],
            1.0,
            None,
            &[],
            true,
        );
        render_shape_overlays(&ctx, &mut enc2, &target, &mut compositor, &manifest2, 1.0, base_ch2);
        ctx.queue().submit(Some(enc2.finish()));
        let rgba2 = ctx.readback_rgba8(&target).unwrap();

        // Outside shapes (10, 10): green base visual intact!
        let bg_px = px_at(&rgba2, w as usize, 10, 10);
        assert!(bg_px[1] > 150 && bg_px[0] < 40 && bg_px[2] < 50, "bg={bg_px:?}");
        // Inside V2 red rect, outside V3 blue rect (50, 45): red!
        let mid_px = px_at(&rgba2, w as usize, 50, 45);
        assert!(mid_px[0] > 200 && mid_px[1] < 50 && mid_px[2] < 50, "mid={mid_px:?}");
        // Center overlap (80, 45): V3 blue wins over V2 red!
        let top_px = px_at(&rgba2, w as usize, 80, 45);
        assert!(top_px[2] > 200 && top_px[0] < 60 && top_px[1] < 90, "top={top_px:?}");

        // 3. Hiding V3 removes top blue shape; center becomes V2 red!
        manifest2
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v3")
            .unwrap()
            .hidden = true;
        let visible_shapes = active_shape_overlays(&manifest2, 1.0, base_ch2);
        assert_eq!(visible_shapes.len(), 1);
        assert_eq!(visible_shapes[0].1.id, "shape-red-v2");
    }
}
