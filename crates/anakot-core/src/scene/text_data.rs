//! Rich-text vector node data model supporting multi-span style runs,
//! variable font axes, OpenType features, paragraph layout, and auto-resize.

use crate::text_style::{
    TextDirection, TextFontStyle, DEFAULT_TEXT_FONT_FAMILY, DEFAULT_TEXT_FONT_SIZE,
    DEFAULT_TEXT_FONT_WEIGHT, DEFAULT_TEXT_LINE_HEIGHT,
};
use anakot_vector::{sanitize_f32, sanitize_f64, Color, Paint};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_one_f64() -> f64 {
    1.0
}

fn default_font_size() -> f64 {
    f64::from(DEFAULT_TEXT_FONT_SIZE)
}

fn default_font_weight() -> u16 {
    DEFAULT_TEXT_FONT_WEIGHT
}

fn default_line_height() -> f64 {
    f64::from(DEFAULT_TEXT_LINE_HEIGHT)
}

fn default_font_family() -> String {
    DEFAULT_TEXT_FONT_FAMILY.to_string()
}

/// Auto-sizing behavior for a vector text box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAutoResize {
    #[default]
    WidthAndHeight,
    Height,
    None,
}

/// Flow direction for a vector text node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorTextDirection {
    #[default]
    Horizontal,
    Vertical,
}

impl From<TextDirection> for VectorTextDirection {
    fn from(d: TextDirection) -> Self {
        match d {
            TextDirection::Horizontal => Self::Horizontal,
            TextDirection::Vertical => Self::Vertical,
        }
    }
}

/// Text case transformation applied at layout time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextCase {
    #[default]
    Original,
    Upper,
    Lower,
    Title,
    SmallCaps,
}

/// Line decoration applied to a text run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextDecoration {
    #[default]
    None,
    Underline,
    Strikethrough,
}

/// Line-wrapping algorithm preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextWrapStyle {
    #[default]
    Normal,
    Balance,
}

/// Paragraph list prefix style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextListStyle {
    #[default]
    None,
    Bullet,
    Numbered,
}

/// Horizontal text alignment within the text node bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextHorizontalAlign {
    #[default]
    Left,
    Center,
    Right,
    Justified,
}

/// Vertical text alignment within the text node bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextVerticalAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// Typographic styling applied to a character range (or as the default run style).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunStyle {
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback_families: Vec<String>,
    #[serde(default = "default_font_size")]
    pub font_size: f64,
    #[serde(default = "default_font_weight")]
    pub font_weight: u16,
    #[serde(default)]
    pub font_style: TextFontStyle,
    /// Extra tracking / letter spacing in stage pixels.
    #[serde(default)]
    pub tracking: f64,
    /// Line-height multiplier relative to `font_size`.
    #[serde(default = "default_line_height")]
    pub line_height: f64,
    #[serde(default)]
    pub decoration: TextDecoration,
    #[serde(default)]
    pub text_case: TextCase,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<Paint>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variable_axes: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub opentype_features: BTreeMap<String, bool>,
}

impl Default for RunStyle {
    fn default() -> Self {
        Self {
            font_family: default_font_family(),
            fallback_families: Vec::new(),
            font_size: default_font_size(),
            font_weight: default_font_weight(),
            font_style: TextFontStyle::Normal,
            tracking: 0.0,
            line_height: default_line_height(),
            decoration: TextDecoration::None,
            text_case: TextCase::Original,
            fills: vec![Paint::solid(Color::from_rgba_array([0.941, 0.941, 0.961, 1.0]))],
            variable_axes: BTreeMap::new(),
            opentype_features: BTreeMap::new(),
        }
    }
}

impl RunStyle {
    pub fn sanitize(&mut self) {
        if self.font_family.trim().is_empty() {
            self.font_family = default_font_family();
        }
        self.font_size = sanitize_f64(self.font_size, default_font_size(), 1.0, 512.0);
        self.font_weight = self.font_weight.clamp(100, 900);
        self.tracking = sanitize_f64(self.tracking, 0.0, -200.0, 400.0);
        self.line_height = sanitize_f64(self.line_height, default_line_height(), 0.5, 5.0);
        for fill in &mut self.fills {
            fill.sanitize();
        }
        for val in self.variable_axes.values_mut() {
            *val = sanitize_f32(*val, 0.0, -10_000.0, 10_000.0);
        }
    }
}

/// Byte-range override referencing a [`RunStyle`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleRun {
    pub start: usize,
    pub end: usize,
    pub style: RunStyle,
}

impl StyleRun {
    pub fn sanitize(&mut self, max_len: usize) {
        self.start = self.start.min(max_len);
        self.end = self.end.clamp(self.start, max_len);
        self.style.sanitize();
    }
}

/// Paragraph-level layout settings for a [`VectorTextData`] node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParagraphStyle {
    #[serde(default)]
    pub align: TextHorizontalAlign,
    #[serde(default)]
    pub valign: TextVerticalAlign,
    #[serde(default)]
    pub direction: VectorTextDirection,
    #[serde(default)]
    pub wrap_style: TextWrapStyle,
    #[serde(default)]
    pub list_style: TextListStyle,
    #[serde(default)]
    pub spacing: f64,
    #[serde(default)]
    pub indent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u32>,
    #[serde(default)]
    pub ellipsis: bool,
    #[serde(default = "default_one_f64")]
    pub paragraph_scale: f64,
}

impl Default for ParagraphStyle {
    fn default() -> Self {
        Self {
            align: TextHorizontalAlign::Left,
            valign: TextVerticalAlign::Top,
            direction: VectorTextDirection::Horizontal,
            wrap_style: TextWrapStyle::Normal,
            list_style: TextListStyle::None,
            spacing: 0.0,
            indent: 0.0,
            max_lines: None,
            ellipsis: false,
            paragraph_scale: 1.0,
        }
    }
}

impl ParagraphStyle {
    pub fn sanitize(&mut self) {
        self.spacing = sanitize_f64(self.spacing, 0.0, 0.0, 1000.0);
        self.indent = sanitize_f64(self.indent, 0.0, 0.0, 1000.0);
        if let Some(m) = self.max_lines {
            self.max_lines = Some(m.max(1));
        }
        self.paragraph_scale = sanitize_f64(self.paragraph_scale, 1.0, 0.1, 10.0);
    }
}

/// Complete rich-text payload stored inside `NodeKind::Text`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorTextData {
    #[serde(default)]
    pub characters: String,
    #[serde(default)]
    pub base_style: RunStyle,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<StyleRun>,
    #[serde(default)]
    pub paragraph: ParagraphStyle,
    #[serde(default)]
    pub auto_resize: TextAutoResize,
}

impl Default for VectorTextData {
    fn default() -> Self {
        Self {
            characters: String::new(),
            base_style: RunStyle::default(),
            runs: Vec::new(),
            paragraph: ParagraphStyle::default(),
            auto_resize: TextAutoResize::WidthAndHeight,
        }
    }
}

impl VectorTextData {
    pub fn sanitize(&mut self) {
        self.base_style.sanitize();
        let len = self.characters.len();
        for run in &mut self.runs {
            run.sanitize(len);
        }
        self.runs.retain(|r| r.end > r.start);
        self.runs.sort_by_key(|r| (r.start, r.end));
        self.paragraph.sanitize();
    }
}
