//! Core NLE project manifest, tracks, clips, transitions, modifiers, keyframes,
//! markers, media metadata, and export contracts.

use crate::background::BackgroundStripData;
use crate::modifiers::{AudioModifier, ClipTransitions, TransitionPreset, VisualModifier};
use crate::paint::PaintStripData;
use crate::scene::{migrate_manifest_v2_to_v3, SceneStore, VectorCelTrack, VectorNodeId};
use crate::shape::ShapeStripData;
use crate::text_style::{sanitize_text_strip_data, TextDirection, TextFontStyle};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

const MIN_DURATION: f64 = 0.001;
const MIN_SCALE: f64 = 0.001;

const IMAGE_EXTENSIONS: [&str; 11] = [
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".svg", ".tif", ".tiff", ".avif", ".ico",
];

fn default_one() -> f64 {
    1.0
}

fn default_version() -> String {
    "2.0.0".to_string()
}

/// Tolerant deserialization for extension enums: returns `None` on unknown
/// variants rather than rejecting a manifest.
fn deserialize_opt_tolerant<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: DeserializeOwned,
    D: Deserializer<'de>,
{
    let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(value) = raw else {
        return Ok(None);
    };
    Ok(serde_json::from_value::<T>(value).ok())
}

fn deserialize_opt_modifiers<'de, D>(deserializer: D) -> Result<Option<Vec<StripModifier>>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(value) = raw else {
        return Ok(None);
    };
    let Some(items) = value.as_array() else {
        return Ok(None);
    };
    if items.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let kept: Vec<StripModifier> = items
        .iter()
        .filter_map(|item| serde_json::from_value::<StripModifier>(item.clone()).ok())
        .collect();
    if kept.is_empty() {
        Ok(None)
    } else {
        Ok(Some(kept))
    }
}

fn deserialize_opt_wipe_transition<'de, D>(
    deserializer: D,
) -> Result<Option<WipeTransition>, D::Error>
where
    D: Deserializer<'de>,
{
    deserialize_opt_tolerant(deserializer)
}

fn deserialize_text_align<'de, D>(deserializer: D) -> Result<TextAlign, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .and_then(|value| serde_json::from_value::<TextAlign>(value).ok())
        .unwrap_or(TextAlign::Left))
}

/// Track kinds aligned with the native Shrimply-style NLE while keeping
/// backward-compatible serde aliases for legacy CutCode Studio manifests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    #[serde(
        alias = "a_cut",
        alias = "b_cut",
        alias = "motion_gfx",
        alias = "channel"
    )]
    Video,
    #[serde(alias = "voice", alias = "sound")]
    Audio,
    #[serde(alias = "text", alias = "subtitle")]
    Caption,
    #[serde(alias = "note")]
    Comment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripType {
    Movie,
    Image,
    Sound,
    Text,
    Shape,
    Paint,
    Background,
    Color,
    Adjustment,
    Effect,
    Motion,
    Meta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    None,
    Fade,
    Dissolve,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    ZoomIn,
    ZoomOut,
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionPlacement {
    Intro,
    Outro,
    Cut,
}

/// Native clip transition descriptor (`intro`, `outro`, or `cut`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub kind: TransitionKind,
    pub placement: TransitionPlacement,
    pub duration: f64,
    #[serde(default)]
    pub easing: EasingType,
    /// Optional expanded Shrimply-parity transition preset (defaults to `TransitionPreset::from(kind)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<TransitionPreset>,
    /// Whether intro and outro transitions are linked on this clip.
    #[serde(default)]
    pub linked: bool,
}

impl Transition {
    /// Return the active [`TransitionPreset`], falling back cleanly to legacy [`TransitionKind`].
    pub fn effective_preset(&self) -> TransitionPreset {
        self.preset.unwrap_or_else(|| TransitionPreset::from(self.kind))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectStripType {
    Crossfade,
    GammaCross,
    Wipe,
    Add,
    Subtract,
    Multiply,
    AlphaOver,
    AlphaUnder,
    ColorMix,
    Glow,
    GaussianBlur,
    Speed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    AlphaOver,
    Add,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
    ColorDodge,
    ColorBurn,
}

impl BlendMode {
    /// Primary Shrimply-parity blend modes exposed in the clip Inspector picker.
    pub const fn common_presets() -> &'static [Self] {
        &[
            Self::Normal,
            Self::Multiply,
            Self::Screen,
            Self::Overlay,
            Self::Add,
            Self::SoftLight,
            Self::Difference,
        ]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::AlphaOver => "Alpha Over",
            Self::Add => "Add",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Darken => "Darken",
            Self::Lighten => "Lighten",
            Self::SoftLight => "Soft Light",
            Self::HardLight => "Hard Light",
            Self::Difference => "Difference",
            Self::Exclusion => "Exclusion",
            Self::ColorDodge => "Color Dodge",
            Self::ColorBurn => "Color Burn",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripModifierType {
    BrightnessContrast,
    Blur,
    ColorBalance,
    Curves,
    HueCorrect,
    WhiteBalance,
    ToneMap,
    SoundEq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StripFilter {
    Nearest,
    #[default]
    Bilinear,
    Bicubic,
}

impl StripFilter {
    pub const ALL: [Self; 3] = [Self::Nearest, Self::Bilinear, Self::Bicubic];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Nearest => "Nearest",
            Self::Bilinear => "Bilinear",
            Self::Bicubic => "Bicubic",
        }
    }
}

/// Playback repeat behavior when a clip extends beyond its source duration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipRepeatMode {
    #[default]
    Hold,
    Loop,
    PingPong,
    None,
}

impl ClipRepeatMode {
    pub const ALL: [Self; 4] = [Self::Hold, Self::Loop, Self::PingPong, Self::None];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hold => "Hold",
            Self::Loop => "Loop",
            Self::PingPong => "Ping-Pong",
            Self::None => "None",
        }
    }
}

/// Video stabilization method configured in the Effect -> Stabilization card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipStabilizationMethod {
    #[default]
    Off,
    Translation,
    TranslationRotation,
    Perspective,
}

impl ClipStabilizationMethod {
    pub const ALL: [Self; 4] = [
        Self::Off,
        Self::Translation,
        Self::TranslationRotation,
        Self::Perspective,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Translation => "2D Translation",
            Self::TranslationRotation => "Trans + Rot",
            Self::Perspective => "Perspective",
        }
    }
}

fn default_shutter_angle() -> f64 {
    180.0
}

fn default_shutter_phase() -> f64 {
    -90.0
}

fn default_motion_blur_samples() -> u32 {
    8
}

/// Shutter-based motion blur configuration for a visual clip (`Angle`, `Phase`, `Samples`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipMotionBlur {
    #[serde(default)]
    pub enabled: bool,
    /// Shutter angle in degrees (`0.0..=360.0`, default `180.0`).
    #[serde(default = "default_shutter_angle")]
    pub shutter_angle: f64,
    /// Shutter phase in degrees (`-180.0..=180.0`, default `-90.0`).
    #[serde(default = "default_shutter_phase")]
    pub shutter_phase: f64,
    /// Temporal sub-frame samples (`2..=32`, default `8`).
    #[serde(default = "default_motion_blur_samples")]
    pub samples: u32,
}

impl Default for ClipMotionBlur {
    fn default() -> Self {
        Self {
            enabled: false,
            shutter_angle: default_shutter_angle(),
            shutter_phase: default_shutter_phase(),
            samples: default_motion_blur_samples(),
        }
    }
}

impl ClipMotionBlur {
    pub fn sanitized(&self) -> Self {
        Self {
            enabled: self.enabled,
            shutter_angle: if self.shutter_angle.is_finite() {
                self.shutter_angle.clamp(0.0, 360.0)
            } else {
                default_shutter_angle()
            },
            shutter_phase: if self.shutter_phase.is_finite() {
                self.shutter_phase.clamp(-180.0, 180.0)
            } else {
                default_shutter_phase()
            },
            samples: self.samples.clamp(2, 32),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StripColorTag {
    #[default]
    None,
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Indigo,
    Purple,
    Pink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WipeTransition {
    Single,
    Double,
    Iris,
    Clock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextValign {
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripEffect {
    #[serde(rename = "type")]
    pub effect_type: EffectStripType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_wipe_transition"
    )]
    pub transition: Option<WipeTransition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input2: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextOutline {
    pub width: f64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextShadow {
    pub dx: f64,
    pub dy: f64,
    pub blur: f64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStripData {
    pub text: String,
    pub size: f64,
    pub color: String,
    #[serde(default, deserialize_with = "deserialize_text_align")]
    pub align: TextAlign,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub valign: Option<TextValign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<TextOutline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<TextShadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub box_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub box_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub box_margin: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_families: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub font_style: Option<TextFontStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub direction: Option<TextDirection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_roundness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_distance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_direction_degrees: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_width: Option<f32>,
}

impl Default for TextStripData {
    fn default() -> Self {
        Self {
            text: String::new(),
            size: crate::text_style::DEFAULT_TEXT_FONT_SIZE as f64,
            color: "#f0f0f5".to_string(),
            align: TextAlign::Center,
            valign: None,
            wrap_width: None,
            outline: None,
            shadow: None,
            font_family: Some(crate::text_style::DEFAULT_TEXT_FONT_FAMILY.to_string()),
            bold: None,
            italic: None,
            box_enabled: Some(false),
            box_color: None,
            box_margin: None,
            font_families: None,
            font_style: None,
            font_weight: None,
            tracking: None,
            line_height: None,
            direction: None,
            background_roundness: None,
            shadow_distance: None,
            shadow_direction_degrees: None,
            shadow_width: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripModifier {
    pub id: String,
    #[serde(rename = "type")]
    pub modifier_type: StripModifierType,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_influence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue_shift: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sat_shift: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub val_shift: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub white_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_key: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq_bands: Option<Vec<f64>>,
}

/// Alias matching the native NLE naming (`Modifier`).
pub type Modifier = StripModifier;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripCrop {
    #[serde(default)]
    pub left: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub bottom: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub id: String,
    pub name: String,
    pub time: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolMode {
    Select,
    Cursor,
    Move,
    Rotate,
    Scale,
    Transform,
    Split,
    Blade,
    BoxSelect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorViewTransform {
    #[default]
    Standard,
    Agx,
    Filmic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRange {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub end: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorManagementSettings {
    #[serde(default)]
    pub view_transform: ColorViewTransform,
    #[serde(default)]
    pub exposure: f64,
    #[serde(default = "default_one")]
    pub gamma: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EasingType {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Spring,
    CubicBezier {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
}

/// Evaluate an easing curve for normalized progress `t` in `0.0..=1.0`.
pub fn eval_easing(easing: EasingType, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match easing {
        EasingType::Linear => t,
        EasingType::EaseIn => t * t * t,
        EasingType::EaseOut => {
            let u = 1.0 - t;
            1.0 - u * u * u
        }
        EasingType::EaseInOut => {
            if t < 0.5 {
                4.0 * t * t * t
            } else {
                let u = -2.0 * t + 2.0;
                1.0 - (u * u * u) / 2.0
            }
        }
        EasingType::Spring => {
            // Critically/lightly damped spring settling smoothly to 1.0.
            if t <= 0.0 {
                0.0
            } else if t >= 1.0 {
                1.0
            } else {
                let decay = (-6.0 * t).exp();
                let osc = (12.0 * t).cos() + 0.5 * (12.0 * t).sin();
                (1.0 - decay * osc).clamp(-0.25, 1.25)
            }
        }
        EasingType::CubicBezier { x1, y1, x2, y2 } => eval_cubic_bezier(x1, y1, x2, y2, t),
    }
}

fn eval_cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);
    // Solve B_x(u) = x via Newton-Raphson with bisection fallback.
    let sample_x = |u: f64| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u
    };
    let sample_dx = |u: f64| {
        let inv = 1.0 - u;
        3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2)
    };
    let sample_y = |u: f64| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
    };

    let mut lo = 0.0;
    let mut hi = 1.0;
    let mut u = x;
    for _ in 0..8 {
        let err = sample_x(u) - x;
        if err.abs() < 1e-6 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let d = sample_dx(u);
        if d.abs() > 1e-6 {
            let next = u - err / d;
            if next > lo && next < hi {
                u = next;
                continue;
            }
        }
        u = 0.5 * (lo + hi);
    }
    sample_y(u)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropValue {
    Bool(bool),
    Number(f64),
    String(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropFieldType {
    Text,
    Color,
    Number,
    Boolean,
    Select,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keyframe {
    pub id: String,
    pub time: f64,
    pub value: f64,
    #[serde(default)]
    pub easing: EasingType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorKeyframe {
    pub id: String,
    pub time: f64,
    pub value: [f32; 4],
    #[serde(default)]
    pub easing: EasingType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepKeyframe {
    pub id: String,
    pub time: f64,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipTransform {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "default_one")]
    pub scale: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_y: Option<f64>,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default = "default_one")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shear_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shear_y: Option<f64>,
}

impl Default for ClipTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            scale_x: None,
            scale_y: None,
            rotation: 0.0,
            opacity: 1.0,
            origin_x: None,
            origin_y: None,
            shear_x: None,
            shear_y: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropSchemaField {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: PropFieldType,
    pub default_value: PropValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframable: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateMeta {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub default_duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub prop_schema: Vec<PropSchemaField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratios: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub track_id: String,
    pub kind: TrackKind,
    pub name: String,
    pub timeline_start: f64,
    pub duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default)]
    pub source_in: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_duration: Option<f64>,
    /// Native declarative JSON motion scene path (e.g. `motion/scene-1.motion.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_scene: Option<String>,
    /// Legacy or alternate motion path (`motion/*.motion.json` or `motion/*.ts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_module: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<BTreeMap<String, PropValue>>,
    #[serde(default)]
    pub transform: ClipTransform,
    #[serde(default = "default_one")]
    pub volume: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_transition: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outro_transition: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_transition: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform_peaks: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframes: Option<BTreeMap<String, Vec<Keyframe>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_keyframes: Option<BTreeMap<String, Vec<ColorKeyframe>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_keyframes: Option<BTreeMap<String, Vec<StepKeyframe>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub strip_type: Option<StripType>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub blend_mode: Option<BlendMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub color_tag: Option<StripColorTag>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub effect: Option<StripEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextStripData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<ShapeStripData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<PaintStripData>,
    /// Root vector scene node ID referencing `ProjectManifest.scene` (v3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector: Option<VectorNodeId>,
    /// Cel-animation metadata for Paint clips stored inside `ProjectManifest.scene` (v3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector_cels: Option<VectorCelTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<BackgroundStripData>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_modifiers"
    )]
    pub modifiers: Option<Vec<StripModifier>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub filter: Option<StripFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_x: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_y: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<StripCrop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiply: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_clips: Option<Vec<Clip>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_group_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverse_frames: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_waveform: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_offset: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_start: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_end: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiply_alpha: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strobe: Option<f64>,
    /// Stackable GPU visual modifiers evaluated live in `anakot-gpu` & `anakot-export`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visual_modifiers: Vec<VisualModifier>,
    /// Stackable audio modifiers attached to audio clips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_modifiers: Vec<AudioModifier>,
    /// Optional structured Shrimply-parity intro/outro transitions bundle (`linked` + easing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions: Option<ClipTransitions>,
    /// Optional clip-level shutter motion blur (`Enabled`, `Angle`, `Phase`, `Samples`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<ClipMotionBlur>,
    /// Optional playback frame-rate override (`None` = Native).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<f64>,
    /// Playback repeat mode when clip extends beyond source length.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub repeat_mode: Option<ClipRepeatMode>,
    /// Stabilization method configured on this clip.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub stabilization: Option<ClipStabilizationMethod>,
}

impl Clip {
    /// Construct a minimal clip with sensible defaults.
    pub fn new(
        id: impl Into<String>,
        track_id: impl Into<String>,
        kind: TrackKind,
        name: impl Into<String>,
        timeline_start: f64,
        duration: f64,
    ) -> Self {
        Self {
            id: id.into(),
            track_id: track_id.into(),
            kind,
            name: name.into(),
            timeline_start: timeline_start.max(0.0),
            duration: duration.max(MIN_DURATION),
            source_path: None,
            source_in: 0.0,
            source_duration: None,
            motion_scene: None,
            motion_module: None,
            props: None,
            transform: ClipTransform::default(),
            volume: 1.0,
            muted: None,
            fade_in: None,
            fade_out: None,
            intro_transition: None,
            outro_transition: None,
            cut_transition: None,
            waveform_peaks: None,
            keyframes: None,
            color_keyframes: None,
            step_keyframes: None,
            color: None,
            notes: None,
            strip_type: None,
            blend_mode: None,
            locked: None,
            color_tag: None,
            effect: None,
            text: None,
            shape: None,
            paint: None,
            vector: None,
            vector_cels: None,
            background: None,
            modifiers: None,
            filter: None,
            flip_x: None,
            flip_y: None,
            crop: None,
            saturation: None,
            multiply: None,
            meta_clips: None,
            connected_group_id: None,
            reverse_frames: None,
            pan: None,
            show_waveform: None,
            sound_offset: None,
            hold_start: None,
            hold_end: None,
            color_width: None,
            color_height: None,
            multiply_alpha: None,
            strobe: None,
            visual_modifiers: Vec::new(),
            audio_modifiers: Vec::new(),
            transitions: None,
            motion_blur: None,
            frame_rate: None,
            repeat_mode: None,
            stabilization: None,
        }
    }

    /// End timestamp on the timeline (`timeline_start + duration`).
    pub fn timeline_end(&self) -> f64 {
        self.timeline_start + self.duration
    }

    /// Return the resolved motion scene path (`motion_scene` or `motion_module`).
    pub fn motion_path(&self) -> Option<&str> {
        self.motion_scene
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .or_else(|| self.motion_module.as_deref().filter(|p| !p.trim().is_empty()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    pub name: String,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub order: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectManifest {
    #[serde(default = "default_version")]
    pub version: String,
    pub id: String,
    pub name: String,
    pub root_dir: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub templates: Vec<TemplateMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers: Option<Vec<Marker>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_frame: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_frame: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_range: Option<PreviewRange>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_tolerant"
    )]
    pub color_management: Option<ColorManagementSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_font_family: Option<String>,
    /// Project-level vector scene graph (omitted from JSON when empty).
    #[serde(default, skip_serializing_if = "SceneStore::is_empty")]
    pub scene: SceneStore,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl ProjectManifest {
    /// Total duration of all clips on the timeline (seconds).
    pub fn duration_sec(&self) -> f64 {
        self.clips
            .iter()
            .filter(|c| c.duration.is_finite() && c.duration > 0.0)
            .map(|c| c.timeline_start.max(0.0) + c.duration)
            .fold(0.0_f64, f64::max)
    }
}

fn has_image_extension(source_path: Option<&str>) -> bool {
    let Some(path) = source_path else {
        return false;
    };
    let clean = path.split(['?', '#']).next().unwrap_or(path).to_lowercase();
    IMAGE_EXTENSIONS.iter().any(|ext| clean.ends_with(ext))
}

/// Infer the default `StripType` when `clip.strip_type` is omitted.
pub fn infer_strip_type(clip: &Clip) -> StripType {
    if clip.background.is_some() {
        return StripType::Background;
    }
    if clip.shape.is_some() {
        return StripType::Shape;
    }
    if clip.paint.is_some() || clip.vector_cels.is_some() {
        return StripType::Paint;
    }
    if clip.motion_path().is_some() {
        return StripType::Motion;
    }
    if clip.text.is_some() || clip.kind == TrackKind::Caption {
        return StripType::Text;
    }
    if clip.effect.is_some() {
        return StripType::Effect;
    }
    if clip.meta_clips.is_some() {
        return StripType::Meta;
    }
    if clip.vector.is_some() {
        return StripType::Shape;
    }
    match clip.kind {
        TrackKind::Audio => StripType::Sound,
        TrackKind::Video if has_image_extension(clip.source_path.as_deref()) => StripType::Image,
        TrackKind::Video => StripType::Movie,
        TrackKind::Caption | TrackKind::Comment => StripType::Text,
    }
}

fn legacy_derived_channels(tracks: &[Track]) -> HashMap<String, i32> {
    let mut indexed: Vec<(usize, &Track)> = tracks.iter().enumerate().collect();
    indexed.sort_by(|(idx_a, a), (idx_b, b)| a.order.cmp(&b.order).then_with(|| idx_a.cmp(idx_b)));

    let total = indexed.len() as i32;
    let mut result = HashMap::with_capacity(indexed.len());
    for (pos, (_, track)) in indexed.into_iter().enumerate() {
        result.insert(track.id.clone(), total - pos as i32);
    }
    result
}

/// Return the 1-based sequencer channel for `track` (higher composites on top).
pub fn channel_of_track(track: &Track, tracks: &[Track]) -> i32 {
    if let Some(ch) = track.channel {
        if ch >= 1 {
            return ch;
        }
    }
    let mut indexed: Vec<(usize, &Track)> = tracks.iter().enumerate().collect();
    indexed.sort_by(|(idx_a, a), (idx_b, b)| a.order.cmp(&b.order).then_with(|| idx_a.cmp(idx_b)));

    indexed
        .iter()
        .position(|(_, item)| item.id == track.id)
        .map(|pos| (indexed.len() - pos) as i32)
        .unwrap_or(1)
}

fn normalize_clip(clip: &mut Clip) {
    clip.timeline_start = if clip.timeline_start.is_finite() {
        clip.timeline_start.max(0.0)
    } else {
        0.0
    };
    clip.duration = if clip.duration.is_finite() && clip.duration > 0.0 {
        clip.duration
    } else {
        MIN_DURATION
    };
    clip.transform.scale = if clip.transform.scale.is_finite() {
        clip.transform.scale.max(MIN_SCALE)
    } else {
        1.0
    };
    if let Some(sx) = clip.transform.scale_x {
        clip.transform.scale_x = Some(if sx.is_finite() { sx.max(MIN_SCALE) } else { 1.0 });
    }
    if let Some(sy) = clip.transform.scale_y {
        clip.transform.scale_y = Some(if sy.is_finite() { sy.max(MIN_SCALE) } else { 1.0 });
    }
    clip.transform.opacity = if clip.transform.opacity.is_finite() {
        clip.transform.opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if let Some(shape) = &mut clip.shape {
        shape.sanitize();
    }
    if let Some(paint) = &mut clip.paint {
        paint.sanitize();
    }
    if let Some(text) = &mut clip.text {
        sanitize_text_strip_data(text);
    }
    if let Some(bg) = &mut clip.background {
        bg.sanitize();
    }
    if clip.strip_type.is_none() {
        clip.strip_type = Some(infer_strip_type(clip));
    }
    let max_trans = (clip.duration * 0.5).max(0.0);
    if let Some(t) = &mut clip.intro_transition {
        t.duration = if t.duration.is_finite() {
            t.duration.clamp(0.0, max_trans)
        } else {
            0.0
        };
    }
    if let Some(t) = &mut clip.outro_transition {
        t.duration = if t.duration.is_finite() {
            t.duration.clamp(0.0, max_trans)
        } else {
            0.0
        };
    }
    if let Some(tr) = &mut clip.transitions {
        tr.clamp_for_duration(clip.duration);
    }
    for vm in &mut clip.visual_modifiers {
        vm.sanitize();
    }
    for am in &mut clip.audio_modifiers {
        am.sanitize();
    }
    if let Some(effect) = &mut clip.effect {
        if let Some(blur) = effect.blur {
            effect.blur = Some(if blur.is_finite() {
                blur.clamp(0.0, 100.0)
            } else {
                0.0
            });
        }
    }
    if let Some(modifiers) = &mut clip.modifiers {
        for modifier in modifiers.iter_mut() {
            if let Some(brightness) = modifier.brightness {
                modifier.brightness = Some(if brightness.is_finite() {
                    brightness.clamp(-1.0, 1.0)
                } else {
                    0.0
                });
            }
            if let Some(contrast) = modifier.contrast {
                modifier.contrast = Some(if contrast.is_finite() {
                    contrast.clamp(-100.0, 100.0)
                } else {
                    0.0
                });
            }
            if let Some(blur) = modifier.blur {
                modifier.blur = Some(if blur.is_finite() {
                    blur.clamp(0.0, 100.0)
                } else {
                    0.0
                });
            }
            if let Some(influence) = modifier.mask_influence {
                modifier.mask_influence = Some(if influence.is_finite() {
                    influence.clamp(0.0, 1.0)
                } else {
                    1.0
                });
            }
        }
    }
    if let Some(saturation) = clip.saturation {
        clip.saturation = Some(if saturation.is_finite() {
            saturation.max(0.0)
        } else {
            1.0
        });
    }
    if let Some(multiply) = clip.multiply {
        clip.multiply = Some(if multiply.is_finite() {
            multiply.max(0.0)
        } else {
            1.0
        });
    }
    if let Some(pan) = clip.pan {
        clip.pan = Some(if pan.is_finite() {
            pan.clamp(-2.0, 2.0)
        } else {
            0.0
        });
    }
    if let Some(strobe) = clip.strobe {
        clip.strobe = Some(if strobe.is_finite() {
            strobe.max(1.0)
        } else {
            1.0
        });
    }
    if let Some(hold_start) = clip.hold_start {
        clip.hold_start = Some(if hold_start.is_finite() {
            hold_start.max(0.0)
        } else {
            0.0
        });
    }
    if let Some(hold_end) = clip.hold_end {
        clip.hold_end = Some(if hold_end.is_finite() {
            hold_end.max(0.0)
        } else {
            0.0
        });
    }
    if let Some(meta_clips) = &mut clip.meta_clips {
        for nested in meta_clips.iter_mut() {
            normalize_clip(nested);
        }
    }
}

/// Normalize a manifest in place (idempotent).
pub fn normalize_manifest(manifest: &mut ProjectManifest) {
    let derived = legacy_derived_channels(&manifest.tracks);
    let mut used = HashSet::new();
    let mut assigned: Vec<Option<i32>> = vec![None; manifest.tracks.len()];

    for (i, track) in manifest.tracks.iter().enumerate() {
        if let Some(raw) = track.channel {
            if raw >= 1 {
                let mut candidate = raw;
                while !used.insert(candidate) {
                    candidate += 1;
                }
                assigned[i] = Some(candidate);
            }
        }
    }
    for (i, track) in manifest.tracks.iter().enumerate() {
        if assigned[i].is_some() {
            continue;
        }
        let mut candidate = derived
            .get(&track.id)
            .copied()
            .unwrap_or((manifest.tracks.len() - i) as i32);
        if candidate < 1 {
            candidate = 1;
        }
        while !used.insert(candidate) {
            candidate += 1;
        }
        assigned[i] = Some(candidate);
    }
    for (track, channel) in manifest.tracks.iter_mut().zip(assigned) {
        track.channel = channel;
    }

    for clip in &mut manifest.clips {
        normalize_clip(clip);
    }

    if let Some(range) = &mut manifest.preview_range {
        range.start = if range.start.is_finite() {
            range.start.max(0.0)
        } else {
            0.0
        };
        range.end = if range.end.is_finite() {
            range.end.max(range.start)
        } else {
            range.start
        };
    }

    if let Some(cm) = &mut manifest.color_management {
        cm.exposure = if cm.exposure.is_finite() {
            cm.exposure.clamp(-10.0, 10.0)
        } else {
            0.0
        };
        cm.gamma = if cm.gamma.is_finite() {
            cm.gamma.clamp(0.1, 5.0)
        } else {
            1.0
        };
    }

    if let Some(markers) = &mut manifest.markers {
        for marker in markers.iter_mut() {
            marker.time = if marker.time.is_finite() {
                marker.time.max(0.0)
            } else {
                0.0
            };
        }
        markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    // Sanitize existing vector scene graph and clear dangling clip references.
    manifest.scene.sanitize();
    for clip in &mut manifest.clips {
        if let Some(vid) = clip.vector {
            if !manifest.scene.contains(vid) {
                clip.vector = None;
                clip.vector_cels = None;
            }
        }
        if let Some(cels) = &mut clip.vector_cels {
            if !manifest.scene.contains(cels.base_cel_id) {
                clip.vector_cels = None;
            } else {
                cels.cels
                    .retain(|entry| manifest.scene.contains(entry.root_node_id));
                cels.sanitize();
            }
        }
    }

    // Dual-safe Phases 1–8 bridge: populate `manifest.scene` + `clip.vector`
    // non-destructively while keeping legacy `shape`/`text`/`paint` fields intact.
    migrate_manifest_v2_to_v3(manifest);
    manifest.scene.sanitize();
}

/// Owned convenience wrapper around [`normalize_manifest`].
pub fn normalized_manifest(mut manifest: ProjectManifest) -> ProjectManifest {
    normalize_manifest(&mut manifest);
    manifest
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionFileEntry {
    pub relative_path: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaMetadata {
    pub asset_path: String,
    pub relative_path: String,
    pub file_name: String,
    pub kind: TrackKind,
    pub duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    pub has_video: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform_peaks: Option<Vec<f32>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceVideoInfo {
    pub id: String,
    pub source_path: String,
    pub file_name: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frame_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub project_root: String,
    pub manifest: ProjectManifest,
    pub output_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay_dir: Option<String>,
    pub include_motion_overlays: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crf: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportStatus {
    Preparing,
    Encoding,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgress {
    pub percent: f64,
    pub current_time_sec: f64,
    pub total_duration_sec: f64,
    pub status: ExportStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_kind_supports_native_and_legacy_serde_aliases() {
        assert_eq!(serde_json::to_string(&TrackKind::Video).unwrap(), "\"video\"");
        assert_eq!(serde_json::to_string(&TrackKind::Audio).unwrap(), "\"audio\"");
        assert_eq!(
            serde_json::to_string(&TrackKind::Caption).unwrap(),
            "\"caption\""
        );
        assert_eq!(
            serde_json::to_string(&TrackKind::Comment).unwrap(),
            "\"comment\""
        );

        for legacy_video in ["\"motion_gfx\"", "\"a_cut\"", "\"b_cut\"", "\"channel\""] {
            let parsed: TrackKind = serde_json::from_str(legacy_video).unwrap();
            assert_eq!(parsed, TrackKind::Video);
        }
        let parsed_voice: TrackKind = serde_json::from_str("\"voice\"").unwrap();
        assert_eq!(parsed_voice, TrackKind::Audio);
    }

    #[test]
    fn easing_curves_evaluate_endpoints_and_cubic_bezier() {
        for easing in [
            EasingType::Linear,
            EasingType::EaseIn,
            EasingType::EaseOut,
            EasingType::EaseInOut,
            EasingType::Spring,
            EasingType::CubicBezier {
                x1: 0.25,
                y1: 0.1,
                x2: 0.25,
                y2: 1.0,
            },
        ] {
            assert!((eval_easing(easing, 0.0) - 0.0).abs() < 1e-4);
            assert!((eval_easing(easing, 1.0) - 1.0).abs() < 1e-4);
        }
        assert!(eval_easing(EasingType::EaseOut, 0.5) > 0.5);
        assert!(eval_easing(EasingType::EaseIn, 0.5) < 0.5);
    }

    #[test]
    fn normalize_manifest_clamps_ranges_and_is_idempotent() {
        let mut clip = Clip::new("c1", "t1", TrackKind::Video, "Scene", -2.0, 4.0);
        clip.motion_scene = Some("motion/scene-1.motion.json".to_string());
        clip.transform.opacity = 1.8;
        clip.intro_transition = Some(Transition {
            kind: TransitionKind::Fade,
            placement: TransitionPlacement::Intro,
            duration: 9.0,
            easing: EasingType::EaseOut,
            preset: None,
            linked: false,
        });
        let mut manifest = ProjectManifest {
            version: "2.0.0".to_string(),
            id: "p1".to_string(),
            name: "Test".to_string(),
            root_dir: "/tmp/test".to_string(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: vec![Track {
                id: "t1".to_string(),
                kind: TrackKind::Video,
                name: "V1".to_string(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: None,
            }],
            clips: vec![clip],
            templates: Vec::new(),
            markers: Some(vec![
                Marker {
                    id: "m2".to_string(),
                    name: "Later".to_string(),
                    time: 5.0,
                    color: None,
                },
                Marker {
                    id: "m1".to_string(),
                    name: "Earlier".to_string(),
                    time: -1.0,
                    color: None,
                },
            ]),
            start_frame: None,
            end_frame: None,
            preview_range: None,
            color_management: None,
            default_font_family: None,
            scene: SceneStore::default(),
            created_at: String::new(),
            updated_at: String::new(),
        };

        normalize_manifest(&mut manifest);
        assert_eq!(manifest.tracks[0].channel, Some(1));
        assert_eq!(manifest.clips[0].timeline_start, 0.0);
        assert_eq!(manifest.clips[0].transform.opacity, 1.0);
        assert_eq!(manifest.clips[0].strip_type, Some(StripType::Motion));
        assert_eq!(manifest.clips[0].intro_transition.as_ref().unwrap().duration, 2.0);
        assert_eq!(manifest.markers.as_ref().unwrap()[0].id, "m1");
        assert_eq!(manifest.markers.as_ref().unwrap()[0].time, 0.0);

        let second = normalized_manifest(manifest.clone());
        assert_eq!(manifest, second);
    }

    #[test]
    fn old_manifest_without_shape_field_deserializes_cleanly() {
        let legacy_json = r#"{
            "version": "2.0.0",
            "id": "legacy-proj",
            "name": "Legacy Project",
            "rootDir": "/tmp/legacy",
            "width": 1920,
            "height": 1080,
            "fps": 30.0,
            "tracks": [
                { "id": "t1", "kind": "video", "name": "V1", "order": 0 }
            ],
            "clips": [
                {
                    "id": "c-legacy",
                    "trackId": "t1",
                    "kind": "video",
                    "name": "Old Footage",
                    "timelineStart": 0.0,
                    "duration": 5.0,
                    "sourcePath": "media/clip.mp4"
                }
            ]
        }"#;

        let mut manifest: ProjectManifest = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(manifest.clips.len(), 1);
        assert!(manifest.clips[0].shape.is_none());
        normalize_manifest(&mut manifest);
        assert_eq!(manifest.clips[0].strip_type, Some(StripType::Movie));

        // Serializing a non-shape clip omits `"shape"` from JSON.
        let serialized = serde_json::to_string(&manifest.clips[0]).unwrap();
        assert!(!serialized.contains("\"shape\""));
    }

    #[test]
    fn infer_strip_type_gives_shape_precedence() {
        let mut clip = Clip::new("c-shp", "t1", TrackKind::Video, "Badge", 0.0, 4.0);
        clip.shape = Some(ShapeStripData::default_for_canvas(1920, 1080));
        assert_eq!(infer_strip_type(&clip), StripType::Shape);

        // Even if other optional fields (motion_scene, text, effect, source_path) are set,
        // `clip.shape.is_some()` takes precedence when inferring StripType::Shape.
        clip.motion_scene = Some("motion/legacy.motion.json".into());
        clip.source_path = Some("assets/pic.png".into());
        assert_eq!(infer_strip_type(&clip), StripType::Shape);

        // Normalization also populates `strip_type = Some(StripType::Shape)` and sanitizes shape.
        clip.shape.as_mut().unwrap().width = -50.0;
        let mut manifest = ProjectManifest {
            version: "2.0.0".into(),
            id: "p-shp".into(),
            name: "Shape Test".into(),
            root_dir: "/tmp/shp".into(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: vec![Track {
                id: "t1".into(),
                kind: TrackKind::Video,
                name: "V1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: None,
            }],
            clips: vec![clip],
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
        };
        normalize_manifest(&mut manifest);
        assert_eq!(manifest.clips[0].strip_type, Some(StripType::Shape));
        assert_eq!(manifest.clips[0].shape.as_ref().unwrap().width, 1.0);
    }
}
