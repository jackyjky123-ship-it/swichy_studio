//! Auto-layout, child sizing, resize constraints, and visual layout grids.

use anakot_vector::{sanitize_dim, sanitize_f64, Color};
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_one_f64() -> f64 {
    1.0
}

/// Auto-layout flow mode on container nodes (`Frame`, `Section`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutMode {
    #[default]
    None,
    Horizontal,
    Vertical,
    Wrap,
    Grid,
}

/// Per-axis sizing mode for auto-layout containers and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisSizing {
    #[default]
    Fixed,
    Hug,
    Fill,
}

/// Main-axis item distribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MainAlign {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

/// Cross-axis item alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossAlign {
    #[default]
    Start,
    Center,
    End,
    Stretch,
    Baseline,
}

/// Wrapped line / grid track content alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentAlign {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

/// Single row or column track definition in `LayoutMode::Grid`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GridTrack {
    Fixed { size: f64 },
    Fr { weight: f64 },
    Hug,
}

impl GridTrack {
    pub fn sanitize(&mut self) {
        match self {
            Self::Fixed { size } => *size = sanitize_dim(*size),
            Self::Fr { weight } => *weight = sanitize_f64(*weight, 1.0, 0.01, 1000.0),
            Self::Hug => {}
        }
    }
}

/// Per-side container padding in stage pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutPadding {
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub bottom: f64,
    #[serde(default)]
    pub left: f64,
}

impl LayoutPadding {
    pub fn uniform(v: f64) -> Self {
        let p = sanitize_dim(v);
        Self {
            top: p,
            right: p,
            bottom: p,
            left: p,
        }
    }

    pub fn sanitize(&mut self) {
        self.top = sanitize_dim(self.top);
        self.right = sanitize_dim(self.right);
        self.bottom = sanitize_dim(self.bottom);
        self.left = sanitize_dim(self.left);
    }
}

/// Container auto-layout configuration (Figma-style semantics).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLayout {
    #[serde(default)]
    pub mode: LayoutMode,
    #[serde(default)]
    pub sizing_h: AxisSizing,
    #[serde(default)]
    pub sizing_v: AxisSizing,
    #[serde(default)]
    pub main_align: MainAlign,
    #[serde(default)]
    pub cross_align: CrossAlign,
    #[serde(default)]
    pub content_align: ContentAlign,
    #[serde(default)]
    pub padding: LayoutPadding,
    #[serde(default)]
    pub gap: f64,
    #[serde(default)]
    pub cross_gap: f64,
    #[serde(default)]
    pub strokes_included_in_layout: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<GridTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<GridTrack>,
}

impl Default for AutoLayout {
    fn default() -> Self {
        Self {
            mode: LayoutMode::None,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Fixed,
            main_align: MainAlign::Start,
            cross_align: CrossAlign::Start,
            content_align: ContentAlign::Start,
            padding: LayoutPadding::default(),
            gap: 0.0,
            cross_gap: 0.0,
            strokes_included_in_layout: false,
            columns: Vec::new(),
            rows: Vec::new(),
        }
    }
}

impl AutoLayout {
    pub fn sanitize(&mut self) {
        self.padding.sanitize();
        self.gap = sanitize_f64(self.gap, 0.0, -10_000.0, 10_000.0);
        self.cross_gap = sanitize_dim(self.cross_gap);
        for col in &mut self.columns {
            col.sanitize();
        }
        for row in &mut self.rows {
            row.sanitize();
        }
    }
}

/// Child-specific overrides when inside an auto-layout container.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildLayout {
    #[serde(default)]
    pub absolute: bool,
    #[serde(default)]
    pub sizing_h: AxisSizing,
    #[serde(default)]
    pub sizing_v: AxisSizing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<f64>,
    #[serde(default = "default_one_f64")]
    pub col_span: f64,
    #[serde(default = "default_one_f64")]
    pub row_span: f64,
}

impl Default for ChildLayout {
    fn default() -> Self {
        Self {
            absolute: false,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Fixed,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            col_span: 1.0,
            row_span: 1.0,
        }
    }
}

impl ChildLayout {
    pub fn sanitize(&mut self) {
        self.min_width = self.min_width.map(sanitize_dim);
        self.max_width = self.max_width.map(sanitize_dim);
        self.min_height = self.min_height.map(sanitize_dim);
        self.max_height = self.max_height.map(sanitize_dim);
        if let (Some(min_w), Some(max_w)) = (self.min_width, self.max_width) {
            if max_w < min_w {
                self.max_width = Some(min_w);
            }
        }
        if let (Some(min_h), Some(max_h)) = (self.min_height, self.max_height) {
            if max_h < min_h {
                self.max_height = Some(min_h);
            }
        }
        self.col_span = sanitize_f64(self.col_span, 1.0, 1.0, 64.0).round();
        self.row_span = sanitize_f64(self.row_span, 1.0, 1.0, 64.0).round();
    }
}

/// Single-axis constraint applied when a parent frame resizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstraintAxis {
    #[default]
    Min,
    Max,
    MinMax,
    Center,
    Scale,
}

/// Horizontal and vertical parent-resize constraints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Constraints {
    #[serde(default)]
    pub horizontal: ConstraintAxis,
    #[serde(default)]
    pub vertical: ConstraintAxis,
}

/// Visual layout guide geometry kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutGridKind {
    #[default]
    Grid,
    Columns,
    Rows,
}

/// Non-rendering visual layout grid overlay attached to a container node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutGrid {
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub kind: LayoutGridKind,
    pub color: Color,
    #[serde(default)]
    pub size: f64,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub gutter: f64,
    #[serde(default)]
    pub margin: f64,
    #[serde(default)]
    pub offset: f64,
}

impl LayoutGrid {
    pub fn sanitize(&mut self) {
        self.color.sanitize();
        self.size = sanitize_f64(self.size, 8.0, 1.0, 2000.0);
        self.count = self.count.min(256);
        self.gutter = sanitize_dim(self.gutter);
        self.margin = sanitize_dim(self.margin);
        self.offset = sanitize_f64(self.offset, 0.0, -10_000.0, 10_000.0);
    }
}
