//! Unified vector scene graph module (v3 schema, cel tracks, migration,
//! keyframe evaluation bridge, feature flags, and dependency-inversion traits).

pub mod cel;
pub mod layout_data;
pub mod migrate;
pub mod node;
pub mod services;
pub mod text_data;

pub use cel::{
    ResolvedVectorCel, VectorCelEntry, VectorCelInterpolation, VectorCelTrack,
    VectorPaletteSwatch,
};
pub use layout_data::{
    AutoLayout, AxisSizing, ChildLayout, ConstraintAxis, Constraints, ContentAlign, CrossAlign,
    GridTrack, LayoutGrid, LayoutGridKind, LayoutMode, LayoutPadding, MainAlign,
};
pub use migrate::{
    evaluate_vector_clip_at, migrate_manifest_v2_to_v3, migrate_paint_clip, migrate_shape_clip,
    migrate_text_clip, prepare_v3_save, EvaluatedVectorClip, MANIFEST_V3_VERSION,
};
pub use node::{
    BoolOpKind, DirtyFlags, DirtySet, MaskType, NodeKind, ParametricShapeKind, SceneError,
    SceneStore, VectorNode, VectorNodeId,
};
pub use services::{
    LayoutRunOutcome, NoopLayoutRunner, NoopTextMeasure, SceneLayoutRunner, SceneTextMeasure,
    TextMeasureResult,
};
pub use text_data::{
    ParagraphStyle, RunStyle, StyleRun, TextAutoResize, TextCase, TextDecoration,
    TextHorizontalAlign, TextListStyle, TextVerticalAlign, TextWrapStyle, VectorTextData,
    VectorTextDirection,
};
