//! Pure-Rust core domain models, rational timebase, JSON Motion Scene Graph,
//! timeline editing/snapping engine, undo/redo history, and instant demo project.

pub mod agent;
pub mod background;
pub mod commands;
pub mod demo;
pub mod history;
pub mod modifiers;
pub mod motion_scene;
pub mod paint;
pub mod project;
pub mod scene;
pub mod shape;
pub mod text_style;
pub mod time;
pub mod timeline_edit;
pub mod timeline_snap;
pub mod tts;

pub use agent::{
    AgentChatEvent, AgentChatEventKind, AgentHistoryEntry, AgentHistoryRole, AgentHistoryStatus,
    AgentPromptRequest, AgentQuestion, AgentQuestionOption, AiModelInfo, AiProviderId,
    AiProviderInfo, AiThinkingLevelInfo, ChatImageAttachment, ClipboardImagePayload,
    LearnedSkillEntry, LearnedSkillKind, LearnedSkillProposal, ProjectPreferences, PtyExitEvent,
    PtyOutputEvent, SelectedObjectRef, VideoFormat, VoiceoverMode, CHAT_IMAGE_MAX_COUNT,
};
pub use background::{
    resolve_background_for_clip, BackgroundGenerator, BackgroundGeneratorKind,
    BackgroundStripData, CenteredLinesBg, CheckerboardBg, ColorGradientBg, GradientMode, GridBg,
    GridLineStyle, NoiseColorMode, NoiseDistribution, PerlinMode, PerlinNoiseBg, RainbowBg,
    RainbowMode, ResolvedBackground, SolidColorBg, TestPatternBg, TestPatternKind, VoronoiBg,
    VoronoiMode, WhiteNoiseBg, DEFAULT_BG_ACCENT_A, DEFAULT_BG_ACCENT_B, DEFAULT_BG_DARK,
    DEFAULT_BG_LIGHT, DEFAULT_BG_SOLID_COLOR,
};
pub use commands::{
    dispatch_command, list_commands, CommandCategory, CommandError, CommandOutcome,
    CommandServices, CommandSpec, SceneSelection,
};
pub use demo::{create_demo_project, DemoProjectBundle};
pub use scene::{
    evaluate_vector_clip_at, migrate_manifest_v2_to_v3, migrate_paint_clip, migrate_shape_clip,
    migrate_text_clip, prepare_v3_save, AutoLayout, AxisSizing, BoolOpKind, ChildLayout,
    ConstraintAxis, Constraints, ContentAlign, CrossAlign, DirtyFlags, DirtySet,
    EvaluatedVectorClip, GridTrack, LayoutGrid, LayoutGridKind, LayoutMode, LayoutPadding,
    LayoutRunOutcome, MainAlign, MaskType, NodeKind, NoopLayoutRunner, NoopTextMeasure,
    ParagraphStyle, ParametricShapeKind, ResolvedVectorCel, RunStyle, SceneError,
    SceneLayoutRunner, SceneStore, SceneTextMeasure, StyleRun, TextAutoResize, TextCase,
    TextDecoration, TextHorizontalAlign, TextListStyle, TextMeasureResult, TextVerticalAlign,
    TextWrapStyle, VectorCelEntry, VectorCelInterpolation, VectorCelTrack, VectorNode,
    VectorNodeId, VectorPaletteSwatch, VectorTextData, VectorTextDirection,
    MANIFEST_V3_VERSION,
};
pub use history::HistoryStack;
pub use modifiers::{
    add_audio_modifier, add_visual_modifier, audio_modifier_catalog, copy_modifiers,
    evaluate_clip_color_at, evaluate_clip_property_at, evaluate_clip_step_at,
    evaluate_motion_blur_modifiers, evaluate_visual_modifiers_at, has_color_keyframe_at,
    has_keyframe_at, has_step_keyframe_at,
    modifier_catalog, move_audio_modifier, move_visual_modifier, paste_modifiers,
    remove_audio_modifier, remove_visual_modifier, replace_clip_properties, reset_audio_modifier,
    reset_visual_modifier, set_clip_transitions, toggle_audio_modifier, toggle_color_keyframe,
    toggle_property_keyframe, toggle_step_keyframe, toggle_visual_modifier, update_audio_modifier,
    update_audio_modifier_param, update_visual_modifier, update_visual_modifier_param,
    visual_modifier_catalog, AudioFilterKind, AudioModifier, AudioModifierEffect, ClipTransitions,
    ModifierCatalogEntry, ModifierCategory, ModifierClipboard, ModifierParamKind,
    ModifierParamSpec, ModifierParamValue, ShapeMaskKind, TransitionPreset, VisualModifier,
    VisualModifierEffect,
};
pub use motion_scene::{
    evaluate_scene, ColorRgba, EvaluatedFrame, EvaluatedPrimitive, EvaluatedPrimitiveKind,
    LayerGradient, LayerKind, LayerStroke, LayerText, MotionLayer, MotionScene, ShaderQuadParams,
};
pub use paint::{
    append_stroke_point, apply_bucket_fill, compute_bucket_fill_loops, default_paint_palette,
    erase_swept_circle, hit_test_vertex, move_selected_vertex, point_in_fill_even_odd,
    remove_selected_vertex, resolve_paint_at, resolve_paint_data_at, BucketFillOutcome,
    PaintDrawing,
    PaintDrawingKeyframe, PaintFill, PaintFillOptions, PaintInterpolation, PaintPaletteEntry,
    PaintPoint, PaintStripData, PaintStroke, PaintStrokeOptions, PaintTaperMode,
    PaintTextureOptions, PaintTransform, PaintVertexRef, ResolvedPaintFrame,
    DEFAULT_FILL_CLOSURE_TOLERANCE, DEFAULT_PAINT_BLACK, DEFAULT_PAINT_WHITE,
    DEFAULT_STROKE_WIDTH,
};
pub use project::{
    channel_of_track, eval_easing, infer_strip_type, normalize_manifest, normalized_manifest,
    BlendMode, Clip, ClipMotionBlur, ClipRepeatMode, ClipStabilizationMethod, ClipTransform,
    ColorKeyframe, ColorManagementSettings, ColorViewTransform,
    EasingType, EffectStripType, ExportProgress, ExportRequest, ExportStatus, Keyframe, Marker,
    MediaMetadata, Modifier, MotionFileEntry, PreviewRange, ProjectManifest, PropFieldType,
    PropSchemaField, PropValue, ReferenceVideoInfo, StepKeyframe, StripColorTag, StripCrop,
    StripEffect, StripFilter, StripModifier, StripModifierType, StripType, TemplateMeta,
    TextAlign, TextOutline, TextShadow, TextStripData, TextValign, ToolMode, Track, TrackKind,
    Transition, TransitionKind, TransitionPlacement, WipeTransition,
};
pub use shape::{
    build_shape_motion_scene, resolve_shape_for_clip, shape_to_motion_scene, ResolvedShape,
    ResolvedShapeShadow, RoundingStrategy, ShapeKind, ShapeShadow, ShapeStripData, ShapeStroke,
    DEFAULT_ARROW_HEAD_LENGTH_PERCENT, DEFAULT_ARROW_SHAFT_WIDTH_PERCENT,
    DEFAULT_CROSS_ARM_THICKNESS_PERCENT, DEFAULT_ELLIPSE_COMPLETION_DEGREES,
    DEFAULT_ELLIPSE_INNER_RADIUS_PERCENT, DEFAULT_SHAPE_CORNER_RADIUS, DEFAULT_SHAPE_FILL,
    DEFAULT_SHAPE_HEIGHT, DEFAULT_SHAPE_SHADOW_COLOR, DEFAULT_SHAPE_SHADOW_DIRECTION_DEGREES,
    DEFAULT_SHAPE_STROKE_COLOR, DEFAULT_SHAPE_STROKE_WIDTH, DEFAULT_SHAPE_WIDTH,
    DEFAULT_STAR_INNER_RADIUS_PERCENT, DEFAULT_STAR_POINTS,
};
pub use text_style::{
    parse_text_color, reset_text_appearance, resolve_font_families, resolve_text_data,
    resolve_text_for_clip, rgba_to_hex, sanitize_text_strip_data, shadow_offset_to_polar,
    shadow_polar_to_offset, ResolvedText, TextDirection, TextFontStyle, BOLD_TEXT_FONT_WEIGHT,
    DEFAULT_TEXT_BOX_COLOR, DEFAULT_TEXT_BOX_MARGIN, DEFAULT_TEXT_BOX_ROUNDNESS,
    DEFAULT_TEXT_COLOR, DEFAULT_TEXT_FONT_FAMILY, DEFAULT_TEXT_FONT_SIZE,
    DEFAULT_TEXT_FONT_WEIGHT, DEFAULT_TEXT_LINE_HEIGHT, DEFAULT_TEXT_OUTLINE_COLOR,
    DEFAULT_TEXT_SHADOW_COLOR, DEFAULT_TEXT_SHADOW_DIRECTION, DEFAULT_TEXT_TRACKING,
};
pub use time::RationalTime;
pub use timeline_edit::{
    box_select_clips, delete_clips, duplicate_clips, move_clips, prepare_track_add, ripple_delete,
    ripple_trim_to_playhead, set_intro_outro_transition, snap_time_to_frame_grid,
    split_at_playhead, trim_clip, CollisionMode, PreparedTrackAdd, RippleTrimSide, TrackAddAction,
    TrackAddError, TimelineEditError, TimelineTool, TrimEdge,
};
pub use timeline_snap::{compute_snap, SnapQuery, SnapResult, SnapTargetKind};
pub use tts::{
    TtsApiKeyStatus, TtsKeySource, TtsModelId, TtsQuotaStatus, TtsSynthesizeRequest,
    TtsSynthesizeResponse, TtsVoiceName,
};
