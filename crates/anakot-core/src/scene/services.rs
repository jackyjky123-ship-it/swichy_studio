//! Dependency-inversion traits keeping `anakot-core` acyclic while letting
//! `anakot-text` and `anakot-layout` plug into shared command dispatch.

use crate::scene::node::{SceneStore, VectorNodeId};
use crate::scene::text_data::VectorTextData;

/// Measured bounding box returned by [`SceneTextMeasure`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextMeasureResult {
    pub width: f64,
    pub height: f64,
    pub baseline: f64,
    pub line_count: usize,
}

/// Text shaping/measurement contract injected by `anakot-text`.
pub trait SceneTextMeasure {
    fn measure_text(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        max_height: Option<f64>,
    ) -> TextMeasureResult;
}

/// Result summary emitted by [`SceneLayoutRunner`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayoutRunOutcome {
    pub updated_nodes: Vec<VectorNodeId>,
}

/// Auto-layout evaluation contract injected by `anakot-layout`.
pub trait SceneLayoutRunner {
    fn run_layout(
        &self,
        scene: &mut SceneStore,
        root_id: VectorNodeId,
        text_measure: &dyn SceneTextMeasure,
    ) -> LayoutRunOutcome;
}

/// Default no-op text measurer used in headless tests without `anakot-text`.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopTextMeasure;

impl SceneTextMeasure for NoopTextMeasure {
    fn measure_text(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        _max_height: Option<f64>,
    ) -> TextMeasureResult {
        let font_size = data.base_style.font_size.max(1.0);
        let lines: Vec<&str> = data.characters.split('\n').collect();
        let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        let raw_w = (max_chars as f64) * font_size * 0.56;
        let width = match max_width {
            Some(limit) if limit > 0.0 => raw_w.min(limit),
            _ => raw_w,
        };
        let line_count = lines.len().max(1);
        let line_h = font_size * data.base_style.line_height.max(0.5);
        TextMeasureResult {
            width,
            height: line_h * (line_count as f64),
            baseline: font_size * 0.8,
            line_count,
        }
    }
}

/// Default no-op layout runner used in headless tests without `anakot-layout`.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopLayoutRunner;

impl SceneLayoutRunner for NoopLayoutRunner {
    fn run_layout(
        &self,
        _scene: &mut SceneStore,
        _root_id: VectorNodeId,
        _text_measure: &dyn SceneTextMeasure,
    ) -> LayoutRunOutcome {
        LayoutRunOutcome::default()
    }
}
