//! Clean-room Design inspector panels (`ui_design`) emitting validated
//! `anakot_core::commands` actions for every control (zero dead controls).
//!
//! Modules stay decoupled from `crate::commands` / `crate::tools` so panels
//! can be wired directly into `EditorCommandRunner` and tested headlessly
//! against `anakot_core::commands::dispatch_command`.

pub mod effects_panel;
pub mod layout_panel;
pub mod paint_panel;
pub mod shape_panel;
pub mod stroke_panel;
pub mod typography_panel;

use anakot_core::VectorNodeId;
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::{
    draw_icon, draw_slider, draw_text_button, draw_toggle_switch, theme, ButtonTone, HitMap, Icon,
    InputState, TextAlign, TextEditState, TextRenderer, TextStyle,
};
use anakot_vector::{sanitize_f32, sanitize_f64, Color, VectorBlendMode};
use serde_json::Value;

/// Which paint stack an eyedropper or asset picker targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaintTarget {
    #[default]
    Fill,
    Stroke,
}

impl PaintTarget {
    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Stroke => "stroke",
        }
    }
}

/// High-level tool switch requested by a design panel without importing `crate::tools`.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignToolHint {
    Move,
    Pen,
    Text,
    Eyedropper,
}

/// Action returned by every interactive control across `ui_design`.
#[derive(Debug, Clone, PartialEq)]
pub enum DesignPanelAction {
    None,
    /// Dispatch a registered `anakot_core::commands` operation by ID.
    Command {
        id: String,
        params: Value,
    },
    /// Hint the host editor to activate a matching canvas tool.
    #[allow(dead_code)]
    SetTool(DesignToolHint),
    /// Begin interactive eyedropper sampling targeting a paint stack entry.
    PickEyedropper {
        node_id: VectorNodeId,
        target: PaintTarget,
        index: Option<usize>,
    },
    /// Open or focus the searchable font picker overlay.
    OpenFontSearch {
        node_id: VectorNodeId,
    },
    /// Open an asset picker dialog for an image/pattern paint entry.
    PickImageAsset {
        node_id: VectorNodeId,
        target: PaintTarget,
        index: usize,
    },
}

impl DesignPanelAction {
    pub fn command(id: impl Into<String>, params: Value) -> Self {
        Self::Command {
            id: id.into(),
            params,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

/// Active color picker color-model tab inside `paint_panel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorPickerMode {
    #[default]
    Hsb,
    Hex,
    Oklch,
}

/// Transient UI-only state shared across the 6 design inspector panels.
#[derive(Debug, Clone)]
pub struct DesignPanelState {
    pub paint_target: PaintTarget,
    pub active_fill_index: usize,
    pub active_stroke_index: usize,
    pub color_mode: ColorPickerMode,
    pub hex_input: TextEditState,
    pub corners_linked: bool,
    pub per_side_stroke_open: bool,
    pub active_effect_index: usize,
    pub selected_gradient_stop: usize,
    pub font_search_open: bool,
    pub font_search_query: TextEditState,
    pub active_slider_id: Option<String>,
    pub time_sec: f32,
}

impl Default for DesignPanelState {
    fn default() -> Self {
        Self {
            paint_target: PaintTarget::Fill,
            active_fill_index: 0,
            active_stroke_index: 0,
            color_mode: ColorPickerMode::Hsb,
            hex_input: TextEditState::new("#ffffff", false),
            corners_linked: true,
            per_side_stroke_open: false,
            active_effect_index: 0,
            selected_gradient_stop: 0,
            font_search_open: false,
            font_search_query: TextEditState::new("", false),
            active_slider_id: None,
            time_sec: 0.0,
        }
    }
}

/// Standard quick-pick swatches used by paint and effect color rows.
pub const DESIGN_SWATCHES: &[Color] = &[
    Color::from_rgba_f32(1.0, 1.0, 1.0, 1.0),
    Color::from_rgba_f32(0.804, 0.839, 0.957, 1.0),
    Color::from_rgba_f32(0.796, 0.651, 0.969, 1.0),
    Color::from_rgba_f32(0.537, 0.706, 0.980, 1.0),
    Color::from_rgba_f32(0.651, 0.890, 0.631, 1.0),
    Color::from_rgba_f32(0.980, 0.702, 0.529, 1.0),
    Color::from_rgba_f32(0.953, 0.545, 0.659, 1.0),
    Color::from_rgba_f32(0.067, 0.067, 0.106, 1.0),
];

/// Complete list of all 17 supported vector blend modes.
pub fn all_blend_modes() -> &'static [VectorBlendMode; 17] {
    &VectorBlendMode::ALL
}

/// Concise UI label for any [`VectorBlendMode`].
pub fn blend_mode_label(mode: VectorBlendMode) -> &'static str {
    match mode {
        VectorBlendMode::PassThrough => "Pass",
        VectorBlendMode::Normal => "Normal",
        VectorBlendMode::Darken => "Darken",
        VectorBlendMode::Multiply => "Multiply",
        VectorBlendMode::ColorBurn => "Burn",
        VectorBlendMode::Lighten => "Lighten",
        VectorBlendMode::Screen => "Screen",
        VectorBlendMode::ColorDodge => "Dodge",
        VectorBlendMode::Overlay => "Overlay",
        VectorBlendMode::SoftLight => "Soft",
        VectorBlendMode::HardLight => "Hard",
        VectorBlendMode::Difference => "Diff",
        VectorBlendMode::Exclusion => "Excl",
        VectorBlendMode::Hue => "Hue",
        VectorBlendMode::Saturation => "Sat",
        VectorBlendMode::Color => "Color",
        VectorBlendMode::Luminosity => "Lum",
    }
}

/// Sanitize a floating-point slider value to finite `[min, max]`.
#[inline]
pub fn clamp_finite_f64(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    sanitize_f64(value, fallback, min, max)
}

/// Sanitize a single-precision slider value to finite `[min, max]`.
#[inline]
pub fn clamp_finite_f32(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    sanitize_f32(value, fallback, min, max)
}

/// Draw a compact card header bar returning the next vertical `y` cursor.
pub fn draw_card_header(
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    x: f32,
    y: f32,
    w: f32,
    icon: Icon,
    title: &str,
) -> f32 {
    let pal = theme::active_theme();
    let r = UiRect::new(x, y, w, 28.0);
    ui.push_rounded_rect(r, pal.bg_card, pal.radius_control, pal.border_subtle, 1.0);
    draw_icon(
        ui,
        text,
        icon,
        UiRect::new(x + 8.0, y + 7.0, 14.0, 14.0),
        pal.accent_hover,
    );
    text.draw_label(
        ui,
        UiRect::new(x + 28.0, y, (w - 36.0).max(40.0), 28.0),
        title,
        TextStyle::ui_bold(11.0, pal.text_primary),
    );
    y + 34.0
}

/// Draw a labeled horizontal numeric scrubber bar supporting click and active drag.
#[allow(clippy::too_many_arguments)]
pub fn draw_labeled_scrubber(
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &InputState,
    state: &mut DesignPanelState,
    in_scroll: bool,
    id: &str,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    value_text: &str,
    value: f64,
    min: f64,
    max: f64,
) -> (Option<f64>, f32) {
    let pal = theme::active_theme();
    let val_w = 58.0;
    text.draw_label(
        ui,
        UiRect::new(x, y, (w - val_w - 6.0).max(32.0), 15.0),
        label,
        TextStyle::ui(10.5, pal.text_secondary),
    );
    text.draw_label(
        ui,
        UiRect::new(x + w - val_w, y, val_w, 15.0),
        value_text,
        TextStyle::mono(10.0, pal.text_primary).with_align(TextAlign::Right),
    );

    let span = (max - min).max(1e-6);
    let clamped = clamp_finite_f64(value, min, max, min);
    let norm = ((clamped - min) / span).clamp(0.0, 1.0) as f32;
    let rect = UiRect::new(x, y + 16.0, w, 16.0);
    let is_dragging = state.active_slider_id.as_deref() == Some(id) && input.mouse_down;
    let (started, ptr_t) = draw_slider(ui, hits, input, id, rect, norm, is_dragging, 8);
    if in_scroll && started {
        state.active_slider_id = Some(id.to_string());
    }
    let active = state.active_slider_id.as_deref() == Some(id);
    if active && !input.mouse_down {
        state.active_slider_id = None;
    }
    let next_val = if in_scroll && (started || (active && input.mouse_down)) {
        Some(clamp_finite_f64(min + f64::from(ptr_t) * span, min, max, clamped))
    } else {
        None
    };
    (next_val, y + 36.0)
}

/// Draw a labeled toggle switch row returning `Some(new_value)` when toggled.
#[allow(clippy::too_many_arguments)]
pub fn draw_pill_toggle_row(
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &InputState,
    in_scroll: bool,
    id: &str,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    value: bool,
) -> (Option<bool>, f32) {
    let pal = theme::active_theme();
    text.draw_label(
        ui,
        UiRect::new(x, y, (w - 44.0).max(32.0), 22.0),
        label,
        TextStyle::ui(10.5, pal.text_secondary),
    );
    let resp = draw_toggle_switch(
        ui,
        hits,
        input,
        id,
        UiRect::new(x + w - 38.0, y + 1.0, 38.0, 20.0),
        value,
        false,
        8,
    );
    let next = if in_scroll && resp.clicked {
        Some(!value)
    } else {
        None
    };
    (next, y + 26.0)
}

/// Draw a row of compact option pills returning `Some(selected_value)` on click.
#[allow(clippy::too_many_arguments)]
pub fn draw_mode_pills<T: Copy + PartialEq>(
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &InputState,
    in_scroll: bool,
    id: &str,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    options: &[(T, &str)],
    current: T,
) -> (Option<T>, f32) {
    let pal = theme::active_theme();
    let mut cursor_y = y;
    if !label.is_empty() {
        text.draw_label(
            ui,
            UiRect::new(x, cursor_y, w, 15.0),
            label,
            TextStyle::ui(10.5, pal.text_secondary),
        );
        cursor_y += 17.0;
    }
    let gap = 4.0;
    let count = options.len().max(1);
    let btn_w = ((w - gap * (count.saturating_sub(1) as f32)) / count as f32).max(22.0);
    let mut picked = None;
    for (idx, &(val, lbl)) in options.iter().enumerate() {
        let r = UiRect::new(x + idx as f32 * (btn_w + gap), cursor_y, btn_w, 22.0);
        let resp = draw_text_button(
            ui,
            text,
            hits,
            input,
            &format!("{id}:{idx}"),
            r,
            lbl,
            None,
            if val == current {
                ButtonTone::Active
            } else {
                ButtonTone::Subtle
            },
            5.0,
            8,
        );
        if in_scroll && resp.clicked {
            picked = Some(val);
        }
    }
    (picked, cursor_y + 27.0)
}

/// Draw a horizontal strip of quick-pick color swatches.
#[allow(clippy::too_many_arguments)]
pub fn draw_swatch_strip(
    ui: &mut UiBatchRenderer,
    hits: &mut HitMap,
    input: &InputState,
    in_scroll: bool,
    id: &str,
    x: f32,
    y: f32,
    w: f32,
    current: Color,
) -> (Option<Color>, f32) {
    let pal = theme::active_theme();
    let gap = 4.0;
    let n = DESIGN_SWATCHES.len() as f32;
    let sw_w = ((w - gap * (n - 1.0)) / n).clamp(12.0, 26.0);
    let mut picked = None;
    for (idx, &sw) in DESIGN_SWATCHES.iter().enumerate() {
        let r = UiRect::new(x + idx as f32 * (sw_w + gap), y, sw_w, 16.0);
        hits.register(format!("{id}:sw:{idx}"), r, 8);
        let selected = (current.r - sw.r).abs() < 0.03
            && (current.g - sw.g).abs() < 0.03
            && (current.b - sw.b).abs() < 0.03;
        ui.push_rounded_rect(
            r,
            sw.to_rgba_f32(),
            3.5,
            if selected { pal.accent } else { pal.border_subtle },
            if selected { 1.8 } else { 1.0 },
        );
        if in_scroll && r.contains(input.mouse_pos[0], input.mouse_pos[1]) && input.mouse_pressed {
            picked = Some(sw.with_alpha(current.a));
        }
    }
    (picked, y + 21.0)
}

#[cfg(test)]
pub(crate) mod test_util {
    use super::DesignPanelAction;
    use anakot_core::{
        dispatch_command, CommandServices, NodeKind, NoopLayoutRunner, NoopTextMeasure,
        ProjectManifest, SceneSelection, SceneStore, VectorNode, VectorNodeId,
    };

    pub fn make_manifest() -> ProjectManifest {
        ProjectManifest {
            version: "3.0.0".to_string(),
            id: "ui-design-test".to_string(),
            name: "UI Design Test".to_string(),
            root_dir: ".".to_string(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: Vec::new(),
            clips: Vec::new(),
            templates: Vec::new(),
            markers: None,
            start_frame: None,
            end_frame: None,
            preview_range: None,
            color_management: None,
            default_font_family: None,
            scene: SceneStore::default(),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    pub fn add_root_node(
        manifest: &mut ProjectManifest,
        name: &str,
        kind: NodeKind,
        width: f64,
        height: f64,
    ) -> VectorNodeId {
        let id = manifest.scene.alloc_id();
        let mut node = VectorNode::new(id, name, kind);
        node.transform.width = width;
        node.transform.height = height;
        manifest.scene.insert_root(node)
    }

    pub fn exec_action(
        manifest: &mut ProjectManifest,
        selection: &mut SceneSelection,
        action: DesignPanelAction,
    ) {
        let DesignPanelAction::Command { id, params } = action else {
            panic!("expected DesignPanelAction::Command, got {action:?}");
        };
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = CommandServices {
            text_measure: &ts,
            layout_runner: &ls,
        };
        dispatch_command(manifest, selection, &mut svc, &id, params)
            .unwrap_or_else(|e| panic!("command `{id}` failed: {e}"));
    }
}
