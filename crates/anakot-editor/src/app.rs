//! `winit 0.30` native desktop window application loop & keyboard shortcut
//! dispatcher for Anakot Studio.

use crate::renderer::StudioRenderer;
use crate::state::{CursorKind, EditorState};
use crate::ui_updater::UpdaterUiPhase;
use anakot_gpu::{GpuContext, SurfaceState};
use anakot_ui::{InputState, KeyAction, Modifiers};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId};

struct WindowGpu {
    window: Arc<Window>,
    ctx: GpuContext,
    surface: SurfaceState<'static>,
    renderer: StudioRenderer,
}

/// Top-level `winit` application handler owning `EditorState` and GPU surfaces.
pub struct AnakotApp {
    state: EditorState,
    input: InputState,
    gpu: Option<WindowGpu>,
    last_frame: Instant,
    initial_size: (u32, u32),
    last_cursor: CursorKind,
    last_title: String,
}

impl AnakotApp {
    pub fn new(state: EditorState, width: u32, height: u32) -> Self {
        Self {
            state,
            input: InputState::new(),
            gpu: None,
            last_frame: Instant::now(),
            initial_size: (width, height),
            last_cursor: CursorKind::Default,
            last_title: String::new(),
        }
    }

    pub fn run(self) -> Result<(), String> {
        crate::branding::sync_installed_desktop_icon();
        let event_loop = EventLoop::new().map_err(|e| format!("failed to create event loop: {e}"))?;
        event_loop.set_control_flow(ControlFlow::Wait);
        let mut app = self;
        event_loop
            .run_app(&mut app)
            .map_err(|e| format!("event loop error: {e}"))
    }

    /// Dispatch global studio keyboard shortcuts when no text field has focus.
    fn handle_global_shortcuts(&mut self) {
        dispatch_global_shortcuts(&mut self.state, &mut self.input);
    }
}

/// Dispatch global studio keyboard shortcuts when no text field has focus.
pub(crate) fn dispatch_global_shortcuts(state: &mut EditorState, input: &mut InputState) {
    if state.welcome_active {
        if input.focused_field.is_some() {
            return;
        }
        let mods = input.modifiers;
        let keys = std::mem::take(&mut input.keys_pressed);
        for key in keys {
            crate::shortcuts::dispatch_hub_shortcut(state, input, &key, mods);
        }
        return;
    }
    if input.focused_field.is_some() {
        return;
    }

    let modal_open = state.is_modal_open();
    if !modal_open && state.show_header_menu {
        let keys = std::mem::take(&mut input.keys_pressed);
        for key in keys {
            if !state.show_header_menu {
                break;
            }
            state.handle_project_menu_key(&key);
        }
        return;
    }

    let mods = input.modifiers;
    let keys = std::mem::take(&mut input.keys_pressed);
    for key in keys {
        crate::shortcuts::dispatch_studio_shortcut(state, input, &key, mods);
    }
}

impl ApplicationHandler for AnakotApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        #[allow(unused_mut)]
        let mut attrs = WindowAttributes::default()
            .with_title("Anakot Studio — Pure-Rust GPU NLE")
            .with_window_icon(crate::branding::window_icon())
            .with_inner_size(LogicalSize::new(
                self.initial_size.0 as f64,
                self.initial_size.1 as f64,
            ))
            .with_min_inner_size(LogicalSize::new(720.0, 480.0));
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            attrs = WindowAttributesExtX11::with_name(attrs, "anakot", "anakot");
            attrs = WindowAttributesExtWayland::with_name(attrs, "anakot", "anakot");
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                eprintln!("anakot: failed to create window: {err}");
                event_loop.exit();
                return;
            }
        };
        self.state.system_theme_is_light = window
            .theme()
            .map(|t| matches!(t, winit::window::Theme::Light));
        self.state.apply_settings();
        let phys = window.inner_size();
        match GpuContext::new_for_surface_with_power(
            Arc::clone(&window),
            phys.width.max(1),
            phys.height.max(1),
            self.state.gpu_wgpu_power_preference(),
        ) {
            Ok((ctx, surface)) => {
                self.state.set_gpu_adapter_info(&ctx.adapter_info());
                let renderer = StudioRenderer::new(&ctx, surface.format());
                window.request_redraw();
                self.gpu = Some(WindowGpu {
                    window,
                    ctx,
                    surface,
                    renderer,
                });
            }
            Err(err) => {
                eprintln!("anakot: failed to initialize wgpu surface: {err}");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let scale = self
            .gpu
            .as_ref()
            .map(|g| g.window.scale_factor() as f32)
            .unwrap_or(1.0);

        match event {
            WindowEvent::CloseRequested => {
                self.state.request_exit();
                if self.state.exit_requested {
                    event_loop.exit();
                } else if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            WindowEvent::Resized(new_size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.surface.resize(&gpu.ctx, new_size.width, new_size.height);
                    gpu.window.request_redraw();
                }
            }
            WindowEvent::ThemeChanged(new_theme) => {
                self.state.system_theme_is_light =
                    Some(matches!(new_theme, winit::window::Theme::Light));
                self.state.apply_settings();
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            WindowEvent::ModifiersChanged(mods) => {
                let s = mods.state();
                self.input.modifiers = Modifiers {
                    shift: s.shift_key(),
                    ctrl: s.control_key(),
                    alt: s.alt_key(),
                    meta: s.super_key(),
                };
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.mouse_pos = [position.x as f32 / scale, position.y as f32 / scale];
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => {
                        // Blur focused field unless re-focused by clicking it this frame.
                        self.input.blur();
                        self.input.on_left_press();
                    }
                    (MouseButton::Left, ElementState::Released) => {
                        self.input.on_left_release();
                    }
                    (MouseButton::Right, ElementState::Pressed) => {
                        self.input.right_pressed = true;
                    }
                    _ => {}
                }
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        self.input.wheel_delta[0] += x;
                        self.input.wheel_delta[1] += y;
                    }
                    MouseScrollDelta::PixelDelta(pos) => {
                        self.input.wheel_delta[0] += pos.x as f32 / 24.0;
                        self.input.wheel_delta[1] += pos.y as f32 / 24.0;
                    }
                }
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            WindowEvent::DroppedFile(path) => {
                if !self.state.welcome_active {
                    let over_ai_panel = self
                        .gpu
                        .as_ref()
                        .map(|g| {
                            let phys = g.window.inner_size();
                            let sf = g.window.scale_factor() as f32;
                            let lw = (phys.width.max(1) as f32) / sf;
                            self.state.layout_cfg.show_ai_panel
                                && self.input.mouse_pos[0] >= lw - self.state.layout_cfg.ai_panel_width
                        })
                        .unwrap_or(false);
                    if over_ai_panel && anakot_media::is_image_path(&path) {
                        self.state.attach_chat_image_from_path(&path);
                    } else {
                        self.state.import_media_paths_async(vec![path]);
                    }
                    if let Some(gpu) = &self.gpu {
                        gpu.window.request_redraw();
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    if let Some(action) = translate_key(&event.logical_key) {
                        self.input.keys_pressed.push(action);
                    }
                    if let Some(gpu) = &self.gpu {
                        gpu.window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = now.duration_since(self.last_frame).as_secs_f32();
                self.last_frame = now;

                self.handle_global_shortcuts();
                if self.state.exit_requested {
                    event_loop.exit();
                    return;
                }
                let _keep_animating = self.state.tick(dt);

                if let Some(gpu) = self.gpu.as_mut() {
                    let phys = gpu.window.inner_size();
                    let sf = gpu.window.scale_factor() as f32;
                    let lw = (phys.width.max(1) as f32) / sf;
                    let lh = (phys.height.max(1) as f32) / sf;

                    match gpu.surface.surface.get_current_texture() {
                        Ok(frame) => {
                            let view = frame
                                .texture
                                .create_view(&wgpu::TextureViewDescriptor::default());
                            let was_welcome = self.state.welcome_active;
                            let prev_layout_cfg = self.state.layout_cfg;
                            gpu.renderer.render_frame(
                                &gpu.ctx,
                                &view,
                                &mut self.state,
                                &mut self.input,
                                lw,
                                lh,
                                sf,
                            );
                            frame.present();
                            if self.state.cursor_kind != self.last_cursor {
                                self.last_cursor = self.state.cursor_kind;
                                let icon = match self.last_cursor {
                                    CursorKind::Default => CursorIcon::Default,
                                    CursorKind::ColResize => CursorIcon::ColResize,
                                    CursorKind::RowResize => CursorIcon::RowResize,
                                    CursorKind::NwseResize => CursorIcon::NwseResize,
                                    CursorKind::NeswResize => CursorIcon::NeswResize,
                                    CursorKind::Move => CursorIcon::Move,
                                    CursorKind::Grab => CursorIcon::Grab,
                                    CursorKind::Grabbing => CursorIcon::Grabbing,
                                    CursorKind::Crosshair => CursorIcon::Crosshair,
                                    CursorKind::Text => CursorIcon::Text,
                                    CursorKind::Eyedropper => CursorIcon::Crosshair,
                                };
                                gpu.window.set_cursor(icon);
                            }
                            let desired_title = if self.state.welcome_active {
                                "Anakot Studio — Projects".to_string()
                            } else {
                                format!("Anakot Studio — {}", self.state.manifest.name)
                            };
                            if desired_title != self.last_title {
                                self.last_title = desired_title.clone();
                                gpu.window.set_title(&desired_title);
                            }
                            if was_welcome != self.state.welcome_active
                                || prev_layout_cfg != self.state.layout_cfg
                            {
                                gpu.window.request_redraw();
                            }
                        }
                        Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                            gpu.surface.resize(&gpu.ctx, phys.width, phys.height);
                        }
                        Err(wgpu::SurfaceError::OutOfMemory) => {
                            event_loop.exit();
                        }
                        Err(_) => {}
                    }
                    self.input.end_frame();
                    if self.state.exit_requested {
                        event_loop.exit();
                    }
                }
            }
            _ => {}
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            let mut dirty = self.state.poll_background_events();
            if let Some(gpu) = self.gpu.as_mut() {
                if gpu.renderer.poll_media_decode() {
                    dirty = true;
                }
            }
            if dirty || self.is_animating() {
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.exit_requested {
            event_loop.exit();
            return;
        }
        let animating = self.is_animating();
        let decoding_media = self
            .gpu
            .as_ref()
            .is_some_and(|g| g.renderer.has_pending_media_decode());

        if animating {
            // Pace animations cleanly at ~60Hz with WaitUntil instead of ControlFlow::Poll
            // so Wayland/X11 input events & compositor pings are never starved!
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(16),
            ));
        } else if decoding_media {
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(16),
            ));
            if let Some(gpu) = self.gpu.as_mut() {
                if gpu.renderer.poll_media_decode() {
                    gpu.window.request_redraw();
                }
            }
        } else if self.state.has_background_watchers() {
            // Wake every 60ms so external ProjectWatcher edits, async dialogs/imports,
            // and provider/model probe results render promptly when idle.
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(60),
            ));
            if self.state.poll_background_events() {
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
        } else {
            // Drain any fast background event (such as a startup update check finishing
            // right before going idle) so it can never be stranded in an mpsc channel.
            if self.state.poll_background_events() {
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

impl AnakotApp {
    fn is_animating(&self) -> bool {
        let updater_animating = matches!(
            self.state.updater.phase,
            UpdaterUiPhase::Downloading { .. }
                | UpdaterUiPhase::Verifying { .. }
                | UpdaterUiPhase::Installing { .. }
        );
        self.state.is_playing
            || self.state.chat.is_working()
            || !self.state.ai_pulse_clips.is_empty()
            || self.state.toast.is_some()
            || self.state.tts_loading
            || self.state.export_loading
            || self.state.media_importing
            || updater_animating
            || self.state.active_drag.is_some()
            || self.input.focused_field.is_some()
    }
}

fn translate_key(key: &Key) -> Option<KeyAction> {
    match key {
        Key::Named(named) => match named {
            NamedKey::Backspace => Some(KeyAction::Backspace),
            NamedKey::Delete => Some(KeyAction::Delete),
            NamedKey::Enter => Some(KeyAction::Enter),
            NamedKey::Tab => Some(KeyAction::Tab),
            NamedKey::Escape => Some(KeyAction::Escape),
            NamedKey::ArrowLeft => Some(KeyAction::ArrowLeft),
            NamedKey::ArrowRight => Some(KeyAction::ArrowRight),
            NamedKey::ArrowUp => Some(KeyAction::ArrowUp),
            NamedKey::ArrowDown => Some(KeyAction::ArrowDown),
            NamedKey::Home => Some(KeyAction::Home),
            NamedKey::End => Some(KeyAction::End),
            NamedKey::Space => Some(KeyAction::Space),
            _ => None,
        },
        Key::Character(s) => {
            if s.is_empty() {
                None
            } else {
                Some(KeyAction::Character(s.to_string()))
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(state: &mut EditorState, input: &mut InputState, key: KeyAction) {
        input.keys_pressed.push(key);
        dispatch_global_shortcuts(state, input);
    }

    #[test]
    fn playback_speed_shortcuts_and_normal_reset() {
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();

        // L speeds up to 2x and starts playing with a toast hint.
        press(&mut state, &mut input, KeyAction::Character("l".into()));
        assert!((state.playback_speed - 2.0).abs() < 1e-6);
        assert!(state.is_playing);
        assert!(state.toast.is_some());

        // 1 resets playback speed to 1x without pausing.
        state.toast = None;
        press(&mut state, &mut input, KeyAction::Character("1".into()));
        assert!((state.playback_speed - 1.0).abs() < 1e-6);
        assert!(state.is_playing);
        assert!(state.toast.is_some());

        // J slows to 0.5x and starts playing with a toast hint.
        state.toast = None;
        press(&mut state, &mut input, KeyAction::Character("j".into()));
        assert!((state.playback_speed - 0.5).abs() < 1e-6);
        assert!(state.is_playing);
        assert!(state.toast.is_some());

        // K while playing at non-normal speed resets to 1x and pauses.
        state.toast = None;
        press(&mut state, &mut input, KeyAction::Character("k".into()));
        assert!((state.playback_speed - 1.0).abs() < 1e-6);
        assert!(!state.is_playing);
        assert!(state.toast.is_some());

        // Pressing K again resumes playback at 1x.
        press(&mut state, &mut input, KeyAction::Character("k".into()));
        assert!((state.playback_speed - 1.0).abs() < 1e-6);
        assert!(state.is_playing);
    }

    #[test]
    fn ctrl_1_toggles_inspector_without_changing_playback_speed() {
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();
        state.playback_speed = 2.0;
        let orig_inspector = state.layout_cfg.show_inspector;

        input.modifiers.ctrl = true;
        press(&mut state, &mut input, KeyAction::Character("1".into()));

        assert_eq!(state.layout_cfg.show_inspector, !orig_inspector);
        assert!((state.playback_speed - 2.0).abs() < 1e-6);
    }

    #[test]
    fn question_mark_toggles_shortcuts_modal_and_escape_closes() {
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();
        state.open_settings();

        // Shift + / produces '?' with shift modifier held.
        input.modifiers.shift = true;
        press(&mut state, &mut input, KeyAction::Character("?".into()));
        assert_eq!(state.active_modal(), crate::state::ActiveModal::Shortcuts);

        // Pressing ? again closes it.
        press(&mut state, &mut input, KeyAction::Character("?".into()));
        assert_eq!(state.active_modal(), crate::state::ActiveModal::None);

        // Re-open with ?, then close with Escape.
        press(&mut state, &mut input, KeyAction::Character("?".into()));
        assert_eq!(state.active_modal(), crate::state::ActiveModal::Shortcuts);
        input.modifiers.shift = false;
        press(&mut state, &mut input, KeyAction::Escape);
        assert_eq!(state.active_modal(), crate::state::ActiveModal::None);
    }
}
