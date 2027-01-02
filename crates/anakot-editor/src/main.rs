//! Anakot Native Studio (`anakot`) — Lightweight pure-Rust GPU NLE & Real-Time
//! AI Co-Editor.
//!
//! Usage:
//!   anakot                                         # Launch live Vulkan/Wayland/X11 studio
//!   anakot --project <dir>                         # Open and live-watch a project folder
//!   anakot --snapshot <out.png> [--width 1440] [--height 900] [--demo-ai-streaming]

mod app;
mod audio;
mod branding;
mod cache_manager;
mod chat;
mod cli_installer;
mod code_highlight;
mod commands;
mod project_menu;
mod quick_add;
mod renderer;
mod settings;
mod shortcuts;
mod state;
mod tools;
mod ui_about;
mod ui_background;
mod ui_chat;
mod ui_design;
mod ui_header;
mod ui_hub;
mod ui_inspector;
mod ui_mcp;
mod ui_paint;
mod ui_preferences;
mod ui_preview;
mod ui_project_modals;
mod ui_properties;
mod ui_settings;
mod ui_shape;
mod ui_text_edit;
mod ui_timeline;
mod ui_updater;
mod welcome;

use crate::app::AnakotApp;
use crate::renderer::StudioRenderer;
use crate::state::EditorState;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DemoSettingsTarget {
    Default,
    Category(anakot_settings::PreferenceCategory),
    Search,
}

struct CliArgs {
    project: Option<PathBuf>,
    snapshot: Option<PathBuf>,
    width: u32,
    height: u32,
    workspace: Option<anakot_ui::WorkspacePreset>,
    demo_ai_streaming: bool,
    demo_update_modal: bool,
    demo_modifiers: bool,
    demo_media_folders: bool,
    demo_settings: Option<DemoSettingsTarget>,
    demo_mcp: bool,
    demo_shortcuts: bool,
    demo_about: bool,
    demo_save_as: bool,
    demo_missing_media: bool,
    demo_confirm_unsaved: bool,
    welcome: bool,
    demo_hub_new_modal: bool,
    demo_hub_missing: bool,
    demo_hub_empty: bool,
    demo_hub_overflow: bool,
    demo_add_menu: bool,
    demo_project_menu: bool,
    demo_project_submenu: bool,
}

/// Detect `--tts-cli` anywhere in CLI arguments and return the sub-arguments
/// forwarded to [`anakot_tts::cli::run_from_args`]. Intercepted BEFORE `winit`
/// or `wgpu` initialization so headless AI agents can invoke zero-leak TTS
/// without `DISPLAY` or `WAYLAND_DISPLAY`.
pub fn try_extract_tts_cli_args(raw_args: &[String]) -> Option<Vec<String>> {
    let idx = raw_args.iter().position(|a| a == "--tts-cli")?;
    let mut forwarded = Vec::with_capacity(raw_args.len().saturating_sub(1));
    forwarded.extend_from_slice(&raw_args[..idx]);
    forwarded.extend_from_slice(&raw_args[idx + 1..]);
    Some(forwarded)
}

/// Detect `--mcp` anywhere in CLI arguments and return the remaining arguments
/// forwarded to [`anakot_mcp::run_stdio_from_args`]. Intercepted BEFORE `winit`
/// or `wgpu` initialization so stdout stays strictly clean for JSON-RPC frames.
pub fn try_extract_mcp_cli_args(raw_args: &[String]) -> Option<Vec<String>> {
    let idx = raw_args.iter().position(|a| a == "--mcp")?;
    let mut forwarded = Vec::with_capacity(raw_args.len().saturating_sub(1));
    forwarded.extend_from_slice(&raw_args[..idx]);
    forwarded.extend_from_slice(&raw_args[idx + 1..]);
    Some(forwarded)
}

fn parse_args(raw_args: &[String]) -> CliArgs {
    let mut args = raw_args.iter().peekable();
    let mut cli = CliArgs {
        project: None,
        snapshot: None,
        width: 1440,
        height: 900,
        workspace: None,
        demo_ai_streaming: false,
        demo_update_modal: false,
        demo_modifiers: false,
        demo_media_folders: false,
        demo_settings: None,
        demo_mcp: false,
        demo_shortcuts: false,
        demo_about: false,
        demo_save_as: false,
        demo_missing_media: false,
        demo_confirm_unsaved: false,
        welcome: false,
        demo_hub_new_modal: false,
        demo_hub_missing: false,
        demo_hub_empty: false,
        demo_hub_overflow: false,
        demo_add_menu: false,
        demo_project_menu: false,
        demo_project_submenu: false,
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--project" => {
                if let Some(p) = args.next() {
                    cli.project = Some(PathBuf::from(p));
                }
            }
            "--snapshot" => {
                if let Some(p) = args.next() {
                    cli.snapshot = Some(PathBuf::from(p));
                }
            }
            "--width" => {
                if let Some(w) = args.next().and_then(|s| s.parse::<u32>().ok()) {
                    cli.width = w.clamp(640, 3840);
                }
            }
            "--height" => {
                if let Some(h) = args.next().and_then(|s| s.parse::<u32>().ok()) {
                    cli.height = h.clamp(420, 2160);
                }
            }
            "--workspace" => {
                if let Some(w) = args.next().and_then(|s| anakot_ui::WorkspacePreset::from_cli_str(s))
                {
                    cli.workspace = Some(w);
                }
            }
            "--demo-ai-streaming" => {
                cli.demo_ai_streaming = true;
            }
            "--demo-update-modal" => {
                cli.demo_update_modal = true;
            }
            "--demo-modifiers" => {
                cli.demo_modifiers = true;
            }
            "--demo-media-folders" => {
                cli.demo_media_folders = true;
            }
            "--demo-settings" => {
                let target = match args.peek().map(|s| s.as_str()) {
                    Some("search") => {
                        let _ = args.next();
                        DemoSettingsTarget::Search
                    }
                    Some(cat_str) if !cat_str.starts_with('-') => {
                        if let Some(cat) = anakot_settings::PreferenceCategory::from_key(cat_str) {
                            let _ = args.next();
                            DemoSettingsTarget::Category(cat)
                        } else {
                            DemoSettingsTarget::Default
                        }
                    }
                    _ => DemoSettingsTarget::Default,
                };
                cli.demo_settings = Some(target);
            }
            "--demo-mcp" => {
                cli.demo_mcp = true;
            }
            "--demo-shortcuts" => {
                cli.demo_shortcuts = true;
            }
            "--demo-about" => {
                cli.demo_about = true;
            }
            "--demo-save-as" => {
                cli.demo_save_as = true;
            }
            "--demo-missing-media" => {
                cli.demo_missing_media = true;
            }
            "--demo-confirm-unsaved" => {
                cli.demo_confirm_unsaved = true;
            }
            "--welcome" | "--hub" => {
                cli.welcome = true;
            }
            "--demo-hub-new-modal" => {
                cli.welcome = true;
                cli.demo_hub_new_modal = true;
            }
            "--demo-hub-missing" => {
                cli.welcome = true;
                cli.demo_hub_missing = true;
            }
            "--demo-hub-empty" => {
                cli.welcome = true;
                cli.demo_hub_empty = true;
            }
            "--demo-hub-overflow" => {
                cli.welcome = true;
                cli.demo_hub_overflow = true;
            }
            "--demo-add-menu" => {
                cli.demo_add_menu = true;
            }
            "--demo-project-menu" => {
                cli.demo_project_menu = true;
            }
            "--demo-project-submenu" => {
                cli.demo_project_submenu = true;
            }
            "--help" | "-h" => {
                println!(
                    "Anakot Studio — Pure-Rust wgpu + Slang NLE & Real-Time AI Co-Editor\n\
                     \n\
                     USAGE:\n\
                       anakot [--project <dir>] [--welcome] [--workspace <edit|effects|ai|preview>] [--width 1440] [--height 900]\n\
                       anakot --snapshot <out.png> [--welcome] [--workspace <edit|effects|ai|preview>] [--width 1440] [--height 900] [--demo-ai-streaming] [--demo-update-modal] [--demo-modifiers] [--demo-settings [appearance|general|performance|cache|integrations|trust|search]] [--demo-mcp] [--demo-shortcuts] [--demo-about] [--demo-save-as] [--demo-missing-media] [--demo-confirm-unsaved] [--demo-project-menu] [--demo-project-submenu]\n\
                       anakot --mcp [--project <dir>]\n\
                       anakot --mcp-install <antigravity|claude|codex|opencode|all>\n\
                       anakot --mcp-status\n\
                       anakot --tts-cli [--status | --project-root <dir> --text <string> ...]\n"
                );
                std::process::exit(0);
            }
            _ => {}
        }
    }
    cli
}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();

    // [HIGH-1] Intercept `--tts-cli` BEFORE winit/wgpu initialization for headless AI runs.
    if let Some(tts_args) = try_extract_tts_cli_args(&raw_args) {
        let code = anakot_tts::cli::run_from_args(&tts_args);
        std::process::exit(code);
    }

    // Intercept MCP CLI subcommands BEFORE winit/wgpu initialization so stdout stays clean.
    if let Some(mcp_args) = try_extract_mcp_cli_args(&raw_args) {
        let code = anakot_mcp::run_stdio_from_args(&mcp_args);
        std::process::exit(code);
    }
    if let Some(idx) = raw_args.iter().position(|a| a == "--mcp-install") {
        let target = raw_args
            .get(idx + 1)
            .map(String::as_str)
            .unwrap_or("all");
        let code = anakot_mcp::run_cli_install(target);
        std::process::exit(code);
    }
    if raw_args.iter().any(|a| a == "--mcp-status") {
        let code = anakot_mcp::run_cli_status();
        std::process::exit(code);
    }

    let cli = parse_args(&raw_args);
    let is_snapshot = cli.snapshot.is_some();

    let mut state = match &cli.project {
        Some(dir) => match EditorState::open_folder(dir, !is_snapshot) {
            Ok(mut s) => {
                if !is_snapshot {
                    s.record_recent_current();
                }
                s
            }
            Err(err) => {
                eprintln!("anakot: failed to open project `{}`: {err}", dir.display());
                std::process::exit(1);
            }
        },
        None => {
            // Interactive launch with no --project opens the Welcome screen; snapshots keep
            // the studio demo default unless --welcome is explicitly passed.
            if cli.welcome || !is_snapshot {
                EditorState::new_welcome(!is_snapshot)
            } else {
                EditorState::new_demo(!is_snapshot)
            }
        }
    };

    if let Some(preset) = cli.workspace {
        state.select_workspace_preset(preset);
    }

    if cli.demo_ai_streaming {
        if cli.workspace.is_none() {
            state.select_workspace_preset(anakot_ui::WorkspacePreset::Ai);
        }
        state.chat.seed_demo_streaming_state();
        state.ai_pulse_clips.insert("clip-scene-2".into(), 0.9);
    }

    if cli.demo_modifiers {
        state.seed_demo_modifiers();
    }

    if cli.demo_media_folders {
        state.select_single_clip(None);
        state.idle_tab = state::InspectorIdleTab::MediaBin;
        if let Some(f1) = state.create_media_bin_folder("Motion Scenes") {
            state.move_media_bin_item_to_folder(0, Some(f1));
        }
        if let Some(f2) = state.create_media_bin_folder("Voiceovers & SFX") {
            if state.media_bin.len() > 2 {
                state.move_media_bin_item_to_folder(2, Some(f2));
            }
        }
    }

    if cli.demo_update_modal {
        state.updater.seed_demo_update_modal();
    }

    if let Some(target) = cli.demo_settings {
        match target {
            DemoSettingsTarget::Default => state.open_settings(),
            DemoSettingsTarget::Category(cat) => state.open_settings_at(cat),
            DemoSettingsTarget::Search => {
                state.open_settings();
                state.settings_ui.search_edit = anakot_ui::TextEditState::new("snap", false);
                state.settings_ui.pending_focus_field = Some("settings:search".to_string());
            }
        }
    }

    if cli.demo_mcp {
        state.open_mcp_modal();
    }

    if cli.demo_shortcuts {
        state.open_shortcuts_modal();
    }

    if cli.demo_about {
        state.open_about_modal();
    }

    if cli.demo_save_as {
        state.open_save_as_modal();
    }

    if cli.demo_missing_media {
        let mut next = state.manifest.clone();
        let mut m1 = anakot_core::Clip::new(
            "demo-missing-vid",
            "track-v1",
            anakot_core::TrackKind::Video,
            "b-roll-intro.mp4",
            2.0,
            3.0,
        );
        m1.source_path = Some("assets/video/b-roll-intro.mp4".to_string());
        let mut m2 = anakot_core::Clip::new(
            "demo-missing-motion",
            "track-v2",
            anakot_core::TrackKind::Video,
            "Lower Third Card",
            5.0,
            2.5,
        );
        m2.motion_scene = Some("motion/lower-third-missing.motion.json".to_string());
        next.clips.push(m1);
        next.clips.push(m2);
        state.commit_manifest(next);
        state.open_find_missing_media();
    }

    if cli.demo_confirm_unsaved {
        state.add_track(anakot_core::TrackKind::Video);
        state.request_exit();
    }

    if cli.demo_hub_empty {
        state.hub.catalog.entries.clear();
        state.welcome_recent.clear();
        state.hub.filter = state::HubFilter::Local;
    }

    if cli.demo_hub_missing {
        state.hub.catalog.entries = vec![
            anakot_project::ProjectCatalogEntry {
                id: "cat_demo_missing".into(),
                name: "Archived Documentary Cut".into(),
                path: PathBuf::from("/tmp/anakot-nonexistent-missing-folder"),
                created_at: "2026-12-20T10:00:00Z".into(),
                last_opened_at: "2026-12-29T18:00:00Z".into(),
            },
        ];
        state.hub.filter = state::HubFilter::All;
    }

    if cli.demo_hub_overflow {
        if state.hub.catalog.entries.is_empty() {
            state.hub.catalog.entries.push(anakot_project::ProjectCatalogEntry {
                id: "cat_demo_ovf".into(),
                name: "Product Launch Trailer".into(),
                path: std::env::temp_dir(),
                created_at: "2026-12-20T10:00:00Z".into(),
                last_opened_at: "2026-12-30T08:00:00Z".into(),
            });
        }
        state.hub.overflow_entry_id = Some(state.hub.catalog.entries[0].id.clone());
        state.hub.overflow_anchor = Some(anakot_gpu::UiRect::new(1050.0, 96.0, 28.0, 28.0));
    }

    if cli.demo_hub_new_modal {
        state.open_new_project_modal();
    }

    if cli.demo_add_menu {
        state.track_add_menu = Some(state::TrackAddMenuState {
            track_id: "track-v2".into(),
            anchor: anakot_gpu::UiRect::new(112.0, 682.0, 21.0, 21.0),
        });
    }

    if cli.demo_project_submenu {
        state.open_project_menu_submenu();
    } else if cli.demo_project_menu {
        state.toggle_project_menu();
    }

    if let Some(out_path) = cli.snapshot {
        if let Err(err) =
            StudioRenderer::render_snapshot_png(&mut state, cli.width, cli.height, &out_path)
        {
            eprintln!("anakot: snapshot render failed: {err}");
            std::process::exit(1);
        }
        println!(
            "Saved Anakot Studio snapshot ({}x{}) -> {}",
            cli.width,
            cli.height,
            out_path.display()
        );
        return;
    }

    let app = AnakotApp::new(state, cli.width, cli.height);
    if let Err(err) = app.run() {
        eprintln!("anakot: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_gpu::GpuContext;
    use anakot_ui::InputState;

    #[test]
    fn headless_studio_frame_renders_all_five_zones_and_registers_hit_targets() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.select_workspace_preset(anakot_ui::WorkspacePreset::Ai);
        state.chat.seed_demo_streaming_state();
        let mut input = InputState::new();

        let layout = renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut input,
            1440.0,
            900.0,
            1.0,
        );

        // Verify all 5 zones are present and properly sized
        assert!(layout.inspector.is_some());
        assert!(layout.ai_panel.is_some());
        assert!(layout.timeline.is_some());
        assert!(layout.preview_stage.w > 200.0);

        // Verify key interactive hit targets registered
        for key in [
            "header:brand",
            "header:toggle_inspector",
            "header:toggle_timeline",
            "header:toggle_ai",
            "preview:follow_ai",
            "transport:play_pause",
            "transport:scrubber",
            "timeline:tool_magnet",
            "timeline:tool_pointer",
            "timeline:tool_select_object",
            "timeline:tool_cut",
            "timeline:ruler",
            "chat:composer",
            "chat:send",
            "chat:steer:0",
        ] {
            assert!(
                renderer.hits.rect_of(key).is_some(),
                "missing expected interactive hit target `{key}`"
            );
        }

        // Verify non-black rendered RGBA8 pixels across the studio frame
        let pixels = ctx.readback_rgba8(&target).unwrap();
        assert_eq!(pixels.len(), 1440 * 900 * 4);
        let active_px = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 30 || px[1] > 30 || px[2] > 30)
            .count();
        assert!(active_px > 50_000, "expected rich studio UI render, got {active_px}");

        // Exercise interactive pointer scrub on timeline ruler -> auto-pauses Follow AI!
        assert!(state.follow_ai);
        let ruler = renderer.hits.rect_of("timeline:ruler").unwrap();
        let mut scrub_input = InputState::new();
        scrub_input.mouse_pos = [ruler.x + 120.0, ruler.y + 12.0];
        scrub_input.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut scrub_input,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.follow_ai, "manual ruler scrub must auto-pause Follow AI");
        assert!(state.follow_ai_paused_by_user);
    }

    #[test]
    fn snapshot_png_writes_valid_png_file() {
        if GpuContext::new_headless().is_err() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("studio.png");
        let mut state = EditorState::new_demo(false);
        StudioRenderer::render_snapshot_png(&mut state, 1280, 720, &out).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        assert!(bytes.len() > 2000);
        // PNG magic header
        assert_eq!(&bytes[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }

    #[test]
    fn review2_critical1_bgra8_swapchain_with_rgba8_stage_target_renders_cleanly() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        // Simulate a real Vulkan/X11/macOS BGRA8 swapchain texture while StageCompositor
        // renders into its Rgba8Unorm offscreen stage_target.
        let bgra_tex = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("bgra8-swapchain-sim"),
            size: wgpu::Extent3d {
                width: 1280,
                height: 720,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let bgra_view = bgra_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut renderer = StudioRenderer::new(&ctx, wgpu::TextureFormat::Bgra8Unorm);
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();

        renderer.render_frame(&ctx, &bgra_view, &mut state, &mut input, 1280.0, 720.0, 1.0);
        ctx.device().poll(wgpu::Maintain::Wait);
    }

    #[test]
    fn review2_high1_tts_cli_flag_extracted_and_executes_headlessly() {
        let raw = vec!["--tts-cli".to_string(), "--status".to_string()];
        let extracted = try_extract_tts_cli_args(&raw).expect("expected --tts-cli match");
        assert_eq!(extracted, vec!["--status".to_string()]);
        let outcome = anakot_tts::cli::execute_from_args(&extracted);
        assert_eq!(outcome.exit_code, 0);
        assert!(outcome.output.contains("\"ok\":true"));

        assert!(try_extract_tts_cli_args(&["--width".to_string(), "1280".to_string()]).is_none());
    }

    #[test]
    fn review2_high3_modal_and_dropdown_intercept_clicks_without_clickthrough() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();

        // Warm-up layout frame to get exact coordinates.
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);

        // 1. Export modal intercepts click on top of play/pause button (underlying button must NOT toggle!).
        state.open_modal(state::ActiveModal::Export);
        let play_r = renderer.hits.rect_of("transport:play_pause").unwrap();
        let mut click_behind = InputState::new();
        click_behind.mouse_pos = [play_r.x + 8.0, play_r.y + 8.0];
        click_behind.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_behind,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.is_playing, "modal backdrop click must not trigger transport play");
        assert_eq!(
            state.active_modal(),
            state::ActiveModal::None,
            "clicking modal backdrop closes modal"
        );

        // 2. FPS dropdown click selects 60 fps WITHOUT focusing Canvas Width underneath.
        state.idle_tab = state::InspectorIdleTab::Project;
        state.show_fps_dropdown = true;
        let insp_r = layout.inspector.unwrap();
        let fps_btn = ui_inspector::fps_dropdown_trigger_rect(insp_r);
        let mut click_60 = InputState::new();
        // Option index 2 ("60 fps") is at menu_y + 4 + 2 * 28 + 10
        click_60.mouse_pos = [fps_btn.x + 20.0, fps_btn.y + fps_btn.h + 4.0 + 4.0 + 56.0 + 10.0];
        click_60.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_60,
            1440.0,
            900.0,
            1.0,
        );
        assert!((state.manifest.fps - 60.0).abs() < 0.1);
        assert!(!state.show_fps_dropdown);
        assert!(
            click_60.focused_field.is_none(),
            "FPS dropdown option click must not click through to Canvas Width input"
        );

        // 3. Clicking outside an open dropdown dismisses it cleanly.
        state.select_workspace_preset(anakot_ui::WorkspacePreset::Ai);
        state.chat.show_provider_menu = true;
        let mut outside = InputState::new();
        outside.mouse_pos = [20.0, 20.0];
        outside.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut outside,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.chat.show_provider_menu);
    }

    #[test]
    fn review2_medium1_escape_cancels_header_rename_and_blur_commits_inspector() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        let orig_name = state.manifest.name.clone();

        // Escape while editing header title must cancel and restore original title.
        state.editing_header_title = true;
        state.header_title_edit.set_text("Temporary Typo");
        let mut esc_input = InputState::new();
        esc_input.focus("header:title_input");
        esc_input.keys_pressed.push(anakot_ui::KeyAction::Escape);
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut esc_input,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.editing_header_title);
        assert_eq!(state.manifest.name, orig_name);

        // Blurring Inspector Canvas Width commits the typed width cleanly.
        state.width_edit.set_text("1280");
        state.prev_focused_field = Some("inspector:canvas_w".to_string());
        let mut blur_input = InputState::new();
        blur_input.blur();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut blur_input,
            1440.0,
            900.0,
            1.0,
        );
        assert_eq!(state.manifest.width, 1280);
    }

    #[test]
    fn review2_medium2_drag_blocks_cross_kind_corruption_and_preserves_multiclip_tracks() {
        use anakot_core::TrackKind;
        use anakot_gpu::UiRect;

        let tracks = vec![
            ("v2".to_string(), TrackKind::Video, UiRect::new(0.0, 0.0, 500.0, 42.0)),
            ("v1".to_string(), TrackKind::Video, UiRect::new(0.0, 46.0, 500.0, 42.0)),
            ("a1".to_string(), TrackKind::Audio, UiRect::new(0.0, 92.0, 500.0, 42.0)),
        ];

        // Single video clip dragged over another Video track succeeds.
        assert_eq!(
            ui_timeline::resolve_drag_target_track(&tracks, 60.0, 1, TrackKind::Video).as_deref(),
            Some("v1")
        );
        // Single video clip dragged over Audio track is blocked (returns None).
        assert_eq!(
            ui_timeline::resolve_drag_target_track(&tracks, 110.0, 1, TrackKind::Video),
            None
        );
        // Multi-clip group drag preserves each clip's source track (returns None).
        assert_eq!(
            ui_timeline::resolve_drag_target_track(&tracks, 60.0, 2, TrackKind::Video),
            None
        );
    }

    #[test]
    fn review2_medium3_real_project_media_bin_welcome_chips_selected_object_and_unique_tracks() {
        use anakot_core::TrackKind;
        use std::collections::HashSet;

        let tmp = tempfile::tempdir().unwrap();
        anakot_project::create_project(tmp.path(), "Real Clean Project").unwrap();
        let mut state = EditorState::open_folder(tmp.path(), false).unwrap();

        // Real empty project has ZERO hardcoded demo media bin items or demo scene chips!
        assert!(state.media_bin.is_empty());
        if let Some(chat::ChatEntry::Assistant { landed_scenes, .. }) = state.chat.messages.first()
        {
            assert!(landed_scenes.is_empty());
        } else {
            panic!("expected welcome assistant message");
        }

        // Globally unique track IDs even after removing a track and calling add_track.
        state.manifest.tracks.retain(|t| t.id != "track-v1");
        state.add_track(TrackKind::Video);
        state.add_track(TrackKind::Video);
        let ids: HashSet<&str> = state.manifest.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), state.manifest.tracks.len());

        // SelectedObjectRef populated from selected clip IDs.
        let demo = EditorState::new_demo(false);
        let obj = chat::build_selected_object(&demo.manifest, &["clip-scene-1".to_string()])
            .expect("expected SelectedObjectRef");
        assert_eq!(obj.clip_id, "clip-scene-1");
        assert_eq!(obj.track_name.as_deref(), Some("V2"));
        assert_eq!(
            obj.motion_module.as_deref(),
            Some("motion/scene-1-hook.motion.json")
        );
    }

    #[test]
    fn phase5_update_modal_states_and_clickthrough_guard() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();

        // Warm-up to get underlying transport play button coordinates.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);
        let play_r = renderer.hits.rect_of("transport:play_pause").unwrap();

        // Open demo Update Available modal.
        state.updater.seed_demo_update_modal();
        let mut idle_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut idle_in, 1440.0, 900.0, 1.0);
        for key in [
            "modal:update_backdrop",
            "modal:update_card",
            "modal:update_now",
            "modal:update_later",
            "modal:update_skip",
        ] {
            assert!(
                renderer.hits.rect_of(key).is_some(),
                "missing update modal target `{key}`"
            );
        }

        // Click on the backdrop right above transport play button -> must NOT toggle playback!
        let mut click_backdrop = InputState::new();
        click_backdrop.mouse_pos = [play_r.x + 8.0, play_r.y + 8.0];
        click_backdrop.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_backdrop,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.is_playing, "update modal backdrop click must not click through");
        assert!(!state.updater.modal_open, "backdrop click dismisses Available modal");
        assert!(
            state.updater.available_badge.is_some(),
            "dismissed update keeps header badge"
        );

        // Next frame renders header `Update v0.2.0` pill; clicking it re-opens modal.
        let mut frame2 = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut frame2, 1440.0, 900.0, 1.0);
        let badge_r = renderer
            .hits
            .rect_of("header:update_badge")
            .expect("expected header:update_badge after Later dismiss");
        let mut click_badge = InputState::new();
        click_badge.mouse_pos = [badge_r.x + 12.0, badge_r.y + 10.0];
        click_badge.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_badge, 1440.0, 900.0, 1.0);
        assert!(state.updater.modal_open, "clicking header update badge re-opens modal");

        // Render Downloading, Verifying, ReadyToRestart, and Error states cleanly.
        let rel = state.updater.available_badge.clone().unwrap();
        for phase in [
            ui_updater::UpdaterUiPhase::Downloading {
                release: rel.clone(),
                downloaded_bytes: 12_500_000,
                total_bytes: 23_174_912,
            },
            ui_updater::UpdaterUiPhase::Verifying {
                release: rel.clone(),
            },
            ui_updater::UpdaterUiPhase::ReadyToRestart {
                exe_path: PathBuf::from("/tmp/anakot"),
                version: "0.2.0".into(),
            },
            ui_updater::UpdaterUiPhase::Error {
                message: "SHA-256 mismatch".into(),
                retry_release: Some(rel),
            },
        ] {
            state.updater.phase = phase;
            state.updater.modal_open = true;
            let mut inp = InputState::new();
            renderer.render_frame(&ctx, &target.view, &mut state, &mut inp, 1440.0, 900.0, 1.0);
        }
    }

    #[test]
    fn phase6_inspector_modifier_stack_keyframes_and_scroll() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.seed_demo_modifiers();
        let mut input = InputState::new();

        // Pass 1 computes content height & registers inspector targets.
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);
        let insp_r = layout.inspector.unwrap();
        assert!(
            state.inspector_content_h > insp_r.h,
            "stacked modifiers should exceed viewport to exercise smooth scrolling"
        );
        for key in [
            "inspector:stopwatch:transform.opacity",
            "inspector:blend_mode_btn",
            "inspector:intro_preset",
            "inspector:trans_linked",
        ] {
            assert!(
                renderer.hits.rect_of(key).is_some(),
                "missing inspector hit target `{key}`"
            );
        }

        // Toggle Stopwatch on transform.opacity -> adds keyframe at playhead!
        let kf_r = renderer
            .hits
            .rect_of("inspector:stopwatch:transform.opacity")
            .unwrap();
        let local_t = (state.playhead_sec - state.primary_selected_clip().unwrap().timeline_start)
            .clamp(0.0, state.primary_selected_clip().unwrap().duration);
        assert!(!anakot_core::has_keyframe_at(
            state.primary_selected_clip().unwrap(),
            "transform.opacity",
            local_t
        ));
        let mut click_kf = InputState::new();
        click_kf.mouse_pos = [kf_r.x + 8.0, kf_r.y + 8.0];
        click_kf.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_kf, 1440.0, 900.0, 1.0);
        assert!(anakot_core::has_keyframe_at(
            state.primary_selected_clip().unwrap(),
            "transform.opacity",
            local_t
        ));

        // Mouse wheel scroll inside inspector smoothly advances inspector_scroll_y.
        let mut wheel_in = InputState::new();
        wheel_in.mouse_pos = [insp_r.x + 60.0, insp_r.y + 180.0];
        wheel_in.wheel_delta = [0.0, -6.0];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut wheel_in, 1440.0, 900.0, 1.0);
        assert!(
            state.inspector_scroll_y > 100.0,
            "expected smooth inspector wheel scroll, got {}",
            state.inspector_scroll_y
        );

        // Open + Add Modifier popover and add Pixelate modifier via click.
        state.show_add_modifier_menu = true;
        state.add_modifier_is_audio = false;
        state.modifier_search_edit.set_text("pixelate");
        let mut pop_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut pop_in, 1440.0, 900.0, 1.0);
        let pix_r = renderer
            .hits
            .rect_of("popover:add_mod_item:pixelate")
            .expect("expected filtered pixelate modifier item");
        let count_before = state.primary_selected_clip().unwrap().visual_modifiers.len();
        let mut click_pix = InputState::new();
        click_pix.mouse_pos = [pix_r.x + 20.0, pix_r.y + 12.0];
        click_pix.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_pix, 1440.0, 900.0, 1.0);
        assert_eq!(
            state.primary_selected_clip().unwrap().visual_modifiers.len(),
            count_before + 1
        );
        assert!(!state.show_add_modifier_menu);

        // Copy & Ctrl+Shift+V Replace clip properties onto clip-scene-2.
        state.copy_selected_modifiers();
        state.select_single_clip(Some("clip-scene-2".into()));
        state.replace_selected_clip_properties();
        assert_eq!(
            state.primary_selected_clip().unwrap().visual_modifiers.len(),
            count_before + 1
        );

        // Exercise Idle Performance tab and Track Selection inspector view cleanly.
        state.select_single_clip(None);
        state.idle_tab = state::InspectorIdleTab::Performance;
        let mut perf_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut perf_in, 1440.0, 900.0, 1.0);
        assert!(state.last_draw_primitives > 20);

        state.select_track(Some("track-v2".into()));
        let mut tr_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut tr_in, 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:track_solo").is_some());
    }

    #[test]
    fn phase6_hidpi_scale_factor_and_compact_960x600_zero_overlap() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        // 1. HiDPI 2.0x scale factor deferred reset runs cleanly inside begin_frame().
        let hi_target = ctx.create_offscreen_target(1920, 1200);
        let mut renderer = StudioRenderer::new(&ctx, hi_target.format);
        let mut state = EditorState::new_demo(false);
        state.seed_demo_modifiers();
        let mut input = InputState::new();
        renderer.render_frame(&ctx, &hi_target.view, &mut state, &mut input, 960.0, 600.0, 2.0);
        assert!((renderer.text.scale_factor() - 2.0).abs() < 0.01);
        assert!(!renderer.text.needs_reset_next_frame());

        // 2. Compact 960x600 with header update badge & modal -> zero overlap!
        let compact_target = ctx.create_offscreen_target(960, 600);
        let mut renderer_c = StudioRenderer::new(&ctx, compact_target.format);
        let mut state_c = EditorState::new_demo(false);
        state_c.updater.seed_demo_update_modal();
        state_c.updater.dismiss_later();
        let mut input_c = InputState::new();
        renderer_c.render_frame(
            &ctx,
            &compact_target.view,
            &mut state_c,
            &mut input_c,
            960.0,
            600.0,
            1.0,
        );

        let title_r = renderer_c.hits.rect_of("header:title").unwrap();
        let ws_r = renderer_c.hits.rect_of("header:workspace_menu").unwrap();
        assert!(
            title_r.x + title_r.w <= ws_r.x + 1.0,
            "header title must not overlap workspace menu at 960x600"
        );
        assert!(
            renderer_c.hits.rect_of("header:ai_status").is_none(),
            "AI status pill should be removed from header"
        );
        assert!(
            renderer_c.hits.rect_of("header:save_status").is_none(),
            "Demo/Saved status chip should be removed from header"
        );
        if let Some(badge_r) = renderer_c.hits.rect_of("header:update_badge") {
            assert!(
                title_r.x + title_r.w <= badge_r.x,
                "header update badge must not overlap project title at 960x600"
            );
        }
    }

    #[test]
    fn phase6_review2_high1_scrolled_off_inspector_buttons_never_leak_clicks() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.seed_demo_modifiers();
        let mut input = InputState::new();

        // Warm-up at scroll_y = 0: `inspector:add_visual_modifier` sits below `insp_rect` over the Timeline!
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);
        let insp_r = layout.inspector.unwrap();
        let add_btn = renderer
            .hits
            .rect_of("inspector:add_visual_modifier")
            .expect("expected add_visual_modifier rect");
        assert!(
            add_btn.y >= insp_r.y + insp_r.h - 2.0,
            "add_visual_modifier should be clipped below insp_rect at scroll_y=0"
        );

        // 1. Clicking at that clipped coordinate over the Timeline must NOT open Add Modifier popover!
        let mut click_timeline = InputState::new();
        click_timeline.mouse_pos = [add_btn.x + 12.0, add_btn.y + 10.0];
        click_timeline.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_timeline,
            1440.0,
            900.0,
            1.0,
        );
        assert!(
            !state.show_add_modifier_menu,
            "clicking Timeline below Inspector must never trigger scrolled-off Inspector button"
        );

        // 2. Scroll Inspector down so Reset Transform scrolls behind pinned clip tabs; clicking Source tab
        // must switch tabs cleanly without firing the scrolled-up Reset Transform button!
        let mut state2 = EditorState::new_demo(false);
        state2.seed_demo_modifiers();
        state2.manifest.clips[0].transform.opacity = 0.42;
        let mut warm2 = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state2, &mut warm2, 1440.0, 900.0, 1.0);
        let reset_r0 = renderer.hits.rect_of("inspector:reset_transform").unwrap();
        let tab_r = renderer.hits.rect_of("inspector:clip_tab:1").unwrap();
        state2.inspector_scroll_y = (reset_r0.y - tab_r.y).max(0.0);

        let mut click_tab = InputState::new();
        click_tab.mouse_pos = [tab_r.x + tab_r.w * 0.5, tab_r.y + tab_r.h * 0.5];
        click_tab.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state2, &mut click_tab, 1440.0, 900.0, 1.0);
        assert_eq!(state2.clip_tab, state::InspectorClipTab::Source);
        assert!(
            (state2.manifest.clips[0].transform.opacity - 0.42).abs() < 1e-4,
            "clicking pinned Inspector tab must not trigger scrolled-up Reset Transform button"
        );
    }

    #[test]
    fn phase6_review2_high2_add_modifier_popover_scrolls_to_bottom_visual_and_audio_items() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.select_single_clip(Some("clip-scene-1".into()));

        // 1. Visual modifier popover ("All" = 28 items): bottom item `scanlines_crt` unreachable at scroll 0,
        // reachable after scrolling wheel inside popover without scrolling underlying Inspector!
        state.show_add_modifier_menu = true;
        state.add_modifier_is_audio = false;
        state.add_modifier_scroll_y = 0.0;
        let mut inp = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut inp, 1440.0, 900.0, 1.0);
        let pop_r = renderer
            .hits
            .rect_of("popover:add_modifier")
            .expect("expected popover:add_modifier");
        assert!(
            renderer.hits.rect_of("popover:add_mod_item:scanlines_crt").is_none(),
            "scanlines_crt should be below initial popover fold"
        );

        let insp_scroll_before = state.inspector_scroll_y;
        let mut wheel_in = InputState::new();
        wheel_in.mouse_pos = [pop_r.x + 80.0, pop_r.y + 180.0];
        wheel_in.wheel_delta = [0.0, -28.0];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut wheel_in, 1440.0, 900.0, 1.0);
        assert!(state.add_modifier_scroll_y > 200.0);
        assert!(
            (state.inspector_scroll_y - insp_scroll_before).abs() < 1e-4,
            "scrolling over popover must not scroll Inspector underneath"
        );
        let crt_r = renderer
            .hits
            .rect_of("popover:add_mod_item:scanlines_crt")
            .expect("expected scanlines_crt visible after scrolling popover");

        let mut click_crt = InputState::new();
        click_crt.mouse_pos = [crt_r.x + 12.0, crt_r.y + 8.0];
        click_crt.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_crt, 1440.0, 900.0, 1.0);
        assert!(
            state
                .primary_selected_clip()
                .unwrap()
                .visual_modifiers
                .iter()
                .any(|m| m.effect.catalog_key() == "scanlines_crt"),
            "clicking scrolled-to scanlines_crt must append ScanlinesCrt modifier"
        );

        // 2. Audio modifier popover (13 items): scroll down and click bottom `loudness_normalize`.
        let audio_id = state
            .manifest
            .clips
            .iter()
            .find(|c| c.kind == anakot_core::TrackKind::Audio)
            .unwrap()
            .id
            .clone();
        state.select_single_clip(Some(audio_id));
        state.show_add_modifier_menu = true;
        state.add_modifier_is_audio = true;
        state.add_modifier_scroll_y = 0.0;
        let mut inp_a = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut inp_a, 1440.0, 900.0, 1.0);
        let pop_a = renderer.hits.rect_of("popover:add_modifier").unwrap();

        let mut wheel_a = InputState::new();
        wheel_a.mouse_pos = [pop_a.x + 80.0, pop_a.y + 180.0];
        wheel_a.wheel_delta = [0.0, -20.0];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut wheel_a, 1440.0, 900.0, 1.0);
        let lufs_r = renderer
            .hits
            .rect_of("popover:add_mod_item:loudness_normalize")
            .expect("expected loudness_normalize visible after scrolling audio popover");

        let mut click_lufs = InputState::new();
        click_lufs.mouse_pos = [lufs_r.x + 12.0, lufs_r.y + 8.0];
        click_lufs.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_lufs, 1440.0, 900.0, 1.0);
        assert!(
            state
                .primary_selected_clip()
                .unwrap()
                .audio_modifiers
                .iter()
                .any(|m| m.effect.catalog_key() == "loudness_normalize"),
            "clicking scrolled-to loudness_normalize must append LoudnessNormalize audio effect"
        );
    }

    #[test]
    fn phase6_review2_high3_keyframed_transform_and_modifier_sliders_upsert_keyframes_on_drag() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.seed_demo_modifiers();
        state.playhead_sec = 1.0;

        // Warm-up to get Opacity stopwatch & slider rects, scrolling Compositing into view.
        let mut inp = InputState::new();
        let layout = renderer.render_frame(&ctx, &target.view, &mut state, &mut inp, 1440.0, 900.0, 1.0);
        let insp_r = layout.inspector.unwrap();
        let kf_op0 = renderer
            .hits
            .rect_of("inspector:stopwatch:transform.opacity")
            .unwrap();
        if kf_op0.y + kf_op0.h > insp_r.y + insp_r.h - 40.0 {
            state.inspector_scroll_y = (kf_op0.y - insp_r.y - 180.0).max(0.0);
            renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        }
        let kf_op = renderer
            .hits
            .rect_of("inspector:stopwatch:transform.opacity")
            .unwrap();
        let sl_op = renderer.hits.rect_of("inspector:slider:Opacity").unwrap();

        // 1. Enable keyframe on transform.opacity at t1 = 1.0s.
        let mut click_kf = InputState::new();
        click_kf.mouse_pos = [kf_op.x + 8.0, kf_op.y + 8.0];
        click_kf.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_kf, 1440.0, 900.0, 1.0);
        assert!(anakot_core::has_keyframe_at(
            state.primary_selected_clip().unwrap(),
            "transform.opacity",
            1.0
        ));

        // Drag Opacity slider to ~0.25 at t1 = 1.0s and release.
        let mut drag1 = InputState::new();
        drag1.mouse_pos = [sl_op.x + sl_op.w * 0.25, sl_op.y + sl_op.h * 0.5];
        drag1.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut drag1, 1440.0, 900.0, 1.0);
        let mut rel1 = InputState::new();
        rel1.mouse_pos = drag1.mouse_pos;
        rel1.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut rel1, 1440.0, 900.0, 1.0);

        let v1 = anakot_core::evaluate_clip_property_at(
            state.primary_selected_clip().unwrap(),
            "transform.opacity",
            1.0,
        )
        .unwrap();
        assert!((v1 - 0.25).abs() < 0.05, "expected keyframe at t1=1.0 updated to ~0.25, got {v1}");

        // 2. Scrub to t2 = 2.5s and drag Opacity slider to ~0.85 -> auto-inserts 2nd keyframe!
        state.playhead_sec = 2.5;
        let mut drag2 = InputState::new();
        drag2.mouse_pos = [sl_op.x + sl_op.w * 0.85, sl_op.y + sl_op.h * 0.5];
        drag2.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut drag2, 1440.0, 900.0, 1.0);
        let mut rel2 = InputState::new();
        rel2.mouse_pos = drag2.mouse_pos;
        rel2.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut rel2, 1440.0, 900.0, 1.0);

        let clip = state.primary_selected_clip().unwrap();
        let kfs = clip.keyframes.as_ref().unwrap().get("transform.opacity").unwrap();
        assert_eq!(kfs.len(), 2, "expected 2 opacity keyframes after dragging at t1 and t2");
        let eval_t1 = anakot_core::evaluate_clip_property_at(clip, "transform.opacity", 1.0).unwrap();
        let eval_mid = anakot_core::evaluate_clip_property_at(clip, "transform.opacity", 1.75).unwrap();
        let eval_t2 = anakot_core::evaluate_clip_property_at(clip, "transform.opacity", 2.5).unwrap();
        assert!((eval_t1 - 0.25).abs() < 0.05);
        assert!((eval_t2 - 0.85).abs() < 0.05);
        assert!(eval_mid > eval_t1 + 0.15 && eval_mid < eval_t2 - 0.15);

        // 3. Also verify keyframed VisualModifier slider (`exposure` on ColorCorrection).
        let vmod_id = clip.visual_modifiers[0].id.clone();
        let mod_path = format!("modifier.{vmod_id}.exposure");
        state.playhead_sec = 1.0;
        // Dynamically scroll down so ColorCorrection exposure slider is visibly inside scroll_view.
        let mut warm_m = InputState::new();
        let layout_m =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm_m, 1440.0, 900.0, 1.0);
        let insp_r_m = layout_m.inspector.unwrap();
        if let Some(raw_sl) = renderer
            .hits
            .rect_of(&format!("inspector:mod_sl:{vmod_id}:exposure"))
        {
            state.inspector_scroll_y =
                (state.inspector_scroll_y + raw_sl.y - (insp_r_m.y + 180.0)).max(0.0);
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm_m, 1440.0, 900.0, 1.0);
        }
        let kf_exp = renderer
            .hits
            .rect_of(&format!("inspector:stopwatch:{mod_path}"))
            .expect("expected modifier exposure stopwatch button");
        let sl_exp = renderer
            .hits
            .rect_of(&format!("inspector:mod_sl:{vmod_id}:exposure"))
            .expect("expected modifier exposure slider");

        let mut click_mkf = InputState::new();
        click_mkf.mouse_pos = [kf_exp.x + 7.0, kf_exp.y + 7.0];
        click_mkf.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_mkf, 1440.0, 900.0, 1.0);

        let mut mdrag1 = InputState::new();
        mdrag1.mouse_pos = [sl_exp.x + sl_exp.w * 0.25, sl_exp.y + sl_exp.h * 0.5];
        mdrag1.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut mdrag1, 1440.0, 900.0, 1.0);
        let mut mrel1 = InputState::new();
        mrel1.mouse_pos = mdrag1.mouse_pos;
        mrel1.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut mrel1, 1440.0, 900.0, 1.0);

        state.playhead_sec = 2.5;
        let mut mdrag2 = InputState::new();
        mdrag2.mouse_pos = [sl_exp.x + sl_exp.w * 0.75, sl_exp.y + sl_exp.h * 0.5];
        mdrag2.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut mdrag2, 1440.0, 900.0, 1.0);
        let mut mrel2 = InputState::new();
        mrel2.mouse_pos = mdrag2.mouse_pos;
        mrel2.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut mrel2, 1440.0, 900.0, 1.0);

        let clip2 = state.primary_selected_clip().unwrap();
        let m_t1 = anakot_core::evaluate_clip_property_at(clip2, &mod_path, 1.0).unwrap();
        let m_t2 = anakot_core::evaluate_clip_property_at(clip2, &mod_path, 2.5).unwrap();
        assert!(
            m_t1 < -1.0 && m_t2 > 1.0,
            "expected exposure keyframes at ~-2.0 and ~+2.0, got t1={m_t1}, t2={m_t2}"
        );
    }

    #[test]
    fn phase6_review2_medium1_medium2_and_low1_fixes() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.seed_demo_modifiers();

        // [MEDIUM-1] Toggling modifier #0 while scrolled down must NOT truncate inspector_content_h or jump scroll.
        let mut warm = InputState::new();
        let layout = renderer.render_frame(&ctx, &target.view, &mut state, &mut warm, 1440.0, 900.0, 1.0);
        let insp_r = layout.inspector.unwrap();
        let full_h = state.inspector_content_h;
        let mod0_id = state.primary_selected_clip().unwrap().visual_modifiers[0]
            .id
            .clone();
        // Scroll down so modifier #0's enable button lands squarely inside the visible viewport.
        let en0_initial = renderer
            .hits
            .rect_of(&format!("inspector:vmod_en:{mod0_id}"))
            .expect("expected initial vmod_en rect");
        state.inspector_scroll_y = (en0_initial.y - insp_r.y - 240.0).max(0.0);
        let mut warm2 = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut warm2, 1440.0, 900.0, 1.0);
        let actual_scroll = state.inspector_scroll_y;
        let en0 = renderer
            .hits
            .rect_of(&format!("inspector:vmod_en:{mod0_id}"))
            .expect("expected vmod_en rect");
        let mut click_en = InputState::new();
        click_en.mouse_pos = [en0.x + 9.0, en0.y + 9.0];
        click_en.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_en, 1440.0, 900.0, 1.0);
        assert!(
            !state.primary_selected_clip().unwrap().visual_modifiers[0].enabled,
            "modifier #0 should be disabled after click"
        );
        assert!(
            (state.inspector_content_h - full_h).abs() < 1.0,
            "inspector_content_h must not truncate on modifier action (got {} vs {})",
            state.inspector_content_h,
            full_h
        );
        assert!((state.inspector_scroll_y - actual_scroll).abs() < 1.0);

        // [MEDIUM-2] Updater startup_check_pending keeps is_busy() true until CheckFinished is drained.
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = anakot_updater::UpdateConfig::new("0.1.0");
        cfg.state_path = tmp.path().join("updater.json");
        cfg.manifest_url_override = Some("http://127.0.0.1:1/unreachable".into());
        let mut upd = ui_updater::UpdaterUiState::with_config(cfg, true, vec![]);
        assert!(upd.startup_check_pending);
        assert!(upd.is_busy());
        upd.apply_event(anakot_updater::UpdateEvent::CheckFinished {
            manual: false,
            result: Err("offline".into()),
        });
        assert!(!upd.startup_check_pending);

        // [LOW-1a] Update modal top-right X button is hidden/disabled during Verifying & Installing.
        state.updater.seed_demo_update_modal();
        let rel = state.updater.available_badge.clone().unwrap();
        for locked_phase in [
            ui_updater::UpdaterUiPhase::Verifying {
                release: rel.clone(),
            },
            ui_updater::UpdaterUiPhase::Installing {
                release: rel.clone(),
            },
        ] {
            state.updater.phase = locked_phase;
            state.updater.modal_open = true;
            let mut inp_l = InputState::new();
            renderer.render_frame(&ctx, &target.view, &mut state, &mut inp_l, 1440.0, 900.0, 1.0);
            assert!(
                renderer.hits.rect_of("modal:update_close").is_none(),
                "top-right X close button must not be active during Verifying/Installing"
            );
        }
        state.updater.modal_open = false;

        // [LOW-1b] Standalone clip TextStripData renders cleanly even when no MotionScene is active.
        state.motion_scenes.clear();
        state.manifest.clips[0].text = Some(anakot_core::TextStripData {
            text: "Standalone Styled Caption".into(),
            size: 56.0,
            color: "#cba6f7".into(),
            align: anakot_core::TextAlign::Left,
            valign: None,
            wrap_width: None,
            outline: Some(anakot_core::TextOutline {
                width: 2.0,
                color: "#0f0f12".into(),
            }),
            shadow: Some(anakot_core::TextShadow {
                dx: 2.0,
                dy: 3.0,
                blur: 6.0,
                color: "#000000".into(),
            }),
            font_family: Some("Monospace".into()),
            bold: Some(true),
            italic: None,
            box_enabled: Some(true),
            box_color: Some("#15151a".into()),
            box_margin: Some(10.0),
            ..anakot_core::TextStripData::default()
        });
        state.playhead_sec = 1.0;
        let mut txt_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut txt_in, 1440.0, 900.0, 1.0);
    }

    #[test]
    fn phase7a_stopwatch_on_autokey_off_and_prev_next_navigation() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.select_single_clip(Some("clip-scene-1".into()));
        state.playhead_sec = 1.0;

        // 1. Initially Stopwatch is OFF: `< ◆ >` nav controls are hidden.
        let mut warm = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm, 1440.0, 900.0, 1.0);
        let insp_r = layout.inspector.unwrap();
        let init_sl = renderer.hits.rect_of("inspector:slider:Opacity").unwrap();
        if init_sl.y + init_sl.h > insp_r.y + insp_r.h - 24.0 {
            state.inspector_scroll_y =
                (init_sl.y + init_sl.h - (insp_r.y + insp_r.h - 60.0)).max(0.0);
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm, 1440.0, 900.0, 1.0);
        }
        let sw_r = renderer
            .hits
            .rect_of("inspector:stopwatch:transform.opacity")
            .expect("expected stopwatch button");
        assert!(renderer.hits.rect_of("inspector:kf_prev:transform.opacity").is_none());
        let sl_r = renderer.hits.rect_of("inspector:slider:Opacity").unwrap();

        // 2. Click Stopwatch OFF -> ON: inserts initial keyframe at t=1.0 and shows `< ◆ >`.
        let mut click_on = InputState::new();
        click_on.mouse_pos = [sw_r.x + 8.0, sw_r.y + 8.0];
        click_on.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_on, 1440.0, 900.0, 1.0);
        assert!(anakot_core::has_keyframe_at(
            state.primary_selected_clip().unwrap(),
            "transform.opacity",
            1.0
        ));

        // Drag slider to 0.20 at t=1.0, then scrub to t=2.5 and drag to 0.80 (auto-key!).
        let mut d1 = InputState::new();
        d1.mouse_pos = [sl_r.x + sl_r.w * 0.20, sl_r.y + sl_r.h * 0.5];
        d1.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut d1, 1440.0, 900.0, 1.0);
        let mut r1 = InputState::new();
        r1.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut r1, 1440.0, 900.0, 1.0);

        state.playhead_sec = 2.5;
        let mut d2 = InputState::new();
        d2.mouse_pos = [sl_r.x + sl_r.w * 0.80, sl_r.y + sl_r.h * 0.5];
        d2.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut d2, 1440.0, 900.0, 1.0);
        let mut r2 = InputState::new();
        r2.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut r2, 1440.0, 900.0, 1.0);

        // 3. Click `<` (`kf_prev`) at t=2.5 -> jumps playhead to t=1.0!
        let prev_r = renderer
            .hits
            .rect_of("inspector:kf_prev:transform.opacity")
            .expect("expected < prev keyframe button");
        let mut click_prev = InputState::new();
        click_prev.mouse_pos = [prev_r.x + 6.0, prev_r.y + 7.0];
        click_prev.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_prev, 1440.0, 900.0, 1.0);
        assert!(
            (state.playhead_sec - 1.0).abs() < 0.02,
            "expected `<` to jump to t=1.0, got {}",
            state.playhead_sec
        );

        // 4. Click `>` (`kf_next`) at t=1.0 -> jumps playhead to t=2.5!
        let next_r = renderer
            .hits
            .rect_of("inspector:kf_next:transform.opacity")
            .expect("expected > next keyframe button");
        let mut click_next = InputState::new();
        click_next.mouse_pos = [next_r.x + 6.0, next_r.y + 7.0];
        click_next.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_next, 1440.0, 900.0, 1.0);
        assert!(
            (state.playhead_sec - 2.5).abs() < 0.02,
            "expected `>` to jump to t=2.5, got {}",
            state.playhead_sec
        );

        // 5. Scrub to midpoint 1.75s (~0.50 opacity), click Stopwatch ON -> OFF:
        // removes all keyframes while preserving the evaluated ~0.50 value as static opacity!
        state.playhead_sec = 1.75;
        let mut click_off = InputState::new();
        click_off.mouse_pos = [sw_r.x + 8.0, sw_r.y + 8.0];
        click_off.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_off, 1440.0, 900.0, 1.0);
        let clip = state.primary_selected_clip().unwrap();
        assert!(
            clip.keyframes
                .as_ref()
                .and_then(|m| m.get("transform.opacity"))
                .is_none(),
            "turning Stopwatch OFF must clear keyframes"
        );
        assert!(
            (clip.transform.opacity - 0.50).abs() < 0.08,
            "turning Stopwatch OFF must preserve evaluated value as static base, got {}",
            clip.transform.opacity
        );
    }

    #[test]
    fn phase7a_media_bin_folder_crud_navigation_and_move() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.idle_tab = state::InspectorIdleTab::MediaBin;

        // 1. Open `+` media menu and create folder via `New Folder` & inline confirm.
        let mut inp = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut inp, 1440.0, 900.0, 1.0);
        let plus_btn = renderer
            .hits
            .rect_of("inspector:media_add_btn")
            .expect("expected + add button in media tab");
        let mut click_plus = InputState::new();
        click_plus.mouse_pos = [plus_btn.x + 12.0, plus_btn.y + 12.0];
        click_plus.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_plus, 1440.0, 900.0, 1.0);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let add_f = renderer
            .hits
            .rect_of("inspector:media_add_folder")
            .expect("expected New Folder item in + popover");
        let mut click_add = InputState::new();
        click_add.mouse_pos = [add_f.x + 12.0, add_f.y + 12.0];
        click_add.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_add, 1440.0, 900.0, 1.0);
        assert!(state.creating_media_folder);

        state.new_folder_name_edit.set_text("B-Roll");
        let confirm_r = renderer
            .hits
            .rect_of("inspector:new_folder_confirm")
            .expect("expected new folder Add button");
        let mut click_ok = InputState::new();
        click_ok.mouse_pos = [confirm_r.x + 12.0, confirm_r.y + 12.0];
        click_ok.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_ok, 1440.0, 900.0, 1.0);
        assert_eq!(state.media_folders.len(), 1);
        let fid = state.media_folders[0].id.clone();
        assert_eq!(state.media_folders[0].name, "B-Roll");

        // 2. Move item 0 into "B-Roll" via state & navigate into folder via click.
        assert!(state.move_media_bin_item_to_folder(0, Some(fid.clone())));
        assert_eq!(state.media_bin[0].folder_id.as_deref(), Some(fid.as_str()));
        let mut frame_f = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut frame_f, 1440.0, 900.0, 1.0);
        let open_r = renderer
            .hits
            .rect_of(&format!("inspector:folder_open:{fid}"))
            .expect("expected folder open row");
        let mut click_open = InputState::new();
        click_open.mouse_pos = [open_r.x + 16.0, open_r.y + 12.0];
        click_open.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_open, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_media_folder_id.as_deref(), Some(fid.as_str()));

        // 3. Breadcrumb back to root, rename folder, then delete folder (item preserved at root).
        let mut frame_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut frame_in, 1440.0, 900.0, 1.0);
        let back_r = renderer
            .hits
            .rect_of("inspector:media_breadcrumb_root")
            .expect("expected All Media breadcrumb");
        let mut click_back = InputState::new();
        click_back.mouse_pos = [back_r.x + 10.0, back_r.y + 10.0];
        click_back.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_back, 1440.0, 900.0, 1.0);
        assert!(state.active_media_folder_id.is_none());

        assert!(state.rename_media_bin_folder(&fid, "Motion Assets"));
        assert_eq!(state.media_folders[0].name, "Motion Assets");

        assert!(state.delete_media_bin_folder(&fid));
        assert!(state.media_folders.is_empty());
        assert!(
            state.media_bin[0].folder_id.is_none(),
            "deleting folder must preserve media items at root"
        );
    }

    #[test]
    fn phase7a_timeline_smooth_block_drag_trim_cut_lock_toolrail_and_scrollbar() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        // 1. Default collision mode is Block + smooth edge-clamping prevents overlap without freezing.
        let mut state = EditorState::new_demo(false);
        assert_eq!(state.collision_mode, anakot_core::CollisionMode::Block);
        let initial = state.manifest.clone();
        let c1_init = initial.clips.iter().find(|c| c.id == "clip-scene-1").unwrap();
        let c2_init = initial.clips.iter().find(|c| c.id == "clip-scene-2").unwrap();
        // Drag clip-scene-1 past clip-scene-2: must slide flush against c2.timeline_start (not freeze!).
        state.preview_move_clips(&initial, &["clip-scene-1".into()], 2.0, None);
        let c1_moved = state.manifest.clips.iter().find(|c| c.id == "clip-scene-1").unwrap();
        assert!(
            (c1_moved.timeline_end() - c2_init.timeline_start).abs() < 1e-4,
            "expected smooth flush clamp at {}, got end {}",
            c2_init.timeline_start,
            c1_moved.timeline_end()
        );
        assert!(c1_moved.timeline_start >= c1_init.timeline_start);

        // Trim clip-scene-1 end past clip-scene-2: must clamp flush at c2.timeline_start.
        state.preview_trim_clip(&initial, "clip-scene-1", anakot_core::TrimEdge::End, 6.0);
        let c1_trimmed = state.manifest.clips.iter().find(|c| c.id == "clip-scene-1").unwrap();
        assert!((c1_trimmed.timeline_end() - c2_init.timeline_start).abs() < 1e-4);

        // 2. At compact 960x600: ALL 8 tool rail buttons fit inside the relocated preview tool rail
        // with zero clipping, and Track Header elements (`select`, `vis`, `lock`, `add`) have ZERO
        // horizontal overlap!
        let compact = ctx.create_offscreen_target(960, 600);
        let mut renderer = StudioRenderer::new(&ctx, compact.format);
        let mut st_c = EditorState::new_demo(false);
        let mut inp_c = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut inp_c, 960.0, 600.0, 1.0);
        let rail = layout.preview_tool_rail;
        assert!(
            rail.x >= layout.preview_stage.x + layout.preview_stage.w - 1.0
                || rail.x + rail.w >= layout.preview_stage.x + layout.preview_stage.w,
            "tool rail must sit at the right edge of the preview center zone"
        );
        for key in [
            "timeline:tool_magnet",
            "timeline:tool_keyframes",
            "timeline:tool_pointer",
            "timeline:tool_select_object",
            "timeline:tool_cut",
            "timeline:mode_overwrite",
            "timeline:mode_block",
            "timeline:mode_new_track",
        ] {
            let r = renderer
                .hits
                .rect_of(key)
                .unwrap_or_else(|| panic!("missing tool rail button `{key}` at 960x600"));
            assert!(
                r.y >= rail.y && r.y + r.h <= rail.y + rail.h + 0.5,
                "tool `{key}` ({r:?}) clipped outside tool rail ({rail:?}) at 960x600"
            );
        }

        let name_r = renderer.hits.rect_of("track:select:track-v2").unwrap();
        let vis_r = renderer.hits.rect_of("track:vis:track-v2").unwrap();
        let add_r = renderer.hits.rect_of("track:add:track-v2").unwrap();
        let kind_r = renderer.hits.rect_of("track:kind_action:track-v2").unwrap();
        assert!(name_r.x + name_r.w <= vis_r.x + 0.5);
        assert!(vis_r.x + vis_r.w <= add_r.x + 0.5);
        assert!(add_r.x + add_r.w <= kind_r.x + 0.5);

        // 3. Track Lock (via `+` menu -> Lock Track) blocks Cut tool edits; unlocking allows Cut split cleanly.
        let mut open_add = InputState::new();
        open_add.mouse_pos = [add_r.x + 10.0, add_r.y + 10.0];
        open_add.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut open_add, 960.0, 600.0, 1.0);
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut InputState::new(), 960.0, 600.0, 1.0);
        let lock_row = renderer.hits.rect_of("timeline:add_menu:lock_track").unwrap();
        let mut click_lock = InputState::new();
        click_lock.mouse_pos = [lock_row.x + 16.0, lock_row.y + 12.0];
        click_lock.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut click_lock, 960.0, 600.0, 1.0);
        assert!(st_c.manifest.tracks.iter().find(|t| t.id == "track-v2").unwrap().locked);

        let clips_before = st_c.manifest.clips.len();
        st_c.active_tool = anakot_core::TimelineTool::Cut;
        let clip_r = renderer.hits.rect_of("clip:clip-scene-1").unwrap();
        let mut try_cut = InputState::new();
        try_cut.mouse_pos = [clip_r.x + clip_r.w * 0.5, clip_r.y + clip_r.h * 0.5];
        try_cut.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut try_cut, 960.0, 600.0, 1.0);
        assert_eq!(st_c.manifest.clips.len(), clips_before, "locked track must block Cut tool");

        // Unlock via `+` menu & Cut succeeds!
        let mut open_add2 = InputState::new();
        open_add2.mouse_pos = [add_r.x + 10.0, add_r.y + 10.0];
        open_add2.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut open_add2, 960.0, 600.0, 1.0);
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut InputState::new(), 960.0, 600.0, 1.0);
        let unlock_row = renderer.hits.rect_of("timeline:add_menu:lock_track").unwrap();
        let mut unlock_click = InputState::new();
        unlock_click.mouse_pos = [unlock_row.x + 16.0, unlock_row.y + 12.0];
        unlock_click.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut unlock_click, 960.0, 600.0, 1.0);
        let mut cut_now = InputState::new();
        cut_now.mouse_pos = [clip_r.x + clip_r.w * 0.5, clip_r.y + clip_r.h * 0.5];
        cut_now.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut cut_now, 960.0, 600.0, 1.0);
        assert_eq!(st_c.manifest.clips.len(), clips_before + 1, "unlocked Cut tool must split clip");

        // 4. Zoom action bar & draggable Horizontal Scrollbar work cleanly.
        let zoom_in = renderer.hits.rect_of("timeline:zoom_in").unwrap();
        let pps0 = st_c.pixels_per_sec;
        let mut click_zi = InputState::new();
        click_zi.mouse_pos = [zoom_in.x + 8.0, zoom_in.y + 8.0];
        click_zi.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut click_zi, 960.0, 600.0, 1.0);
        assert!(st_c.pixels_per_sec > pps0);

        let htrack = renderer.hits.rect_of("timeline:hscroll_track").unwrap();
        let mut click_hs = InputState::new();
        click_hs.mouse_pos = [htrack.x + htrack.w * 0.85, htrack.y + htrack.h * 0.5];
        click_hs.on_left_press();
        renderer.render_frame(&ctx, &compact.view, &mut st_c, &mut click_hs, 960.0, 600.0, 1.0);
        assert!(st_c.scroll_x_sec > 0.1, "horizontal scrollbar click/drag must scroll timeline");
    }

    #[test]
    fn select_object_tool_drag_populates_chat_composer_chip_and_overlay() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);

        // Activate the relocated Adobe-style Select Object tool button.
        let tool_r = renderer
            .hits
            .rect_of("timeline:tool_select_object")
            .expect("select object tool button");
        let mut click_tool = InputState::new();
        click_tool.mouse_pos = [tool_r.x + tool_r.w * 0.5, tool_r.y + tool_r.h * 0.5];
        click_tool.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_tool,
            1440.0,
            900.0,
            1.0,
        );
        assert!(state.select_object_mode, "clicking tool must enable select-object mode");
        assert_eq!(state.active_tool, anakot_core::TimelineTool::Pointer);

        // Drag a small region over the center hero card on the preview stage.
        let stage = layout.preview_stage;
        let cx = stage.x + stage.w * 0.5;
        let cy = stage.y + stage.h * 0.5;
        let mut press = InputState::new();
        press.mouse_pos = [cx, cy];
        press.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut press, 1440.0, 900.0, 1.0);
        assert!(
            matches!(state.active_drag, Some(state::ActiveDrag::StageObjectSelect { .. })),
            "press inside stage must start StageObjectSelect drag"
        );
        assert!(state.stage_selection_rect.is_some());

        let mut release = InputState::new();
        release.mouse_pos = [cx + 5.0, cy + 5.0];
        release.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut release, 1440.0, 900.0, 1.0);
        // Selecting a stage object auto-reveals the AI panel; render the follow-up frame.
        assert!(state.layout_cfg.show_ai_panel);
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut InputState::new(),
            1440.0,
            900.0,
            1.0,
        );

        let sel = state
            .stage_selected_object
            .clone()
            .expect("drag over hero card must select an object");
        assert!(!sel.object_id.is_empty());
        assert!(!sel.name.is_empty());
        assert_eq!(state.selected_clip_ids, vec![sel.clip_id.clone()]);
        let chat_sel = state
            .chat
            .selected_object
            .clone()
            .expect("stage selection must populate chat.selected_object");
        assert_eq!(chat_sel.clip_id, sel.clip_id);
        assert_eq!(chat_sel.name, sel.name);
        let expected_prefix = format!("Edit selected object \"{}\" — ", sel.name);
        assert!(
            state.chat.composer.text.starts_with(&expected_prefix),
            "composer must be auto-filled, got {:?}",
            state.chat.composer.text
        );
        let clear_r = renderer
            .hits
            .rect_of("chat:selected_object_clear")
            .expect("selected-object chip must render in AI chat");
        assert!(renderer.hits.rect_of("chat:selected_object_chip").is_some());

        // Explicit chip removal clears both chip and SelectedObjectRef context.
        let mut clear_click = InputState::new();
        clear_click.mouse_pos = [clear_r.x + clear_r.w * 0.5, clear_r.y + clear_r.h * 0.5];
        clear_click.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut clear_click,
            1440.0,
            900.0,
            1.0,
        );
        assert!(state.stage_selected_object.is_none());
        assert!(state.chat.selected_object.is_none());
    }

    #[test]
    fn media_bin_import_uses_native_picker_buttons_instead_of_path_text_input() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.select_single_clip(None);
        state.idle_tab = state::InspectorIdleTab::MediaBin;
        let mut input = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);
        let plus = renderer
            .hits
            .rect_of("inspector:media_add_btn")
            .expect("media tab must expose + add menu button");
        let mut click_plus = InputState::new();
        click_plus.mouse_pos = [plus.x + 10.0, plus.y + 10.0];
        click_plus.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_plus, 1440.0, 900.0, 1.0);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:media_add_sequence").is_some());
        assert!(renderer.hits.rect_of("inspector:media_import_btn").is_some());
        assert!(renderer.hits.rect_of("inspector:media_import_folder_btn").is_some());
        assert!(
            renderer.hits.rect_of("inspector:media_import_input").is_none(),
            "typed path input must be replaced by native OS chooser buttons"
        );
    }

    #[test]
    fn welcome_lists_recent_projects_and_enters_studio_on_new_or_recent() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let cfg_dir = tmp.path().join("cfg");
        let projects_dir = tmp.path().join("projects");
        let existing_root = tmp.path().join("Existing Project");
        anakot_project::create_project(&existing_root, "Existing Project").unwrap();

        let old_cfg = std::env::var_os("ANAKOT_CONFIG_DIR");
        let old_projects = std::env::var_os("ANAKOT_PROJECTS_DIR");
        std::env::set_var("ANAKOT_CONFIG_DIR", &cfg_dir);
        std::env::set_var("ANAKOT_PROJECTS_DIR", &projects_dir);

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.welcome_active = true;
        state.welcome_recent = vec![welcome::RecentProject {
            name: "Existing Project".into(),
            path: existing_root.clone(),
            last_opened: "2026-12-28T00:00:00Z".into(),
        }];
        let mut input = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);

        assert!(renderer.hits.rect_of("welcome:new_project").is_some());
        assert!(renderer.hits.rect_of("welcome:open_project").is_some());
        let recent_r = renderer
            .hits
            .rect_of("welcome:recent:0")
            .expect("recent project row must be registered");
        let pixels = ctx.readback_rgba8(&target).unwrap();
        let active_px = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 30 || px[1] > 30 || px[2] > 30)
            .count();
        assert!(active_px > 2_000, "welcome screen must render visible chrome");

        // Clicking a recent project enters the Studio editor on that project.
        let mut click_recent = InputState::new();
        click_recent.mouse_pos = [recent_r.x + 40.0, recent_r.y + 20.0];
        click_recent.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_recent,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.welcome_active, "recent click must enter Studio");
        assert_eq!(state.manifest.name, "Existing Project");
        assert_eq!(
            state.project_root.as_deref(),
            Some(existing_root.as_path())
        );
        let persisted = crate::welcome::load_recent_projects_from(
            &crate::welcome::config_dir().join("recent_projects.json"),
        );
        assert_eq!(persisted[0].name, "Existing Project");

        // Re-open hub and click New Project: opens New Project modal, then Create enters Studio.
        state.welcome_active = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);
        let new_r = renderer.hits.rect_of("welcome:new_project").unwrap();
        let mut click_new = InputState::new();
        click_new.mouse_pos = [new_r.x + new_r.w * 0.5, new_r.y + new_r.h * 0.5];
        click_new.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_new,
            1440.0,
            900.0,
            1.0,
        );
        assert!(state.hub.new_modal.open, "New Project must open creation modal");
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);
        let create_r = renderer
            .hits
            .rect_of("hub:new_modal:create")
            .expect("New Project modal must expose Create Project button");
        let mut click_create = InputState::new();
        click_create.mouse_pos = [create_r.x + create_r.w * 0.5, create_r.y + create_r.h * 0.5];
        click_create.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_create,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.welcome_active, "Create Project must enter Studio");
        let root = state.project_root.clone().expect("new project root");
        assert!(root.join("project.json").is_file());
        assert!(root.starts_with(projects_dir.canonicalize().unwrap_or(projects_dir.clone())));
        // Render a post-click Studio frame to confirm the editor swaps in cleanly.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("timeline:tool_select_object").is_some());

        match old_cfg {
            Some(v) => std::env::set_var("ANAKOT_CONFIG_DIR", v),
            None => std::env::remove_var("ANAKOT_CONFIG_DIR"),
        }
        match old_projects {
            Some(v) => std::env::set_var("ANAKOT_PROJECTS_DIR", v),
            None => std::env::remove_var("ANAKOT_PROJECTS_DIR"),
        }
    }

    #[test]
    fn preview_stage_renders_real_mp4_video_clip_frames_at_playhead() {
        let Ok(ffmpeg) = anakot_media::waveform::ffmpeg_binary() else {
            return;
        };
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        let tmp = tempfile::tempdir().unwrap();
        let video_path = tmp.path().join("preview_sample.mp4");
        let status = std::process::Command::new(&ffmpeg)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=320x180:d=1:r=24",
                "-f",
                "lavfi",
                "-i",
                "color=c=lime:s=320x180:d=1:r=24",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                "-map",
                "[v]",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&video_path)
            .status()
            .unwrap();
        assert!(status.success(), "ffmpeg sample generation failed");

        let mut state = EditorState::new_demo(false);
        state.manifest.clips.clear();
        let mut clip = anakot_core::Clip::new(
            "clip-video-1",
            "track-v2",
            anakot_core::TrackKind::Video,
            "preview_sample.mp4",
            0.0,
            2.0,
        );
        clip.source_path = Some(video_path.to_string_lossy().into_owned());
        state.manifest.clips.push(clip);

        let target = ctx.create_offscreen_target(1280, 720);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        renderer.set_media_sync_mode(true);
        let mut input = InputState::new();

        // At t=0.25s -> red frame inside preview stage.
        state.playhead_sec = 0.25;
        let layout = renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut input,
            1280.0,
            720.0,
            1.0,
        );
        assert_eq!(state.stage_media_status, Some(state::StageMediaStatus::Ready));
        let px_red = ctx.readback_rgba8(&target).unwrap();
        let cx = (layout.preview_stage.x + layout.preview_stage.w * 0.5) as usize;
        let cy = (layout.preview_stage.y + layout.preview_stage.h * 0.5) as usize;
        let idx = (cy * 1280 + cx) * 4;
        assert!(
            px_red[idx] > 180 && px_red[idx + 1] < 60,
            "expected red preview frame at 0.25s, got {:?}",
            &px_red[idx..idx + 4]
        );

        // At t=1.5s -> green frame inside preview stage.
        state.playhead_sec = 1.5;
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut input,
            1280.0,
            720.0,
            1.0,
        );
        assert_eq!(state.stage_media_status, Some(state::StageMediaStatus::Ready));
        let px_green = ctx.readback_rgba8(&target).unwrap();
        assert!(
            px_green[idx + 1] > 180 && px_green[idx] < 60,
            "expected green preview frame at 1.5s, got {:?}",
            &px_green[idx..idx + 4]
        );

        // Missing file -> Error status (not silent empty stage).
        state.manifest.clips[0].source_path = Some(tmp.path().join("missing.mp4").to_string_lossy().into_owned());
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut input,
            1280.0,
            720.0,
            1.0,
        );
        assert!(
            matches!(state.stage_media_status, Some(state::StageMediaStatus::Error(_))),
            "expected Error status for missing file, got {:?}",
            state.stage_media_status
        );
    }

    #[test]
    fn after_effects_timeline_quick_add_ruler_and_visual_tab_polish() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.select_single_clip(Some("clip-scene-1".into()));

        // Seed two keyframes on transform.opacity and expand track keyframes so sub-lane renders.
        let mut next = state.manifest.clone();
        let _ = anakot_core::toggle_property_keyframe(
            &mut next,
            "clip-scene-1",
            "transform.opacity",
            0.5,
            0.25,
            anakot_core::EasingType::EaseInOut,
        );
        let _ = anakot_core::toggle_property_keyframe(
            &mut next,
            "clip-scene-1",
            "transform.opacity",
            2.0,
            1.0,
            anakot_core::EasingType::EaseInOut,
        );
        state.commit_manifest(next);
        state.show_keyframes = true;
        state.expanded_tracks.insert("track-v2".into());

        // Turn on Ruler & verify quick-add icons, Transform pills, clock icons, and `<>` buttons.
        let mut inp = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut inp, 1440.0, 900.0, 1.0);

        for key in [
            "preview:ruler",
            "track:vis:track-v2",
            "track:add:track-v2",
            "track:kind_action:track-v2",
            "inspector:compositing_toggle",
            "inspector:transform_toggle",
            "inspector:transitions_toggle",
            "inspector:scale_lock",
            "inspector:pill:PosX",
            "inspector:pill:PosY",
            "inspector:pill:AnchorX",
            "inspector:pill:ShearX",
            "inspector:pill:Rotation",
            "inspector:stopwatch:transform.opacity",
            "inspector:expr_toggle:transform.opacity",
            "inspector:stopwatch:transform.x",
            "inspector:stopwatch:transform.originX",
            "inspector:stopwatch:transform.scaleX",
            "inspector:stopwatch:transform.shearX",
            "inspector:stopwatch:transform.rotation",
        ] {
            assert!(
                renderer.hits.rect_of(key).is_some(),
                "missing expected UI hit target `{key}`"
            );
        }

        // Toggle Ruler via button & drag a measurement vector across preview stage.
        let ruler_btn = renderer.hits.rect_of("preview:ruler").unwrap();
        let mut click_ruler = InputState::new();
        click_ruler.mouse_pos = [ruler_btn.x + 10.0, ruler_btn.y + 10.0];
        click_ruler.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_ruler,
            1440.0,
            900.0,
            1.0,
        );
        assert!(state.show_ruler);

        let stage = layout.preview_stage;
        let mut m_press = InputState::new();
        m_press.mouse_pos = [stage.x + stage.w * 0.25, stage.y + stage.h * 0.35];
        m_press.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut m_press, 1440.0, 900.0, 1.0);
        let mut m_drag = InputState::new();
        m_drag.mouse_pos = [stage.x + stage.w * 0.68, stage.y + stage.h * 0.62];
        m_drag.mouse_down = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut m_drag, 1440.0, 900.0, 1.0);
        assert!(state.ruler_measure.is_some());

        // Add Background and Text Layer at free playhead slots (via core helper & `+` menu).
        let mut m_rel = InputState::new();
        m_rel.mouse_pos = m_drag.mouse_pos;
        m_rel.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut m_rel, 1440.0, 900.0, 1.0);

        let clips_before = state.manifest.clips.len();
        state.playhead_sec = 9.0;
        state.add_background_layer_on_track("track-v2");
        assert_eq!(state.manifest.clips.len(), clips_before + 1);
        let added_bg = state.primary_selected_clip().unwrap();
        assert_eq!(added_bg.strip_type, Some(anakot_core::StripType::Background));
        assert!(added_bg.background.is_some());
        assert_eq!(state.clip_tab, state::InspectorClipTab::Effect);

        let add_btn = renderer.hits.rect_of("track:add:track-v2").unwrap();
        state.playhead_sec = 14.0;
        state.track_add_menu = Some(state::TrackAddMenuState {
            track_id: "track-v2".into(),
            anchor: add_btn,
        });
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let txt_row = renderer.hits.rect_of("timeline:add_menu:text").unwrap();
        let mut click_txt = InputState::new();
        click_txt.mouse_pos = [txt_row.x + 12.0, txt_row.y + 12.0];
        click_txt.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_txt, 1440.0, 900.0, 1.0);
        assert_eq!(state.manifest.clips.len(), clips_before + 2);
        let added_txt = state.primary_selected_clip().unwrap();
        assert_eq!(added_txt.strip_type, Some(anakot_core::StripType::Text));
        assert!((added_txt.duration - 5.0).abs() < 1e-6);
        assert!(added_txt.intro_transition.is_none() && added_txt.outro_transition.is_none());
        assert!(added_txt.fade_in.is_none() && added_txt.fade_out.is_none());
        assert!(!state.prop_text_collapsed && state.prop_transform_collapsed);

        // Switch back to clip-scene-1 so the Visual tab + AE keyframe sub-lane + Ruler are all visible
        // in our verification snapshot PNG!
        state.select_single_clip(Some("clip-scene-1".into()));
        state.playhead_sec = 1.25;
        let mut hover_in = InputState::new();
        hover_in.mouse_pos = [stage.x + stage.w * 0.52, stage.y + stage.h * 0.45];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut hover_in, 1440.0, 900.0, 1.0);

        let snap_path = std::env::temp_dir().join("anakot-ui-verify.png");
        if let Some(parent) = snap_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let rgba = ctx.readback_rgba8(&target).unwrap();
        renderer::write_rgba8_png(&snap_path, 1440, 900, &rgba).unwrap();
    }

    #[test]
    fn settings_modal_persists_toggles_and_logo_returns_to_welcome() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.settings_store_path = tmp.path().join("settings.json");
        state.settings = settings::AppSettings::default();
        state.apply_settings();

        let mut idle = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut idle, 1440.0, 900.0, 1.0);
        let settings_btn = renderer
            .hits
            .rect_of("header:settings")
            .expect("header should expose a Settings gear button");
        let logo_btn = renderer
            .hits
            .rect_of("header:brand")
            .expect("header should expose the clickable Anakot logo");

        // Open Settings from the header gear button.
        let mut click_settings = InputState::new();
        click_settings.mouse_pos = [settings_btn.x + 14.0, settings_btn.y + 14.0];
        click_settings.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_settings,
            1440.0,
            900.0,
            1.0,
        );
        assert_eq!(
            state.active_modal(),
            state::ActiveModal::Settings,
            "gear button opens Settings modal"
        );
        // Opens on Appearance › Interface now that Interface preferences are implemented.
        for key in [
            "modal:settings_card",
            "settings:cat:appearance",
            "settings:cat:general",
            "settings:cat:performance",
            "settings:cat:cache",
            "settings:cat:integrations",
            "settings:search",
            "settings:pref:window_style",
            "settings:pref:color_scheme",
            "settings:pref:theme_color",
            "settings:theme_preset:0",
            "settings:reset_category",
            "settings:done",
        ] {
            assert!(
                renderer.hits.rect_of(key).is_some(),
                "missing settings target `{key}`"
            );
        }

        // Switch to General to verify studio toggles & updates card.
        let gen_btn = renderer.hits.rect_of("settings:cat:general").unwrap();
        let mut click_gen = InputState::new();
        click_gen.mouse_pos = [gen_btn.x + 12.0, gen_btn.y + 12.0];
        click_gen.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_gen,
            1440.0,
            900.0,
            1.0,
        );
        for key in [
            "settings:pref:show_guides",
            "settings:pref:show_ruler",
            "settings:pref:magnet_snap",
            "settings:pref:follow_ai",
            "settings:pref:auto_check_updates",
            "settings:check_updates",
        ] {
            assert!(
                renderer.hits.rect_of(key).is_some(),
                "missing General settings target `{key}`"
            );
        }

        // Toggle Safe-Area Guides and confirm it applies live and persists to disk.
        let guides_btn = renderer.hits.rect_of("settings:pref:show_guides").unwrap();
        let mut click_guides = InputState::new();
        click_guides.mouse_pos = [guides_btn.x + 20.0, guides_btn.y + 18.0];
        click_guides.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_guides,
            1440.0,
            900.0,
            1.0,
        );
        assert!(state.settings.show_guides);
        assert!(state.show_guides);
        let persisted =
            settings::AppSettings::load_from(&state.settings_store_path);
        assert!(persisted.show_guides, "toggle must persist to settings.json");

        // Done closes the settings modal.
        let done_btn = renderer.hits.rect_of("settings:done").unwrap();
        let mut click_done = InputState::new();
        click_done.mouse_pos = [done_btn.x + 20.0, done_btn.y + 14.0];
        click_done.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_done,
            1440.0,
            900.0,
            1.0,
        );
        assert_eq!(state.active_modal(), state::ActiveModal::None);

        // Header menu also has a Settings row.
        let menu_btn = renderer.hits.rect_of("header:menu").unwrap();
        let mut click_menu = InputState::new();
        click_menu.mouse_pos = [menu_btn.x + 14.0, menu_btn.y + 14.0];
        click_menu.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_menu,
            1440.0,
            900.0,
            1.0,
        );
        let mut idle2 = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut idle2, 1440.0, 900.0, 1.0);
        assert!(
            renderer.hits.rect_of("header_menu:settings").is_some(),
            "header menu must expose Settings"
        );
        state.show_header_menu = false;
        let mut idle3 = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut idle3, 1440.0, 900.0, 1.0);

        // Clicking the studio logo returns to the Welcome / Recent Projects screen.
        let mut click_logo = InputState::new();
        click_logo.mouse_pos = [logo_btn.x + 10.0, logo_btn.y + 10.0];
        click_logo.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_logo,
            1440.0,
            900.0,
            1.0,
        );
        assert!(state.welcome_active, "clicking the logo returns to Welcome");
        let mut welcome_frame = InputState::new();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut welcome_frame,
            1440.0,
            900.0,
            1.0,
        );
        assert!(
            renderer.hits.rect_of("welcome:settings").is_some(),
            "Welcome screen must expose Settings"
        );
        assert!(
            renderer.hits.rect_of("welcome:check_updates").is_some(),
            "Welcome screen must expose Check for Updates"
        );

        // Settings can also be opened from the Welcome screen (and render above it).
        let w_settings = renderer.hits.rect_of("welcome:settings").unwrap();
        let mut click_w_settings = InputState::new();
        click_w_settings.mouse_pos = [w_settings.x + 14.0, w_settings.y + 14.0];
        click_w_settings.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_w_settings,
            1440.0,
            900.0,
            1.0,
        );
        assert_eq!(state.active_modal(), state::ActiveModal::Settings);
        assert!(renderer.hits.rect_of("modal:settings_card").is_some());
        state.settings_ui.select_category(anakot_settings::PreferenceCategory::General);
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut InputState::new(),
            1440.0,
            900.0,
            1.0,
        );
        assert!(renderer.hits.rect_of("settings:check_updates").is_some());
    }

    #[test]
    fn mcp_cli_flag_extracted_and_modal_renders_with_live_bridge_integration() {
        // 1. CLI extraction for --mcp
        let raw = vec![
            "--mcp".to_string(),
            "--project".to_string(),
            "/tmp/proj".to_string(),
        ];
        assert_eq!(
            try_extract_mcp_cli_args(&raw),
            Some(vec!["--project".to_string(), "/tmp/proj".to_string()])
        );
        assert!(try_extract_mcp_cli_args(&["--width".to_string(), "1280".to_string()]).is_none());

        // 2. Live bridge + EditorState::poll_mcp_bridge integration (hermetic tempdir)
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.settings_store_path = tmp.path().join("settings.json");
        state.mcp_bridge = Some(
            anakot_mcp::bridge::LiveBridgeServer::start(
                tmp.path().to_path_buf(),
                None,
                Some(state.manifest.name.clone()),
            )
            .unwrap(),
        );
        let client = anakot_mcp::bridge::LiveBridgeClient::connect_from_config_dir(tmp.path())
            .expect("client connects to live bridge");
        let seek_client = client.clone();
        let seek_thread = std::thread::spawn(move || {
            seek_client
                .call(anakot_mcp::bridge::LiveBridgeCommand::ControlStudio(
                    anakot_mcp::bridge::StudioControlAction::Seek { time_sec: 3.5 },
                ))
                .unwrap()
        });
        let mut polled = false;
        for _ in 0..50 {
            if state.poll_mcp_bridge() {
                polled = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(polled);
        assert_eq!(seek_thread.join().unwrap()["ok"], true);
        assert!((state.playhead_sec - 3.5).abs() < 0.01);

        // CommitManifest pulses clip and supports Undo
        let orig_count = state.manifest.clips.len();
        let mut next_m = state.manifest.clone();
        next_m.clips.push(anakot_core::Clip::new(
            "clip-mcp-live",
            "track-v2",
            anakot_core::TrackKind::Video,
            "MCP Live Scene",
            5.0,
            2.0,
        ));
        let commit_thread = std::thread::spawn(move || {
            client
                .call(anakot_mcp::bridge::LiveBridgeCommand::CommitManifest {
                    manifest: next_m,
                    toast: Some("Landed via MCP".into()),
                    pulse_clip_ids: vec!["clip-mcp-live".into()],
                    focus_time_sec: Some(5.0),
                    focus_label: Some("MCP Live Scene".into()),
                })
                .unwrap()
        });
        for _ in 0..50 {
            if state.poll_mcp_bridge() && state.manifest.clips.len() == orig_count + 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert_eq!(commit_thread.join().unwrap()["committed"], true);
        assert_eq!(state.manifest.clips.len(), orig_count + 1);
        assert!(state.ai_pulse_clips.contains_key("clip-mcp-live"));
        assert!((state.playhead_sec - 5.0).abs() < 0.01);
        state.undo();
        assert_eq!(state.manifest.clips.len(), orig_count);

        // 3. Headless GPU UI test for MCP modal at 1440x900 and 960x600
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        state.select_workspace_preset(anakot_ui::WorkspacePreset::Ai);
        let mut idle = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut idle, 1440.0, 900.0, 1.0);
        let mcp_btn = renderer
            .hits
            .rect_of("chat:mcp_connect")
            .expect("AI panel header must expose MCP button");
        let play_r = renderer.hits.rect_of("transport:play_pause").unwrap();

        let mut click_mcp = InputState::new();
        click_mcp.mouse_pos = [mcp_btn.x + 12.0, mcp_btn.y + 10.0];
        click_mcp.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_mcp, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::Mcp);
        for key in [
            "modal:mcp_card",
            "modal:close_mcp",
            "mcp:toggle_bridge",
            "mcp:refresh",
            "mcp:copy_cmd",
            "mcp:done",
            "mcp:copy:0",
            "mcp:copy:1",
            "mcp:copy:2",
            "mcp:copy:3",
        ] {
            assert!(
                renderer.hits.rect_of(key).is_some(),
                "missing MCP modal target `{key}`"
            );
        }

        // Backdrop click-through guard prevents toggling playback underneath
        let mut click_backdrop = InputState::new();
        click_backdrop.mouse_pos = [play_r.x + 8.0, play_r.y + 8.0];
        click_backdrop.on_left_press();
        renderer.render_frame(
            &ctx,
            &target.view,
            &mut state,
            &mut click_backdrop,
            1440.0,
            900.0,
            1.0,
        );
        assert!(!state.is_playing);
        assert_eq!(state.active_modal(), state::ActiveModal::None);

        // Compact 960x600 renders cleanly without panic
        state.open_mcp_modal();
        let small = ctx.create_offscreen_target(960, 600);
        let mut small_r = StudioRenderer::new(&ctx, small.format);
        let mut small_in = InputState::new();
        small_r.render_frame(&ctx, &small.view, &mut state, &mut small_in, 960.0, 600.0, 1.0);
        assert!(small_r.hits.rect_of("modal:mcp_card").is_some());
    }

    #[test]
    fn add_text_and_v_move_tool_moves_text_on_stage_with_undo_redo_and_keyframes() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.playhead_sec = 1.0;

        // 1. Add an empty Video track and insert a text layer at t=1.0s using strict
        //    occupied-slot insertion (track-v2 is already occupied by clip-scene-1).
        state.add_track(anakot_core::TrackKind::Video);
        let new_track_id = state.manifest.tracks.last().unwrap().id.clone();
        state.add_text_layer_on_track(&new_track_id);
        let txt_id = state.primary_selected_clip().unwrap().id.clone();
        let txt_track = state.primary_selected_clip().unwrap().track_id.clone();
        assert_eq!(txt_track, new_track_id);
        assert_ne!(
            txt_track, "track-v2",
            "strict insertion must target the free Video track instead of occupied track-v2"
        );
        assert_eq!(state.clip_tab, state::InspectorClipTab::Text);

        // 2. Activate Pointer (V) tool (clearing any ruler or select-object mode).
        state.show_ruler = true;
        state.select_object_mode = true;
        let mut key_v = InputState::new();
        key_v.keys_pressed.push(anakot_ui::KeyAction::Character("v".into()));
        app::dispatch_global_shortcuts(&mut state, &mut key_v);
        assert_eq!(state.active_tool, anakot_core::TimelineTool::Pointer);
        assert!(!state.show_ruler);
        assert!(!state.select_object_mode);

        // 3. Render one frame to get stage rect; text has valign=Middle -> y_frac=0.42, centered X.
        let mut warm = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm, 1440.0, 900.0, 1.0);
        let stage = layout.preview_stage;
        let start_x = stage.x + stage.w * 0.5;
        let start_y = stage.y + stage.h * 0.45;

        // Press on the text layer and drag by (+120, -60) logical px.
        let mut press = InputState::new();
        press.mouse_pos = [start_x, start_y];
        press.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut press, 1440.0, 900.0, 1.0);
        assert!(
            matches!(&state.active_drag, Some(state::ActiveDrag::MoveStageClip { clip_id, .. }) if clip_id == &txt_id),
            "clicking text on preview stage in Pointer (V) mode must grab the text clip itself, got {:?}",
            state.active_drag
        );

        let mut drag = InputState::new();
        drag.mouse_pos = [start_x + 120.0, start_y - 60.0];
        drag.mouse_down = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut drag, 1440.0, 900.0, 1.0);

        let mut release = InputState::new();
        release.mouse_pos = drag.mouse_pos;
        release.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut release, 1440.0, 900.0, 1.0);

        let moved_clip = state.manifest.clips.iter().find(|c| c.id == txt_id).unwrap();
        let expected_dx = 120.0 * (state.manifest.width as f64 / stage.w as f64);
        let expected_dy = -60.0 * (state.manifest.height as f64 / stage.h as f64);
        assert!(
            (moved_clip.transform.x - expected_dx).abs() < 2.0,
            "expected transform.x ~{expected_dx:.1}, got {:.1}",
            moved_clip.transform.x
        );
        assert!(
            (moved_clip.transform.y - expected_dy).abs() < 2.0,
            "expected transform.y ~{expected_dy:.1}, got {:.1}",
            moved_clip.transform.y
        );

        // 4. Undo restores (0, 0); Redo restores the moved position!
        state.undo();
        let undone = state.manifest.clips.iter().find(|c| c.id == txt_id).unwrap();
        assert!(undone.transform.x.abs() < 1e-4 && undone.transform.y.abs() < 1e-4);
        state.redo();
        let redone = state.manifest.clips.iter().find(|c| c.id == txt_id).unwrap();
        assert!((redone.transform.x - expected_dx).abs() < 2.0);
        assert!((redone.transform.y - expected_dy).abs() < 2.0);

        // 5. Expand Transform in contextual Text panel, keyframe Position (syncs X & Y),
        // scrub to t=2.5s, drag on stage -> auto-keys BOTH X & Y!
        state.prop_transform_collapsed = false;
        let mut warm_fx = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm_fx, 1440.0, 900.0, 1.0);
        // Scroll the Inspector so the Transform section header sits just inside the
        // unpinned scroll viewport (the Text cards above it are tall in v0.8.0).
        let insp_rect = layout.inspector.expect("inspector visible");
        let tf_toggle = renderer
            .hits
            .rect_of("inspector:transform_toggle")
            .expect("Transform section header");
        state.inspector_scroll_y = (tf_toggle.y - (insp_rect.y + 80.0)).max(0.0);
        let mut warm_fx2 = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut warm_fx2, 1440.0, 900.0, 1.0);
        let sw_pos = renderer
            .hits
            .rect_of("inspector:stopwatch:transform.x")
            .expect("Position stopwatch");
        let mut click_sw = InputState::new();
        click_sw.mouse_pos = [sw_pos.x + 8.0, sw_pos.y + 8.0];
        click_sw.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_sw, 1440.0, 900.0, 1.0);

        let kf_clip = state.manifest.clips.iter().find(|c| c.id == txt_id).unwrap();
        assert!(anakot_core::has_keyframe_at(kf_clip, "transform.x", 0.0));
        assert!(
            anakot_core::has_keyframe_at(kf_clip, "transform.y", 0.0),
            "Position stopwatch must also keyframe transform.y in sync"
        );

        state.playhead_sec = 2.5;
        let drag_start_x = start_x + 120.0;
        let drag_start_y = start_y - 60.0;
        let mut p2 = InputState::new();
        p2.mouse_pos = [drag_start_x, drag_start_y];
        p2.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut p2, 1440.0, 900.0, 1.0);
        let mut d2 = InputState::new();
        d2.mouse_pos = [drag_start_x - 80.0, drag_start_y + 40.0];
        d2.mouse_down = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut d2, 1440.0, 900.0, 1.0);
        let mut r2 = InputState::new();
        r2.mouse_pos = d2.mouse_pos;
        r2.on_left_release();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut r2, 1440.0, 900.0, 1.0);

        let kf_clip2 = state.manifest.clips.iter().find(|c| c.id == txt_id).unwrap();
        assert_eq!(kf_clip2.keyframes.as_ref().unwrap()["transform.x"].len(), 2);
        assert_eq!(kf_clip2.keyframes.as_ref().unwrap()["transform.y"].len(), 2);
    }

    #[test]
    fn text_blur_commit_tool_mutual_exclusion_magnet_end_snap_and_text_track_drag() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);

        // 1. Typing in Text Inspector input and blurring commits text instead of losing it.
        //    Place at a free slot (demo clips on track-v2 end at 8.5s).
        state.playhead_sec = 9.0;
        state.add_text_layer_on_track("track-v2");
        let txt_id = state.primary_selected_clip().unwrap().id.clone();
        state.clip_text_edit.set_text("Committed Title");
        state.prev_focused_field = Some("inspector:clip_text_input".to_string());
        let mut blur_in = InputState::new();
        blur_in.blur();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut blur_in, 1440.0, 900.0, 1.0);
        let txt_clip = state.manifest.clips.iter().find(|c| c.id == txt_id).unwrap();
        assert_eq!(
            txt_clip.text.as_ref().unwrap().text,
            "Committed Title",
            "blurring inspector:clip_text_input must commit edited text"
        );

        // 2. Cut tool (C) disables Ruler & Select Object and does NOT start MarqueeSelect on empty click.
        state.show_ruler = true;
        state.select_object_mode = true;
        let mut key_c = InputState::new();
        key_c.keys_pressed.push(anakot_ui::KeyAction::Character("c".into()));
        app::dispatch_global_shortcuts(&mut state, &mut key_c);
        assert_eq!(state.active_tool, anakot_core::TimelineTool::Cut);
        assert!(!state.show_ruler);
        assert!(!state.select_object_mode);

        let mut warm = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm, 1440.0, 900.0, 1.0);
        let tl_tracks = layout.timeline_tracks.unwrap();
        let mut empty_click = InputState::new();
        empty_click.mouse_pos = [tl_tracks.x + tl_tracks.w - 20.0, tl_tracks.y + tl_tracks.h - 10.0];
        empty_click.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut empty_click, 1440.0, 900.0, 1.0);
        assert!(
            !matches!(state.active_drag, Some(state::ActiveDrag::MarqueeSelect { .. })),
            "Cut tool must not start MarqueeSelect on empty timeline click"
        );

        // 3. Magnet Snap snaps BOTH start edge AND end edge of a dragged clip.
        state.magnet_snap = true;
        state.playhead_sec = 10.0;
        let snapped = state.snap_clip_range(7.96, 2.0, &[]); // end = 9.96 -> snaps to playhead 10.0!
        assert!(
            ((snapped + 2.0) - 10.0).abs() < 1e-4,
            "expected end edge to snap to 10.0, got end {}",
            snapped + 2.0
        );

        // 4. Text clips can be dragged between Video and Caption tracks, while Video->Audio stays blocked.
        let tracks = vec![
            ("v2".to_string(), anakot_core::TrackKind::Video, anakot_gpu::UiRect::new(0.0, 0.0, 500.0, 40.0)),
            ("t1".to_string(), anakot_core::TrackKind::Caption, anakot_gpu::UiRect::new(0.0, 44.0, 500.0, 40.0)),
            ("a1".to_string(), anakot_core::TrackKind::Audio, anakot_gpu::UiRect::new(0.0, 88.0, 500.0, 40.0)),
        ];
        assert_eq!(
            ui_timeline::resolve_drag_target_track_for_clip(&tracks, 60.0, 1, anakot_core::TrackKind::Video, true).as_deref(),
            Some("t1")
        );
        assert_eq!(
            ui_timeline::resolve_drag_target_track_for_clip(&tracks, 100.0, 1, anakot_core::TrackKind::Video, true),
            None
        );
        assert_eq!(
            ui_timeline::resolve_drag_target_track_for_clip(&tracks, 60.0, 1, anakot_core::TrackKind::Video, false),
            None
        );
    }

    #[test]
    fn slice_c_quick_add_track_header_visibility_placement_locked_hidden_and_undo() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);

        // Ensure demo has Video, Caption, and Audio tracks visible in timeline headers.
        let has_caption = state
            .manifest
            .tracks
            .iter()
            .any(|t| t.kind == anakot_core::TrackKind::Caption);
        let caption_track_id = if has_caption {
            state
                .manifest
                .tracks
                .iter()
                .find(|t| t.kind == anakot_core::TrackKind::Caption)
                .unwrap()
                .id
                .clone()
        } else {
            let mut next = state.manifest.clone();
            next.tracks.push(anakot_core::Track {
                id: "track-t1".into(),
                kind: anakot_core::TrackKind::Caption,
                name: "T1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: -1,
                channel: Some(10),
            });
            state.commit_manifest(next);
            "track-t1".to_string()
        };
        let audio_track_id = state
            .manifest
            .tracks
            .iter()
            .find(|t| t.kind == anakot_core::TrackKind::Audio)
            .expect("demo has an audio track")
            .id
            .clone();

        // Give timeline plenty of height so Video, Caption, and Audio headers are all visible.
        state.layout_cfg.timeline_height = 360.0;
        let mut warm = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut warm, 1440.0, 900.0, 1.0);

        // 1. Clean Shrimply-style track headers expose [Pill] [Vis] [+] [KindIcon], and `+` popover exposes context actions.
        for tid in ["track-v2", caption_track_id.as_str(), audio_track_id.as_str()] {
            assert!(renderer.hits.rect_of(&format!("track:select:{tid}")).is_some());
            assert!(renderer.hits.rect_of(&format!("track:vis:{tid}")).is_some());
            assert!(renderer.hits.rect_of(&format!("track:add:{tid}")).is_some());
            assert!(renderer.hits.rect_of(&format!("track:kind_action:{tid}")).is_some());
        }
        let v2_add = renderer.hits.rect_of("track:add:track-v2").unwrap();
        state.track_add_menu = Some(state::TrackAddMenuState {
            track_id: "track-v2".into(),
            anchor: v2_add,
        });
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        for key in [
            "timeline:add_menu:import_media",
            "timeline:add_menu:text",
            "timeline:add_menu:shape",
            "timeline:add_menu:paint",
        ] {
            assert!(renderer.hits.rect_of(key).is_some(), "Video `+` menu must expose `{key}`");
        }
        state.track_add_menu = None;

        // 2. Locked track refuses Text, Shape, Paint, and Background with message & ZERO mutation.
        let mut lock_m = state.manifest.clone();
        lock_m
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .locked = true;
        state.commit_manifest(lock_m);
        let locked_manifest_snapshot = state.manifest.clone();
        let undo_before_locked = state.history.can_undo();

        for menu_key in [
            "timeline:add_menu:text",
            "timeline:add_menu:shape",
            "timeline:add_menu:paint",
        ] {
            state.track_add_menu = Some(state::TrackAddMenuState {
                track_id: "track-v2".into(),
                anchor: v2_add,
            });
            renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
            let r = renderer.hits.rect_of(menu_key).unwrap();
            let mut click = InputState::new();
            click.mouse_pos = [r.x + 12.0, r.y + 12.0];
            click.on_left_press();
            renderer.render_frame(&ctx, &target.view, &mut state, &mut click, 1440.0, 900.0, 1.0);
            assert_eq!(state.manifest, locked_manifest_snapshot, "locked track `{menu_key}` mutated manifest");
            let toast_msg = state.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
            assert!(
                toast_msg.to_ascii_lowercase().contains("locked"),
                "locked track `{menu_key}` must explain refusal in toast, got `{toast_msg}`"
            );
        }
        assert_eq!(state.history.can_undo(), undo_before_locked);

        // Unlock track-v2 for strict Shrimply insertion tests.
        let mut unlock_m = state.manifest.clone();
        unlock_m
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .locked = false;
        state.commit_manifest(unlock_m);

        // 3a. Occupied start on V2 at t=1.0s strictly rejects without creating overflow tracks.
        state.playhead_sec = 1.0;
        let clips_before = state.manifest.clips.len();
        let tracks_before = state.manifest.tracks.len();
        state.track_add_menu = Some(state::TrackAddMenuState {
            track_id: "track-v2".into(),
            anchor: v2_add,
        });
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let shp_row = renderer.hits.rect_of("timeline:add_menu:shape").unwrap();
        let mut click_occ = InputState::new();
        click_occ.mouse_pos = [shp_row.x + 12.0, shp_row.y + 12.0];
        click_occ.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_occ, 1440.0, 900.0, 1.0);
        assert_eq!(state.manifest.clips.len(), clips_before);
        assert_eq!(state.manifest.tracks.len(), tracks_before);
        assert!(state.toast.as_ref().unwrap().0.contains("occupied"));

        // 3b. Free slot on V2 at t=9.0s inserts frame-snapped 4s Shape with 1 undo entry.
        state.playhead_sec = 9.0;
        state.inspector_scroll_y = 180.0;
        state.track_add_menu = Some(state::TrackAddMenuState {
            track_id: "track-v2".into(),
            anchor: v2_add,
        });
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let shp_row2 = renderer.hits.rect_of("timeline:add_menu:shape").unwrap();
        let mut click_shp = InputState::new();
        click_shp.mouse_pos = [shp_row2.x + 12.0, shp_row2.y + 12.0];
        click_shp.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_shp, 1440.0, 900.0, 1.0);

        assert_eq!(state.manifest.clips.len(), clips_before + 1);
        let shape_clip = state.primary_selected_clip().unwrap().clone();
        assert_eq!(shape_clip.strip_type, Some(anakot_core::StripType::Shape));
        assert_eq!(shape_clip.kind, anakot_core::TrackKind::Video);
        assert_eq!(shape_clip.track_id, "track-v2");
        assert!(shape_clip.shape.is_some());
        assert!((shape_clip.timeline_start - 9.0).abs() < 1e-6);
        assert!((shape_clip.duration - 5.0).abs() < 1e-6);
        assert!(shape_clip.intro_transition.is_none() && shape_clip.outro_transition.is_none());
        assert!(shape_clip.fade_in.is_none() && shape_clip.fade_out.is_none());
        assert!((state.inspector_scroll_y - 0.0).abs() < 1e-3);

        // Single undo removes the added clip cleanly.
        state.undo();
        assert_eq!(state.manifest.clips.len(), clips_before);
        assert_eq!(state.manifest.tracks.len(), tracks_before);

        // 4. Text on Caption stays Caption family (never crosses track families) + Hidden track warning.
        let mut hide_cap = state.manifest.clone();
        hide_cap
            .tracks
            .iter_mut()
            .find(|t| t.id == caption_track_id)
            .unwrap()
            .hidden = true;
        state.commit_manifest(hide_cap);
        state.playhead_sec = 2.0;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let cap_kind_btn = renderer
            .hits
            .rect_of(&format!("track:kind_action:{caption_track_id}"))
            .unwrap();
        let mut click_cap = InputState::new();
        click_cap.mouse_pos = [cap_kind_btn.x + 8.0, cap_kind_btn.y + 8.0];
        click_cap.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_cap, 1440.0, 900.0, 1.0);
        let cap_clip = state.primary_selected_clip().unwrap();
        assert_eq!(cap_clip.track_id, caption_track_id);
        assert_eq!(cap_clip.kind, anakot_core::TrackKind::Caption);
        assert_eq!(cap_clip.strip_type, Some(anakot_core::StripType::Text));
        let hidden_toast = state.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
        assert!(
            hidden_toast.to_ascii_lowercase().contains("hidden"),
            "adding to a hidden track must warn in toast, got `{hidden_toast}`"
        );
    }

    #[test]
    fn slice_c_effect_quick_add_eligibility_chooser_append_and_reveal() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.layout_cfg.timeline_height = 340.0;

        // 1. Ineligible: no selection on track-v2 -> explains why & mutates nothing.
        state.select_single_clip(None);
        let snap0 = state.manifest.clone();
        assert!(!quick_add::trigger_effect_quick_add(&mut state, "track-v2"));
        assert!(!state.show_add_modifier_menu);
        assert_eq!(state.manifest, snap0);
        assert!(state
            .toast
            .as_ref()
            .map(|(m, _)| m.as_str())
            .unwrap_or("")
            .contains("Select"));

        // 2. Ineligible: Text clip selected on its own track -> refuses & mutates nothing.
        state.playhead_sec = 9.0;
        let txt_id = quick_add::add_text_layer(&mut state, "track-v2").unwrap();
        let txt_track = state
            .manifest
            .clips
            .iter()
            .find(|c| c.id == txt_id)
            .unwrap()
            .track_id
            .clone();
        let snap_txt = state.manifest.clone();
        assert!(!quick_add::trigger_effect_quick_add(&mut state, &txt_track));
        assert!(!state.show_add_modifier_menu);
        assert_eq!(state.manifest, snap_txt);
        assert!(state
            .toast
            .as_ref()
            .map(|(m, _)| m.as_str())
            .unwrap_or("")
            .contains("Text"));

        // 3. Ineligible: Shape clip selected on its own track -> refuses & mutates nothing.
        state.playhead_sec = 14.0;
        let shp_id = quick_add::add_shape_layer(&mut state, "track-v2").unwrap();
        let shp_track = state
            .manifest
            .clips
            .iter()
            .find(|c| c.id == shp_id)
            .unwrap()
            .track_id
            .clone();
        let snap_shp = state.manifest.clone();
        assert!(!quick_add::trigger_effect_quick_add(&mut state, &shp_track));
        assert!(!state.show_add_modifier_menu);
        assert_eq!(state.manifest, snap_shp);
        assert!(state
            .toast
            .as_ref()
            .map(|(m, _)| m.as_str())
            .unwrap_or("")
            .contains("Shape"));

        // 4. Ineligible: selected clip is on a DIFFERENT track than clicked row.
        state.select_single_clip(Some("clip-scene-1".into()));
        let other_video_track = state
            .manifest
            .tracks
            .iter()
            .find(|t| t.kind == anakot_core::TrackKind::Video && t.id != "track-v2")
            .unwrap()
            .id
            .clone();
        assert!(!quick_add::trigger_effect_quick_add(&mut state, &other_video_track));
        assert!(!state.show_add_modifier_menu);

        // 5. Eligible: primary selected Motion clip on track-v2, even when modifiers were collapsed
        //    and Info tab was active -> opens searchable chooser, appends 1 modifier, keeps selection,
        //    switches to Visual tab, expands modifiers, and reveals/scrolls to the new effect card.
        state.clip_tab = state::InspectorClipTab::Info;
        state.modifiers_collapsed = true;
        state.inspector_scroll_y = 0.0;
        // Seed a few modifiers first so the newly appended card starts below the viewport fold.
        for key in ["color_correction", "color_grading", "pixelate"] {
            let _ = state.append_visual_modifier_and_reveal("clip-scene-1", key);
        }
        state.pending_effect_reveal = None;
        state.clip_tab = state::InspectorClipTab::Info;
        state.modifiers_collapsed = true;
        state.inspector_scroll_y = 0.0;

        let clips_before = state.manifest.clips.len();
        let mods_before = state.primary_selected_clip().unwrap().visual_modifiers.len();
        assert!(quick_add::trigger_effect_quick_add(&mut state, "track-v2"));
        assert!(state.show_add_modifier_menu);
        assert_eq!(state.manifest.clips.len(), clips_before);

        // Render popover frame -> search box focuses and clicking an item appends 1 modifier + reveals.
        let mut pop_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut pop_in, 1440.0, 900.0, 1.0);
        assert_eq!(pop_in.focused_field.as_deref(), Some("popover:add_mod_search"));
        let item_r = renderer
            .hits
            .rect_of("popover:add_mod_item:vignette")
            .expect("searchable chooser must list visual modifiers");
        let mut pick = InputState::new();
        pick.mouse_pos = [item_r.x + 12.0, item_r.y + 10.0];
        pick.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut pick, 1440.0, 900.0, 1.0);

        assert!(!state.show_add_modifier_menu);
        assert_eq!(state.manifest.clips.len(), clips_before);
        assert_eq!(state.primary_selected_clip().unwrap().id, "clip-scene-1");
        assert_eq!(
            state.primary_selected_clip().unwrap().visual_modifiers.len(),
            mods_before + 1
        );
        assert_eq!(state.clip_tab, state::InspectorClipTab::Effect);
        assert!(!state.modifiers_collapsed);
        // Layout may consume `pending_effect_reveal` on the same frame or the next frame;
        // render one extra settle frame if still pending, then verify scroll revealed the card.
        if state.pending_effect_reveal.is_some() {
            let mut reveal_in = InputState::new();
            renderer.render_frame(&ctx, &target.view, &mut state, &mut reveal_in, 1440.0, 900.0, 1.0);
        }
        assert!(state.pending_effect_reveal.is_none());
        assert!(
            state.inspector_scroll_y > 0.0,
            "revealing the appended effect card below the fold must scroll inspector down"
        );

        // Single undo removes the appended modifier.
        state.undo();
        assert_eq!(
            state.primary_selected_clip().unwrap().visual_modifiers.len(),
            mods_before
        );
    }

    #[test]
    fn slice_c_image_quick_add_capture_cancel_failure_revalidate_and_dedup() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.project_root = Some(tmp.path().to_path_buf());
        state.select_single_clip(Some("clip-scene-1".into()));
        state.clip_tab = state::InspectorClipTab::Info;

        // 1. Failure path (missing image file): zero history entries, selection & panel unchanged.
        let snap_before_fail = state.manifest.clone();
        let bin_before_fail = state.media_bin.len();
        let failed = quick_add::add_image_layer_from_path_at(
            &mut state,
            "track-v2",
            1.5,
            &tmp.path().join("does-not-exist.png"),
        );
        assert!(failed.is_none());
        assert_eq!(state.manifest, snap_before_fail);
        assert_eq!(state.media_bin.len(), bin_before_fail);
        assert_eq!(state.primary_selected_clip().unwrap().id, "clip-scene-1");
        assert_eq!(state.clip_tab, state::InspectorClipTab::Info);

        // 2. Async import failure path via `add_image_layer_async` + `poll_background_events`:
        //    zero history entries, zero clips added, selection & panel unchanged.
        state.add_image_layer_async(
            "track-v2".into(),
            1.25,
            tmp.path().join("also-missing.png"),
        );
        for _ in 0..50 {
            state.poll_background_events();
            if !state.media_importing {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(!state.media_importing);
        assert_eq!(state.manifest, snap_before_fail);
        assert_eq!(state.media_bin.len(), bin_before_fail);
        assert_eq!(state.primary_selected_clip().unwrap().id, "clip-scene-1");
        assert_eq!(state.clip_tab, state::InspectorClipTab::Info);

        // Write a real 16x16 PNG fixture for valid import tests.
        let png_path = tmp.path().join("overlay_badge.png");
        let rgba = vec![240u8; 16 * 16 * 4];
        renderer::write_rgba8_png(&png_path, 16, 16, &rgba).unwrap();

        // 3. Revalidate lock on completion: track locked after click -> zero mutation.
        let mut lock_m = state.manifest.clone();
        lock_m
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .locked = true;
        state.commit_manifest(lock_m);
        let locked_snap = state.manifest.clone();
        assert!(
            quick_add::add_image_layer_from_path_at(&mut state, "track-v2", 1.25, &png_path)
                .is_none()
        );
        assert_eq!(state.manifest, locked_snap);
        // Unlock track-v2 again.
        let mut unlock_m = state.manifest.clone();
        unlock_m
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .locked = false;
        state.commit_manifest(unlock_m);

        // 4. Valid import with playhead moved AFTER capture: places at captured playhead (1.25s),
        //    elevates above active base visual on V2, adds asset to media bin ONCE, selects Image,
        //    opens Visual tab at top, and commits 1 undo entry.
        let captured_playhead = 1.25;
        state.playhead_sec = 9.5; // user scrubbed elsewhere before dialog completed
        state.inspector_scroll_y = 220.0;
        let clips_before = state.manifest.clips.len();
        let bin_before = state.media_bin.len();
        let img_id = quick_add::add_image_layer_from_path_at(
            &mut state,
            "track-v2",
            captured_playhead,
            &png_path,
        )
        .expect("valid PNG import should succeed");
        assert_eq!(state.manifest.clips.len(), clips_before + 1);
        assert_eq!(state.media_bin.len(), bin_before + 1);
        let img_clip = state.primary_selected_clip().unwrap().clone();
        assert_eq!(img_clip.id, img_id);
        assert_eq!(img_clip.strip_type, Some(anakot_core::StripType::Image));
        assert!((img_clip.timeline_start - captured_playhead).abs() < 1e-6);
        assert!((img_clip.duration - 5.0).abs() < 1e-6);
        assert!(img_clip.intro_transition.is_none() && img_clip.outro_transition.is_none());
        assert_ne!(img_clip.track_id, "track-v2");
        assert_eq!(state.clip_tab, state::InspectorClipTab::Effect);
        assert!((state.inspector_scroll_y - 0.0).abs() < 1e-3);
        assert!(state.pending_inspector_scroll_top);

        // Completing a second image layer for the same project asset deduplicates the media bin entry.
        let bin_after_first = state.media_bin.len();
        let existing_rel = img_clip.source_path.clone().unwrap();
        let existing_meta = anakot_core::MediaMetadata {
            asset_path: tmp.path().join(&existing_rel).to_string_lossy().into_owned(),
            file_name: img_clip.name.clone(),
            relative_path: existing_rel.clone(),
            kind: anakot_core::TrackKind::Video,
            duration: 4.0,
            width: Some(16),
            height: Some(16),
            fps: None,
            video_codec: None,
            audio_codec: None,
            has_audio: false,
            has_video: true,
            waveform_peaks: None,
        };
        let img_id_2 = quick_add::complete_image_layer_import(&mut state, "track-v2", 6.0, existing_meta)
            .expect("second placement of same image asset should still add a new clip");
        assert_ne!(img_id_2, img_id);
        assert_eq!(
            state.media_bin.len(),
            bin_after_first,
            "same image asset must be added to media bin only once"
        );

        // Undo removes second image clip cleanly in 1 step.
        state.undo();
        assert!(!state.manifest.clips.iter().any(|c| c.id == img_id_2));
        assert!(state.manifest.clips.iter().any(|c| c.id == img_id));
    }

    #[test]
    fn slice_c_contextual_properties_text_live_draft_shape_controls_and_drag_coalescing() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);

        // 1. Add Text layer -> Contextual Text panel (NO tabs, NO Apply button, content focused).
        state.playhead_sec = 9.0;
        let txt1_id = quick_add::add_text_layer(&mut state, "track-v2").unwrap();
        // Attach a legacy visual modifier on the Text clip to confirm the panel hides it yet preserves data.
        let mut with_legacy_mod = state.manifest.clone();
        let legacy_mod_id = anakot_core::add_visual_modifier(
            &mut with_legacy_mod,
            &txt1_id,
            anakot_core::VisualModifierEffect::from_catalog_key("color_correction").unwrap(),
        )
        .unwrap();
        state.commit_manifest(with_legacy_mod);
        state.pending_text_focus_clip_id = Some(txt1_id.clone());

        let mut focus_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut focus_in, 1440.0, 900.0, 1.0);
        assert_eq!(
            focus_in.focused_field.as_deref(),
            Some("inspector:text_content_edit"),
            "new Text clip must focus content field"
        );
        assert!(
            renderer.hits.rect_of("inspector:clip_tab:0").is_none(),
            "Text contextual panel must have NO Visual/Playback/Info tabs"
        );
        assert!(
            renderer.hits.rect_of("inspector:add_visual_modifier").is_none(),
            "inert Text modifier stack must be hidden"
        );
        assert!(renderer.hits.rect_of("inspector:prop_text_toggle").is_some());

        // 2. Live typing -> Escape reverts with 0 undo entries.
        let orig_text = state
            .manifest
            .clips
            .iter()
            .find(|c| c.id == txt1_id)
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .text
            .clone();
        let mut type_in = InputState::new();
        type_in.focus("inspector:text_content_edit");
        type_in.keys_pressed.push(anakot_ui::KeyAction::Character("A".into()));
        type_in.keys_pressed.push(anakot_ui::KeyAction::Character("B".into()));
        renderer.render_frame(&ctx, &target.view, &mut state, &mut type_in, 1440.0, 900.0, 1.0);
        assert_eq!(
            state.manifest.clips.iter().find(|c| c.id == txt1_id).unwrap().text.as_ref().unwrap().text,
            "AB",
            "typing updates Text clip live without Apply button"
        );
        let mut esc_in = InputState::new();
        esc_in.focus("inspector:text_content_edit");
        esc_in.keys_pressed.push(anakot_ui::KeyAction::Escape);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut esc_in, 1440.0, 900.0, 1.0);
        assert_eq!(
            state.manifest.clips.iter().find(|c| c.id == txt1_id).unwrap().text.as_ref().unwrap().text,
            orig_text,
            "Escape must revert live draft"
        );

        // 3. Multi-character live typing + Enter commits ONE undo entry.
        state.clip_text_edit.set_text("");
        for ch in ["H", "e", "l", "l", "o"] {
            let mut k = InputState::new();
            k.focus("inspector:text_content_edit");
            k.keys_pressed.push(anakot_ui::KeyAction::Character(ch.into()));
            renderer.render_frame(&ctx, &target.view, &mut state, &mut k, 1440.0, 900.0, 1.0);
        }
        let mut enter_in = InputState::new();
        enter_in.focus("inspector:text_content_edit");
        enter_in.keys_pressed.push(anakot_ui::KeyAction::Enter);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut enter_in, 1440.0, 900.0, 1.0);
        assert_eq!(
            state.manifest.clips.iter().find(|c| c.id == txt1_id).unwrap().text.as_ref().unwrap().text,
            "Hello"
        );
        state.undo();
        assert_eq!(
            state.manifest.clips.iter().find(|c| c.id == txt1_id).unwrap().text.as_ref().unwrap().text,
            orig_text,
            "single undo must revert entire coalesced text edit"
        );
        state.redo();
        assert_eq!(
            state.manifest.clips.iter().find(|c| c.id == txt1_id).unwrap().text.as_ref().unwrap().text,
            "Hello"
        );

        // 4. Selection switch syncs draft and never leaks previous clip's draft; legacy modifier preserved!
        state.playhead_sec = 14.0;
        let txt2_id = quick_add::add_text_layer(&mut state, "track-v2").unwrap();
        state.update_text_draft_live(&txt2_id, "Second Clip Draft".into());
        state.clip_text_edit.set_text("Second Clip Draft");
        state.select_single_clip(Some(txt1_id.clone()));
        assert_eq!(state.clip_text_edit.text, "Hello");
        assert_eq!(
            state.manifest.clips.iter().find(|c| c.id == txt2_id).unwrap().text.as_ref().unwrap().text,
            "Second Clip Draft"
        );
        let txt1 = state.manifest.clips.iter().find(|c| c.id == txt1_id).unwrap();
        assert!(
            txt1.visual_modifiers.iter().any(|m| m.id == legacy_mod_id),
            "existing modifier data on Text clip must be preserved when hidden"
        );

        // 5. Shape contextual panel: NO tabs, upgraded 11-kind Shrimply selector,
        //    Corner Radius shown for Rect & hidden when switching to Ellipse (index 1).
        state.playhead_sec = 19.0;
        let shp_id = quick_add::add_shape_layer(&mut state, "track-v2").unwrap();
        let mut shp_warm = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut shp_warm, 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:clip_tab:0").is_none());
        assert!(renderer.hits.rect_of("inspector:transitions_toggle").is_none());
        assert!(renderer.hits.rect_of("inspector:add_visual_modifier").is_none());
        assert!(renderer.hits.rect_of("inspector:prop_shape_toggle").is_some());
        for idx in 0..11 {
            assert!(
                renderer.hits.rect_of(&format!("inspector:shape_kind:{idx}")).is_some(),
                "expected 11-kind shape button {idx}"
            );
        }
        assert!(renderer.hits.rect_of("inspector:shape_corner_radius").is_some());

        // Switching shape kind to Ellipse (index 1) hides Corner Radius and shows Ellipse params.
        let ell_btn = renderer.hits.rect_of("inspector:shape_kind:1").unwrap();
        let mut click_ell = InputState::new();
        click_ell.mouse_pos = [ell_btn.x + 8.0, ell_btn.y + 8.0];
        click_ell.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_ell, 1440.0, 900.0, 1.0);
        let mut after_ell = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut after_ell, 1440.0, 900.0, 1.0);
        assert_eq!(
            state.manifest.clips.iter().find(|c| c.id == shp_id).unwrap().shape.as_ref().unwrap().kind,
            anakot_core::ShapeKind::Ellipse
        );
        assert!(
            renderer.hits.rect_of("inspector:shape_corner_radius").is_none(),
            "Corner Radius must be hidden for Ellipse"
        );
        assert!(
            renderer.hits.rect_of("inspector:shape_ellipse_inner").is_some(),
            "Ellipse inner radius control must show for Ellipse"
        );
    }

    #[test]
    fn slice_c_ui_snapshots_at_210_316_420_widths_and_stage_shape() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);

        let tmp = tempfile::tempdir().unwrap();
        let out_dir = std::env::var("ANAKOT_SLICE_C_SNAPSHOT_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| tmp.path().to_path_buf());
        std::fs::create_dir_all(&out_dir).unwrap();

        // 1. Contextual Text Inspector snapshots at 210px, 316px, and 420px.
        let mut text_state = EditorState::new_demo(false);
        text_state.playhead_sec = 9.0;
        let txt_id = quick_add::add_text_layer(&mut text_state, "track-v2").unwrap();
        text_state.update_text_draft_live(&txt_id, "Contextual Properties".into());
        text_state.clip_text_edit.set_text("Contextual Properties");
        text_state.commit_text_draft();
        text_state.prop_text_extras_expanded = true;

        for width in [210.0_f32, 316.0, 420.0] {
            text_state.layout_cfg.inspector_width = width;
            text_state.inspector_scroll_y = 0.0;
            let mut inp = InputState::new();
            renderer.render_frame(&ctx, &target.view, &mut text_state, &mut inp, 1440.0, 900.0, 1.0);
            let mut inp2 = InputState::new();
            renderer.render_frame(&ctx, &target.view, &mut text_state, &mut inp2, 1440.0, 900.0, 1.0);
            let rgba = ctx.readback_rgba8(&target).unwrap();
            let path = out_dir.join(format!("slice_c_text_inspector_{}px.png", width as u32));
            renderer::write_rgba8_png(&path, 1440, 900, &rgba).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.len() > 2000 && bytes[0..8] == [137, 80, 78, 71, 13, 10, 26, 10]);
        }

        // 2. Contextual Shape Inspector snapshots at 210px, 316px, and 420px with Shape rendered on stage.
        let mut shape_state = EditorState::new_demo(false);
        shape_state.playhead_sec = 9.0;
        let shp_id = quick_add::add_shape_layer(&mut shape_state, "track-v2").unwrap();
        let mut next = shape_state.manifest.clone();
        if let Some(c) = next.clips.iter_mut().find(|c| c.id == shp_id) {
            if let Some(s) = c.shape.as_mut() {
                s.fill = Some("#3584e4".into());
                s.stroke = Some(anakot_core::ShapeStroke::new("#f9e2af", 6.0));
                s.width = 560.0;
                s.height = 300.0;
                s.corner_radius = 28.0;
            }
        }
        shape_state.commit_manifest(next);

        for width in [210.0_f32, 316.0, 420.0] {
            shape_state.layout_cfg.inspector_width = width;
            shape_state.inspector_scroll_y = 0.0;
            let mut inp = InputState::new();
            renderer.render_frame(&ctx, &target.view, &mut shape_state, &mut inp, 1440.0, 900.0, 1.0);
            let mut inp2 = InputState::new();
            renderer.render_frame(&ctx, &target.view, &mut shape_state, &mut inp2, 1440.0, 900.0, 1.0);
            let rgba = ctx.readback_rgba8(&target).unwrap();
            let path = out_dir.join(format!("slice_c_shape_inspector_{}px.png", width as u32));
            renderer::write_rgba8_png(&path, 1440, 900, &rgba).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.len() > 2000 && bytes[0..8] == [137, 80, 78, 71, 13, 10, 26, 10]);
        }
    }

    #[test]
    fn phase1_default_edit_preset_hides_ai_and_persists_layout() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let prefs_path = tmp.path().join("ui.json");

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.ui_prefs_store_path = prefs_path.clone();
        state.persist_ui_prefs = true;

        // Default Edit workspace hides AI panel while keeping Inspector + Timeline open.
        let mut idle = InputState::new();
        let layout = renderer.render_frame(&ctx, &target.view, &mut state, &mut idle, 1440.0, 900.0, 1.0);
        assert_eq!(state.workspace_prefs.active_preset, anakot_ui::WorkspacePreset::Edit);
        assert!(layout.inspector.is_some());
        assert!(layout.timeline.is_some());
        assert!(layout.ai_panel.is_none());
        assert!(renderer.hits.rect_of("header:workspace_menu").is_some());

        // Clicking header AI toggle opens AI panel and persists it.
        let ai_btn = renderer.hits.rect_of("header:toggle_ai").unwrap();
        let mut click_ai = InputState::new();
        click_ai.mouse_pos = [ai_btn.x + ai_btn.w * 0.5, ai_btn.y + ai_btn.h * 0.5];
        click_ai.on_left_press();
        let _ = renderer.render_frame(&ctx, &target.view, &mut state, &mut click_ai, 1440.0, 900.0, 1.0);
        assert!(state.layout_cfg.show_ai_panel);

        // Customize AI width, toggle closed with Ctrl+3, reopen with Ctrl+3 -> remembers width.
        state.layout_cfg.ai_panel_width = 410.0;
        state.persist_workspace_preferences();

        let mut k = InputState::new();
        k.modifiers.ctrl = true;
        k.keys_pressed.push(anakot_ui::KeyAction::Character("3".into()));
        crate::app::dispatch_global_shortcuts(&mut state, &mut k);
        assert!(!state.layout_cfg.show_ai_panel);
        assert!((state.layout_cfg.ai_panel_width - 410.0).abs() < 0.1);

        let mut k2 = InputState::new();
        k2.modifiers.ctrl = true;
        k2.keys_pressed.push(anakot_ui::KeyAction::Character("3".into()));
        crate::app::dispatch_global_shortcuts(&mut state, &mut k2);
        assert!(state.layout_cfg.show_ai_panel);
        assert!((state.layout_cfg.ai_panel_width - 410.0).abs() < 0.1);

        // Reloading from disk recovers the saved AI width and visibility.
        let reloaded = crate::ui_preferences::load_workspace_preferences_from(&prefs_path);
        assert!(reloaded.edit.show_ai_panel);
        assert!((reloaded.edit.ai_panel_width - 410.0).abs() < 0.1);
    }

    #[test]
    fn phase1_workspace_menu_switches_presets_blocks_click_through_and_resets() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        let mut idle = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut idle, 1440.0, 900.0, 1.0);

        // Open Workspace menu
        let ws_btn = renderer.hits.rect_of("header:workspace_menu").unwrap();
        let mut open_click = InputState::new();
        open_click.mouse_pos = [ws_btn.x + ws_btn.w * 0.5, ws_btn.y + ws_btn.h * 0.5];
        open_click.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut open_click, 1440.0, 900.0, 1.0);
        assert!(state.show_workspace_menu);

        // Render menu to register popover hit targets
        let mut idle2 = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut idle2, 1440.0, 900.0, 1.0);
        let eff_row = renderer.hits.rect_of("header:workspace_menu:effects").unwrap();
        let play_r = renderer.hits.rect_of("transport:play_pause").unwrap();

        // Click outside (over transport play/pause) -> closes menu WITHOUT toggling playback!
        assert!(!state.is_playing);
        let mut outside = InputState::new();
        outside.mouse_pos = [play_r.x + play_r.w * 0.5, play_r.y + play_r.h * 0.5];
        outside.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut outside, 1440.0, 900.0, 1.0);
        assert!(!state.show_workspace_menu);
        assert!(!state.is_playing, "workspace popover must block click-through");

        // Reopen and switch to Effects preset
        state.show_workspace_menu = true;
        let mut click_eff = InputState::new();
        click_eff.mouse_pos = [eff_row.x + 20.0, eff_row.y + eff_row.h * 0.5];
        click_eff.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_eff, 1440.0, 900.0, 1.0);
        assert_eq!(state.workspace_prefs.active_preset, anakot_ui::WorkspacePreset::Effects);
        assert!(!state.show_workspace_menu);
        assert!((state.layout_cfg.inspector_width - 384.0).abs() < 0.1);

        // Customize Effects width, enter Preview, exit via Escape -> restores Effects custom width
        state.layout_cfg.inspector_width = 455.0;
        state.persist_workspace_preferences();
        state.select_workspace_preset(anakot_ui::WorkspacePreset::Preview);
        let preview_layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(preview_layout.inspector.is_none());
        assert!(preview_layout.ai_panel.is_none());
        assert!(preview_layout.timeline.is_none());

        let mut esc = InputState::new();
        esc.keys_pressed.push(anakot_ui::KeyAction::Escape);
        crate::app::dispatch_global_shortcuts(&mut state, &mut esc);
        assert_eq!(state.workspace_prefs.active_preset, anakot_ui::WorkspacePreset::Effects);
        assert!((state.layout_cfg.inspector_width - 455.0).abs() < 0.1);

        // Reset Layout via menu restores Effects defaults
        state.show_workspace_menu = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let reset_r = renderer.hits.rect_of("header:workspace_menu:reset").unwrap();
        let mut click_reset = InputState::new();
        click_reset.mouse_pos = [reset_r.x + 20.0, reset_r.y + reset_r.h * 0.5];
        click_reset.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_reset, 1440.0, 900.0, 1.0);
        assert!((state.layout_cfg.inspector_width - 384.0).abs() < 0.1);
    }

    #[test]
    fn phase1_splitter_cursor_drag_double_click_reset_and_reversible_collapse() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        let layout = renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let left_sp = layout.left_splitter.expect("left splitter");
        let tl_sp = layout.timeline_splitter.expect("timeline splitter");

        // Hovering splitters sets matching resize cursor
        let mut hov_left = InputState::new();
        hov_left.mouse_pos = [left_sp.x + left_sp.w * 0.5, left_sp.y + 100.0];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut hov_left, 1440.0, 900.0, 1.0);
        assert_eq!(state.cursor_kind, state::CursorKind::ColResize);

        let mut hov_tl = InputState::new();
        hov_tl.mouse_pos = [tl_sp.x + 200.0, tl_sp.y + tl_sp.h * 0.5];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut hov_tl, 1440.0, 900.0, 1.0);
        assert_eq!(state.cursor_kind, state::CursorKind::RowResize);

        // Drag left splitter wider by +120px
        let start_x = left_sp.x + left_sp.w * 0.5;
        let mut press = InputState::new();
        press.mouse_pos = [start_x, left_sp.y + 120.0];
        press.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut press, 1440.0, 900.0, 1.0);

        let mut drag = InputState::new();
        drag.mouse_pos = [start_x + 120.0, left_sp.y + 120.0];
        drag.mouse_down = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut drag, 1440.0, 900.0, 1.0);
        assert!((state.layout_cfg.inspector_width - 436.0).abs() < 1.5);

        let mut release = InputState::new();
        release.mouse_pos = [start_x + 120.0, left_sp.y + 120.0];
        release.on_left_release();
        let after_drag = renderer.render_frame(&ctx, &target.view, &mut state, &mut release, 1440.0, 900.0, 1.0);
        assert!(state.active_drag.is_none());

        // Double-click left splitter -> resets back to Edit default (316px)
        let sp2 = after_drag.left_splitter.unwrap();
        let mut dbl = InputState::new();
        dbl.mouse_pos = [sp2.x + sp2.w * 0.5, sp2.y + 120.0];
        dbl.double_clicked = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut dbl, 1440.0, 900.0, 1.0);
        assert!((state.layout_cfg.inspector_width - 316.0).abs() < 0.5);

        // Dragging below collapse threshold collapses Inspector while preserving open width
        let layout3 = renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let sp3 = layout3.left_splitter.unwrap();
        let mut p_col = InputState::new();
        p_col.mouse_pos = [sp3.x + sp3.w * 0.5, sp3.y + 120.0];
        p_col.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut p_col, 1440.0, 900.0, 1.0);

        let mut drag_col = InputState::new();
        drag_col.mouse_pos = [40.0, sp3.y + 120.0];
        drag_col.mouse_down = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut drag_col, 1440.0, 900.0, 1.0);
        assert!(!state.layout_cfg.show_inspector);
        assert!((state.layout_cfg.inspector_width - 316.0).abs() < 1.0);
    }

    #[test]
    fn phase1_responsive_header_and_presets_never_overlap_across_sizes() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let sizes = [
            (720u32, 480u32),
            (960, 600),
            (1280, 720),
            (1440, 900),
            (1920, 1080),
        ];
        for (w, h) in sizes {
            let target = ctx.create_offscreen_target(w, h);
            let mut renderer = StudioRenderer::new(&ctx, target.format);
            let mut state = EditorState::new_demo(false);
            state.select_workspace_preset(anakot_ui::WorkspacePreset::Ai);
            let saved_cfg = state.layout_cfg;

            let layout = renderer.render_frame(
                &ctx,
                &target.view,
                &mut state,
                &mut InputState::new(),
                w as f32,
                h as f32,
                1.0,
            );
            // Responsive hiding must NEVER overwrite saved preferences
            assert_eq!(state.layout_cfg, saved_cfg);
            if w == 720 {
                assert!(layout.ai_panel.is_none(), "AI must hide first at 720px");
                assert!(layout.inspector.is_some());
            } else {
                assert!(layout.ai_panel.is_some(), "AI should fit at {w}x{h}");
            }

            // Header controls must never overlap
            let tl_btn = renderer.hits.rect_of("header:toggle_timeline").unwrap();
            let ai_btn = renderer.hits.rect_of("header:toggle_ai").unwrap();
            let title_r = renderer.hits.rect_of("header:title").unwrap();
            let ws_r = renderer.hits.rect_of("header:workspace_menu").unwrap();
            let exp_r = renderer.hits.rect_of("header:export").unwrap();
            assert!(tl_btn.x + tl_btn.w <= ai_btn.x + 1.0, "timeline toggle overlaps AI toggle at {w}x{h}");
            assert!(ai_btn.x + ai_btn.w <= title_r.x + 1.0, "left toggles overlap title at {w}x{h}");
            assert!(title_r.x + title_r.w <= ws_r.x + 1.0, "title overlaps workspace menu at {w}x{h}");
            assert!(ws_r.x + ws_r.w <= exp_r.x + 1.0, "workspace menu overlaps export at {w}x{h}");
        }
    }

    #[test]
    fn phase2_hub_filters_search_demo_row_and_empty_state() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let proj_a = tmp.path().join("Documentary Cut");
        let proj_b = tmp.path().join("Reel Promo");
        anakot_project::create_project(&proj_a, "Documentary Cut").unwrap();
        anakot_project::create_project(&proj_b, "Reel Promo").unwrap();

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.welcome_active = true;
        state.hub.catalog.register_and_touch(&proj_a, "Documentary Cut");
        state.hub.catalog.register_and_touch(&proj_b, "Reel Promo");

        // All view shows both local projects plus Demo Project row.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("hub:nav:all").is_some());
        assert!(renderer.hits.rect_of("hub:nav:local").is_some());
        assert!(renderer.hits.rect_of("hub:demo_project").is_some());
        assert!(renderer.hits.rect_of("welcome:recent:0").is_some());
        assert!(renderer.hits.rect_of("welcome:recent:1").is_some());

        // Switching to Local hides Demo Project.
        let local_nav = renderer.hits.rect_of("hub:nav:local").unwrap();
        let mut click_local = InputState::new();
        click_local.mouse_pos = [local_nav.x + 20.0, local_nav.y + 16.0];
        click_local.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_local, 1440.0, 900.0, 1.0);
        assert_eq!(state.hub.filter, state::HubFilter::Local);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("hub:demo_project").is_none());

        // Search filters case-insensitively by name/path.
        state.hub.search_edit.set_text("documentary");
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("welcome:recent:0").is_some());
        assert!(renderer.hits.rect_of("welcome:recent:1").is_none());

        // Empty state shows New Project & Open Project Folder actions.
        state.hub.search_edit.set_text("no-such-project-xyz");
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("hub:empty:new").is_some());
        assert!(renderer.hits.rect_of("hub:empty:open").is_some());

        // Clicking Demo Project from All view enters Studio in Demo mode.
        state.hub.search_edit.set_text("");
        state.hub.filter = state::HubFilter::All;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let demo_r = renderer.hits.rect_of("hub:demo_project").unwrap();
        let mut click_demo = InputState::new();
        click_demo.mouse_pos = [demo_r.x + 30.0, demo_r.y + 20.0];
        click_demo.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_demo, 1440.0, 900.0, 1.0);
        assert!(!state.welcome_active);
        assert_eq!(state.save_status, state::ProjectSaveStatus::Demo);
    }

    #[test]
    fn phase2_hub_new_project_modal_custom_resolution_fps_and_open_path_fallback() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let projects_root = tmp.path().join("Projects");

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.welcome_active = true;
        state.open_new_project_modal();
        state.hub.new_modal.name_edit.set_text("Vertical Short");
        state
            .hub
            .new_modal
            .location_edit
            .set_text(projects_root.to_string_lossy().into_owned());

        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        // Select Vertical 9:16 (index 1) and 60 fps (index 2)
        let res1 = renderer.hits.rect_of("hub:new_modal:res:1").unwrap();
        let mut click_res = InputState::new();
        click_res.mouse_pos = [res1.x + res1.w * 0.5, res1.y + res1.h * 0.5];
        click_res.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_res, 1440.0, 900.0, 1.0);
        assert_eq!(state.hub.new_modal.resolution_idx, 1);

        let fps2 = renderer.hits.rect_of("hub:new_modal:fps:2").unwrap();
        let mut click_fps = InputState::new();
        click_fps.mouse_pos = [fps2.x + fps2.w * 0.5, fps2.y + fps2.h * 0.5];
        click_fps.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_fps, 1440.0, 900.0, 1.0);
        assert_eq!(state.hub.new_modal.fps_idx, 2);

        let create_r = renderer.hits.rect_of("hub:new_modal:create").unwrap();
        let mut click_create = InputState::new();
        click_create.mouse_pos = [create_r.x + create_r.w * 0.5, create_r.y + create_r.h * 0.5];
        click_create.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_create, 1440.0, 900.0, 1.0);

        assert!(!state.welcome_active);
        assert_eq!(state.manifest.name, "Vertical Short");
        assert_eq!(state.manifest.width, 1080);
        assert_eq!(state.manifest.height, 1920);
        assert!((state.manifest.fps - 60.0).abs() < 0.01);
        let created_root = state.project_root.clone().unwrap();

        // Returning to Hub saves project & releases watcher, then Open by Path reopens it.
        state.go_to_welcome();
        assert!(state.welcome_active);
        state.open_hub_path_modal();
        state
            .hub
            .open_path_edit
            .set_text(created_root.to_string_lossy().into_owned());
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let open_r = renderer.hits.rect_of("hub:open_modal:open").unwrap();
        let mut click_open = InputState::new();
        click_open.mouse_pos = [open_r.x + open_r.w * 0.5, open_r.y + open_r.h * 0.5];
        click_open.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_open, 1440.0, 900.0, 1.0);
        assert!(!state.welcome_active);
        assert_eq!(state.manifest.name, "Vertical Short");
    }

    #[test]
    fn phase2_hub_overflow_menu_rename_remove_and_missing_folder() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let cfg_dir = tmp.path().join("cfg");
        let old_cfg = std::env::var_os("ANAKOT_CONFIG_DIR");
        std::env::set_var("ANAKOT_CONFIG_DIR", &cfg_dir);

        let proj = tmp.path().join("Safe Folder");
        anakot_project::create_project(&proj, "Safe Folder").unwrap();

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.welcome_active = true;
        let entry = state.hub.catalog.register_and_touch(&proj, "Safe Folder");
        state.save_hub_catalog();

        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let menu_r = renderer.hits.rect_of("hub:row_menu:0").unwrap();
        let mut click_menu = InputState::new();
        click_menu.mouse_pos = [menu_r.x + menu_r.w * 0.5, menu_r.y + menu_r.h * 0.5];
        click_menu.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_menu, 1440.0, 900.0, 1.0);
        assert_eq!(state.hub.overflow_entry_id.as_deref(), Some(entry.id.as_str()));

        // Render overflow popover and click Rename
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("hub:overflow:open").is_some());
        assert!(renderer.hits.rect_of("hub:overflow:reveal").is_some());
        let rename_r = renderer.hits.rect_of("hub:overflow:rename").unwrap();
        let mut click_rename = InputState::new();
        click_rename.mouse_pos = [rename_r.x + 20.0, rename_r.y + 14.0];
        click_rename.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_rename, 1440.0, 900.0, 1.0);
        assert_eq!(state.hub.renaming_entry_id.as_deref(), Some(entry.id.as_str()));

        state.rename_hub_entry(&entry.id, "Director Cut").unwrap();
        assert_eq!(state.hub.catalog.find_by_id(&entry.id).unwrap().name, "Director Cut");
        assert!(proj.join("project.json").is_file(), "rename must not move/delete folder");

        // Re-open overflow and click Remove from List -> removes entry without deleting disk files
        state.hub.overflow_entry_id = Some(entry.id.clone());
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let remove_r = renderer.hits.rect_of("hub:overflow:remove").unwrap();
        let mut click_remove = InputState::new();
        click_remove.mouse_pos = [remove_r.x + 20.0, remove_r.y + 14.0];
        click_remove.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_remove, 1440.0, 900.0, 1.0);
        assert!(state.hub.catalog.entries.is_empty());
        assert!(proj.join("project.json").is_file(), "Remove from List must NEVER delete files");

        match old_cfg {
            Some(v) => std::env::set_var("ANAKOT_CONFIG_DIR", v),
            None => std::env::remove_var("ANAKOT_CONFIG_DIR"),
        }
    }

    #[test]
    fn phase3_left_dock_single_clean_tab_strip_and_effect_source_tabs() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);

        // Idle left dock shows one clean tab strip (no stacked dock:mode bar).
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("dock:mode:0").is_none());
        assert!(renderer.hits.rect_of("inspector:idle_tab:3").is_some());

        // Selecting a clip shows clean `Effect | Source` tabs only (no 3rd competing tab!).
        state.select_single_clip(Some("clip-scene-1".into()));
        assert_eq!(state.clip_tab, state::InspectorClipTab::Effect);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:clip_tab:0").is_some());
        assert!(renderer.hits.rect_of("inspector:clip_tab:1").is_some());
        assert!(renderer.hits.rect_of("inspector:clip_tab:2").is_none());

        // Switching to Media idle tab after deselect exposes search + `+` add menu.
        state.select_single_clip(None);
        state.idle_tab = state::InspectorIdleTab::MediaBin;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:media_search").is_some());
        assert!(renderer.hits.rect_of("inspector:media_add_btn").is_some());
        assert!(
            renderer.hits.rect_of("inspector:tts_script").is_none(),
            "TTS must be removed from Media/Sequence tab"
        );
    }

    #[test]
    fn phase3_effect_source_sections_order_resets_and_audio_inspector() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);

        // Video clip: verify Playback -> Stabilization -> Compositing -> Transform -> Motion blur order
        state.select_single_clip(Some("clip-scene-1".into()));
        let mut next = state.manifest.clone();
        if let Some(c) = next.clips.iter_mut().find(|c| c.id == "clip-scene-1") {
            c.fade_in = Some(0.5);
            c.transform.x = 120.0;
            c.transform.opacity = 0.6;
        }
        state.commit_manifest(next);

        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let pb_r = renderer.hits.rect_of("inspector:playback_toggle").expect("Playback section");
        let st_r = renderer.hits.rect_of("inspector:stabilization_toggle").expect("Stabilization section");
        let co_r = renderer.hits.rect_of("inspector:compositing_toggle").expect("Compositing section");
        let tr_r = renderer.hits.rect_of("inspector:transform_toggle").expect("Transform section");
        let mb_r = renderer.hits.rect_of("inspector:motion_blur_toggle").expect("Motion blur section");
        assert!(pb_r.y < st_r.y, "Playback must precede Stabilization");
        assert!(st_r.y < co_r.y, "Stabilization must precede Compositing");
        assert!(co_r.y < tr_r.y, "Compositing must precede Transform");
        assert!(tr_r.y < mb_r.y, "Transform must precede Motion blur");

        // Reset Playback affects ONLY Playback (Transform & Compositing stay untouched!)
        let reset_pb = renderer.hits.rect_of("inspector:reset_playback").unwrap();
        let mut click_rpb = InputState::new();
        click_rpb.mouse_pos = [reset_pb.x + 10.0, reset_pb.y + 10.0];
        click_rpb.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_rpb, 1440.0, 900.0, 1.0);
        let c = state.primary_selected_clip().unwrap();
        assert!((c.fade_in.unwrap_or(0.0)).abs() < 1e-4, "Playback fade_in reset");
        assert!((c.transform.x - 120.0).abs() < 1e-4, "Transform must not be touched by Playback reset");
        assert!((c.transform.opacity - 0.6).abs() < 1e-4, "Compositing must not be touched by Playback reset");

        // Source tab exposes Replace/Relink Source and Clip Metadata
        state.clip_tab = state::InspectorClipTab::Source;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:relink_source").is_some());
        assert!(renderer.hits.rect_of("inspector:clip_name").is_some());

        // Audio clip: verify Playback -> Audio Mix -> Audio Effects and isolated Audio Mix reset
        let audio_id = state
            .manifest
            .clips
            .iter()
            .find(|c| c.kind == anakot_core::TrackKind::Audio)
            .unwrap()
            .id
            .clone();
        state.select_single_clip(Some(audio_id.clone()));
        let mut next_a = state.manifest.clone();
        if let Some(ac) = next_a.clips.iter_mut().find(|c| c.id == audio_id) {
            ac.fade_in = Some(0.4);
            ac.volume = 0.5;
            ac.pan = Some(-0.5);
        }
        state.commit_manifest(next_a);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let apb = renderer.hits.rect_of("inspector:playback_toggle").expect("Audio Playback section");
        let amix = renderer.hits.rect_of("inspector:audio_mix_toggle").expect("Audio Mix section");
        assert!(apb.y < amix.y, "Playback must precede Audio Mix");

        let reset_mix = renderer.hits.rect_of("inspector:reset_audio_mix").unwrap();
        let mut click_rmix = InputState::new();
        click_rmix.mouse_pos = [reset_mix.x + 10.0, reset_mix.y + 10.0];
        click_rmix.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_rmix, 1440.0, 900.0, 1.0);
        let ac = state.primary_selected_clip().unwrap();
        assert!((ac.volume - 1.0).abs() < 1e-4, "Audio Mix volume reset");
        assert!((ac.pan.unwrap_or(0.0)).abs() < 1e-4, "Audio Mix pan reset");
        assert!((ac.fade_in.unwrap_or(0.0) - 0.4).abs() < 1e-4, "Playback fade_in preserved");
    }

    #[test]
    fn phase3_media_search_and_keyboard_modifier_selection() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);

        // 1. Media search filters visible rows live
        state.idle_tab = state::InspectorIdleTab::MediaBin;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:bin:0").is_some());
        state.media_search_edit.set_text("definitely-nonexistent-media-xyz");
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:bin:0").is_none());
        assert!(renderer.hits.rect_of("inspector:media_search_clear").is_some());

        // 2. Add Modifier popover supports slug search + ArrowDown + Enter keyboard selection
        state.select_single_clip(Some("clip-scene-1".into()));
        state.show_add_modifier_menu = true;
        state.add_modifier_is_audio = false;
        state.modifier_search_edit.set_text("vignette");
        state.modifier_popover_selected_idx = 0;

        let mut kb = InputState::new();
        kb.focus("popover:add_mod_search");
        kb.keys_pressed.push(anakot_ui::KeyAction::Enter);
        let mods_before = state.primary_selected_clip().unwrap().visual_modifiers.len();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut kb, 1440.0, 900.0, 1.0);
        assert!(!state.show_add_modifier_menu, "Enter must pick modifier and close popover");
        assert_eq!(
            state.primary_selected_clip().unwrap().visual_modifiers.len(),
            mods_before + 1
        );
    }

    #[test]
    fn phase4_track_add_menu_context_actions_toggle_escape_and_outside_click() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);

        // 1. Clicking Video track `+` opens popover with Import Media, Text, Shape, Paint
        let v_add = renderer.hits.rect_of("track:add:track-v2").unwrap();
        let mut click_v = InputState::new();
        click_v.mouse_pos = [v_add.x + v_add.w * 0.5, v_add.y + v_add.h * 0.5];
        click_v.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_v, 1440.0, 900.0, 1.0);
        assert!(state.track_add_menu.is_some());

        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("timeline:add_menu:import_media").is_some());
        assert!(renderer.hits.rect_of("timeline:add_menu:text").is_some());
        assert!(renderer.hits.rect_of("timeline:add_menu:shape").is_some());
        assert!(renderer.hits.rect_of("timeline:add_menu:paint").is_some());
        assert!(renderer.hits.rect_of("timeline:add_menu:import_audio").is_none());
        assert!(renderer.hits.rect_of("timeline:add_menu:voiceover").is_none());

        // 2. Second click on the same `+` button toggles the menu closed!
        let mut click_v2 = InputState::new();
        click_v2.mouse_pos = [v_add.x + v_add.w * 0.5, v_add.y + v_add.h * 0.5];
        click_v2.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_v2, 1440.0, 900.0, 1.0);
        assert!(state.track_add_menu.is_none(), "second click on + must toggle menu closed");

        // 3. Audio track `+` shows Import Audio + Voiceover/TTS only, and Escape closes it.
        let a_add = renderer.hits.rect_of("track:add:track-a1").unwrap();
        let mut click_a = InputState::new();
        click_a.mouse_pos = [a_add.x + a_add.w * 0.5, a_add.y + a_add.h * 0.5];
        click_a.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_a, 1440.0, 900.0, 1.0);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("timeline:add_menu:import_audio").is_some());
        assert!(renderer.hits.rect_of("timeline:add_menu:voiceover").is_some());
        assert!(renderer.hits.rect_of("timeline:add_menu:text").is_none());

        let mut esc = InputState::new();
        esc.keys_pressed.push(anakot_ui::KeyAction::Escape);
        crate::app::dispatch_global_shortcuts(&mut state, &mut esc);
        assert!(state.track_add_menu.is_none(), "Escape must close track add menu");

        // 4. Outside click closes popover WITHOUT clicking through to transport play/pause.
        state.track_add_menu = Some(state::TrackAddMenuState {
            track_id: "track-v2".into(),
            anchor: v_add,
        });
        let play_r = renderer.hits.rect_of("transport:play_pause").unwrap();
        let mut outside = InputState::new();
        outside.mouse_pos = [play_r.x + play_r.w * 0.5, play_r.y + play_r.h * 0.5];
        outside.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut outside, 1440.0, 900.0, 1.0);
        assert!(state.track_add_menu.is_none());
        assert!(!state.is_playing, "track add popover must block click-through");
    }

    #[test]
    fn phase4_insert_text_media_voiceover_locked_track_guard_and_single_undo() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let proj_root = tmp.path().join("Phase4Proj");
        anakot_project::create_project(&proj_root, "Phase4Proj").unwrap();

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::open_folder(&proj_root, false).unwrap();
        state.playhead_sec = 2.0;

        // 1. Insert Text via Video track `+` menu -> creates 1 clip at playhead, persists, 1 undo.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let v_add = renderer.hits.rect_of("track:add:track-v2").unwrap();
        state.track_add_menu = Some(state::TrackAddMenuState {
            track_id: "track-v2".into(),
            anchor: v_add,
        });
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let txt_row = renderer.hits.rect_of("timeline:add_menu:text").unwrap();
        let mut click_txt = InputState::new();
        click_txt.mouse_pos = [txt_row.x + 20.0, txt_row.y + 12.0];
        click_txt.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_txt, 1440.0, 900.0, 1.0);
        assert_eq!(state.manifest.clips.len(), 1);
        assert!((state.manifest.clips[0].timeline_start - 2.0).abs() < 0.05);
        // Persisted to disk
        let disk_manifest = anakot_project::open_project(&proj_root).unwrap();
        assert_eq!(disk_manifest.clips.len(), 1);
        // Single undo removes it
        state.undo();
        assert!(state.manifest.clips.is_empty());

        // 2. Import real PNG fixture onto V1 at playhead -> creates 1 clip, 1 undo, refuses locked/incompatible track.
        let png_path = tmp.path().join("frame.png");
        let rgba = vec![200u8; 16 * 16 * 4];
        renderer::write_rgba8_png(&png_path, 16, 16, &rgba).unwrap();

        let cid = state
            .insert_media_on_track_at("track-v1", anakot_core::TrackKind::Video, 3.0, &png_path)
            .expect("media insert on unlocked V1 must succeed");
        assert!(state.manifest.clips.iter().any(|c| c.id == cid && c.track_id == "track-v1"));

        // Incompatible track (Video into Audio track A1) -> rejected with toast, zero mutation.
        let count_before = state.manifest.clips.len();
        assert!(state
            .insert_media_on_track_at("track-a1", anakot_core::TrackKind::Video, 3.0, &png_path)
            .is_err());
        assert_eq!(state.manifest.clips.len(), count_before);

        // Locked track -> rejected with clear toast, NEVER silently mutates another track!
        let mut locked_m = state.manifest.clone();
        locked_m
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-a1")
            .unwrap()
            .locked = true;
        state.commit_manifest(locked_m);
        assert!(!state.begin_track_voiceover("track-a1"));
        assert!(state.toast.as_ref().is_some_and(|(m, _)| m.contains("locked")));

        // Unlock A1 -> Voiceover flow captures track + playhead and inserts generated clip cleanly!
        let mut unlocked_m = state.manifest.clone();
        unlocked_m
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-a1")
            .unwrap()
            .locked = false;
        state.commit_manifest(unlocked_m);
        state.playhead_sec = 4.5;
        assert!(state.begin_track_voiceover("track-a1"));
        let tts_cid = state
            .add_generated_tts_clip("assets/vo.wav".into(), 2.2, vec![0.4; 32])
            .expect("TTS clip must insert on A1");
        let tts_clip = state.manifest.clips.iter().find(|c| c.id == tts_cid).unwrap();
        assert_eq!(tts_clip.track_id, "track-a1");
        assert!((tts_clip.timeline_start - 4.5).abs() < 0.01);
    }

    #[test]
    fn left_panel_redesign_motion_blur_media_default_audio_tts_and_footer_nav() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);

        // 1. Default idle screen is Media tab with Search + `+` button and NO TTS input
        assert_eq!(state.idle_tab, state::InspectorIdleTab::MediaBin);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("inspector:media_search").is_some());
        assert!(renderer.hits.rect_of("inspector:media_add_btn").is_some());
        assert!(renderer.hits.rect_of("inspector:tts_script").is_none());

        // 2. Clicking `+` -> `New Sequence` adds a sequence item cleanly
        let before_bin = state.media_bin.len();
        let plus = renderer.hits.rect_of("inspector:media_add_btn").unwrap();
        let mut cp = InputState::new();
        cp.mouse_pos = [plus.x + 10.0, plus.y + 10.0];
        cp.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut cp, 1440.0, 900.0, 1.0);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let seq_row = renderer
            .hits
            .rect_of("inspector:media_add_sequence")
            .expect("New Sequence must appear in + popover");
        let mut cs = InputState::new();
        cs.mouse_pos = [seq_row.x + 16.0, seq_row.y + 12.0];
        cs.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut cs, 1440.0, 900.0, 1.0);
        assert_eq!(state.media_bin.len(), before_bin + 1);
        assert!(state.media_bin[0].motion_scene.is_some());

        // 3. Selecting a Video clip shows Motion blur card; toggling Enabled persists defaults
        state.select_single_clip(Some("clip-scene-1".into()));
        let mut warm_v = InputState::new();
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut warm_v, 1440.0, 900.0, 1.0);
        let insp_r = layout.inspector.unwrap();
        let mb_en = renderer
            .hits
            .rect_of("inspector:motion_blur_enabled")
            .expect("Motion blur enabled toggle must exist");
        state.inspector_scroll_y = (mb_en.y - (insp_r.y + 160.0)).max(0.0);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let mb_en2 = renderer.hits.rect_of("inspector:motion_blur_enabled").unwrap();
        let mut click_mb = InputState::new();
        click_mb.mouse_pos = [mb_en2.x + 10.0, mb_en2.y + 10.0];
        click_mb.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_mb, 1440.0, 900.0, 1.0);
        let mb = state
            .primary_selected_clip()
            .unwrap()
            .motion_blur
            .as_ref()
            .expect("motion_blur must be set");
        assert!(mb.enabled);
        assert!((mb.shutter_angle - 180.0).abs() < 1e-4);
        assert!((mb.shutter_phase - (-90.0)).abs() < 1e-4);
        assert_eq!(mb.samples, 8);

        // 4. Clicking bottom-left Media icon returns directly from selected clip to Media tab
        let media_footer = renderer
            .hits
            .rect_of("inspector:idle_tab:3")
            .expect("bottom Media icon must exist");
        assert!(media_footer.y > insp_r.y + insp_r.h - 40.0);
        let mut click_mf = InputState::new();
        click_mf.mouse_pos = [media_footer.x + 10.0, media_footer.y + 10.0];
        click_mf.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_mf, 1440.0, 900.0, 1.0);
        assert!(state.primary_selected_clip().is_none());
        assert_eq!(state.idle_tab, state::InspectorIdleTab::MediaBin);

        // 5. Audio voiceover flow opens Audio tab with TTS focused
        assert!(state.begin_track_voiceover("track-a1"));
        assert_eq!(state.idle_tab, state::InspectorIdleTab::Audio);
        let mut vo_in = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut vo_in, 1440.0, 900.0, 1.0);
        assert_eq!(vo_in.focused_field.as_deref(), Some("inspector:tts_script"));
        assert!(renderer.hits.rect_of("inspector:tts_generate").is_some());
    }

    #[test]
    fn header_menu_sectioned_dropdown_submenu_hover_click_and_zero_clickthrough() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);

        // 1. Clicking header:menu opens the sectioned Project options menu.
        let menu_btn = renderer.hits.rect_of("header:menu").unwrap();
        let mut click_open = InputState::new();
        click_open.mouse_pos = [menu_btn.x + 14.0, menu_btn.y + 14.0];
        click_open.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_open, 1440.0, 900.0, 1.0);
        assert!(state.show_header_menu);

        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        // Expected current-capability rows on a demo (non-disk) project:
        for id in [
            "header_menu:new_project",
            "header_menu:open_project",
            "header_menu:new_track",
            "header_menu:import",
            "header_menu:find_missing_media",
            "header_menu:save",
            "header_menu:save_as",
            "header_menu:undo",
            "header_menu:redo",
            "header_menu:settings",
            "header_menu:mcp",
            "header_menu:shortcuts",
            "header_menu:check_updates",
            "header_menu:about",
            "header_menu:close",
        ] {
            assert!(renderer.hits.rect_of(id).is_some(), "missing row {id}");
        }
        // Only Restart Local Service stays capability-hidden:
        assert!(
            renderer
                .hits
                .rect_of("header_menu:restart_local_service")
                .is_none(),
            "unexpected row header_menu:restart_local_service"
        );

        // Section ordering top-to-bottom across all 15 rows:
        let ys: Vec<f32> = [
            "header_menu:new_project",
            "header_menu:open_project",
            "header_menu:new_track",
            "header_menu:import",
            "header_menu:find_missing_media",
            "header_menu:save",
            "header_menu:save_as",
            "header_menu:undo",
            "header_menu:redo",
            "header_menu:settings",
            "header_menu:mcp",
            "header_menu:shortcuts",
            "header_menu:check_updates",
            "header_menu:about",
            "header_menu:close",
        ]
        .iter()
        .map(|id| renderer.hits.rect_of(id).unwrap().y)
        .collect();
        for pair in ys.windows(2) {
            assert!(pair[1] > pair[0], "rows must be ordered top-to-bottom");
        }

        // 2. Clicking disabled Undo row keeps menu open with zero click-through.
        let undo_r = renderer.hits.rect_of("header_menu:undo").unwrap();
        let mut click_disabled = InputState::new();
        click_disabled.mouse_pos = [undo_r.x + 20.0, undo_r.y + 10.0];
        click_disabled.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_disabled, 1440.0, 900.0, 1.0);
        assert!(state.show_header_menu, "clicking disabled row keeps menu open");

        // 3. Clicking outside (over transport:play_pause) dismisses menu with zero click-through.
        let play_r = renderer.hits.rect_of("transport:play_pause").unwrap();
        assert!(!state.is_playing);
        let mut outside = InputState::new();
        outside.mouse_pos = [play_r.x + 10.0, play_r.y + 10.0];
        outside.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut outside, 1440.0, 900.0, 1.0);
        assert!(!state.show_header_menu);
        assert!(!state.is_playing, "outside click must not click through to play/pause");

        // 4. Hovering New Track opens submenu with all 4 track kinds; clicking Audio Track adds it.
        state.toggle_project_menu();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let new_track_r = renderer.hits.rect_of("header_menu:new_track").unwrap();
        let mut hover_nt = InputState::new();
        hover_nt.mouse_pos = [new_track_r.x + 80.0, new_track_r.y + 14.0];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut hover_nt, 1440.0, 900.0, 1.0);
        assert!(state.project_menu_ui.submenu_open);
        for sub_id in [
            "header_menu:new_track:comment",
            "header_menu:new_track:caption",
            "header_menu:new_track:video",
            "header_menu:new_track:audio",
        ] {
            let sr = renderer
                .hits
                .rect_of(sub_id)
                .unwrap_or_else(|| panic!("missing submenu row {sub_id}"));
            assert!(
                sr.x + sr.w <= new_track_r.x + 1.0,
                "submenu must flip left of right-aligned main menu"
            );
        }

        // Hover-tunnel: diagonal move over Import (sibling row below New Track) keeps submenu open briefly.
        let import_r = renderer.hits.rect_of("header_menu:import").unwrap();
        state.time_sec = 10.0;
        let mut tunnel_move = InputState::new();
        tunnel_move.mouse_pos = [import_r.x + 20.0, import_r.y + 12.0];
        renderer.render_frame(&ctx, &target.view, &mut state, &mut tunnel_move, 1440.0, 900.0, 1.0);
        assert!(
            state.project_menu_ui.submenu_open,
            "hover tunnel should preserve submenu during brief diagonal transit"
        );

        // Clicking Audio Track adds an audio track and closes the menu.
        let tracks_before = state.manifest.tracks.len();
        let audio_r = renderer.hits.rect_of("header_menu:new_track:audio").unwrap();
        let mut click_audio = InputState::new();
        click_audio.mouse_pos = [audio_r.x + 20.0, audio_r.y + 14.0];
        click_audio.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_audio, 1440.0, 900.0, 1.0);
        assert!(!state.show_header_menu);
        assert_eq!(state.manifest.tracks.len(), tracks_before + 1);
        assert_eq!(
            state.manifest.tracks.last().unwrap().kind,
            anakot_core::TrackKind::Audio
        );

        // 5. Undo is now enabled and clicking it reverts the added track.
        state.toggle_project_menu();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let undo_r2 = renderer.hits.rect_of("header_menu:undo").unwrap();
        let mut click_undo = InputState::new();
        click_undo.mouse_pos = [undo_r2.x + 20.0, undo_r2.y + 14.0];
        click_undo.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_undo, 1440.0, 900.0, 1.0);
        assert_eq!(state.manifest.tracks.len(), tracks_before);

        // 6. Close action sets exit_requested cleanly.
        state.toggle_project_menu();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let close_r = renderer.hits.rect_of("header_menu:close").unwrap();
        let mut click_close = InputState::new();
        click_close.mouse_pos = [close_r.x + 20.0, close_r.y + 14.0];
        click_close.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_close, 1440.0, 900.0, 1.0);
        assert!(state.exit_requested);
        assert!(!state.show_header_menu);
    }

    #[test]
    fn header_menu_keyboard_navigation_and_submenu_activation() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.toggle_project_menu();

        // Down x3 -> New Track, Right -> open submenu, Down -> Caption Track, Space -> activate!
        let tracks_before = state.manifest.tracks.len();
        let mut nav = InputState::new();
        nav.keys_pressed = vec![
            anakot_ui::KeyAction::ArrowDown,
            anakot_ui::KeyAction::ArrowDown,
            anakot_ui::KeyAction::ArrowDown,
            anakot_ui::KeyAction::ArrowRight,
            anakot_ui::KeyAction::ArrowDown,
            anakot_ui::KeyAction::Space,
        ];
        crate::app::dispatch_global_shortcuts(&mut state, &mut nav);
        assert!(!state.show_header_menu);
        assert!(!state.is_playing, "Space inside menu must activate row, not play timeline");
        assert_eq!(state.manifest.tracks.len(), tracks_before + 1);
        assert_eq!(
            state.manifest.tracks.last().unwrap().kind,
            anakot_core::TrackKind::Caption
        );

        // Escape closes submenu first, then closes the menu without toggling preview preset.
        state.open_project_menu_submenu();
        assert!(state.project_menu_ui.submenu_open);
        let mut esc1 = InputState::new();
        esc1.keys_pressed.push(anakot_ui::KeyAction::Escape);
        crate::app::dispatch_global_shortcuts(&mut state, &mut esc1);
        assert!(state.show_header_menu, "first Esc closes only submenu");
        assert!(!state.project_menu_ui.submenu_open);

        let mut esc2 = InputState::new();
        esc2.keys_pressed.push(anakot_ui::KeyAction::Escape);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut esc2, 1440.0, 900.0, 1.0);
        assert!(!state.show_header_menu, "second Esc closes menu via render_frame too");
    }

    #[test]
    fn header_menu_save_action_persists_disk_project_and_ctrl_q_requests_exit() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let project_dir = crate::welcome::create_welcome_project(tmp.path(), "Disk Test").unwrap();

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::open_folder(&project_dir, false).unwrap();
        state.toggle_project_menu();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);

        // Disk-backed project exposes the Save row.
        let save_r = renderer
            .hits
            .rect_of("header_menu:save")
            .expect("disk-backed project must expose Save");
        let mut click_save = InputState::new();
        click_save.mouse_pos = [save_r.x + 20.0, save_r.y + 14.0];
        click_save.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_save, 1440.0, 900.0, 1.0);
        assert!(!state.show_header_menu);
        assert!(matches!(state.save_status, state::ProjectSaveStatus::Saved));
        assert!(project_dir.join("project.json").exists());

        // Ctrl+Q requests exit cleanly.
        let mut ctrl_q = InputState::new();
        ctrl_q.modifiers.ctrl = true;
        ctrl_q.keys_pressed.push(anakot_ui::KeyAction::Character("q".into()));
        crate::app::dispatch_global_shortcuts(&mut state, &mut ctrl_q);
        assert!(state.exit_requested);
    }

    #[test]
    fn active_modal_mutual_exclusion_and_demo_settings_cli_parsing() {
        let mut state = EditorState::new_demo(false);
        assert_eq!(state.active_modal(), state::ActiveModal::None);
        assert!(!state.is_modal_open());

        state.open_settings();
        assert_eq!(state.active_modal(), state::ActiveModal::Settings);
        state.open_shortcuts_modal();
        assert_eq!(state.active_modal(), state::ActiveModal::Shortcuts);
        state.open_mcp_modal();
        assert_eq!(state.active_modal(), state::ActiveModal::Mcp);
        state.open_new_project_modal();
        assert_eq!(state.active_modal(), state::ActiveModal::NewProject);
        assert!(!state.hub.open_path_modal_open);
        state.close_modal();
        assert_eq!(state.active_modal(), state::ActiveModal::None);
        assert!(!state.hub.new_modal.open);

        // Escape inside Settings closes an open choice popover before closing modal.
        state.open_settings();
        state.settings_ui.open_choice = Some((
            anakot_settings::PreferenceId::WindowStyle,
            anakot_gpu::UiRect::new(0.0, 0.0, 120.0, 28.0),
        ));
        state.handle_settings_escape();
        assert_eq!(state.active_modal(), state::ActiveModal::Settings);
        assert!(state.settings_ui.open_choice.is_none());
        state.handle_settings_escape();
        assert_eq!(state.active_modal(), state::ActiveModal::None);

        // CLI parser supports bare flag, every category, search, and trailing flags.
        let bare = parse_args(&["--demo-settings".into()]);
        assert_eq!(bare.demo_settings, Some(DemoSettingsTarget::Default));

        let with_next_flag = parse_args(&["--demo-settings".into(), "--welcome".into()]);
        assert_eq!(with_next_flag.demo_settings, Some(DemoSettingsTarget::Default));
        assert!(with_next_flag.welcome);

        for (arg, expected) in [
            ("appearance", anakot_settings::PreferenceCategory::Appearance),
            ("general", anakot_settings::PreferenceCategory::General),
            ("performance", anakot_settings::PreferenceCategory::Performance),
            ("cache", anakot_settings::PreferenceCategory::Cache),
            ("integrations", anakot_settings::PreferenceCategory::Integrations),
            ("trust", anakot_settings::PreferenceCategory::Trust),
        ] {
            let parsed = parse_args(&["--demo-settings".into(), arg.into()]);
            assert_eq!(parsed.demo_settings, Some(DemoSettingsTarget::Category(expected)));
        }

        let search = parse_args(&["--demo-settings".into(), "search".into()]);
        assert_eq!(search.demo_settings, Some(DemoSettingsTarget::Search));
    }

    #[test]
    fn settings_two_pane_search_categories_reset_and_narrow_layout() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.open_settings();

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut input = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1440.0, 900.0, 1.0);

        // Category switching works via left rail.
        let integ_btn = renderer.hits.rect_of("settings:cat:integrations").unwrap();
        let mut click_integ = InputState::new();
        click_integ.mouse_pos = [integ_btn.x + 12.0, integ_btn.y + 12.0];
        click_integ.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_integ, 1440.0, 900.0, 1.0);
        assert_eq!(
            state.settings_ui.active_category,
            anakot_settings::PreferenceCategory::Integrations
        );
        assert!(renderer.hits.rect_of("settings:pref:mcp_enabled").is_some());
        assert!(renderer.hits.rect_of("settings:open_mcp").is_some());

        // Switching back to General and modifying a preference exposes per-row Reset
        // and Reset Category only clears that category (keeping MCP override intact).
        state.set_preference(
            anakot_settings::PreferenceId::McpEnabled,
            anakot_settings::PreferenceValue::Bool(false),
        ).unwrap();
        state.settings_ui.select_category(anakot_settings::PreferenceCategory::General);
        state.set_preference(
            anakot_settings::PreferenceId::ShowGuides,
            anakot_settings::PreferenceValue::Bool(true),
        ).unwrap();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(
            renderer.hits.rect_of("settings:reset:show_guides").is_some(),
            "non-default row exposes per-row reset button"
        );
        let reset_cat_r = renderer.hits.rect_of("settings:reset_category").unwrap();
        let mut click_reset = InputState::new();
        click_reset.mouse_pos = [reset_cat_r.x + 20.0, reset_cat_r.y + 12.0];
        click_reset.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_reset, 1440.0, 900.0, 1.0);
        assert!(!state.settings.show_guides, "General reset restores ShowGuides");
        assert!(
            !state.settings.mcp_enabled,
            "Reset General must NOT reset Integrations prefs"
        );

        // Search filtering + empty state + Clear Search + global shortcut suppression.
        let search_r = renderer.hits.rect_of("settings:search").unwrap();
        let mut click_search = InputState::new();
        click_search.mouse_pos = [search_r.x + 20.0, search_r.y + 14.0];
        click_search.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_search, 1440.0, 900.0, 1.0);
        assert_eq!(click_search.focused_field.as_deref(), Some("settings:search"));

        // Global Space shortcut must not start playback while search is focused.
        click_search.keys_pressed.push(anakot_ui::KeyAction::Space);
        crate::app::dispatch_global_shortcuts(&mut state, &mut click_search);
        assert!(!state.is_playing);

        state.settings_ui.search_edit = anakot_ui::TextEditState::new("zzz_no_match_zzz", false);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("settings:search_empty_clear").is_some());

        let clear_r = renderer.hits.rect_of("settings:search_empty_clear").unwrap();
        let mut click_clear = InputState::new();
        click_clear.mouse_pos = [clear_r.x + 12.0, clear_r.y + 12.0];
        click_clear.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_clear, 1440.0, 900.0, 1.0);
        assert!(state.settings_ui.search_edit.text.is_empty());

        // Narrow viewport (600x500) collapses cleanly without panicking.
        let narrow = ctx.create_offscreen_target(600, 500);
        let mut narrow_r = StudioRenderer::new(&ctx, narrow.format);
        narrow_r.render_frame(&ctx, &narrow.view, &mut state, &mut InputState::new(), 600.0, 500.0, 1.0);
        assert!(narrow_r.hits.rect_of("modal:settings_card").is_some());
        assert!(narrow_r.hits.rect_of("settings:cat:general").is_some());
    }

    #[test]
    fn settings_hub_mode_focus_persists_and_blocks_clickthrough() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let mut state = EditorState::new_welcome(false);
        state.open_settings();

        let target = ctx.create_offscreen_target(1280, 800);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut input = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut input, 1280.0, 800.0, 1.0);

        let search_r = renderer.hits.rect_of("settings:search").unwrap();
        let mut click_search = InputState::new();
        click_search.mouse_pos = [search_r.x + 16.0, search_r.y + 12.0];
        click_search.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_search, 1280.0, 800.0, 1.0);
        assert_eq!(
            click_search.focused_field.as_deref(),
            Some("settings:search"),
            "Hub mode must propagate Settings search focus back to InputState"
        );
    }

    struct ThemeResetGuard;
    impl Drop for ThemeResetGuard {
        fn drop(&mut self) {
            anakot_ui::theme::reset_active_theme();
        }
    }

    static THEME_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn theme_interface_settings_live_update_and_reload_persistence() {
        let _lock = THEME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _reset = ThemeResetGuard;
        anakot_ui::theme::reset_active_theme();

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(path.clone());

        state
            .set_preference(
                anakot_settings::PreferenceId::WindowStyle,
                anakot_settings::PreferenceValue::Text("compact".into()),
            )
            .unwrap();
        assert_eq!(
            anakot_ui::theme::active_theme().window_style,
            anakot_settings::WindowStyle::Compact
        );

        state
            .set_preference(
                anakot_settings::PreferenceId::ColorScheme,
                anakot_settings::PreferenceValue::Text("light".into()),
            )
            .unwrap();
        assert!(anakot_ui::theme::active_theme().is_light);

        state
            .set_preference_input(anakot_settings::PreferenceId::ThemeColor, "#2563eb")
            .unwrap();
        let th = anakot_ui::theme::active_theme();
        assert!(anakot_ui::theme::contrast_ratio(th.text_on_accent, th.accent) >= 4.5);

        // Reset global theme, reload store from disk, and verify reapply matches.
        anakot_ui::theme::reset_active_theme();
        assert!(!anakot_ui::theme::active_theme().is_light);

        let mut reloaded = EditorState::new_demo(false);
        reloaded.set_settings_store_path(path);
        let th2 = anakot_ui::theme::active_theme();
        assert!(th2.is_light);
        assert_eq!(th2.window_style, anakot_settings::WindowStyle::Compact);
        assert_eq!(th2.accent, th.accent);

        // Resetting Appearance restores defaults without touching General toggles.
        reloaded
            .set_preference(
                anakot_settings::PreferenceId::ShowGuides,
                anakot_settings::PreferenceValue::Bool(true),
            )
            .unwrap();
        reloaded.reset_settings_category(anakot_settings::PreferenceCategory::Appearance);
        let th3 = anakot_ui::theme::active_theme();
        assert!(!th3.is_light);
        assert_eq!(th3.window_style, anakot_settings::WindowStyle::Studio);
        assert!(reloaded.settings.show_guides);
    }

    #[test]
    fn theme_snapshots_render_across_light_dark_window_styles_and_custom_accent() {
        let _lock = THEME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _reset = ThemeResetGuard;
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(960, 600);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut state = EditorState::new_demo(false);
        state.open_settings_at(anakot_settings::PreferenceCategory::Appearance);

        for (style, scheme, accent) in [
            (
                anakot_settings::WindowStyle::Studio,
                anakot_settings::ColorScheme::Dark,
                [0xcb, 0xa6, 0xf7],
            ),
            (
                anakot_settings::WindowStyle::Studio,
                anakot_settings::ColorScheme::Light,
                [0xcb, 0xa6, 0xf7],
            ),
            (
                anakot_settings::WindowStyle::Compact,
                anakot_settings::ColorScheme::Dark,
                [0xcb, 0xa6, 0xf7],
            ),
            (
                anakot_settings::WindowStyle::Elevated,
                anakot_settings::ColorScheme::Dark,
                [0xfa, 0xb3, 0x87],
            ),
            (
                anakot_settings::WindowStyle::Studio,
                anakot_settings::ColorScheme::Light,
                [0x25, 0x63, 0xeb],
            ),
        ] {
            anakot_ui::theme::set_active_theme(anakot_ui::theme::ThemeSpec {
                window_style: style,
                color_scheme: scheme,
                accent_rgb: accent,
                system_is_light: None,
                ..Default::default()
            });
            renderer.render_frame(
                &ctx,
                &target.view,
                &mut state,
                &mut InputState::new(),
                960.0,
                600.0,
                1.0,
            );
            assert!(renderer.hits.rect_of("settings:theme_preset:0").is_some());
        }

        // Verify clear_color reflects uniform Latte Crust in Light mode vs Mocha Crust in Dark.
        anakot_ui::theme::set_active_theme(anakot_ui::theme::ThemeSpec {
            color_scheme: anakot_settings::ColorScheme::Light,
            ..Default::default()
        });
        let light_cc = anakot_ui::theme::clear_color();
        assert!((light_cc.r - (0xdc as f64 / 255.0)).abs() < 0.01);
        anakot_ui::theme::reset_active_theme();
        let dark_cc = anakot_ui::theme::clear_color();
        assert!((dark_cc.r - (0x11 as f64 / 255.0)).abs() < 0.01);
    }

    // ---- Phase 5 runtime hook tests ----

    #[test]
    fn settings_hook_caption_font_size_and_background_caption_vs_video() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.manifest.tracks.push(anakot_core::Track {
            id: "track-c1".into(),
            kind: anakot_core::TrackKind::Caption,
            name: "C1".into(),
            muted: false,
            hidden: false,
            locked: false,
            order: -1,
            channel: Some(10),
        });
        state
            .set_preference(
                anakot_settings::PreferenceId::CaptionFontSize,
                anakot_settings::PreferenceValue::Int(72),
            )
            .unwrap();
        state
            .set_preference_input(
                anakot_settings::PreferenceId::CaptionBackgroundColor,
                "#223344dd",
            )
            .unwrap();

        state.playhead_sec = 10.0;
        let cap_id = quick_add::add_text_layer(&mut state, "track-c1").unwrap();
        let cap = state.manifest.clips.iter().find(|c| c.id == cap_id).unwrap();
        let cap_td = cap.text.as_ref().unwrap();
        assert_eq!(cap_td.size, 72.0);
        assert_eq!(cap_td.box_enabled, Some(true), "Caption tracks auto-enable box");
        assert_eq!(cap_td.box_color.as_deref(), Some("#223344dd"));

        state.playhead_sec = 12.0;
        let vid_id = quick_add::add_text_layer(&mut state, "track-v2").unwrap();
        let vid = state.manifest.clips.iter().find(|c| c.id == vid_id).unwrap();
        let vid_td = vid.text.as_ref().unwrap();
        assert_eq!(vid_td.size, 72.0);
        assert_eq!(vid_td.box_enabled, Some(false), "Video text tracks keep box off");
        assert_eq!(vid_td.box_color.as_deref(), Some("#223344dd"));
    }

    #[test]
    fn settings_hook_text_font_family_quick_add_and_resolve_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.manifest.default_font_family = None;
        state
            .set_preference_input(anakot_settings::PreferenceId::TextFontFamily, "Inter")
            .unwrap();
        assert_eq!(state.resolved_default_font_family(), Some("Inter"));

        state.playhead_sec = 10.0;
        let id = quick_add::add_text_layer(&mut state, "track-v2").unwrap();
        let clip = state.manifest.clips.iter().find(|c| c.id == id).unwrap();
        assert_eq!(clip.text.as_ref().unwrap().font_family.as_deref(), Some("Inter"));

        // Manifest override still takes precedence over global setting fallback.
        state.manifest.default_font_family = Some("JetBrains Mono".into());
        assert_eq!(state.resolved_default_font_family(), Some("JetBrains Mono"));
    }

    #[test]
    fn settings_hook_default_visual_duration_sec_across_layer_types() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state
            .set_preference(
                anakot_settings::PreferenceId::DefaultVisualDurationSec,
                anakot_settings::PreferenceValue::Float(2.5),
            )
            .unwrap();

        state.playhead_sec = 10.0;
        let t_id = quick_add::add_text_layer(&mut state, "track-v2").unwrap();
        state.playhead_sec = 14.0;
        let s_id = quick_add::add_shape_layer(&mut state, "track-v2").unwrap();
        state.playhead_sec = 18.0;
        let p_id = quick_add::add_paint_layer(&mut state, "track-v2").unwrap();

        for id in [t_id, s_id, p_id] {
            let clip = state.manifest.clips.iter().find(|c| c.id == id).unwrap();
            assert!((clip.duration - 2.5).abs() < 1e-4, "clip {id} duration should be 2.5s");
        }
    }

    #[test]
    fn settings_hook_timeline_snap_radius_px_alters_snapping() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.magnet_snap = true;
        state.pixels_per_sec = 100.0;
        state.playhead_sec = 5.0; // snap target at 5.0s

        // At 100 px/s, 5.20s is 20px away from playhead 5.0s.
        state
            .set_preference(
                anakot_settings::PreferenceId::TimelineSnapRadiusPx,
                anakot_settings::PreferenceValue::Int(5),
            )
            .unwrap();
        let tight = state.snap_time(5.20, &[]);
        assert!(
            (tight - 5.0).abs() > 0.05,
            "5px radius must not snap 20px away (got {tight})"
        );

        state
            .set_preference(
                anakot_settings::PreferenceId::TimelineSnapRadiusPx,
                anakot_settings::PreferenceValue::Int(30),
            )
            .unwrap();
        let wide = state.snap_time(5.20, &[]);
        assert!(
            (wide - 5.0).abs() < 1e-4,
            "30px radius must snap 20px away (got {wide})"
        );
    }

    #[test]
    fn settings_hook_timeline_selection_follows_playhead_stack_gaps_and_drag_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state
            .set_preference(
                anakot_settings::PreferenceId::TimelineSelectionFollowsPlayhead,
                anakot_settings::PreferenceValue::Bool(true),
            )
            .unwrap();

        // Demo has clip-scene-1 on V2 (0..4.5s) above audio on A1/A2.
        state.user_scrub_to(1.0);
        assert_eq!(state.selected_clip_ids, vec!["clip-scene-1".to_string()]);

        // Empty gap clears selection.
        state.user_scrub_to(30.0);
        assert!(state.selected_clip_ids.is_empty());

        // Dragging prevents selection churn.
        state.select_single_clip(Some("clip-scene-2".into()));
        state.active_drag = Some(state::ActiveDrag::ScrubRuler);
        state.playhead_sec = 1.0;
        state.sync_selection_to_playhead();
        assert_eq!(state.selected_clip_ids, vec!["clip-scene-2".to_string()]);
        state.active_drag = None;
    }

    #[test]
    fn settings_hook_timeline_scrub_stops_playback() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));

        // Default true: scrubbing pauses playback.
        state.is_playing = true;
        state.user_scrub_to(2.0);
        assert!(!state.is_playing);

        // Disabled: scrubbing keeps playback running.
        state
            .set_preference(
                anakot_settings::PreferenceId::TimelineScrubStopsPlayback,
                anakot_settings::PreferenceValue::Bool(false),
            )
            .unwrap();
        state.is_playing = true;
        state.user_scrub_to(3.0);
        assert!(state.is_playing);
    }

    #[test]
    fn settings_hook_timeline_playhead_follow_edge_page_center_off() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.pixels_per_sec = 100.0;
        state.last_timeline_tracks_width = 400.0; // 4.0s visible window

        // Off: scroll never changes.
        state
            .set_preference(
                anakot_settings::PreferenceId::TimelinePlayheadFollow,
                anakot_settings::PreferenceValue::Text("off".into()),
            )
            .unwrap();
        state.scroll_x_sec = 0.0;
        state.ensure_time_visible(7.0);
        assert!((state.scroll_x_sec - 0.0).abs() < 1e-6);

        // Center: centers playhead inside the 4.0s window.
        state
            .set_preference(
                anakot_settings::PreferenceId::TimelinePlayheadFollow,
                anakot_settings::PreferenceValue::Text("center".into()),
            )
            .unwrap();
        state.ensure_time_visible(5.0);
        assert!((state.scroll_x_sec - 3.0).abs() < 0.05);

        // Page: stays put inside window, jumps ahead past end.
        state
            .set_preference(
                anakot_settings::PreferenceId::TimelinePlayheadFollow,
                anakot_settings::PreferenceValue::Text("page".into()),
            )
            .unwrap();
        state.scroll_x_sec = 0.0;
        state.ensure_time_visible(3.2);
        assert!((state.scroll_x_sec - 0.0).abs() < 1e-6);
        state.ensure_time_visible(4.2);
        assert!(state.scroll_x_sec > 3.5);

        // Edge: nudges smoothly before reaching the right edge.
        state
            .set_preference(
                anakot_settings::PreferenceId::TimelinePlayheadFollow,
                anakot_settings::PreferenceValue::Text("edge".into()),
            )
            .unwrap();
        state.scroll_x_sec = 0.0;
        state.ensure_time_visible(3.85);
        assert!(state.scroll_x_sec > 0.1);
    }

    #[test]
    fn settings_hook_timeline_scroll_speed_pct_scales_horizontal_wheel() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.pixels_per_sec = 120.0;

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let tracks = layout.timeline_tracks.unwrap();

        let run_wheel = |state: &mut EditorState, renderer: &mut StudioRenderer| -> f64 {
            state.scroll_x_sec = 0.0;
            let mut inp = InputState::new();
            inp.mouse_pos = [tracks.x + 80.0, tracks.y + 40.0];
            inp.wheel_delta = [-2.0, 0.0];
            renderer.render_frame(&ctx, &target.view, state, &mut inp, 1440.0, 900.0, 1.0);
            state.scroll_x_sec
        };

        state
            .set_preference(
                anakot_settings::PreferenceId::TimelineScrollSpeedPct,
                anakot_settings::PreferenceValue::Int(100),
            )
            .unwrap();
        let base_dx = run_wheel(&mut state, &mut renderer);

        state
            .set_preference(
                anakot_settings::PreferenceId::TimelineScrollSpeedPct,
                anakot_settings::PreferenceValue::Int(200),
            )
            .unwrap();
        let fast_dx = run_wheel(&mut state, &mut renderer);
        assert!(base_dx > 0.1);
        assert!((fast_dx - base_dx * 2.0).abs() < 0.05, "200% speed doubles scroll delta");
    }

    #[test]
    fn settings_hook_default_audio_crossfade_sec_applies_to_audio_transitions() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state
            .set_preference(
                anakot_settings::PreferenceId::DefaultAudioCrossfadeSec,
                anakot_settings::PreferenceValue::Float(1.2),
            )
            .unwrap();

        let audio_id = state
            .manifest
            .clips
            .iter()
            .find(|c| c.kind == anakot_core::TrackKind::Audio)
            .expect("demo audio clip")
            .id
            .clone();
        assert!(state.apply_default_audio_transition(
            &audio_id,
            anakot_core::TransitionPlacement::Intro,
            anakot_core::TransitionKind::Fade,
        ));
        let updated = state.manifest.clips.iter().find(|c| c.id == audio_id).unwrap();
        let tr = updated.intro_transition.as_ref().unwrap();
        assert!((tr.duration - 1.2).abs() < 1e-4);
    }

    #[test]
    fn settings_hook_preview_controls_visible_padding_and_shadow_size() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);

        let default_layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(default_layout.preview_rail.w > 0.0);
        assert!(default_layout.transport_bar.h > 0.0);

        state
            .set_preference(
                anakot_settings::PreferenceId::PreviewControlsVisible,
                anakot_settings::PreferenceValue::Bool(false),
            )
            .unwrap();
        state
            .set_preference(
                anakot_settings::PreferenceId::PreviewPaddingPx,
                anakot_settings::PreferenceValue::Int(48),
            )
            .unwrap();
        state
            .set_preference(
                anakot_settings::PreferenceId::PreviewShadowSizePx,
                anakot_settings::PreferenceValue::Int(0),
            )
            .unwrap();
        assert_eq!(state.preview_shadow_size_px(), 0.0);

        let hidden_layout =
            renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert_eq!(hidden_layout.preview_rail.w, 0.0);
        assert_eq!(hidden_layout.transport_bar.h, 0.0);
        assert!(hidden_layout.preview_tool_rail.w > 0.0);
        assert!(renderer.hits.rect_of("transport:play_pause").is_none());
    }

    #[test]
    fn settings_hook_text_selection_color_and_gpu_power_preference() {
        let _lock = THEME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _reset = ThemeResetGuard;
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));

        state
            .set_preference_input(
                anakot_settings::PreferenceId::TextSelectionColor,
                "#3399ff88",
            )
            .unwrap();
        let spec = state.active_theme_spec();
        assert_eq!(spec.text_selection_rgba, [0x33, 0x99, 0xff, 0x88]);
        let sel = anakot_ui::theme::ThemePalette::from_spec(spec).text_selection_color;
        assert!((sel[0] - 0x33 as f32 / 255.0).abs() < 1e-4);
        assert!((sel[2] - 1.0).abs() < 1e-4);

        for (key, expected) in [
            ("high_performance", wgpu::PowerPreference::HighPerformance),
            ("default", wgpu::PowerPreference::None),
            ("low_power", wgpu::PowerPreference::LowPower),
        ] {
            state
                .set_preference(
                    anakot_settings::PreferenceId::GpuPowerPreference,
                    anakot_settings::PreferenceValue::Text(key.into()),
                )
                .unwrap();
            assert_eq!(state.gpu_wgpu_power_preference(), expected);
        }
    }

    #[test]
    fn settings_hook_invalid_numeric_and_color_inputs_clamp_or_revert() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(path.clone());

        // Out-of-range numeric values clamp cleanly.
        state
            .set_preference_input(anakot_settings::PreferenceId::CaptionFontSize, "9999")
            .unwrap();
        assert_eq!(state.caption_font_size(), 240.0);

        // Non-numeric / invalid color inputs fail without corrupting stored values.
        assert!(state
            .set_preference_input(anakot_settings::PreferenceId::CaptionFontSize, "not_a_number")
            .is_err());
        assert_eq!(state.caption_font_size(), 240.0);

        assert!(state
            .set_preference_input(anakot_settings::PreferenceId::CaptionBackgroundColor, "nope")
            .is_err());
        assert_eq!(state.caption_background_color_hex(), "#11111bcc");

        // Reload confirms persisted values contain no garbage.
        let reopened = anakot_settings::SettingsStore::open(&path);
        assert_eq!(
            anakot_settings::PreferenceSource::int(&reopened, anakot_settings::PreferenceId::CaptionFontSize),
            240
        );
        assert_eq!(
            anakot_settings::PreferenceSource::text(&reopened, anakot_settings::PreferenceId::CaptionBackgroundColor),
            "#11111bcc"
        );
    }

    #[test]
    fn integrations_gemini_byok_save_mask_env_reset_isolation_and_tts_deeplink() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let settings_path = tmp.path().join("settings.json");
        let secrets_path = tmp.path().join("secrets.json");

        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(settings_path.clone());
        state.tts_secrets_path_override = Some(secrets_path.clone());
        state.tts_env_key_override = Some(None);
        state.refresh_tts_api_key_status();
        assert!(!state.tts_key_status.configured);

        // Unconfigured Audio TTS card shows `Set API Key…` deep-link button.
        state.select_single_clip(None);
        state.idle_tab = state::InspectorIdleTab::Audio;
        state.layout_cfg.show_inspector = true;
        state.tts_card_collapsed = false;
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let set_btn = renderer
            .hits
            .rect_of("inspector:tts_set_api_key")
            .expect("TTS card must show Set API Key… when unconfigured");

        let mut click = InputState::new();
        click.mouse_pos = [set_btn.x + 12.0, set_btn.y + 10.0];
        click.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::Settings);
        assert_eq!(
            state.settings_ui.active_category,
            anakot_settings::PreferenceCategory::Integrations
        );
        assert!(state.settings_ui.gemini_key_editing);
        assert_eq!(
            click.focused_field.as_deref(),
            Some("settings:gemini_key_input"),
            "deep-link must focus the masked Gemini API key input immediately"
        );
        assert!(state.settings_ui.pending_focus_field.is_none());

        // Subsequent idle frame preserves focus on the masked key field.
        click.mouse_pressed = false;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click, 1440.0, 900.0, 1.0);
        assert_eq!(
            click.focused_field.as_deref(),
            Some("settings:gemini_key_input")
        );

        // Save key -> 0600 secrets.json, masked status, zero leakage into settings.json.
        let secret = "AIzaSyTEST_BYOK_SECRET_9999";
        state.save_tts_api_key(secret).unwrap();
        assert!(state.tts_key_status.configured);
        assert_eq!(state.tts_key_status.source, anakot_tts::TtsKeySource::SecretsFile);
        assert_eq!(state.tts_key_status.masked_key.as_deref(), Some("AIza...9999"));
        assert!(state.settings_ui.gemini_key_edit.text.is_empty());
        assert!(!state.settings_ui.gemini_key_editing);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&secrets_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let settings_raw = std::fs::read_to_string(&settings_path).unwrap_or_default();
        assert!(!settings_raw.contains(secret), "plaintext secret leaked to settings.json");
        assert!(
            state.toast.as_ref().is_none_or(|(m, _)| !m.contains(secret)),
            "plaintext secret leaked to toast"
        );

        // Resetting Integrations category must NEVER erase secrets.json.
        state.reset_settings_category(anakot_settings::PreferenceCategory::Integrations);
        state.refresh_tts_api_key_status();
        assert!(state.tts_saved_key_present);
        assert_eq!(state.tts_key_status.masked_key.as_deref(), Some("AIza...9999"));

        // Env override takes precedence over saved key.
        state.tts_env_key_override = Some(Some("AIzaSyENV_OVERRIDE_7777".into()));
        state.refresh_tts_api_key_status();
        assert_eq!(state.tts_key_status.source, anakot_tts::TtsKeySource::Env);
        assert_eq!(state.tts_key_status.masked_key.as_deref(), Some("AIza...7777"));

        // Clearing saved key clears file while keeping env precedence intact.
        state.clear_tts_api_key().unwrap();
        assert!(!state.tts_saved_key_present);
    }

    #[test]
    fn integrations_ffmpeg_path_override_and_async_probe_polling() {
        use std::sync::Mutex;
        static FFMPEG_TEST_LOCK: Mutex<()> = Mutex::new(());
        let _lock = FFMPEG_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        struct ResetOverride;
        impl Drop for ResetOverride {
            fn drop(&mut self) {
                anakot_media::waveform::set_ffmpeg_binary_override(None);
            }
        }
        let _guard = ResetOverride;

        let tmp = tempfile::tempdir().unwrap();
        let fake_ffmpeg = tmp.path().join("ffmpeg");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(
                &fake_ffmpeg,
                "#!/bin/sh\necho 'ffmpeg version 7.1-test Copyright (c) FFmpeg'\n",
            )
            .unwrap();
            std::fs::set_permissions(&fake_ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(not(unix))]
        std::fs::write(&fake_ffmpeg, "").unwrap();

        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state
            .set_preference(
                anakot_settings::PreferenceId::FfmpegBinaryPath,
                anakot_settings::PreferenceValue::Text(fake_ffmpeg.to_string_lossy().into_owned()),
            )
            .unwrap();

        // Poll async probe until completed (bounded ~1s).
        for _ in 0..100 {
            if !matches!(
                state.settings_ui.ffmpeg_probe,
                ui_settings::FfmpegProbeState::Checking
            ) {
                break;
            }
            let _ = state.tick(0.016);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        #[cfg(unix)]
        match &state.settings_ui.ffmpeg_probe {
            ui_settings::FfmpegProbeState::Available { version, .. } => {
                assert!(version.contains("7.1-test"), "unexpected version: {version}");
            }
            other => panic!("expected Available probe result, got {other:?}"),
        }

        // Invalid path transitions probe to Unavailable.
        let missing = tmp.path().join("nonexistent-ffmpeg");
        state
            .set_preference(
                anakot_settings::PreferenceId::FfmpegBinaryPath,
                anakot_settings::PreferenceValue::Text(missing.to_string_lossy().into_owned()),
            )
            .unwrap();
        for _ in 0..100 {
            if !matches!(
                state.settings_ui.ffmpeg_probe,
                ui_settings::FfmpegProbeState::Checking
            ) {
                break;
            }
            let _ = state.tick(0.016);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(
            state.settings_ui.ffmpeg_probe,
            ui_settings::FfmpegProbeState::Unavailable(_)
        ));

        // Reset clears override back to blank auto-detect.
        state.reset_preference(anakot_settings::PreferenceId::FfmpegBinaryPath);
        assert_eq!(
            anakot_settings::PreferenceSource::text(
                &state.settings_store,
                anakot_settings::PreferenceId::FfmpegBinaryPath
            ),
            ""
        );
    }

    #[test]
    fn cache_settings_page_scan_two_step_confirm_and_busy_disable() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("proj");
        let tts_cache = proj.join(".cache").join("tts");
        let project_json = proj.join("project.json");
        std::fs::create_dir_all(&tts_cache).unwrap();
        std::fs::write(tts_cache.join("vo.wav"), vec![7u8; 512]).unwrap();
        std::fs::write(&project_json, r#"{"name":"keep"}"#).unwrap();

        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.project_root = Some(proj.clone());
        state.open_settings_at(anakot_settings::PreferenceCategory::Cache);
        for _ in 0..100 {
            if !state.settings_ui.cache.scanning {
                break;
            }
            let _ = state.tick(0.016);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);

        // Step 1: clicking Clear arms inline two-step confirm without deleting files yet.
        let clear_r = renderer
            .hits
            .rect_of("settings:cache:clear:project_tts")
            .expect("project_tts Clear button must be visible");
        let mut click_clear = InputState::new();
        click_clear.mouse_pos = [clear_r.x + 12.0, clear_r.y + 12.0];
        click_clear.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_clear, 1440.0, 900.0, 1.0);
        assert_eq!(
            state.settings_ui.cache.pending_confirm,
            Some(cache_manager::CacheConfirmTarget::Bucket(
                cache_manager::CacheBucketKind::ProjectTts
            ))
        );
        assert!(tts_cache.join("vo.wav").is_file(), "must not delete before confirm");

        // Active export/TTS clears confirmation and disables destructive buttons.
        state.export_loading = true;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(state.settings_ui.cache.pending_confirm.is_none());
        let clear_disabled_r = renderer
            .hits
            .rect_of("settings:cache:clear:project_tts")
            .unwrap();
        let mut click_busy = InputState::new();
        click_busy.mouse_pos = [clear_disabled_r.x + 12.0, clear_disabled_r.y + 12.0];
        click_busy.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_busy, 1440.0, 900.0, 1.0);
        assert!(state.settings_ui.cache.pending_confirm.is_none());
        state.export_loading = false;

        // Re-arm and click Cancel to abort cleanly.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let clear_r2 = renderer.hits.rect_of("settings:cache:clear:project_tts").unwrap();
        let mut click_arm = InputState::new();
        click_arm.mouse_pos = [clear_r2.x + 12.0, clear_r2.y + 12.0];
        click_arm.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_arm, 1440.0, 900.0, 1.0);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let cancel_r = renderer.hits.rect_of("settings:cache:cancel").unwrap();
        let mut click_cancel = InputState::new();
        click_cancel.mouse_pos = [cancel_r.x + 12.0, cancel_r.y + 12.0];
        click_cancel.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_cancel, 1440.0, 900.0, 1.0);
        assert!(state.settings_ui.cache.pending_confirm.is_none());
        assert!(tts_cache.join("vo.wav").is_file());
        assert!(project_json.is_file());

        // Safe clear removes cache file while keeping project.json intact.
        let outcome = cache_manager::clear_buckets(
            &cache_manager::default_bucket_specs(Some(&proj)),
            Some(cache_manager::CacheBucketKind::ProjectTts),
        );
        assert!(outcome.error.is_none());
        assert!(!tts_cache.join("vo.wav").exists());
        assert!(project_json.is_file());
    }

    #[test]
    fn shortcuts_registry_integrity_search_and_dispatch_parity() {
        use std::collections::HashSet;
        let mut ids = HashSet::new();
        let mut seen_bindings = HashSet::new();
        for def in shortcuts::SHORTCUTS {
            assert!(!def.id.is_empty() && !def.keys_display.is_empty() && !def.description.is_empty());
            assert!(ids.insert(def.id), "duplicate shortcut id {}", def.id);
            for b in def.bindings {
                if b.trigger == shortcuts::KeyTrigger::PointerHint {
                    continue;
                }
                assert!(
                    seen_bindings.insert((def.scope, *b)),
                    "conflicting binding {:?} in scope {:?}",
                    b,
                    def.scope
                );
            }
        }

        // Tokenized search checks.
        assert!(!shortcuts::search_shortcuts("ripple").is_empty());
        assert!(shortcuts::search_shortcuts("ctrl+z")
            .iter()
            .any(|d| d.id == "edit.undo"));
        assert!(shortcuts::search_shortcuts("zzz_no_such_shortcut").is_empty());

        // Dispatch parity checks across Studio and Hub scopes.
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();
        input.keys_pressed.push(anakot_ui::KeyAction::Space);
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert!(state.is_playing);
        input.keys_pressed.push(anakot_ui::KeyAction::Space);
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert!(!state.is_playing);

        // Focused text input suppresses global shortcuts.
        input.focus("inspector:clip_name");
        input.keys_pressed.push(anakot_ui::KeyAction::Space);
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert!(!state.is_playing);
        input.blur();

        // Ctrl+E toggles Export, Ctrl+, toggles Settings, Shift+? toggles Shortcuts.
        input.modifiers.ctrl = true;
        input.keys_pressed.push(anakot_ui::KeyAction::Character("e".into()));
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert_eq!(state.active_modal(), state::ActiveModal::Export);
        input.keys_pressed.push(anakot_ui::KeyAction::Character(",".into()));
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert_eq!(state.active_modal(), state::ActiveModal::Settings);
        input.modifiers.ctrl = false;
        input.modifiers.shift = true;
        input.keys_pressed.push(anakot_ui::KeyAction::Character("?".into()));
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert_eq!(state.active_modal(), state::ActiveModal::Shortcuts);
        input.modifiers.shift = false;
        input.modifiers.ctrl = true;
        input.keys_pressed.push(anakot_ui::KeyAction::Character("f".into()));
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert!(state.shortcuts_ui.pending_focus_search);

        // Headless Shortcuts modal renders search, empty state, clear, and Done button.
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        let mut modal_input = InputState::new();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut modal_input, 1440.0, 900.0, 1.0);
        assert_eq!(modal_input.focused_field.as_deref(), Some("shortcuts:search"));
        assert!(renderer.hits.rect_of("shortcuts:done").is_some());

        state.shortcuts_ui.search_edit = anakot_ui::TextEditState::new("zzz_no_match", false);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("shortcuts:search_empty_clear").is_some());

        let clear_r = renderer.hits.rect_of("shortcuts:search_empty_clear").unwrap();
        let mut click_clear = InputState::new();
        click_clear.mouse_pos = [clear_r.x + 12.0, clear_r.y + 12.0];
        click_clear.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_clear, 1440.0, 900.0, 1.0);
        assert!(state.shortcuts_ui.search_edit.text.is_empty());
    }

    #[test]
    fn about_modal_menu_entry_and_gpu_info() {
        const {
            assert!(project_menu::MenuCapabilities::CURRENT.about);
        }
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let mut state = EditorState::new_demo(false);
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);

        state.toggle_project_menu();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let about_row = renderer
            .hits
            .rect_of("header_menu:about")
            .expect("About Anakot menu entry must be enabled");
        let mut click_about = InputState::new();
        click_about.mouse_pos = [about_row.x + 16.0, about_row.y + 10.0];
        click_about.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_about, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::About);
        assert!(
            state
                .gpu_adapter_summary
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
            "GPU adapter info must be populated"
        );

        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("about:check_updates").is_some());
        let close_r = renderer.hits.rect_of("about:close_btn").unwrap();
        let mut click_close = InputState::new();
        click_close.mouse_pos = [close_r.x + 12.0, close_r.y + 12.0];
        click_close.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_close, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::None);
    }

    #[test]
    fn project_lifecycle_dirty_tracking_and_confirm_unsaved_flows() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);

        // Fresh demo starts clean.
        let mut state = EditorState::new_demo(false);
        assert!(!state.is_dirty());

        // Mutating demo marks dirty; undo returns clean.
        state.add_track(anakot_core::TrackKind::Video);
        assert!(state.is_dirty());
        state.undo();
        assert!(!state.is_dirty());

        // Dirty demo close opens ConfirmUnsaved instead of exiting.
        state.add_track(anakot_core::TrackKind::Audio);
        assert!(state.is_dirty());
        state.request_exit();
        assert_eq!(state.active_modal(), state::ActiveModal::ConfirmUnsaved);
        assert!(!state.exit_requested);

        // Cancel keeps app open.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let cancel_r = renderer.hits.rect_of("confirm_unsaved:cancel").unwrap();
        let mut click = InputState::new();
        click.mouse_pos = [cancel_r.x + 12.0, cancel_r.y + 12.0];
        click.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::None);
        assert!(!state.exit_requested);

        // Save & Quit on demo delegates to SaveAs modal and exits after saving.
        let tmp = tempfile::tempdir().unwrap();
        state.request_exit();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let save_r = renderer.hits.rect_of("confirm_unsaved:save").unwrap();
        let mut click_save = InputState::new();
        click_save.mouse_pos = [save_r.x + 12.0, save_r.y + 12.0];
        click_save.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_save, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::SaveAs);
        assert_eq!(
            state.pending_after_save_as,
            Some(state::PendingUnsavedAction::CloseApp)
        );

        state.save_as_modal.name_edit.set_text("Saved On Quit");
        state
            .save_as_modal
            .location_edit
            .set_text(tmp.path().to_string_lossy().into_owned());
        let saved_dir = state.submit_save_as_modal().unwrap();
        assert!(saved_dir.join("project.json").is_file());
        assert!(state.exit_requested);
        assert!(!state.is_dirty());

        // Discard & Quit exits immediately without writing to disk.
        let mut dirty2 = EditorState::new_demo(false);
        dirty2.add_track(anakot_core::TrackKind::Video);
        dirty2.request_exit();
        assert_eq!(dirty2.active_modal(), state::ActiveModal::ConfirmUnsaved);
        dirty2.confirm_unsaved_discard();
        assert!(dirty2.exit_requested);
        assert!(dirty2.project_root.is_none());
    }

    #[test]
    fn project_lifecycle_new_open_save_save_as_and_watcher_retargeting() {
        let tmp = tempfile::tempdir().unwrap();
        let ext_dir = tmp.path().join("external");
        std::fs::create_dir_all(&ext_dir).unwrap();
        let ext_file = ext_dir.join("outside.mp4");
        std::fs::write(&ext_file, b"external media").unwrap();

        // New Project via modal creates folder, attaches watcher, starts clean.
        let mut state = EditorState::new_demo(false);
        state.open_new_project_modal();
        state.hub.new_modal.name_edit.set_text("Project A");
        state
            .hub
            .new_modal
            .location_edit
            .set_text(tmp.path().to_string_lossy().into_owned());
        let dir_a = state.submit_new_project_modal().unwrap();
        assert_eq!(state.project_root.as_deref(), Some(dir_a.as_path()));
        assert!(dir_a.join("project.json").is_file());
        assert!(dir_a.join("motion").is_dir());
        assert!(dir_a.join("assets").is_dir());
        assert!(!state.is_dirty());

        // Add local asset, motion scene, and external absolute media reference.
        std::fs::write(dir_a.join("assets/video/local.mp4"), b"local video").unwrap();
        let demo = anakot_core::create_demo_project();
        let scene = demo.motion_scenes.values().next().unwrap().clone();
        anakot_project::write_motion_scene(&dir_a, "motion/hero.motion.json", &scene).unwrap();
        state
            .motion_scenes
            .insert("motion/hero.motion.json".to_string(), scene);

        let mut next = state.manifest.clone();
        let mut c_local = anakot_core::Clip::new(
            "c-local",
            "track-v1",
            anakot_core::TrackKind::Video,
            "Local",
            0.0,
            2.0,
        );
        c_local.source_path = Some("assets/video/local.mp4".to_string());
        let mut c_ext = anakot_core::Clip::new(
            "c-ext",
            "track-v1",
            anakot_core::TrackKind::Video,
            "External",
            2.0,
            2.0,
        );
        c_ext.source_path = Some(ext_file.to_string_lossy().into_owned());
        next.clips.push(c_local);
        next.clips.push(c_ext);
        state.commit_manifest(next);
        assert!(!state.is_dirty(), "auto-save keeps disk project clean");

        // Save As copies motion + local assets, leaves external ref, retargets watcher.
        let dir_b = tmp.path().join("Project B");
        let saved_b = state.save_project_as_to(&dir_b, Some("Project B")).unwrap();
        assert_eq!(state.project_root.as_deref(), Some(saved_b.as_path()));
        assert_eq!(state.manifest.name, "Project B");
        assert!(saved_b.join("project.json").is_file());
        assert!(saved_b.join("motion/hero.motion.json").is_file());
        assert!(saved_b.join("assets/video/local.mp4").is_file());
        assert!(!saved_b.join("assets/video/outside.mp4").exists());
        assert!(!state.is_dirty());

        // External edit to old dir_a must NOT affect active state.
        let mut old_manifest = anakot_project::open_project(&dir_a).unwrap();
        old_manifest.name = "Old Folder Ignored".to_string();
        anakot_project::write_project_file(
            &dir_a,
            &anakot_project::serialize_manifest(&old_manifest).unwrap(),
        )
        .unwrap();

        // External edit to new dir_b MUST be picked up by retargeted watcher.
        let mut new_manifest = anakot_project::open_project(&saved_b).unwrap();
        new_manifest.name = "Externally Updated B".to_string();
        anakot_project::write_project_file(
            &saved_b,
            &anakot_project::serialize_manifest(&new_manifest).unwrap(),
        )
        .unwrap();
        let mut saw_update = false;
        for _ in 0..80 {
            let _ = state.poll_background_events();
            if state.manifest.name == "Externally Updated B" {
                saw_update = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            saw_update,
            "watcher must retarget to Project B after Save As (got `{}`)",
            state.manifest.name
        );

        // Open Project A back via typed-path fallback modal.
        state.open_hub_path_modal();
        state
            .hub
            .open_path_edit
            .set_text(dir_a.to_string_lossy().into_owned());
        state.submit_open_path_modal().unwrap();
        assert_eq!(state.project_root.as_deref(), Some(dir_a.as_path()));

        // Demo project Ctrl+S delegates to SaveAs; Ctrl+Shift+S opens SaveAs.
        let mut demo_state = EditorState::new_demo(false);
        let mut input = InputState::new();
        input.modifiers.ctrl = true;
        input.keys_pressed.push(anakot_ui::KeyAction::Character("s".into()));
        app::dispatch_global_shortcuts(&mut demo_state, &mut input);
        assert_eq!(demo_state.active_modal(), state::ActiveModal::SaveAs);
        demo_state.close_modal();
        input.modifiers.shift = true;
        input.keys_pressed.push(anakot_ui::KeyAction::Character("s".into()));
        app::dispatch_global_shortcuts(&mut demo_state, &mut input);
        assert_eq!(demo_state.active_modal(), state::ActiveModal::SaveAs);
    }

    #[test]
    fn missing_media_scan_locate_sibling_relink_and_remove_clip() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let proj_dir = crate::welcome::create_welcome_project(tmp.path(), "Missing Test").unwrap();
        let recovery_dir = tmp.path().join("recovery");
        std::fs::create_dir_all(&recovery_dir).unwrap();
        let rec_a = recovery_dir.join("missing_a.mp4");
        let rec_b = recovery_dir.join("missing_b.mp4");
        std::fs::write(&rec_a, b"video a").unwrap();
        std::fs::write(&rec_b, b"video b").unwrap();

        let mut state = EditorState::open_folder(&proj_dir, false).unwrap();
        // Clean project reports all media present.
        state.open_find_missing_media();
        assert_eq!(state.active_modal(), state::ActiveModal::None);
        assert!(state
            .toast
            .as_ref()
            .is_some_and(|(m, _)| m.contains("All project media files are present")));

        // Add 4 missing clips (c1 & c2 exact same path, c3 sibling filename, c4 missing motion).
        let mut next = state.manifest.clone();
        for (id, src) in [
            ("c1", "assets/video/missing_a.mp4"),
            ("c2", "assets/video/missing_a.mp4"),
            ("c3", "/old/folder/missing_b.mp4"),
        ] {
            let mut c = anakot_core::Clip::new(
                id,
                "track-v1",
                anakot_core::TrackKind::Video,
                id,
                0.0,
                2.0,
            );
            c.source_path = Some(src.to_string());
            next.clips.push(c);
        }
        let mut c4 = anakot_core::Clip::new(
            "c4",
            "track-v2",
            anakot_core::TrackKind::Video,
            "Gone Motion",
            2.0,
            2.0,
        );
        c4.motion_scene = Some("motion/gone.motion.json".to_string());
        next.clips.push(c4);
        state.commit_manifest(next);

        state.open_find_missing_media();
        assert_eq!(state.active_modal(), state::ActiveModal::MissingMedia);
        assert_eq!(state.missing_media_items.len(), 4);

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("missing_media:locate:c1").is_some());
        assert!(renderer.hits.rect_of("missing_media:remove:c4").is_some());

        // Relinking c1 also relinks exact-match c2 and sibling-filename c3.
        let relinked = state.relink_missing_media("c1", &rec_a);
        assert_eq!(relinked, 3);
        assert_eq!(state.missing_media_items.len(), 1);
        assert_eq!(state.missing_media_items[0].clip_id, "c4");
        assert!(state.toast.as_ref().is_some_and(|(m, _)| m.contains('3')));

        // Removing final missing clip c4 via UI button auto-closes the modal.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let rm_r = renderer.hits.rect_of("missing_media:remove:c4").unwrap();
        let mut click_rm = InputState::new();
        click_rm.mouse_pos = [rm_r.x + 12.0, rm_r.y + 12.0];
        click_rm.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_rm, 1440.0, 900.0, 1.0);
        assert!(state.missing_media_items.is_empty());
        assert_eq!(state.active_modal(), state::ActiveModal::None);
        assert!(!state.manifest.clips.iter().any(|c| c.id == "c4"));
    }

    #[test]
    fn qa_interaction_matrix_pointer_keyboard_modals_and_shortcut_blocking() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);

        // 1. Project options menu -> keyboard submenu -> double Esc closes submenu then menu.
        state.toggle_project_menu();
        let mut nav = InputState::new();
        nav.keys_pressed = vec![
            anakot_ui::KeyAction::ArrowDown,
            anakot_ui::KeyAction::ArrowDown,
            anakot_ui::KeyAction::ArrowDown,
            anakot_ui::KeyAction::ArrowRight,
        ];
        app::dispatch_global_shortcuts(&mut state, &mut nav);
        assert!(state.project_menu_ui.submenu_open);
        nav.keys_pressed.push(anakot_ui::KeyAction::Escape);
        app::dispatch_global_shortcuts(&mut state, &mut nav);
        assert!(state.show_header_menu && !state.project_menu_ui.submenu_open);
        nav.keys_pressed.push(anakot_ui::KeyAction::Escape);
        app::dispatch_global_shortcuts(&mut state, &mut nav);
        assert!(!state.show_header_menu);

        // 2. Settings (Ctrl+,) -> visit all 5 categories via rail clicks.
        let mut input = InputState::new();
        input.modifiers.ctrl = true;
        input.keys_pressed.push(anakot_ui::KeyAction::Character(",".into()));
        app::dispatch_global_shortcuts(&mut state, &mut input);
        assert_eq!(state.active_modal(), state::ActiveModal::Settings);
        input.modifiers.ctrl = false;

        for (cat_key, expected) in [
            ("appearance", anakot_settings::PreferenceCategory::Appearance),
            ("general", anakot_settings::PreferenceCategory::General),
            ("performance", anakot_settings::PreferenceCategory::Performance),
            ("cache", anakot_settings::PreferenceCategory::Cache),
            ("integrations", anakot_settings::PreferenceCategory::Integrations),
            ("trust", anakot_settings::PreferenceCategory::Trust),
        ] {
            renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
            let r = renderer
                .hits
                .rect_of(&format!("settings:cat:{cat_key}"))
                .unwrap_or_else(|| panic!("missing category rail button {cat_key}"));
            let mut click = InputState::new();
            click.mouse_pos = [r.x + 16.0, r.y + 12.0];
            click.on_left_press();
            renderer.render_frame(&ctx, &target.view, &mut state, &mut click, 1440.0, 900.0, 1.0);
            assert_eq!(state.settings_ui.active_category, expected);
        }

        // Open Performance > GPU Preference choice popover & pick Power Saving (no global theme side effect).
        state
            .settings_ui
            .select_category(anakot_settings::PreferenceCategory::Performance);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let gpu_trig = renderer
            .hits
            .rect_of("settings:pref:gpu_power_preference")
            .expect("GPU Preference trigger must exist");
        let mut click_gpu = InputState::new();
        click_gpu.mouse_pos = [gpu_trig.x + 20.0, gpu_trig.y + 12.0];
        click_gpu.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_gpu, 1440.0, 900.0, 1.0);
        assert!(state.settings_ui.open_choice.is_some());

        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let opt_r = renderer
            .hits
            .rect_of("settings:choice:gpu_power_preference:opt:2")
            .expect("LowPower choice popover option must exist");
        let mut click_opt = InputState::new();
        click_opt.mouse_pos = [opt_r.x + 16.0, opt_r.y + 12.0];
        click_opt.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_opt, 1440.0, 900.0, 1.0);
        assert!(state.settings_ui.open_choice.is_none());
        assert_eq!(
            anakot_settings::PreferenceSource::choice::<anakot_settings::GpuPowerPreference>(
                &state.settings_store,
                anakot_settings::PreferenceId::GpuPowerPreference
            ),
            anakot_settings::GpuPowerPreference::LowPower
        );

        // Ctrl+F focuses Settings search; focused input blocks Space/V/C global shortcuts.
        let mut search_in = InputState::new();
        search_in.modifiers.ctrl = true;
        search_in.keys_pressed.push(anakot_ui::KeyAction::Character("f".into()));
        app::dispatch_global_shortcuts(&mut state, &mut search_in);
        search_in.modifiers.ctrl = false;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut search_in, 1440.0, 900.0, 1.0);
        assert_eq!(search_in.focused_field.as_deref(), Some("settings:search"));

        state.active_tool = anakot_core::TimelineTool::Pointer;
        search_in.keys_pressed = vec![
            anakot_ui::KeyAction::Space,
            anakot_ui::KeyAction::Character("c".into()),
            anakot_ui::KeyAction::Character("v".into()),
        ];
        app::dispatch_global_shortcuts(&mut state, &mut search_in);
        assert!(!state.is_playing);
        assert_eq!(state.active_tool, anakot_core::TimelineTool::Pointer);
        state.settings_ui.search_edit = anakot_ui::TextEditState::new("gpu", false);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("settings:pref:gpu_power_preference").is_some());
        state.close_modal();

        // 3. Shortcuts modal (?) -> Ctrl+F focus -> Space blocked -> Esc clears search then closes.
        let mut sc_in = InputState::new();
        sc_in.modifiers.shift = true;
        sc_in.keys_pressed.push(anakot_ui::KeyAction::Character("?".into()));
        app::dispatch_global_shortcuts(&mut state, &mut sc_in);
        assert_eq!(state.active_modal(), state::ActiveModal::Shortcuts);
        sc_in.modifiers.shift = false;
        sc_in.modifiers.ctrl = true;
        sc_in.keys_pressed.push(anakot_ui::KeyAction::Character("f".into()));
        app::dispatch_global_shortcuts(&mut state, &mut sc_in);
        sc_in.modifiers.ctrl = false;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut sc_in, 1440.0, 900.0, 1.0);
        assert_eq!(sc_in.focused_field.as_deref(), Some("shortcuts:search"));
        sc_in.keys_pressed.push(anakot_ui::KeyAction::Space);
        app::dispatch_global_shortcuts(&mut state, &mut sc_in);
        assert!(!state.is_playing);
        state.shortcuts_ui.search_edit.set_text("ripple");
        state.handle_shortcuts_escape();
        assert_eq!(state.active_modal(), state::ActiveModal::Shortcuts);
        assert!(state.shortcuts_ui.search_edit.text.is_empty());
        state.handle_shortcuts_escape();
        assert_eq!(state.active_modal(), state::ActiveModal::None);

        // 4. About modal renders GPU info and closes.
        state.open_about_modal();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(state.gpu_adapter_summary.as_deref().is_some_and(|s| !s.is_empty()));
        let about_close = renderer.hits.rect_of("about:close_btn").unwrap();
        let mut click_about_close = InputState::new();
        click_about_close.mouse_pos = [about_close.x + 12.0, about_close.y + 12.0];
        click_about_close.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_about_close, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::None);

        // 5. Missing Media modal rescan and close.
        let mut next = state.manifest.clone();
        let mut miss = anakot_core::Clip::new(
            "qa-miss",
            "track-v1",
            anakot_core::TrackKind::Video,
            "missing.mp4",
            0.0,
            2.0,
        );
        miss.source_path = Some("assets/video/qa-missing.mp4".to_string());
        next.clips.push(miss);
        state.commit_manifest(next);
        state.open_find_missing_media();
        assert_eq!(state.active_modal(), state::ActiveModal::MissingMedia);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("missing_media:rescan").is_some());
        let mm_close = renderer.hits.rect_of("missing_media:close_btn").unwrap();
        let mut click_mm_close = InputState::new();
        click_mm_close.mouse_pos = [mm_close.x + 12.0, mm_close.y + 12.0];
        click_mm_close.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_mm_close, 1440.0, 900.0, 1.0);
        assert_eq!(state.active_modal(), state::ActiveModal::None);

        // 6. ConfirmUnsaved cancel keeps open; discard exits.
        state.request_exit();
        assert_eq!(state.active_modal(), state::ActiveModal::ConfirmUnsaved);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let c_btn = renderer.hits.rect_of("confirm_unsaved:cancel").unwrap();
        let mut click_c = InputState::new();
        click_c.mouse_pos = [c_btn.x + 12.0, c_btn.y + 12.0];
        click_c.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_c, 1440.0, 900.0, 1.0);
        assert!(!state.exit_requested);
        state.request_exit();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let d_btn = renderer.hits.rect_of("confirm_unsaved:discard").unwrap();
        let mut click_d = InputState::new();
        click_d.mouse_pos = [d_btn.x + 12.0, d_btn.y + 12.0];
        click_d.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_d, 1440.0, 900.0, 1.0);
        assert!(state.exit_requested);
    }

    #[test]
    fn qa_resilience_corrupt_backup_readonly_toast_0600_cache_and_ffmpeg() {
        let tmp = tempfile::tempdir().unwrap();

        // 1. Corrupt settings.json creates .bak backup, warns, and recovers defaults.
        let corrupt_path = tmp.path().join("settings.json");
        std::fs::write(&corrupt_path, b"{ broken json !!!").unwrap();
        let mut corrupt_store = anakot_settings::SettingsStore::open(&corrupt_path);
        let warns = corrupt_store.take_warnings();
        assert!(warns
            .iter()
            .any(|w| matches!(w, anakot_settings::SettingsWarning::CorruptFile { .. })));
        assert!(tmp.path().join("settings.json.bak").is_file());
        assert_eq!(
            anakot_settings::PreferenceSource::int(
                &corrupt_store,
                anakot_settings::PreferenceId::CaptionFontSize
            ),
            48
        );

        // 2. Read-only / unwritable config directory surfaces save error + toast.
        let ro_dir = tmp.path().join("readonly-cfg");
        std::fs::create_dir_all(&ro_dir).unwrap();
        #[cfg(unix)]
        struct RestorePerms(std::path::PathBuf);
        #[cfg(unix)]
        impl Drop for RestorePerms {
            fn drop(&mut self) {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }
        #[cfg(unix)]
        let _restore = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            RestorePerms(ro_dir.clone())
        };

        let mut state = EditorState::new_demo(false);
        let mut target_settings = ro_dir.join("settings.json");
        // If running in an environment where 0o555 is still writable (e.g. root),
        // use the directory path itself so atomic save deterministically fails.
        let mut probe_store = anakot_settings::SettingsStore::open(&target_settings);
        if probe_store.save().is_ok() {
            let _ = std::fs::remove_file(&target_settings);
            target_settings = ro_dir.clone();
        }
        state.set_settings_store_path(target_settings);
        let _ = state.set_preference(
            anakot_settings::PreferenceId::ShowGuides,
            anakot_settings::PreferenceValue::Bool(true),
        );
        assert!(
            state.settings_ui.save_status.starts_with("Save failed:"),
            "expected Save failed status, got `{}`",
            state.settings_ui.save_status
        );
        assert!(
            state
                .toast
                .as_ref()
                .is_some_and(|(m, _)| m.contains("Could not save settings")),
            "expected save failure toast, got {:?}",
            state.toast
        );

        // 3. secrets.json uses 0600 permissions and never leaks into settings.json.
        let secrets_path = tmp.path().join("secrets.json");
        let isolated_settings = tmp.path().join("isolated-settings.json");
        state.set_settings_store_path(isolated_settings.clone());
        state.tts_secrets_path_override = Some(secrets_path.clone());
        state.tts_env_key_override = Some(None);
        state.save_tts_api_key("AIzaSyQA_RESILIENCE_KEY_5555").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&secrets_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let settings_text = std::fs::read_to_string(&isolated_settings).unwrap_or_default();
        assert!(!settings_text.contains("AIzaSyQA_RESILIENCE_KEY_5555"));

        // 4. Cache traversal rejection.
        let allowed = tmp.path().join("cache-root");
        std::fs::create_dir_all(&allowed).unwrap();
        assert!(
            cache_manager::validate_cache_target_within(&allowed.join(".."), &allowed).is_err()
        );
        assert!(cache_manager::validate_cache_target_within(tmp.path(), &allowed).is_err());

        // 5. Invalid FFmpeg override path fails cleanly.
        let bad_ffmpeg = tmp.path().join("does-not-exist-ffmpeg");
        assert!(anakot_media::waveform::probe_ffmpeg_version(Some(&bad_ffmpeg)).is_err());
    }

    #[test]
    fn phase9_code_theme_live_highlighting_and_persistence() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let settings_path = tmp.path().join("settings.json");
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(settings_path.clone());
        assert_eq!(state.code_theme(), anakot_settings::CodeTheme::CatppuccinMocha);

        state
            .set_preference(
                anakot_settings::PreferenceId::CodeTheme,
                anakot_settings::PreferenceValue::Text("catppuccin_latte".into()),
            )
            .unwrap();
        assert_eq!(state.code_theme(), anakot_settings::CodeTheme::CatppuccinLatte);

        state
            .set_preference(
                anakot_settings::PreferenceId::CodeTheme,
                anakot_settings::PreferenceValue::Text("nord".into()),
            )
            .unwrap();
        let reopened = anakot_settings::SettingsStore::open(&settings_path);
        use anakot_settings::PreferenceSource;
        assert_eq!(
            reopened.choice::<anakot_settings::CodeTheme>(anakot_settings::PreferenceId::CodeTheme),
            anakot_settings::CodeTheme::Nord
        );

        // Render Settings → Appearance (scrolled to CodeTheme) and AI streaming live preview.
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);

        state.open_settings_at(anakot_settings::PreferenceCategory::Appearance);
        state.settings_ui.scroll_y = 260.0;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(
            renderer.hits.rect_of("settings:pref:code_theme").is_some(),
            "Code Theme preference row must be reachable on Appearance"
        );
        state.close_modal();

        state.select_workspace_preset(anakot_ui::WorkspacePreset::Ai);
        state.chat.seed_demo_streaming_state();
        // Frame 1 measures transcript height and sets scroll_y via auto_scroll_bottom;
        // frame 2 renders the live code preview inside transcript_rect regardless of font metrics.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("chat:toggle_code_preview").is_some());
    }

    #[test]
    fn phase9_project_trust_gates_ai_chat_and_mutating_mcp_commands() {
        use anakot_mcp::bridge::LiveBridgeCommand;
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let settings_path = tmp.path().join("settings.json");
        let project_dir = tmp.path().join("untrusted_proj");
        std::fs::create_dir_all(&project_dir).unwrap();

        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(settings_path.clone());
        state.project_root = Some(project_dir.clone());
        state.layout_cfg.show_ai_panel = true;

        // Opt-in default: Project Trust starts disabled so existing workflows stay unlocked.
        assert!(!state.require_project_trust());
        assert!(state.is_active_project_trusted());

        // Enable Project Trust: untrusted disk project blocks AI submit & mutating MCP.
        state
            .set_preference(
                anakot_settings::PreferenceId::RequireProjectTrust,
                anakot_settings::PreferenceValue::Bool(true),
            )
            .unwrap();
        assert!(!state.is_active_project_trusted());

        state.chat.composer.set_text("add a title card");
        assert!(!state.submit_ai_composer());
        assert!(state.handle_mcp_command(LiveBridgeCommand::Ping).ok);
        assert!(state.handle_mcp_command(LiveBridgeCommand::GetStudioStatus).ok);
        assert!(
            !state
                .handle_mcp_command(LiveBridgeCommand::CommitManifest {
                    manifest: state.manifest.clone(),
                    toast: None,
                    pulse_clip_ids: Vec::new(),
                    focus_time_sec: None,
                    focus_label: None,
                })
                .ok
        );
        assert!(
            !state
                .handle_mcp_command(LiveBridgeCommand::ControlStudio(
                    anakot_mcp::bridge::StudioControlAction::Undo,
                ))
                .ok
        );
        let sample_scene: anakot_core::MotionScene =
            serde_json::from_value(serde_json::json!({ "duration": 5.0 })).unwrap();
        assert!(
            !state
                .handle_mcp_command(LiveBridgeCommand::UpsertMotionScene {
                    relative_path: "motion/test.json".into(),
                    scene: sample_scene,
                })
                .ok
        );

        // Render Studio frame, confirm Trust banner appears, and click Trust Folder.
        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        let trust_btn = renderer
            .hits
            .rect_of("chat:trust_project")
            .expect("untrusted banner must show Trust Folder button");
        let mut click = InputState::new();
        click.mouse_pos = [trust_btn.x + 12.0, trust_btn.y + 10.0];
        click.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click, 1440.0, 900.0, 1.0);

        assert!(state.is_active_project_trusted());
        assert_eq!(state.trusted_sources().len(), 1);
        assert!(
            state
                .handle_mcp_command(LiveBridgeCommand::CommitManifest {
                    manifest: state.manifest.clone(),
                    toast: None,
                    pulse_clip_ids: Vec::new(),
                    focus_time_sec: None,
                    focus_label: None,
                })
                .ok
        );

        // Persisted in settings.json.
        let reopened = anakot_settings::SettingsStore::open(&settings_path);
        assert!(reopened.is_path_trusted(&project_dir));

        // Open Settings → Trust and remove the trusted folder via UI click.
        state.open_settings_at(anakot_settings::PreferenceCategory::Trust);
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("settings:pref:require_project_trust").is_some());
        let rm_btn = renderer
            .hits
            .rect_of("settings:trust:remove:0")
            .expect("trusted folder row must expose Remove button");
        let mut click_rm = InputState::new();
        click_rm.mouse_pos = [rm_btn.x + 12.0, rm_btn.y + 10.0];
        click_rm.on_left_press();
        renderer.render_frame(&ctx, &target.view, &mut state, &mut click_rm, 1440.0, 900.0, 1.0);
        assert!(!state.is_active_project_trusted());
        assert!(state.trusted_sources().is_empty());
    }

    #[test]
    fn phase9_cli_installer_card_renders_and_scrolls_on_integrations() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let mut state = EditorState::new_demo(false);
        state.set_settings_store_path(tmp.path().join("settings.json"));
        state.open_settings_at(anakot_settings::PreferenceCategory::Integrations);
        state.cli_install_status = cli_installer::CliInstallStatus::NotInstalled {
            target_link: tmp.path().join("anakot"),
        };

        let target = ctx.create_offscreen_target(1440, 900);
        let mut renderer = StudioRenderer::new(&ctx, target.format);

        // Top of Integrations keeps MCP + FFmpeg visible without scrolling.
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("settings:pref:mcp_enabled").is_some());
        assert!(renderer.hits.rect_of("settings:open_mcp").is_some());
        assert!(renderer.hits.rect_of("settings:pref:ffmpeg_binary_path").is_some());

        // Scroll down to expose CLI installer action.
        state.settings_ui.scroll_y = 200.0;
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("settings:cli:install").is_some());

        // Installed symlink exposes Remove action instead.
        state.cli_install_status = cli_installer::CliInstallStatus::Installed {
            link_path: tmp.path().join("anakot"),
            target_exe: tmp.path().join("anakot-bin"),
            on_path: true,
            is_symlink: true,
        };
        renderer.render_frame(&ctx, &target.view, &mut state, &mut InputState::new(), 1440.0, 900.0, 1.0);
        assert!(renderer.hits.rect_of("settings:cli:uninstall").is_some());
    }
}
