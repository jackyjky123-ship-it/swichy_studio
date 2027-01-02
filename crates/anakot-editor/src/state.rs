//! Central mutable state for the Anakot native desktop studio: project
//! manifest, undo/redo history, motion scenes, Follow-AI live preview sync,
//! timeline interactions, inspector fields, and AI co-editor integration.

use crate::chat::{ChatUiState, LandedSceneChip};
use crate::settings::AppSettings;
use crate::ui_updater::UpdaterUiState;
use anakot_core::{
    add_visual_modifier, box_select_clips, compute_snap, copy_modifiers, create_demo_project,
    delete_clips, duplicate_clips, evaluate_clip_property_at, evaluate_visual_modifiers_at,
    infer_strip_type, move_clips, normalize_manifest, paste_modifiers, replace_clip_properties,
    ripple_delete, ripple_trim_to_playhead, set_clip_transitions, set_intro_outro_transition,
    split_at_playhead, trim_clip, Clip, ClipTransitions, CollisionMode, EasingType, HistoryStack,
    ModifierCategory, ModifierClipboard, MotionScene, ProjectManifest, RationalTime,
    RippleTrimSide, SelectedObjectRef, SnapQuery, TimelineTool, Track, TrackKind, TransitionKind,
    TransitionPlacement, TransitionPreset, TrimEdge, VisualModifier, VisualModifierEffect,
};
use anakot_gpu::{ActiveTransitionPreset, UiRect};
use anakot_media::{import_media_files, is_image_path};
use anakot_project::{
    open_project, read_motion_scenes, suppress_manifest, write_project_file, ProjectWatchEvent,
    ProjectWatcher, SuppressionCache,
};
use anakot_tts::{tts_synthesize, TtsModelId, TtsSynthesizeRequest, TtsVoiceName};
use anakot_ui::{LayoutConfig, TextEditState, WorkspacePreferences, WorkspacePreset};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// Idle inspector tabs (when no clip or track is selected).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorIdleTab {
    Project,
    Info,
    Performance,
    MediaBin,
    Audio,
}

/// Clip inspector tabs (contextual: Video/Audio use Effect|Source|Info; Text uses Text|Effect|Source).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorClipTab {
    Effect,
    Source,
    /// Legacy alias folded into `Source`; kept for test compatibility.
    #[allow(dead_code)]
    Info,
    Text,
}

/// Unified float slider target for smooth pointer-captured Inspector dragging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InspectorFloatProp {
    PosX,
    PosY,
    AnchorX,
    AnchorY,
    ScaleX,
    ScaleY,
    ShearX,
    ShearY,
    Rotation,
    Opacity,
    Volume,
    Pan,
    FadeIn,
    FadeOut,
    Speed,
    IntroDuration,
    OutroDuration,
    TextSize,
    OutlineWidth,
    #[allow(dead_code)]
    ShadowBlur,
    #[allow(dead_code)]
    LetterSpacing,
    LineHeight,
    TextShadowDx,
    TextShadowDy,
    TextBoxMargin,
    ShapeWidth,
    ShapeHeight,
    ShapeCornerRadius,
    ShapeStrokeWidth,
    MotionBlurAngle,
    MotionBlurPhase,
    MotionBlurSamples,
}

/// User-created folder inside the Media Bin tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaBinFolder {
    pub id: String,
    pub name: String,
    pub collapsed: bool,
}

/// Media bin entry shown in the left Inspector -> Media Bin tab.
#[derive(Debug, Clone)]
pub struct MediaBinItem {
    pub name: String,
    pub kind: TrackKind,
    pub duration: f64,
    pub path: Option<String>,
    pub motion_scene: Option<String>,
    pub folder_id: Option<String>,
    pub has_audio: bool,
    pub waveform_peaks: Option<Vec<f32>>,
}

/// Preview-stage object currently selected with the Adobe-style Select Object tool.
#[derive(Debug, Clone, PartialEq)]
pub struct StageObjectSelection {
    pub clip_id: String,
    pub object_id: String,
    pub name: String,
    pub kind_label: String,
    /// `[x, y, width, height]` normalized to the preview stage (0..=1).
    pub norm_bounds: [f32; 4],
}

impl StageObjectSelection {
    pub fn screen_bounds(&self, stage: UiRect) -> UiRect {
        UiRect::new(
            stage.x + self.norm_bounds[0] * stage.w,
            stage.y + self.norm_bounds[1] * stage.h,
            self.norm_bounds[2] * stage.w,
            self.norm_bounds[3] * stage.h,
        )
    }

    pub fn to_selected_object_ref(&self, manifest: &ProjectManifest) -> Option<SelectedObjectRef> {
        let clip = manifest.clips.iter().find(|c| c.id == self.clip_id)?;
        let track_name = manifest
            .tracks
            .iter()
            .find(|t| t.id == clip.track_id)
            .map(|t| t.name.clone());
        Some(SelectedObjectRef {
            clip_id: clip.id.clone(),
            name: self.name.clone(),
            strip_type: infer_strip_type(clip),
            track_id: clip.track_id.clone(),
            track_name,
            motion_module: clip.motion_path().map(str::to_string),
        })
    }
}

/// Active pointer-captured drag interaction.
#[derive(Debug, Clone)]
pub enum ActiveDrag {
    ScrubRuler,
    ScrubTransport,
    TimelineHScroll {
        start_mouse_x: f32,
        initial_scroll_x: f64,
        sec_per_px: f64,
    },
    MoveClips {
        anchor_mouse_x: f32,
        initial_manifest: ProjectManifest,
        clip_ids: Vec<String>,
        dragged_clip_kind: TrackKind,
        dragged_is_text: bool,
        initial_start_sec: f64,
        initial_duration_sec: f64,
    },
    MoveStageClip {
        clip_id: String,
        start_mouse: [f32; 2],
        initial_x: f64,
        initial_y: f64,
        local_t: f64,
        initial_manifest: ProjectManifest,
    },
    TrimClip {
        clip_id: String,
        edge: TrimEdge,
        initial_manifest: ProjectManifest,
    },
    TransitionHandle {
        clip_id: String,
        placement: TransitionPlacement,
        initial_manifest: ProjectManifest,
    },
    InspectorClipFloat {
        clip_id: String,
        prop: InspectorFloatProp,
        initial_manifest: ProjectManifest,
    },
    InspectorScrubFloat {
        clip_id: String,
        prop: InspectorFloatProp,
        start_mouse_x: f32,
        initial_value: f32,
        sensitivity: f32,
        min: f32,
        max: f32,
        kf_path: Option<String>,
        local_t: f64,
        initial_manifest: ProjectManifest,
    },
    MoveKeyframe {
        clip_id: String,
        property_path: String,
        keyframe_id: String,
        initial_manifest: ProjectManifest,
    },
    MeasureRuler {
        origin: [f32; 2],
    },
    InspectorVisualModParam {
        clip_id: String,
        mod_id: String,
        param_key: &'static str,
        initial_manifest: ProjectManifest,
    },
    InspectorAudioModParam {
        clip_id: String,
        mod_id: String,
        param_key: &'static str,
        initial_manifest: ProjectManifest,
    },
    MarqueeSelect {
        origin: [f32; 2],
    },
    StageObjectSelect {
        origin: [f32; 2],
    },
    ResizeLeftPane {
        start_x: f32,
        initial_w: f32,
    },
    ResizeRightPane {
        start_x: f32,
        initial_w: f32,
    },
    ResizeTimeline {
        start_y: f32,
        initial_h: f32,
    },
}

/// Decode/render status of an active video or image clip on the preview stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageMediaStatus {
    Loading,
    Ready,
    Error(String),
}

/// Active video or static image clip resolved at the playhead.
#[allow(dead_code)]
pub struct ActiveStageMedia {
    pub resolved_path: PathBuf,
    pub is_image: bool,
    pub source_time_sec: f64,
    pub local_time_sec: f64,
    pub offset_xy: [f64; 2],
    pub scale_xy: [f64; 2],
    pub rotation_deg: f64,
    pub opacity: f64,
    pub transition: Option<ActiveTransitionPreset>,
    pub modifiers: Vec<VisualModifier>,
}

/// Unified highest-channel visible visual clip on the preview stage.
#[allow(dead_code)]
pub enum ActiveStageVisual<'a> {
    Scene(ActiveStageScene<'a>),
    Media(ActiveStageMedia),
}

type TtsJobResult = Result<(String, f64, Vec<f32>), String>;

/// Target action for non-blocking background native file/folder pickers so
/// `rfd` / `zenity` NEVER blocks inside `RedrawRequested` while holding a swapchain frame.
#[derive(Debug, Clone)]
pub enum FileDialogTarget {
    ImportMediaFiles,
    ImportMediaFolder,
    AddImageLayer {
        track_id: String,
        playhead_sec: f64,
    },
    InsertTrackMedia {
        track_id: String,
        expected_kind: TrackKind,
        playhead_sec: f64,
    },
    OpenWelcomeProject,
    OpenStudioProject,
    PickNewProjectLocation,
    PickSaveAsLocation,
    ReplaceClipSource {
        clip_id: String,
    },
    PickFfmpegBinary,
    PickTrustedFolder,
    AttachChatImage,
}

#[derive(Debug, Clone)]
struct FileDialogResult {
    target: FileDialogTarget,
    paths: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
enum MediaImportOutcome {
    Media {
        item: MediaBinItem,
    },
    ImageLayer {
        track_id: String,
        playhead_sec: f64,
        meta: anakot_core::MediaMetadata,
    },
    TrackMedia {
        track_id: String,
        expected_kind: TrackKind,
        playhead_sec: f64,
        meta: anakot_core::MediaMetadata,
    },
    Done {
        imported: usize,
        total: usize,
        last_error: Option<String>,
    },
}

/// Coalesced live Text editing session: live typing mutates `manifest` directly
/// for instant preview without pushing history, then Enter/blur commits ONE undo
/// entry or Escape restores `baseline_manifest` with zero undo entries.
#[derive(Debug, Clone)]
pub struct TextEditSession {
    pub clip_id: String,
    pub baseline_manifest: ProjectManifest,
    pub baseline_text: String,
}
pub type ActiveStageScene<'a> = (
    &'a Clip,
    &'a MotionScene,
    f64,
    Option<ActiveTransitionPreset>,
    Vec<VisualModifier>,
);

/// Persistence status displayed next to the project title in the header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectSaveStatus {
    /// Unsaved built-in demo session (no folder on disk).
    Demo,
    /// Project manifest on disk matches in-memory state.
    Saved,
    /// Last disk persistence attempt failed.
    Error(String),
}

/// Deferred lifecycle action paused behind the `ConfirmUnsaved` modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingUnsavedAction {
    CloseApp,
    NewProject,
    OpenProjectDialog,
    #[allow(dead_code)]
    OpenProjectPath(PathBuf),
}

/// Draft state for the in-app **Save Project As…** modal.
#[derive(Debug, Clone)]
pub struct SaveAsModalState {
    pub name_edit: TextEditState,
    pub location_edit: TextEditState,
    pub error: Option<String>,
}

impl Default for SaveAsModalState {
    fn default() -> Self {
        Self {
            name_edit: TextEditState::new("", false),
            location_edit: TextEditState::new("", false),
            error: None,
        }
    }
}

/// Kind of missing clip reference reported by **Find Missing Media…**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingMediaKind {
    SourceMedia,
    MotionScene,
}

/// One missing clip reference discovered by [`EditorState::scan_missing_media`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingMediaEntry {
    pub clip_id: String,
    pub clip_name: String,
    pub track_name: String,
    pub kind: MissingMediaKind,
    pub stored_path: String,
    pub resolved_path: PathBuf,
}

/// Single mutually-exclusive active modal dialog across Hub and Studio modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveModal {
    #[default]
    None,
    Settings,
    Shortcuts,
    Export,
    Mcp,
    Updater,
    About,
    NewProject,
    OpenProjectPath,
    SaveAs,
    MissingMedia,
    ConfirmUnsaved,
}

/// Desired OS pointer cursor updated by the renderer on each frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorKind {
    #[default]
    Default,
    ColResize,
    RowResize,
    NwseResize,
    NeswResize,
    Move,
    Grab,
    Grabbing,
    Crosshair,
    Text,
    Eyedropper,
}

/// Top-level application screen mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppMode {
    Hub,
    #[default]
    Studio,
}

/// Navigation filter in the Projects hub sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HubFilter {
    /// Local projects plus the built-in Demo Project.
    #[default]
    All,
    /// Only local project folders stored on disk.
    Local,
}

/// Resolution presets offered in the New Project modal.
pub const HUB_RESOLUTION_PRESETS: [(&str, u32, u32); 4] = [
    ("1080p · 16:9", 1920, 1080),
    ("Vertical · 9:16", 1080, 1920),
    ("Square · 1:1", 1080, 1080),
    ("4K · 16:9", 3840, 2160),
];

/// Frame-rate presets offered in the New Project modal.
pub const HUB_FPS_PRESETS: [(&str, f64); 3] = [
    ("24 fps", 24.0),
    ("30 fps", 30.0),
    ("60 fps", 60.0),
];

/// State for the Projects hub New Project creation modal.
#[derive(Debug, Clone)]
pub struct HubNewProjectModal {
    pub open: bool,
    pub name_edit: TextEditState,
    pub location_edit: TextEditState,
    pub resolution_idx: usize,
    pub fps_idx: usize,
    pub error: Option<String>,
}

impl Default for HubNewProjectModal {
    fn default() -> Self {
        Self {
            open: false,
            name_edit: TextEditState::new("Untitled Project", false),
            location_edit: TextEditState::new(
                crate::welcome::default_projects_root()
                    .to_string_lossy()
                    .into_owned(),
                false,
            ),
            resolution_idx: 0,
            fps_idx: 1,
            error: None,
        }
    }
}

/// State for the Projects hub dashboard, catalog, search, overflow menu, and modals.
#[derive(Debug, Clone)]
pub struct HubState {
    pub catalog: anakot_project::ProjectCatalog,
    pub filter: HubFilter,
    pub search_edit: TextEditState,
    pub scroll_y: f32,
    pub overflow_entry_id: Option<String>,
    pub overflow_anchor: Option<UiRect>,
    pub renaming_entry_id: Option<String>,
    pub rename_edit: TextEditState,
    pub new_modal: HubNewProjectModal,
    pub open_path_modal_open: bool,
    pub open_path_edit: TextEditState,
    pub open_path_error: Option<String>,
}

impl Default for HubState {
    fn default() -> Self {
        Self {
            catalog: anakot_project::ProjectCatalog::default(),
            filter: HubFilter::All,
            search_edit: TextEditState::new("", false),
            scroll_y: 0.0,
            overflow_entry_id: None,
            overflow_anchor: None,
            renaming_entry_id: None,
            rename_edit: TextEditState::new("", false),
            new_modal: HubNewProjectModal::default(),
            open_path_modal_open: false,
            open_path_edit: TextEditState::new("", false),
            open_path_error: None,
        }
    }
}

/// Open state for the context-aware timeline track `+` add popover.
#[derive(Debug, Clone)]
pub struct TrackAddMenuState {
    pub track_id: String,
    pub anchor: UiRect,
}

/// Complete studio state shared across layout, UI panels, preview, and tests.
pub struct EditorState {
    pub manifest: ProjectManifest,
    pub history: HistoryStack<ProjectManifest>,
    pub motion_scenes: BTreeMap<String, MotionScene>,
    pub project_root: Option<PathBuf>,
    pub save_status: ProjectSaveStatus,
    pub suppression: Arc<SuppressionCache>,
    watcher: Option<ProjectWatcher>,
    watch_rx: Option<Receiver<ProjectWatchEvent>>,

    // Layout & playback
    pub workspace_prefs: WorkspacePreferences,
    pub layout_cfg: LayoutConfig,
    pub(crate) ui_prefs_store_path: PathBuf,
    pub(crate) persist_ui_prefs: bool,
    pub cursor_kind: CursorKind,
    pub playhead_sec: f64,
    pub is_playing: bool,
    pub playback_speed: f64,
    pub live_fps: f32,
    pub frame_time_ms: f32,
    pub last_draw_primitives: usize,
    pub show_guides: bool,
    pub show_ruler: bool,
    pub ruler_measure: Option<([f32; 2], [f32; 2])>,
    pub time_sec: f32,

    // Follow-AI live preview state
    pub follow_ai: bool,
    pub follow_ai_paused_by_user: bool,
    pub toast: Option<(String, f32)>,
    pub ai_pulse_clips: HashMap<String, f32>,

    // Timeline interaction
    pub active_tool: TimelineTool,
    pub collision_mode: CollisionMode,
    pub magnet_snap: bool,
    pub show_keyframes: bool,
    pub pixels_per_sec: f64,
    pub scroll_x_sec: f64,
    pub scroll_y_px: f32,
    pub selected_clip_ids: Vec<String>,
    pub active_drag: Option<ActiveDrag>,
    pub active_snap_guide: Option<f64>,
    pub marquee_rect: Option<UiRect>,
    pub track_add_menu: Option<TrackAddMenuState>,
    pub pending_tts_target_track: Option<(String, f64)>,
    pub pending_tts_focus: bool,

    // Preview-stage Select Object tool
    pub select_object_mode: bool,
    pub stage_selected_object: Option<StageObjectSelection>,
    pub stage_selection_rect: Option<UiRect>,
    pub stage_media_status: Option<StageMediaStatus>,

    // Projects hub / Welcome launcher
    pub welcome_active: bool,
    pub welcome_recent: Vec<crate::welcome::RecentProject>,
    pub welcome_error: Option<String>,
    pub hub: HubState,

    // Inspector & header editing
    pub media_search_edit: TextEditState,
    pub idle_tab: InspectorIdleTab,
    pub clip_tab: InspectorClipTab,
    pub inspector_scroll_y: f32,
    pub inspector_content_h: f32,
    pub selected_track_id: Option<String>,
    pub track_solo_id: Option<String>,
    pub collapsed_modifiers: HashSet<String>,
    pub expanded_tracks: HashSet<String>,
    pub expanded_kf_props: HashSet<String>,
    pub scale_locked: bool,
    pub playback_collapsed: bool,
    pub stabilization_collapsed: bool,
    pub audio_mix_collapsed: bool,
    pub compositing_collapsed: bool,
    pub transform_collapsed: bool,
    pub motion_blur_collapsed: bool,
    pub transitions_collapsed: bool,
    pub modifiers_collapsed: bool,
    pub tts_card_collapsed: bool,
    pub prop_text_collapsed: bool,
    pub prop_text_extras_expanded: bool,
    pub prop_shape_collapsed: bool,
    pub prop_transform_collapsed: bool,
    pub prop_transitions_collapsed: bool,
    pub prop_details_collapsed: bool,
    pub pending_text_focus_clip_id: Option<String>,
    pub pending_inspector_scroll_top: bool,
    pub pending_effect_reveal: Option<String>,
    pub pending_modifier_search_focus: bool,
    pub text_edit_session: Option<TextEditSession>,
    pub inline_text_edit: crate::ui_text_edit::InlineTextEditState,
    pub available_font_families: Vec<String>,
    pub paint_preview: crate::ui_paint::PaintPreviewState,
    pub modifier_clipboard: Option<ModifierClipboard>,
    pub show_add_modifier_menu: bool,
    pub add_modifier_is_audio: bool,
    pub add_modifier_scroll_y: f32,
    pub modifier_search_edit: TextEditState,
    pub modifier_category_filter: Option<ModifierCategory>,
    pub modifier_popover_selected_idx: usize,
    pub open_transition_picker: Option<TransitionPlacement>,
    pub show_blend_menu: bool,
    pub show_frame_rate_menu: bool,
    pub show_repeat_menu: bool,
    pub show_stabilization_menu: bool,
    pub show_upsampling_menu: bool,
    pub show_media_add_menu: bool,
    pub media_add_anchor: Option<UiRect>,
    pub selected_media_item_idx: Option<usize>,
    pub show_easing_menu: Option<TransitionPlacement>,
    pub show_header_menu: bool,
    /// Pointer/keyboard state of the open header Project options menu.
    pub project_menu_ui: crate::project_menu::ProjectMenuUiState,
    /// Set by the Project options `Close` action / `Ctrl+Q`; the app loop exits on it.
    pub exit_requested: bool,
    pub show_workspace_menu: bool,
    pub text_letter_spacing: f32,
    pub text_line_height: f32,
    pub editing_header_title: bool,
    pub header_title_edit: TextEditState,
    pub project_name_edit: TextEditState,
    pub fps_edit: TextEditState,
    pub width_edit: TextEditState,
    pub height_edit: TextEditState,
    pub clip_name_edit: TextEditState,
    pub clip_text_edit: TextEditState,
    pub text_color_hex_edit: TextEditState,
    pub text_outline_color_hex_edit: TextEditState,
    pub text_shadow_color_hex_edit: TextEditState,
    pub text_box_color_hex_edit: TextEditState,
    pub shape_fill_hex_edit: TextEditState,
    pub shape_stroke_hex_edit: TextEditState,
    pub tts_script_edit: TextEditState,
    pub media_path_edit: TextEditState,
    pub export_path_edit: TextEditState,
    pub show_fps_dropdown: bool,
    pub active_modal: ActiveModal,
    pub prev_focused_field: Option<String>,
    pub media_bin: Vec<MediaBinItem>,
    pub media_folders: Vec<MediaBinFolder>,
    pub active_media_folder_id: Option<String>,
    pub creating_media_folder: bool,
    pub new_folder_name_edit: TextEditState,
    pub renaming_media_folder_id: Option<String>,
    pub rename_folder_edit: TextEditState,
    pub moving_media_item_idx: Option<usize>,
    pub tts_loading: bool,
    pub tts_status: Option<String>,
    tts_rx: Option<Receiver<TtsJobResult>>,
    pub export_loading: bool,
    pub export_status: Option<String>,
    export_rx: Option<Receiver<Result<String, String>>>,
    pub media_importing: bool,
    file_dialog_rx: Option<Receiver<FileDialogResult>>,
    media_import_rx: Option<Receiver<MediaImportOutcome>>,

    // Audio stereo meter (left, right, left_peak, right_peak) in 0..=1
    pub stereo_meter: [f32; 4],
    audio: crate::audio::AudioEngine,

    // Right AI Co-Editor & Phase 5 Self-Updater
    pub chat: ChatUiState,
    pub updater: UpdaterUiState,

    // Persisted app preferences (Settings modal)
    pub settings: AppSettings,
    pub settings_store: anakot_settings::SettingsStore,
    pub settings_ui: crate::ui_settings::SettingsUiState,
    pub shortcuts_ui: crate::shortcuts::ShortcutsUiState,
    pub system_theme_is_light: Option<bool>,
    pub last_timeline_tracks_width: f32,
    pub(crate) settings_store_path: PathBuf,

    // Cached Gemini TTS BYOK status (never stores plaintext key in EditorState)
    pub tts_key_status: anakot_tts::TtsApiKeyStatus,
    pub tts_saved_key_present: bool,
    pub tts_secrets_path_override: Option<PathBuf>,
    #[cfg(test)]
    pub tts_env_key_override: Option<Option<String>>,

    // Cached GPU adapter summary for About Anakot modal
    pub gpu_adapter_summary: Option<String>,
    /// Cached `anakot` CLI PATH symlink status (refreshed off-render in Settings).
    pub cli_install_status: crate::cli_installer::CliInstallStatus,

    // Phase 7 dirty tracking, Save As…, Missing Media, and unsaved confirmation
    pub last_saved_manifest_hash: String,
    pub pending_unsaved_action: Option<PendingUnsavedAction>,
    pub pending_after_save_as: Option<PendingUnsavedAction>,
    pub save_as_modal: SaveAsModalState,
    pub missing_media_items: Vec<MissingMediaEntry>,
    pub missing_media_scroll_y: f32,
    pub missing_media_scrollbar_dragging: bool,
    pub missing_media_scrollbar_grab_y: f32,

    // External AI Desktop App MCP bridge & Connect modal state
    pub mcp_bridge: Option<anakot_mcp::bridge::LiveBridgeServer>,
    pub mcp_client_reports: Vec<anakot_mcp::clients::ClientReport>,
    pub mcp_status_message: Option<String>,
    pub mcp_last_tool: Option<String>,
    pub mcp_call_count: u64,
    pub mcp_last_activity_at: Option<std::time::Instant>,

    // Phase 8 vector commands, interactive stage tools, and design panels
    pub command_runner: crate::commands::EditorCommandRunner,
    pub tool_controller: crate::tools::ToolController,
    pub scene_selection: anakot_core::SceneSelection,
    pub design_panel: crate::ui_design::DesignPanelState,
    pub shape_flyout_open: bool,
    pub design_mode_active: bool,
}

impl EditorState {
    /// Launch into the instant playable demo project (with optional CLI provider probing).
    pub fn new_demo(probe_providers: bool) -> Self {
        let demo = create_demo_project();
        Self::from_bundle(demo.manifest, demo.motion_scenes, None, probe_providers)
    }

    /// Current top-level screen mode (`AppMode::Hub` or `AppMode::Studio`).
    pub fn app_mode(&self) -> AppMode {
        if self.welcome_active {
            AppMode::Hub
        } else {
            AppMode::Studio
        }
    }

    /// Launch into the Projects hub (interactive launch with no --project).
    pub fn new_welcome(probe_providers: bool) -> Self {
        let mut state = Self::new_demo(probe_providers);
        state.welcome_active = true;
        state.reload_hub_catalog();
        state.welcome_error = None;
        state
    }

    /// Reload the project catalog from `~/.config/anakot/catalog.json` (migrating
    /// legacy `recent_projects.json` on first run) and sync `welcome_recent`.
    pub fn reload_hub_catalog(&mut self) {
        let cat_path = crate::welcome::catalog_path();
        let legacy_path = crate::welcome::recent_projects_path();
        self.hub.catalog = anakot_project::ProjectCatalog::load_or_migrate(&cat_path, &legacy_path);
        self.sync_welcome_recent_from_catalog();
    }

    /// Sync the legacy `welcome_recent` view from `self.hub.catalog`, or adopt any
    /// manually-seeded `welcome_recent` items in unit tests.
    pub fn sync_hub_catalog_if_seeded(&mut self) {
        if self.hub.catalog.entries.is_empty() && !self.welcome_recent.is_empty() {
            for item in self.welcome_recent.iter().rev() {
                self.hub.catalog.register_and_touch(&item.path, &item.name);
            }
        }
    }

    fn sync_welcome_recent_from_catalog(&mut self) {
        self.welcome_recent = self
            .hub
            .catalog
            .entries
            .iter()
            .map(|e| crate::welcome::RecentProject {
                name: e.name.clone(),
                path: e.path.clone(),
                last_opened: e.last_opened_at.clone(),
            })
            .collect();
    }

    /// Save the current catalog to disk (`catalog.json`) and mirror `recent_projects.json`.
    pub fn save_hub_catalog(&mut self) {
        let cat_path = crate::welcome::catalog_path();
        let _ = self.hub.catalog.save_to(&cat_path);
        self.sync_welcome_recent_from_catalog();
        let _ = crate::welcome::save_recent_projects_from(
            &crate::welcome::recent_projects_path(),
            &self.welcome_recent,
        );
    }

    /// Open the built-in Demo Project from the Projects hub without adding it to the local catalog.
    pub fn open_hub_demo_project(&mut self) {
        let prev_bridge = self.mcp_bridge.take();
        let prev_reports = std::mem::take(&mut self.mcp_client_reports);
        let prev_status = self.mcp_status_message.take();
        let prev_tool = self.mcp_last_tool.take();
        let prev_calls = self.mcp_call_count;
        let prev_activity = self.mcp_last_activity_at.take();
        let had_bridge = prev_bridge.is_some();
        let interactive = self.persist_ui_prefs;

        let mut demo = Self::new_demo(interactive);
        if had_bridge {
            demo.mcp_bridge = prev_bridge;
            demo.mcp_client_reports = prev_reports;
            demo.mcp_status_message = prev_status;
            demo.mcp_last_tool = prev_tool;
            demo.mcp_call_count = prev_calls;
            demo.mcp_last_activity_at = prev_activity;
            demo.sync_mcp_session();
        }
        demo.welcome_active = false;
        demo.welcome_error = None;
        *self = demo;
    }

    /// Open the New Project modal in the Projects hub with fresh defaults.
    pub fn open_new_project_modal(&mut self) {
        self.hub.renaming_entry_id = None;
        self.hub.new_modal = HubNewProjectModal {
            open: true,
            name_edit: TextEditState::new("Untitled Project", false),
            location_edit: TextEditState::new(
                crate::welcome::default_projects_root()
                    .to_string_lossy()
                    .into_owned(),
                false,
            ),
            resolution_idx: 0,
            fps_idx: 1,
            error: None,
        };
        self.open_modal(ActiveModal::NewProject);
    }

    /// Create and open a new project using the settings configured in `hub.new_modal`.
    pub fn submit_new_project_modal(&mut self) -> Result<PathBuf, String> {
        let name = self.hub.new_modal.name_edit.text.trim().to_string();
        if name.is_empty() {
            let msg = "Please enter a project name.".to_string();
            self.hub.new_modal.error = Some(msg.clone());
            return Err(msg);
        }
        let loc_str = self.hub.new_modal.location_edit.text.trim().to_string();
        let parent = if loc_str.is_empty() {
            crate::welcome::default_projects_root()
        } else {
            PathBuf::from(loc_str)
        };
        let &(_, width, height) = HUB_RESOLUTION_PRESETS
            .get(self.hub.new_modal.resolution_idx)
            .unwrap_or(&HUB_RESOLUTION_PRESETS[0]);
        let &(_, fps) = HUB_FPS_PRESETS
            .get(self.hub.new_modal.fps_idx)
            .unwrap_or(&HUB_FPS_PRESETS[1]);

        match crate::welcome::create_project_with_options(&parent, &name, width, height, fps) {
            Ok(root) => {
                self.hub.new_modal.open = false;
                self.hub.new_modal.error = None;
                self.open_welcome_project(&root)?;
                Ok(root)
            }
            Err(err) => {
                self.hub.new_modal.error = Some(err.clone());
                Err(err)
            }
        }
    }

    /// Open the typed-path Open Project fallback modal in the Projects hub.
    pub fn open_hub_path_modal(&mut self) {
        self.hub.renaming_entry_id = None;
        self.hub.open_path_error = None;
        self.open_modal(ActiveModal::OpenProjectPath);
        if self.hub.open_path_edit.text.trim().is_empty() {
            self.hub.open_path_edit.set_text(
                crate::welcome::default_projects_root()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }

    /// Validate and open a project folder entered in the typed-path modal.
    pub fn submit_open_path_modal(&mut self) -> Result<(), String> {
        let raw = self.hub.open_path_edit.text.trim().to_string();
        if raw.is_empty() {
            let msg = "Enter the path to an Anakot project folder.".to_string();
            self.hub.open_path_error = Some(msg.clone());
            return Err(msg);
        }
        let path = PathBuf::from(raw);
        match self.open_welcome_project(&path) {
            Ok(()) => {
                self.close_modal();
                self.hub.open_path_error = None;
                Ok(())
            }
            Err(err) => {
                self.hub.open_path_error = Some(err.clone());
                Err(err)
            }
        }
    }

    /// Rename a catalog entry's display name (and update its manifest name if readable,
    /// without moving its folder on disk).
    pub fn rename_hub_entry(&mut self, id: &str, new_name: &str) -> Result<(), String> {
        self.hub.catalog.rename_display_name(id, new_name)?;
        self.save_hub_catalog();
        self.hub.renaming_entry_id = None;
        self.show_toast(format!("Renamed project to {}", new_name.trim()));
        Ok(())
    }

    /// Remove a project entry from the catalog list ONLY (never deletes files on disk).
    pub fn remove_hub_entry(&mut self, id: &str) {
        if self.hub.catalog.remove_by_id(id) {
            self.save_hub_catalog();
            self.show_toast("Removed project from list (files kept on disk)");
        }
        if self.hub.overflow_entry_id.as_deref() == Some(id) {
            self.hub.overflow_entry_id = None;
            self.hub.overflow_anchor = None;
        }
        if self.hub.renaming_entry_id.as_deref() == Some(id) {
            self.hub.renaming_entry_id = None;
        }
    }

    /// Reveal a catalog project folder in the OS file manager.
    pub fn reveal_hub_entry(&mut self, id: &str) {
        let Some(entry) = self.hub.catalog.find_by_id(id).cloned() else {
            return;
        };
        if let Err(err) = crate::welcome::reveal_in_file_manager(&entry.path) {
            self.welcome_error = Some(err);
        }
        self.hub.overflow_entry_id = None;
        self.hub.overflow_anchor = None;
    }

    /// Open a project folder from the Projects hub and enter the Studio editor.
    /// Preserves any running MCP Live Bridge and runtime/test overrides so
    /// external AI apps stay connected across project switches.
    pub fn open_welcome_project(&mut self, root: &Path) -> Result<(), String> {
        let prev_bridge = self.mcp_bridge.take();
        let prev_reports = std::mem::take(&mut self.mcp_client_reports);
        let prev_status = self.mcp_status_message.take();
        let prev_tool = self.mcp_last_tool.take();
        let prev_calls = self.mcp_call_count;
        let prev_activity = self.mcp_last_activity_at.take();
        let prev_gpu_summary = self.gpu_adapter_summary.take();
        let prev_settings_path = self.settings_store_path.clone();
        let prev_secrets_override = self.tts_secrets_path_override.clone();
        #[cfg(test)]
        let prev_env_override = self.tts_env_key_override.clone();
        let had_bridge = prev_bridge.is_some();
        let interactive = self.persist_ui_prefs;

        let opened = match Self::open_folder(root, interactive) {
            Ok(s) => s,
            Err(err) => {
                self.mcp_bridge = prev_bridge;
                self.mcp_client_reports = prev_reports;
                self.mcp_status_message = prev_status;
                self.mcp_last_tool = prev_tool;
                self.mcp_call_count = prev_calls;
                self.mcp_last_activity_at = prev_activity;
                self.gpu_adapter_summary = prev_gpu_summary;
                return Err(err);
            }
        };
        *self = opened;
        self.gpu_adapter_summary = prev_gpu_summary;
        self.settings_store_path = prev_settings_path;
        self.tts_secrets_path_override = prev_secrets_override;
        #[cfg(test)]
        {
            self.tts_env_key_override = prev_env_override;
        }
        if had_bridge {
            self.mcp_bridge = prev_bridge;
            self.mcp_client_reports = prev_reports;
            self.mcp_status_message = prev_status;
            self.mcp_last_tool = prev_tool;
            self.mcp_call_count = prev_calls;
            self.mcp_last_activity_at = prev_activity;
            self.sync_mcp_session();
        }
        self.welcome_active = false;
        self.welcome_error = None;
        self.record_recent_current();
        Ok(())
    }

    /// Persist the currently open project at the top of the project catalog and recent list.
    pub fn record_recent_current(&mut self) {
        if let Some(root) = self.project_root.clone() {
            self.reload_hub_catalog();
            self.hub.catalog.register_and_touch(&root, &self.manifest.name);
            self.save_hub_catalog();
        }
    }

    /// Leave the Studio editor and return to the Projects hub:
    /// saves the current project, releases its file watcher, and refreshes the catalog.
    pub fn go_to_welcome(&mut self) {
        self.persist_if_disk();
        self.record_recent_current();
        self.watcher = None;
        self.watch_rx = None;
        self.is_playing = false;
        self.close_all_popovers();
        self.active_modal = ActiveModal::None;
        self.updater.modal_open = false;
        self.editing_header_title = false;
        self.select_object_mode = false;
        self.hub.renaming_entry_id = None;
        self.hub.new_modal.open = false;
        self.hub.open_path_modal_open = false;
        self.reload_hub_catalog();
        self.welcome_error = None;
        self.welcome_active = true;
        self.sync_mcp_session();
    }

    /// Live facts deciding which Project options rows apply right now.
    pub fn project_menu_context(&self) -> crate::project_menu::MenuContext {
        crate::project_menu::MenuContext {
            disk_backed: self.project_root.is_some(),
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            can_close: true,
        }
    }

    /// The filtered Project options menu for the current project.
    pub fn project_menu_sections(&self) -> Vec<crate::project_menu::MenuSection> {
        crate::project_menu::build(
            crate::project_menu::MenuCapabilities::CURRENT,
            self.project_menu_context(),
        )
    }

    /// Toggle the header Project options menu (closing the Workspace menu).
    pub fn toggle_project_menu(&mut self) {
        if self.show_header_menu {
            self.close_project_menu();
        } else {
            self.project_menu_ui.reset();
            self.show_workspace_menu = false;
            self.track_add_menu = None;
            self.show_header_menu = true;
        }
    }

    pub fn close_project_menu(&mut self) {
        self.show_header_menu = false;
        self.project_menu_ui.reset();
    }

    /// Open the Project options menu with the `New Track` submenu expanded
    /// (used by `--demo-project-submenu` and headless UI tests).
    pub fn open_project_menu_submenu(&mut self) {
        self.close_project_menu();
        self.show_workspace_menu = false;
        self.track_add_menu = None;
        self.show_header_menu = true;
        let sections = self.project_menu_sections();
        let flat = crate::project_menu::flat_entries(&sections);
        if let Some(idx) = flat.iter().position(|e| e.id == "new_track") {
            self.project_menu_ui.open_submenu_at(&sections, idx);
        }
    }

    /// Route one key press to the open Project options menu.
    pub fn handle_project_menu_key(&mut self, key: &anakot_ui::KeyAction) {
        use crate::project_menu::MenuKeyOutcome;
        let sections = self.project_menu_sections();
        match self.project_menu_ui.handle_key(&sections, key) {
            MenuKeyOutcome::Activate(action) => self.activate_project_action(action),
            MenuKeyOutcome::Close => self.close_project_menu(),
            MenuKeyOutcome::Handled | MenuKeyOutcome::Ignored => {}
        }
    }

    /// Run a Project options menu action (closing the menu first).
    pub fn activate_project_action(&mut self, action: crate::project_menu::ProjectMenuAction) {
        use crate::project_menu::ProjectMenuAction as A;
        self.close_project_menu();
        match action {
            A::NewProject => self.request_new_project_studio(),
            A::OpenProject => self.request_open_project_studio(),
            A::NewTrack(kind) => self.add_track(kind),
            A::Import => self.open_file_dialog(FileDialogTarget::ImportMediaFiles),
            A::FindMissingMedia => self.open_find_missing_media(),
            A::Save => self.save_project_now(),
            A::SaveAs => self.open_save_as_modal(),
            A::Undo => self.undo(),
            A::Redo => self.redo(),
            A::Settings => self.open_settings(),
            A::ConnectMcp => self.open_mcp_modal(),
            A::Shortcuts => self.open_shortcuts_modal(),
            A::CheckForUpdates => self.updater.trigger_manual_check(),
            A::AboutAnakot => self.open_about_modal(),
            A::Close => self.request_exit(),
            // Always capability-hidden; never rendered or dispatched.
            A::RestartLocalService => {}
        }
    }

    /// Deterministic hash of the normalized serialized manifest for dirty tracking.
    pub fn manifest_content_hash(manifest: &ProjectManifest) -> String {
        let json = anakot_project::serialize_manifest(manifest)
            .unwrap_or_else(|_| serde_json::to_string(manifest).unwrap_or_default());
        anakot_project::content_hash(&json)
    }

    /// Whether the project has unsaved edits, a failed disk save, or an active
    /// uncommitted live text draft.
    pub fn is_dirty(&self) -> bool {
        matches!(self.save_status, ProjectSaveStatus::Error(_))
            || self.text_edit_session.is_some()
            || self.inline_text_edit.is_active()
            || Self::manifest_content_hash(&self.manifest) != self.last_saved_manifest_hash
    }

    /// Open a project folder from Studio mode, showing a toast on failure.
    pub fn open_studio_project(&mut self, root: &Path) -> Result<(), String> {
        self.open_welcome_project(root).inspect_err(|err| {
            self.show_toast(format!("Could not open project: {err}"));
        })
    }

    /// Handle **New Project** from Studio mode (prompts if dirty).
    pub fn request_new_project_studio(&mut self) {
        if self.is_dirty() {
            self.pending_unsaved_action = Some(PendingUnsavedAction::NewProject);
            self.open_modal(ActiveModal::ConfirmUnsaved);
        } else {
            self.open_new_project_modal();
        }
    }

    /// Handle **Open Project…** from Studio mode (prompts if dirty).
    pub fn request_open_project_studio(&mut self) {
        if self.is_dirty() {
            self.pending_unsaved_action = Some(PendingUnsavedAction::OpenProjectDialog);
            self.open_modal(ActiveModal::ConfirmUnsaved);
        } else {
            self.open_file_dialog(FileDialogTarget::OpenStudioProject);
        }
    }

    /// Open a specific project path from Studio mode (prompts if dirty).
    #[allow(dead_code)]
    pub fn request_open_project_path_studio(&mut self, path: PathBuf) {
        if self.is_dirty() {
            self.pending_unsaved_action = Some(PendingUnsavedAction::OpenProjectPath(path));
            self.open_modal(ActiveModal::ConfirmUnsaved);
        } else {
            let _ = self.open_studio_project(&path);
        }
    }

    /// Open the in-app **Save Project As…** modal seeded from the current project.
    pub fn open_save_as_modal(&mut self) {
        let default_parent = self
            .project_root
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(crate::welcome::default_projects_root);
        let default_name = if self.manifest.name.trim().is_empty() {
            "Untitled Project".to_string()
        } else {
            self.manifest.name.clone()
        };
        self.save_as_modal = SaveAsModalState {
            name_edit: TextEditState::new(default_name, false),
            location_edit: TextEditState::new(default_parent.to_string_lossy().into_owned(), false),
            error: None,
        };
        self.open_modal(ActiveModal::SaveAs);
    }

    /// Validate and execute **Save Project As…** using `self.save_as_modal`.
    pub fn submit_save_as_modal(&mut self) -> Result<PathBuf, String> {
        let name = self.save_as_modal.name_edit.text.trim().to_string();
        if name.is_empty() {
            let msg = "Please enter a project name.".to_string();
            self.save_as_modal.error = Some(msg.clone());
            return Err(msg);
        }
        let loc_raw = self.save_as_modal.location_edit.text.trim().to_string();
        let parent = if loc_raw.is_empty() {
            crate::welcome::default_projects_root()
        } else {
            PathBuf::from(loc_raw)
        };
        let safe_name = anakot_project::sanitize_project_folder_name(&name);
        let dest = anakot_project::allocate_unique_project_folder(&parent, &safe_name).map_err(
            |e| {
                let msg = format!("Could not prepare destination folder: {e}");
                self.save_as_modal.error = Some(msg.clone());
                msg
            },
        )?;
        self.save_project_as_to(&dest, Some(&name)).inspect_err(|err| {
            self.save_as_modal.error = Some(err.clone());
        })
    }

    /// Save the active project into `dest_dir`, retargeting `project_root` and
    /// `ProjectWatcher` cleanly. External absolute media paths remain references.
    pub fn save_project_as_to(
        &mut self,
        dest_dir: &Path,
        new_name: Option<&str>,
    ) -> Result<PathBuf, String> {
        self.commit_text_draft_if_active();
        let mut manifest_to_save = self.manifest.clone();
        if let Some(name) = new_name.map(str::trim).filter(|n| !n.is_empty()) {
            manifest_to_save.name = name.to_string();
        }
        let saved = anakot_project::save_project_as(
            dest_dir,
            self.project_root.as_deref(),
            &manifest_to_save,
            &self.motion_scenes,
        )
        .map_err(|e| e.to_string())?;
        let canon_dest = std::fs::canonicalize(dest_dir).unwrap_or_else(|_| PathBuf::from(&saved.root_dir));

        // Drop old watcher before attaching to the new project folder so stale events cannot land.
        self.watcher = None;
        self.watch_rx = None;
        self.manifest = saved.clone();
        self.history.replace_current(saved.clone());
        self.header_title_edit.set_text(&saved.name);
        self.project_name_edit.set_text(&saved.name);
        self.last_saved_manifest_hash = Self::manifest_content_hash(&self.manifest);
        self.attach_watcher(&canon_dest)?;
        self.save_status = ProjectSaveStatus::Saved;
        self.record_recent_current();
        self.sync_mcp_session();
        self.show_toast(format!("Saved project to {}", saved.name));

        let deferred = self.pending_after_save_as.take();
        self.save_as_modal.error = None;
        self.close_modal();
        if let Some(action) = deferred {
            self.execute_pending_unsaved_action(action);
        }
        Ok(canon_dest)
    }

    /// Explicit Save (`Ctrl+S` / menu): write disk-backed projects immediately,
    /// or delegate unsaved/demo projects to **Save As…**.
    pub fn save_project_now(&mut self) {
        self.commit_text_draft_if_active();
        if self.project_root.is_none() {
            self.open_save_as_modal();
            return;
        }
        self.persist_if_disk();
        match &self.save_status {
            ProjectSaveStatus::Saved => self.show_toast("Project saved"),
            ProjectSaveStatus::Error(err) => {
                let msg = format!("Save failed: {err}");
                self.show_toast(msg);
            }
            ProjectSaveStatus::Demo => {}
        }
    }

    /// Quit the app: prompt `ConfirmUnsaved` when dirty, otherwise shut down cleanly.
    pub fn request_exit(&mut self) {
        if self.is_dirty() {
            self.pending_unsaved_action = Some(PendingUnsavedAction::CloseApp);
            self.open_modal(ActiveModal::ConfirmUnsaved);
            return;
        }
        self.finish_exit(true);
    }

    fn execute_pending_unsaved_action(&mut self, action: PendingUnsavedAction) {
        match action {
            PendingUnsavedAction::CloseApp => self.finish_exit(false),
            PendingUnsavedAction::NewProject => self.open_new_project_modal(),
            PendingUnsavedAction::OpenProjectDialog => {
                self.open_file_dialog(FileDialogTarget::OpenStudioProject);
            }
            PendingUnsavedAction::OpenProjectPath(path) => {
                let _ = self.open_studio_project(&path);
            }
        }
    }

    /// **Save & Continue / Save & Quit** action inside `ActiveModal::ConfirmUnsaved`.
    pub fn confirm_unsaved_save(&mut self) {
        self.commit_text_draft_if_active();
        if self.project_root.is_some() {
            self.persist_if_disk();
            if matches!(self.save_status, ProjectSaveStatus::Saved) {
                let pending = self.pending_unsaved_action.take();
                self.pending_after_save_as = None;
                self.close_modal();
                if let Some(action) = pending {
                    self.execute_pending_unsaved_action(action);
                }
            } else if let ProjectSaveStatus::Error(ref err) = self.save_status {
                self.show_toast(format!("Save failed: {err}"));
            }
        } else {
            self.pending_after_save_as = self.pending_unsaved_action.take();
            self.open_save_as_modal();
        }
    }

    /// **Discard** action inside `ActiveModal::ConfirmUnsaved`.
    pub fn confirm_unsaved_discard(&mut self) {
        self.text_edit_session = None;
        self.inline_text_edit = crate::ui_text_edit::InlineTextEditState::new();
        let pending = self.pending_unsaved_action.take();
        self.pending_after_save_as = None;
        self.close_modal();
        if let Some(action) = pending {
            self.execute_pending_unsaved_action(action);
        }
    }

    /// **Cancel** action inside `ActiveModal::ConfirmUnsaved`.
    pub fn cancel_confirm_unsaved(&mut self) {
        self.pending_unsaved_action = None;
        self.pending_after_save_as = None;
        self.close_modal();
    }

    /// Perform clean shutdown of background watchers/jobs and request event-loop exit.
    fn finish_exit(&mut self, persist: bool) {
        self.is_playing = false;
        if persist {
            self.commit_text_draft_if_active();
            self.persist_if_disk();
            self.record_recent_current();
        }
        self.watcher = None;
        self.watch_rx = None;
        self.tts_rx = None;
        self.export_rx = None;
        self.file_dialog_rx = None;
        self.media_import_rx = None;
        self.stop_mcp_bridge();
        self.exit_requested = true;
    }

    /// Scan all clips for missing `source_path` or `motion_scene` files.
    pub fn scan_missing_media(&self) -> Vec<MissingMediaEntry> {
        let mut missing = Vec::new();
        let track_names: HashMap<&str, &str> = self
            .manifest
            .tracks
            .iter()
            .map(|t| (t.id.as_str(), t.name.as_str()))
            .collect();

        for clip in &self.manifest.clips {
            let track_name = track_names
                .get(clip.track_id.as_str())
                .copied()
                .unwrap_or("Track")
                .to_string();

            if let Some(mpath) = clip.motion_path().map(str::trim).filter(|s| !s.is_empty()) {
                let resolved = self.resolve_media_path(mpath);
                let present = if self.project_root.is_some() {
                    resolved.is_file()
                } else {
                    self.motion_scenes.contains_key(mpath) || resolved.is_file()
                };
                if !present {
                    missing.push(MissingMediaEntry {
                        clip_id: clip.id.clone(),
                        clip_name: clip.name.clone(),
                        track_name,
                        kind: MissingMediaKind::MotionScene,
                        stored_path: mpath.to_string(),
                        resolved_path: resolved,
                    });
                }
                continue;
            }

            if let Some(src) = clip.source_path.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                let resolved = self.resolve_media_path(src);
                if !resolved.is_file() {
                    missing.push(MissingMediaEntry {
                        clip_id: clip.id.clone(),
                        clip_name: clip.name.clone(),
                        track_name,
                        kind: MissingMediaKind::SourceMedia,
                        stored_path: src.to_string(),
                        resolved_path: resolved,
                    });
                }
            }
        }
        missing
    }

    /// Re-scan missing media for the open modal (auto-closing if all resolved).
    pub fn refresh_missing_media_list(&mut self) {
        self.missing_media_items = self.scan_missing_media();
        if self.missing_media_items.is_empty() && self.active_modal() == ActiveModal::MissingMedia {
            self.close_modal();
            self.show_toast("All missing media relinked");
        }
    }

    /// Run **Find Missing Media…**: toast if everything is present, or open the modal.
    pub fn open_find_missing_media(&mut self) {
        let items = self.scan_missing_media();
        if items.is_empty() {
            self.missing_media_items.clear();
            self.show_toast("All project media files are present");
            return;
        }
        self.missing_media_items = items;
        self.missing_media_scroll_y = 0.0;
        self.missing_media_scrollbar_dragging = false;
        self.open_modal(ActiveModal::MissingMedia);
    }

    fn format_stored_media_path(&self, path: &Path) -> String {
        self.project_root
            .as_ref()
            .and_then(|root| path.strip_prefix(root).ok())
            .map(|rel| rel.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned())
    }

    /// Relink `clip_id` to `located_path`, plus any sibling missing clips of the
    /// same kind sharing the exact stored path or matching a file by filename
    /// inside `located_path.parent()`. Returns total number of relinked clips.
    pub fn relink_missing_media(&mut self, clip_id: &str, located_path: &Path) -> usize {
        let missing_snapshot = self.scan_missing_media();
        let Some(target) = missing_snapshot.iter().find(|m| m.clip_id == clip_id) else {
            return 0;
        };
        let target_kind = target.kind;
        let target_stored = target.stored_path.clone();
        let parent_dir = located_path.parent().map(Path::to_path_buf);

        let missing_by_id: HashMap<&str, &MissingMediaEntry> = missing_snapshot
            .iter()
            .map(|m| (m.clip_id.as_str(), m))
            .collect();

        let mut next = self.manifest.clone();
        let mut relinked_paths: Vec<(String, PathBuf, MissingMediaKind)> = Vec::new();
        for clip in &mut next.clips {
            let Some(entry) = missing_by_id.get(clip.id.as_str()) else {
                continue;
            };
            if entry.kind != target_kind {
                continue;
            }
            let matched_path: Option<PathBuf> = if clip.id == clip_id || entry.stored_path == target_stored
            {
                Some(located_path.to_path_buf())
            } else if let Some(ref dir) = parent_dir {
                Path::new(&entry.stored_path)
                    .file_name()
                    .map(|fname| dir.join(fname))
                    .filter(|cand| cand.is_file())
            } else {
                None
            };

            if let Some(new_path) = matched_path {
                let stored = self.format_stored_media_path(&new_path);
                match target_kind {
                    MissingMediaKind::SourceMedia => {
                        clip.source_path = Some(stored.clone());
                    }
                    MissingMediaKind::MotionScene => {
                        clip.motion_scene = Some(stored.clone());
                    }
                }
                relinked_paths.push((stored, new_path, target_kind));
            }
        }

        let count = relinked_paths.len();
        if count == 0 {
            return 0;
        }
        for (stored, abs_path, kind) in relinked_paths {
            if kind == MissingMediaKind::MotionScene {
                if let Ok(raw) = std::fs::read_to_string(&abs_path) {
                    if let Ok(scene) = serde_json::from_str::<MotionScene>(&raw) {
                        self.motion_scenes.insert(stored, scene);
                    }
                }
            }
        }

        self.commit_manifest(next);
        self.request_missing_waveforms();
        self.refresh_missing_media_list();
        self.show_toast(format!(
            "Relinked {count} missing {}",
            if count == 1 { "clip" } else { "clips" }
        ));
        count
    }

    /// Remove a missing clip from the timeline in one undoable commit and refresh the list.
    pub fn remove_missing_media_clip(&mut self, clip_id: &str) {
        let mut next = self.manifest.clone();
        let before = next.clips.len();
        next.clips.retain(|c| c.id != clip_id);
        if next.clips.len() == before {
            return;
        }
        self.selected_clip_ids.retain(|id| id != clip_id);
        self.commit_manifest(next);
        self.refresh_missing_media_list();
        self.show_toast("Removed missing clip");
    }

    /// Close all open floating dropdowns, popovers, and context menus.
    pub fn close_all_popovers(&mut self) {
        self.close_project_menu();
        self.show_workspace_menu = false;
        self.track_add_menu = None;
        self.show_add_modifier_menu = false;
        self.open_transition_picker = None;
        self.show_blend_menu = false;
        self.show_frame_rate_menu = false;
        self.show_repeat_menu = false;
        self.show_stabilization_menu = false;
        self.show_upsampling_menu = false;
        self.show_media_add_menu = false;
        self.show_easing_menu = None;
        self.chat.show_provider_menu = false;
        self.chat.show_model_menu = false;
        self.chat.show_thinking_menu = false;
        self.show_fps_dropdown = false;
        self.hub.overflow_entry_id = None;
        self.hub.overflow_anchor = None;
        self.settings_ui.open_choice = None;
    }

    /// Return the single currently active modal, keeping legacy updater/hub
    /// open flags synchronized.
    pub fn active_modal(&self) -> ActiveModal {
        if self.updater.modal_open {
            ActiveModal::Updater
        } else if self.hub.new_modal.open {
            ActiveModal::NewProject
        } else if self.hub.open_path_modal_open {
            ActiveModal::OpenProjectPath
        } else {
            self.active_modal
        }
    }

    pub fn is_modal_open(&self) -> bool {
        self.active_modal() != ActiveModal::None
    }

    /// Transition to `modal`, closing all floating popovers and any other modal.
    pub fn open_modal(&mut self, modal: ActiveModal) {
        self.close_all_popovers();
        self.hub.new_modal.open = modal == ActiveModal::NewProject;
        self.hub.open_path_modal_open = modal == ActiveModal::OpenProjectPath;
        self.updater.modal_open = modal == ActiveModal::Updater;
        self.active_modal = modal;
    }

    /// Close the active modal, respecting updater non-cancellable phases.
    pub fn close_modal(&mut self) {
        if self.active_modal() == ActiveModal::Updater {
            match self.updater.phase {
                crate::ui_updater::UpdaterUiPhase::Downloading { .. } => {
                    self.updater.cancel_download();
                    self.updater.dismiss_later();
                }
                crate::ui_updater::UpdaterUiPhase::Verifying { .. }
                | crate::ui_updater::UpdaterUiPhase::Installing { .. } => {
                    return;
                }
                _ => {
                    self.updater.dismiss_later();
                }
            }
        }
        let prev_modal = self.active_modal();
        self.active_modal = ActiveModal::None;
        self.hub.new_modal.open = false;
        self.hub.open_path_modal_open = false;
        self.updater.modal_open = false;
        self.settings_ui.open_choice = None;
        self.settings_ui.clear_sensitive_drafts();
        if prev_modal == ActiveModal::ConfirmUnsaved {
            self.pending_unsaved_action = None;
        }
        if prev_modal == ActiveModal::SaveAs {
            self.pending_after_save_as = None;
        }
    }

    /// Handle Escape while the Settings modal is active: close an open choice
    /// popover first before closing Settings itself.
    pub fn handle_settings_escape(&mut self) {
        if !self.settings_ui.close_choice_popover() {
            self.close_modal();
        }
    }

    /// Handle Escape while the Shortcuts modal is active: clear search first
    /// before closing the modal.
    pub fn handle_shortcuts_escape(&mut self) {
        if !self.shortcuts_ui.search_edit.text.is_empty() {
            self.shortcuts_ui.clear_search();
        } else {
            self.close_modal();
        }
    }

    /// Open the Settings modal (closing any other floating menu/modal first).
    pub fn open_settings(&mut self) {
        self.settings_ui.on_open();
        self.refresh_tts_api_key_status();
        self.trigger_ffmpeg_probe();
        self.refresh_cli_install_status();
        if self.settings_ui.active_category == anakot_settings::PreferenceCategory::Cache {
            self.settings_ui
                .cache
                .start_scan(self.project_root.as_deref());
        }
        self.open_modal(ActiveModal::Settings);
    }

    /// Open the Settings modal directly on `category`.
    pub fn open_settings_at(&mut self, category: anakot_settings::PreferenceCategory) {
        self.settings_ui.select_category(category);
        self.settings_ui.clear_search();
        self.open_settings();
    }

    /// Open Settings → Integrations focused directly on the masked Gemini API key field.
    pub fn open_gemini_api_key_settings(&mut self) {
        self.open_settings_at(anakot_settings::PreferenceCategory::Integrations);
        self.settings_ui.gemini_key_editing = true;
        self.settings_ui.gemini_key_edit.clear();
        self.settings_ui.gemini_key_error = None;
        self.settings_ui.pending_focus_field = Some("settings:gemini_key_input".to_string());
    }

    /// Open the Keyboard Shortcuts modal (closing any other floating menu/modal first).
    pub fn open_shortcuts_modal(&mut self) {
        self.shortcuts_ui.on_open();
        self.open_modal(ActiveModal::Shortcuts);
    }

    /// Open the About Anakot modal.
    pub fn open_about_modal(&mut self) {
        self.open_modal(ActiveModal::About);
    }

    /// Record the active GPU adapter description for display in About Anakot.
    pub fn set_gpu_adapter_info(&mut self, info: &wgpu::AdapterInfo) {
        self.gpu_adapter_summary = Some(crate::ui_about::format_gpu_adapter_info(info));
    }

    fn resolved_secrets_path(&self) -> Option<PathBuf> {
        if let Some(ref p) = self.tts_secrets_path_override {
            return Some(p.clone());
        }
        anakot_tts::gemini_client::secrets_file_path().ok()
    }

    /// Refresh cached Gemini TTS API key status from env + `secrets.json`.
    pub fn refresh_tts_api_key_status(&mut self) {
        let env_val: Option<String> = {
            #[cfg(test)]
            {
                if let Some(ref ov) = self.tts_env_key_override {
                    ov.clone()
                } else {
                    std::env::var(anakot_tts::gemini_client::GEMINI_API_KEY_ENV).ok()
                }
            }
            #[cfg(not(test))]
            {
                std::env::var(anakot_tts::gemini_client::GEMINI_API_KEY_ENV).ok()
            }
        };
        if let Some(path) = self.resolved_secrets_path() {
            self.tts_saved_key_present =
                anakot_tts::gemini_client::read_api_key_from_file(&path).is_some();
            self.tts_key_status =
                anakot_tts::gemini_client::api_key_status_from(env_val.as_deref(), &path);
        } else {
            self.tts_saved_key_present = false;
            self.tts_key_status = if let Some(key) = env_val.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                anakot_tts::TtsApiKeyStatus {
                    configured: true,
                    source: anakot_tts::TtsKeySource::Env,
                    masked_key: anakot_tts::gemini_client::mask_api_key(key),
                }
            } else {
                anakot_tts::TtsApiKeyStatus {
                    configured: false,
                    source: anakot_tts::TtsKeySource::None,
                    masked_key: None,
                }
            };
        }
    }

    /// Persist a Gemini API key to `secrets.json` (0600) and wipe the input buffer.
    pub fn save_tts_api_key(&mut self, raw_key: &str) -> Result<(), String> {
        let trimmed = raw_key.trim();
        if trimmed.is_empty() {
            let msg = "API key cannot be empty".to_string();
            self.settings_ui.gemini_key_error = Some(msg.clone());
            return Err(msg);
        }
        let path = self
            .resolved_secrets_path()
            .ok_or_else(|| "Could not determine Anakot secrets directory".to_string())?;
        anakot_tts::gemini_client::save_api_key_to_path(&path, trimmed).inspect_err(|err| {
            self.settings_ui.gemini_key_error = Some(err.clone());
        })?;
        self.settings_ui.gemini_key_edit.clear();
        self.settings_ui.gemini_key_editing = false;
        self.settings_ui.gemini_key_error = None;
        self.refresh_tts_api_key_status();
        self.show_toast("Gemini API key saved");
        Ok(())
    }

    /// Clear the saved Gemini API key from `secrets.json` (never alters env vars).
    pub fn clear_tts_api_key(&mut self) -> Result<(), String> {
        let path = self
            .resolved_secrets_path()
            .ok_or_else(|| "Could not determine Anakot secrets directory".to_string())?;
        anakot_tts::gemini_client::save_api_key_to_path(&path, "")?;
        self.settings_ui.gemini_key_edit.clear();
        self.settings_ui.gemini_key_editing = false;
        self.settings_ui.gemini_key_error = None;
        self.refresh_tts_api_key_status();
        self.show_toast("Saved Gemini API key cleared");
        Ok(())
    }

    /// Apply the persisted `ffmpeg_binary_path` override into `anakot-media`.
    pub fn apply_ffmpeg_override(&self) {
        use anakot_settings::PreferenceSource;
        let raw = self
            .settings_store
            .text(anakot_settings::PreferenceId::FfmpegBinaryPath)
            .trim();
        let ov = if raw.is_empty() {
            None
        } else {
            Some(PathBuf::from(raw))
        };
        anakot_media::waveform::set_ffmpeg_binary_override(ov);
    }

    /// Kick off an asynchronous `ffmpeg -version` probe for the current setting.
    pub fn trigger_ffmpeg_probe(&mut self) {
        use anakot_settings::PreferenceSource;
        let raw = self
            .settings_store
            .text(anakot_settings::PreferenceId::FfmpegBinaryPath)
            .trim();
        let ov = if raw.is_empty() {
            None
        } else {
            Some(PathBuf::from(raw))
        };
        self.settings_ui.start_ffmpeg_probe(ov);
    }

    /// Open the External AI Apps (MCP) modal and refresh desktop client config statuses.
    pub fn open_mcp_modal(&mut self) {
        self.refresh_mcp_clients();
        self.open_modal(ActiveModal::Mcp);
    }

    /// Sync the active `layout_cfg` back into `workspace_prefs` and atomically save
    /// to `~/.config/anakot/ui.json` when interactive UI persistence is enabled.
    pub fn persist_workspace_preferences(&mut self) {
        self.workspace_prefs.sync_from_layout(self.layout_cfg);
        if self.persist_ui_prefs {
            let _ = crate::ui_preferences::save_workspace_preferences_to(
                &self.ui_prefs_store_path,
                &self.workspace_prefs,
            );
        }
    }

    /// Switch to a workspace preset (`Edit`, `Effects`, `AI`, `Preview`) and persist.
    pub fn select_workspace_preset(&mut self, preset: WorkspacePreset) {
        self.layout_cfg = self.workspace_prefs.select_preset(preset);
        self.show_workspace_menu = false;
        if self.persist_ui_prefs {
            let _ = crate::ui_preferences::save_workspace_preferences_to(
                &self.ui_prefs_store_path,
                &self.workspace_prefs,
            );
        }
    }

    /// Toggle maximized Preview workspace on/off, restoring the previous preset when exiting.
    pub fn toggle_preview_workspace(&mut self) {
        self.layout_cfg = self.workspace_prefs.toggle_preview_mode();
        self.show_workspace_menu = false;
        if self.persist_ui_prefs {
            let _ = crate::ui_preferences::save_workspace_preferences_to(
                &self.ui_prefs_store_path,
                &self.workspace_prefs,
            );
        }
    }

    /// Restore the active workspace preset back to its factory defaults and persist.
    pub fn reset_workspace_layout(&mut self) {
        self.layout_cfg = self.workspace_prefs.reset_active_preset();
        self.show_workspace_menu = false;
        if self.persist_ui_prefs {
            let _ = crate::ui_preferences::save_workspace_preferences_to(
                &self.ui_prefs_store_path,
                &self.workspace_prefs,
            );
        }
        self.show_toast(format!(
            "Reset {} workspace layout",
            self.workspace_prefs.active_preset.label()
        ));
    }

    /// Toggle the left Inspector dock (exiting Preview mode if active) and persist.
    pub fn toggle_inspector_pane(&mut self) {
        if self.layout_cfg.fullscreen_preview {
            self.toggle_preview_workspace();
        }
        self.layout_cfg.show_inspector = !self.layout_cfg.show_inspector;
        self.persist_workspace_preferences();
    }

    /// Toggle the bottom Timeline dock (exiting Preview mode if active) and persist.
    pub fn toggle_timeline_pane(&mut self) {
        if self.layout_cfg.fullscreen_preview {
            self.toggle_preview_workspace();
        }
        self.layout_cfg.show_timeline = !self.layout_cfg.show_timeline;
        self.persist_workspace_preferences();
    }

    /// Toggle the right AI Co-Editor dock (exiting Preview mode if active) and persist.
    pub fn toggle_ai_pane(&mut self) {
        if self.layout_cfg.fullscreen_preview {
            self.toggle_preview_workspace();
        }
        self.layout_cfg.show_ai_panel = !self.layout_cfg.show_ai_panel;
        self.persist_workspace_preferences();
    }

    /// Reset only the left dock width to the current preset's default and persist.
    pub fn reset_inspector_width(&mut self) {
        self.layout_cfg = self.workspace_prefs.reset_inspector_width();
        self.persist_workspace_preferences();
    }

    /// Reset only the right AI dock width to the current preset's default and persist.
    pub fn reset_ai_width(&mut self) {
        self.layout_cfg = self.workspace_prefs.reset_ai_width();
        self.persist_workspace_preferences();
    }

    /// Reset only the bottom timeline height to the current preset's default and persist.
    pub fn reset_timeline_height(&mut self) {
        self.layout_cfg = self.workspace_prefs.reset_timeline_height();
        self.persist_workspace_preferences();
    }

    pub fn refresh_mcp_clients(&mut self) {
        let exe = anakot_mcp::clients::current_anakot_executable();
        self.mcp_client_reports = anakot_mcp::clients::inspect_all_clients(&exe);
    }

    pub fn start_mcp_bridge(&mut self) {
        if self.mcp_bridge.is_some() {
            self.sync_mcp_session();
            return;
        }
        let cfg = crate::welcome::config_dir();
        match anakot_mcp::bridge::LiveBridgeServer::start(
            cfg,
            self.project_root.clone(),
            Some(self.manifest.name.clone()),
        ) {
            Ok(server) => {
                self.mcp_bridge = Some(server);
            }
            Err(err) => {
                self.mcp_status_message = Some(format!("MCP bridge failed to start: {err}"));
            }
        }
    }

    pub fn stop_mcp_bridge(&mut self) {
        if let Some(mut server) = self.mcp_bridge.take() {
            server.shutdown();
        }
    }

    pub fn sync_mcp_session(&self) {
        if let Some(server) = &self.mcp_bridge {
            let root = if self.welcome_active {
                None
            } else {
                self.project_root.as_deref()
            };
            let name = if self.welcome_active {
                None
            } else {
                Some(self.manifest.name.as_str())
            };
            server.update_session_project(root, name);
        }
    }

    pub fn set_mcp_enabled(&mut self, enabled: bool) {
        self.settings.mcp_enabled = enabled;
        if enabled {
            self.start_mcp_bridge();
            self.mcp_status_message = Some("MCP Live Bridge enabled".to_string());
            self.show_toast("MCP Live Bridge enabled");
        } else {
            self.stop_mcp_bridge();
            self.mcp_status_message = Some("MCP Live Bridge disabled".to_string());
            self.show_toast("MCP Live Bridge disabled");
        }
        let _ = self.persist_settings();
    }

    pub fn connect_mcp_client(&mut self, app: anakot_mcp::clients::McpClientApp) {
        let exe = anakot_mcp::clients::current_anakot_executable();
        match anakot_mcp::clients::install_for_client(app, &exe) {
            Ok(path) => {
                let msg = format!(
                    "Connected {} → {} (restart app to reload)",
                    app.display_name(),
                    path.display()
                );
                self.mcp_status_message = Some(msg.clone());
                self.show_toast(format!("Connected {}", app.display_name()));
            }
            Err(err) => {
                let msg = format!("Failed to connect {}: {err}", app.display_name());
                self.mcp_status_message = Some(msg);
                self.show_toast(format!("Could not connect {}", app.short_label()));
            }
        }
        self.refresh_mcp_clients();
    }

    pub fn disconnect_mcp_client(&mut self, app: anakot_mcp::clients::McpClientApp) {
        match anakot_mcp::clients::uninstall_for_client(app) {
            Ok(_) => {
                self.mcp_status_message = Some(format!(
                    "Disconnected {} (restart app to reload)",
                    app.display_name()
                ));
                self.show_toast(format!("Disconnected {}", app.display_name()));
            }
            Err(err) => {
                self.mcp_status_message =
                    Some(format!("Failed to disconnect {}: {err}", app.display_name()));
            }
        }
        self.refresh_mcp_clients();
    }

    pub fn copy_mcp_snippet(&mut self, app: anakot_mcp::clients::McpClientApp) {
        let exe = anakot_mcp::clients::current_anakot_executable();
        let snippet = anakot_mcp::clients::format_snippet(app, &exe);
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(snippet)) {
            Ok(()) => {
                let msg = format!("Copied {} MCP config snippet", app.display_name());
                self.mcp_status_message = Some(msg.clone());
                self.show_toast(msg);
            }
            Err(err) => {
                self.mcp_status_message = Some(format!("Clipboard unavailable: {err}"));
            }
        }
    }

    pub fn copy_mcp_command(&mut self) {
        let exe = anakot_mcp::clients::current_anakot_executable();
        let cmd = format!("\"{}\" --mcp", exe.display());
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(cmd.clone())) {
            Ok(()) => {
                self.mcp_status_message = Some(format!("Copied: {cmd}"));
                self.show_toast("Copied anakot --mcp command");
            }
            Err(err) => {
                self.mcp_status_message = Some(format!("Clipboard unavailable: {err}"));
            }
        }
    }

    pub fn mcp_recently_active(&self) -> bool {
        self.mcp_last_activity_at
            .is_some_and(|at| at.elapsed().as_secs_f32() < 15.0)
    }

    /// Derive the runtime [`anakot_ui::theme::ThemeSpec`] from persisted settings
    /// and any live OS appearance hint.
    pub fn active_theme_spec(&self) -> anakot_ui::theme::ThemeSpec {
        use anakot_settings::{parse_hex_color, ChoicePreference, ColorScheme, PreferenceId as P, PreferenceSource, WindowStyle};
        let window_style = self.settings_store.choice::<WindowStyle>(P::WindowStyle);
        let color_scheme = self.settings_store.choice::<ColorScheme>(P::ColorScheme);
        let hex_str = self.settings_store.text(P::ThemeColor);
        let rgba = parse_hex_color(hex_str).unwrap_or([0xcb, 0xa6, 0xf7, 0xff]);
        let sel_rgba = self.settings_store.color_rgba(P::TextSelectionColor);
        let _ = WindowStyle::OPTIONS;
        anakot_ui::theme::ThemeSpec {
            window_style,
            color_scheme,
            accent_rgb: [rgba[0], rgba[1], rgba[2]],
            text_selection_rgba: sel_rgba,
            system_is_light: self.system_theme_is_light,
        }
    }

    // ---- Phase 5 preference accessors ----

    pub fn caption_font_size(&self) -> f32 {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        self.settings_store.int(P::CaptionFontSize).clamp(8, 240) as f32
    }

    pub fn caption_background_color_hex(&self) -> String {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        let text = self.settings_store.text(P::CaptionBackgroundColor);
        if text.is_empty() {
            "#11111bcc".to_string()
        } else {
            text.to_string()
        }
    }

    pub fn default_text_font_family(&self) -> &str {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        let f = self.settings_store.text(P::TextFontFamily).trim();
        if f.is_empty() {
            "Sans-Serif"
        } else {
            f
        }
    }

    /// Project manifest override wins if set; otherwise falls back to the
    /// user's `text_font_family` preference.
    pub fn resolved_default_font_family(&self) -> Option<&str> {
        self.manifest
            .default_font_family
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let pref = self.default_text_font_family();
                (!pref.is_empty()).then_some(pref)
            })
    }

    pub fn default_visual_duration_sec(&self) -> f64 {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        self.settings_store
            .float(P::DefaultVisualDurationSec)
            .clamp(0.1, 60.0)
    }

    pub fn timeline_snap_radius_px(&self) -> f64 {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        (self.settings_store.int(P::TimelineSnapRadiusPx) as f64).clamp(1.0, 50.0)
    }

    pub fn timeline_scroll_speed_factor(&self) -> f64 {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        (self.settings_store.int(P::TimelineScrollSpeedPct) as f64 / 100.0).clamp(0.25, 4.0)
    }

    pub fn default_audio_crossfade_sec(&self) -> f64 {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        self.settings_store
            .float(P::DefaultAudioCrossfadeSec)
            .clamp(0.0, 10.0)
    }

    pub fn preview_layout_options(&self) -> anakot_ui::PreviewLayoutOptions {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        anakot_ui::PreviewLayoutOptions {
            controls_visible: self.settings_store.bool(P::PreviewControlsVisible),
            padding_px: (self.settings_store.int(P::PreviewPaddingPx) as f32).clamp(0.0, 200.0),
        }
    }

    pub fn preview_shadow_size_px(&self) -> f32 {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        (self.settings_store.int(P::PreviewShadowSizePx) as f32).clamp(0.0, 200.0)
    }

    pub fn gpu_wgpu_power_preference(&self) -> wgpu::PowerPreference {
        use anakot_settings::{GpuPowerPreference, PreferenceId as P, PreferenceSource};
        match self
            .settings_store
            .choice::<GpuPowerPreference>(P::GpuPowerPreference)
        {
            GpuPowerPreference::HighPerformance => wgpu::PowerPreference::HighPerformance,
            GpuPowerPreference::Default => wgpu::PowerPreference::None,
            GpuPowerPreference::LowPower => wgpu::PowerPreference::LowPower,
        }
    }

    /// Apply an audio transition using the user's `default_audio_crossfade_sec` setting.
    #[allow(dead_code)]
    pub fn apply_default_audio_transition(
        &mut self,
        clip_id: &str,
        placement: TransitionPlacement,
        kind: TransitionKind,
    ) -> bool {
        let dur = self.default_audio_crossfade_sec();
        let mut next = self.manifest.clone();
        if set_intro_outro_transition(&mut next, clip_id, placement, kind, dur).is_ok() {
            self.commit_manifest(next);
            true
        } else {
            false
        }
    }

    /// Select the topmost visible unlocked clip under the playhead when
    /// `timeline_selection_follows_playhead` is enabled (prefers visual/caption
    /// over audio; clears selection on empty gaps; skips while dragging/editing).
    pub fn sync_selection_to_playhead(&mut self) {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        if !self
            .settings_store
            .bool(P::TimelineSelectionFollowsPlayhead)
            || self.active_drag.is_some()
            || self.inline_text_edit.is_active()
            || self.text_edit_session.is_some()
        {
            return;
        }
        let t = self.playhead_sec;
        let best = self
            .manifest
            .clips
            .iter()
            .filter_map(|clip| {
                if clip.muted == Some(true) || clip.locked == Some(true) {
                    return None;
                }
                if t < clip.timeline_start || t >= clip.timeline_end() {
                    return None;
                }
                let track = self.manifest.tracks.iter().find(|tr| tr.id == clip.track_id)?;
                if track.hidden || track.locked {
                    return None;
                }
                let is_audio_rank = if clip.kind == TrackKind::Audio { 1u8 } else { 0u8 };
                Some(((is_audio_rank, track.order), clip.id.clone()))
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, id)| id);

        let unchanged = match &best {
            Some(id) => self.selected_clip_ids.len() == 1 && self.selected_clip_ids[0] == *id,
            None => self.selected_clip_ids.is_empty(),
        };
        if !unchanged {
            self.select_single_clip(best);
        }
    }

    /// Apply persisted preferences into live editor toggles only.
    pub fn apply_editor_toggles(&mut self) {
        self.show_guides = self.settings.show_guides;
        self.show_ruler = self.settings.show_ruler;
        if !self.show_ruler {
            self.ruler_measure = None;
        }
        self.magnet_snap = self.settings.magnet_snap;
        self.follow_ai = self.settings.follow_ai;
    }

    /// Apply persisted appearance preferences to the global runtime theme.
    pub fn apply_theme_settings(&self) {
        anakot_ui::theme::set_active_theme(self.active_theme_spec());
    }

    /// Apply persisted preferences into live editor toggles and runtime theme.
    pub fn apply_settings(&mut self) {
        self.apply_editor_toggles();
        self.apply_theme_settings();
    }

    fn is_theme_preference(id: anakot_settings::PreferenceId) -> bool {
        use anakot_settings::PreferenceId as P;
        matches!(
            id,
            P::WindowStyle | P::ColorScheme | P::ThemeColor | P::TextSelectionColor
        )
    }

    /// Ensure `settings_store` points at `settings_store_path` (supports tests
    /// that redirect `state.settings_store_path` after construction).
    fn ensure_settings_store_synced(&mut self) {
        if self.settings_store.path() != Some(self.settings_store_path.as_path()) {
            let mut store = anakot_settings::SettingsStore::open(&self.settings_store_path);
            self.settings.write_to(&mut store);
            self.settings_store = store;
        }
    }

    /// Redirect settings persistence to a custom path and reload the store.
    #[cfg(test)]
    pub fn set_settings_store_path(&mut self, path: PathBuf) {
        self.settings_store_path = path.clone();
        self.settings_store = anakot_settings::SettingsStore::open(&path);
        self.settings = AppSettings::from_source(&self.settings_store);
        self.apply_settings();
    }

    /// Validate, apply, and persist one preference value.
    pub fn set_preference(
        &mut self,
        id: anakot_settings::PreferenceId,
        value: anakot_settings::PreferenceValue,
    ) -> Result<(), String> {
        use anakot_settings::PreferenceId as P;
        self.ensure_settings_store_synced();
        let prev_mcp = self.settings.mcp_enabled;
        self.settings_store.set(id, value).map_err(|e| e.to_string())?;
        self.settings = AppSettings::from_source(&self.settings_store);
        if id == P::McpEnabled && self.settings.mcp_enabled != prev_mcp {
            self.set_mcp_enabled(self.settings.mcp_enabled);
        } else {
            self.apply_editor_toggles();
            if Self::is_theme_preference(id) {
                self.apply_theme_settings();
            }
            if id == P::FfmpegBinaryPath {
                self.apply_ffmpeg_override();
                self.trigger_ffmpeg_probe();
            }
        }
        let _ = self.save_settings_store();
        Ok(())
    }

    /// Parse free-form text input into a preference, apply, and persist.
    pub fn set_preference_input(
        &mut self,
        id: anakot_settings::PreferenceId,
        raw: &str,
    ) -> Result<(), String> {
        use anakot_settings::PreferenceId as P;
        self.ensure_settings_store_synced();
        let prev_mcp = self.settings.mcp_enabled;
        self.settings_store
            .set_input(id, raw)
            .map_err(|e| e.to_string())?;
        self.settings = AppSettings::from_source(&self.settings_store);
        if id == P::McpEnabled && self.settings.mcp_enabled != prev_mcp {
            self.set_mcp_enabled(self.settings.mcp_enabled);
        } else {
            self.apply_editor_toggles();
            if Self::is_theme_preference(id) {
                self.apply_theme_settings();
            }
            if id == P::FfmpegBinaryPath {
                self.apply_ffmpeg_override();
                self.trigger_ffmpeg_probe();
            }
        }
        let _ = self.save_settings_store();
        Ok(())
    }

    /// Reset a single preference to its default, apply, and persist.
    pub fn reset_preference(&mut self, id: anakot_settings::PreferenceId) {
        use anakot_settings::PreferenceId as P;
        self.ensure_settings_store_synced();
        let prev_mcp = self.settings.mcp_enabled;
        self.settings_store.reset(id);
        self.settings = AppSettings::from_source(&self.settings_store);
        if id == P::McpEnabled && self.settings.mcp_enabled != prev_mcp {
            self.set_mcp_enabled(self.settings.mcp_enabled);
        } else {
            self.apply_editor_toggles();
            if Self::is_theme_preference(id) {
                self.apply_theme_settings();
            }
            if id == P::FfmpegBinaryPath {
                self.apply_ffmpeg_override();
                self.trigger_ffmpeg_probe();
            }
        }
        let _ = self.save_settings_store();
    }

    /// Reset all implemented preferences in `category` (never touches
    /// `secrets.json` or other categories).
    pub fn reset_settings_category(&mut self, category: anakot_settings::PreferenceCategory) {
        self.ensure_settings_store_synced();
        let prev_mcp = self.settings.mcp_enabled;
        for meta in anakot_settings::visible_in_category(category) {
            self.settings_store.reset(meta.id);
        }
        self.settings = AppSettings::from_source(&self.settings_store);
        if self.settings.mcp_enabled != prev_mcp {
            self.set_mcp_enabled(self.settings.mcp_enabled);
        } else {
            self.apply_editor_toggles();
            if category == anakot_settings::PreferenceCategory::Appearance {
                self.apply_theme_settings();
            }
            if category == anakot_settings::PreferenceCategory::Integrations {
                self.apply_ffmpeg_override();
                self.trigger_ffmpeg_probe();
            }
        }
        self.settings_ui.drafts.clear();
        self.settings_ui.errors.clear();
        let _ = self.save_settings_store();
        self.show_toast(format!("{} settings reset to defaults", category.label()));
    }

    fn save_settings_store(&mut self) -> Result<(), String> {
        match self.settings_store.save() {
            Ok(()) => {
                self.settings_ui.save_status = "Changes save automatically".to_string();
                Ok(())
            }
            Err(err) => {
                let msg = err.to_string();
                self.settings_ui.save_status = format!("Save failed: {msg}");
                self.show_toast(format!("Could not save settings: {msg}"));
                Err(msg)
            }
        }
    }

    /// Save current preferences to `~/.config/anakot/settings.json`.
    pub fn persist_settings(&mut self) -> Result<(), String> {
        self.ensure_settings_store_synced();
        self.settings.write_to(&mut self.settings_store);
        self.save_settings_store()
    }

    /// Open a project folder on disk and attach a live [`ProjectWatcher`].
    pub fn open_folder(root: &Path, probe_providers: bool) -> Result<Self, String> {
        let manifest = open_project(root).map_err(|e| e.to_string())?;
        let motion_scenes = read_motion_scenes(root).unwrap_or_default();
        let mut state =
            Self::from_bundle(manifest, motion_scenes, Some(root.to_path_buf()), probe_providers);
        state.attach_watcher(root)?;
        Ok(state)
    }

    pub fn from_bundle(
        mut manifest: ProjectManifest,
        motion_scenes: BTreeMap<String, MotionScene>,
        project_root: Option<PathBuf>,
        probe_providers: bool,
    ) -> Self {
        normalize_manifest(&mut manifest);
        let history = HistoryStack::new(manifest.clone());

        // Populate Media Bin dynamically from the project's actual clips and motion scenes.
        let mut media_bin = Vec::new();
        let mut seen_motion = HashSet::new();
        let mut seen_source = HashSet::new();
        let mut welcome_scenes = Vec::new();

        for clip in &manifest.clips {
            if let Some(mpath) = clip.motion_path() {
                if seen_motion.insert(mpath.to_string()) {
                    media_bin.push(MediaBinItem {
                        name: clip.name.clone(),
                        kind: clip.kind,
                        duration: clip.duration,
                        path: None,
                        motion_scene: Some(mpath.to_string()),
                        folder_id: None,
                        has_audio: false,
                        waveform_peaks: None,
                    });
                }
                if welcome_scenes.len() < 3 {
                    welcome_scenes.push(LandedSceneChip {
                        clip_id: clip.id.clone(),
                        label: clip.name.clone(),
                        time_sec: clip.timeline_start,
                    });
                }
            } else if let Some(spath) = clip.source_path.as_deref().filter(|s| !s.trim().is_empty()) {
                if seen_source.insert(spath.to_string()) {
                    let has_audio = clip.kind == TrackKind::Audio
                        || clip
                            .waveform_peaks
                            .as_ref()
                            .is_some_and(|p| !p.is_empty());
                    media_bin.push(MediaBinItem {
                        name: clip.name.clone(),
                        kind: clip.kind,
                        duration: clip.duration,
                        path: Some(spath.to_string()),
                        motion_scene: None,
                        folder_id: None,
                        has_audio,
                        waveform_peaks: clip.waveform_peaks.clone(),
                    });
                }
            } else if project_root.is_none() && clip.kind == TrackKind::Audio {
                media_bin.push(MediaBinItem {
                    name: clip.name.clone(),
                    kind: clip.kind,
                    duration: clip.duration,
                    path: None,
                    motion_scene: None,
                    folder_id: None,
                    has_audio: true,
                    waveform_peaks: clip.waveform_peaks.clone(),
                });
            }
        }
        // Include any standalone motion/*.motion.json files not yet placed on the timeline.
        for (rel_path, scene) in &motion_scenes {
            if seen_motion.insert(rel_path.clone()) {
                media_bin.push(MediaBinItem {
                    name: scene
                        .name
                        .clone()
                        .unwrap_or_else(|| rel_path.clone()),
                    kind: TrackKind::Video,
                    duration: scene.duration.max(0.5),
                    path: None,
                    motion_scene: Some(rel_path.clone()),
                    folder_id: None,
                    has_audio: false,
                    waveform_peaks: None,
                });
            }
        }

        let header_title_edit = TextEditState::new(&manifest.name, false);
        let project_name_edit = TextEditState::new(&manifest.name, false);
        let fps_edit = TextEditState::new(format!("{}", manifest.fps.round() as i32), false);
        let width_edit = TextEditState::new(format!("{}", manifest.width), false);
        let height_edit = TextEditState::new(format!("{}", manifest.height), false);
        let settings_store_path = crate::settings::settings_path();
        let mut settings_store = anakot_settings::SettingsStore::open(&settings_store_path);
        let settings = AppSettings::from_source(&settings_store);
        let mut initial_settings_toast: Option<String> = None;
        for warn in settings_store.take_warnings() {
            if matches!(
                warn,
                anakot_settings::SettingsWarning::CorruptFile { .. }
                    | anakot_settings::SettingsWarning::ReadFailed { .. }
            ) {
                initial_settings_toast = Some(warn.to_string());
            }
        }
        let ui_prefs_store_path = crate::ui_preferences::ui_preferences_path();
        let workspace_prefs = if probe_providers {
            crate::ui_preferences::load_workspace_preferences_from(&ui_prefs_store_path)
        } else {
            WorkspacePreferences::default()
        };
        let layout_cfg = workspace_prefs.active_layout();
        let save_status = if project_root.is_some() {
            ProjectSaveStatus::Saved
        } else {
            ProjectSaveStatus::Demo
        };
        let updater = UpdaterUiState::new(
            probe_providers && settings.auto_check_updates,
            std::env::args().skip(1).collect(),
        );
        let mcp_bridge = if probe_providers && settings.mcp_enabled {
            anakot_mcp::bridge::LiveBridgeServer::start(
                crate::welcome::config_dir(),
                project_root.clone(),
                Some(manifest.name.clone()),
            )
            .ok()
        } else {
            None
        };

        let last_saved_manifest_hash = Self::manifest_content_hash(&manifest);
        let state = Self {
            manifest,
            history,
            motion_scenes,
            project_root,
            save_status,
            suppression: Arc::new(SuppressionCache::default()),
            watcher: None,
            watch_rx: None,
            workspace_prefs,
            layout_cfg,
            ui_prefs_store_path,
            persist_ui_prefs: probe_providers,
            cursor_kind: CursorKind::Default,
            playhead_sec: 1.25,
            is_playing: false,
            playback_speed: 1.0,
            live_fps: 60.0,
            frame_time_ms: 16.6,
            last_draw_primitives: 0,
            show_guides: settings.show_guides,
            show_ruler: settings.show_ruler,
            ruler_measure: None,
            time_sec: 0.0,
            follow_ai: settings.follow_ai,
            follow_ai_paused_by_user: false,
            toast: initial_settings_toast.map(|msg| (msg, 5.0)),
            ai_pulse_clips: HashMap::new(),
            active_tool: TimelineTool::Pointer,
            collision_mode: CollisionMode::Block,
            magnet_snap: settings.magnet_snap,
            show_keyframes: false,
            pixels_per_sec: 86.0,
            scroll_x_sec: 0.0,
            scroll_y_px: 0.0,
            selected_clip_ids: Vec::new(),
            active_drag: None,
            active_snap_guide: None,
            marquee_rect: None,
            track_add_menu: None,
            pending_tts_target_track: None,
            pending_tts_focus: false,
            select_object_mode: false,
            stage_selected_object: None,
            stage_selection_rect: None,
            stage_media_status: None,
            welcome_active: false,
            welcome_recent: Vec::new(),
            welcome_error: None,
            hub: HubState::default(),
            media_search_edit: TextEditState::new("", false),
            idle_tab: InspectorIdleTab::MediaBin,
            clip_tab: InspectorClipTab::Effect,
            inspector_scroll_y: 0.0,
            inspector_content_h: 0.0,
            selected_track_id: None,
            track_solo_id: None,
            collapsed_modifiers: HashSet::new(),
            expanded_tracks: HashSet::new(),
            expanded_kf_props: HashSet::new(),
            scale_locked: true,
            playback_collapsed: false,
            stabilization_collapsed: false,
            audio_mix_collapsed: false,
            compositing_collapsed: false,
            transform_collapsed: false,
            motion_blur_collapsed: false,
            transitions_collapsed: true,
            modifiers_collapsed: false,
            tts_card_collapsed: false,
            prop_text_collapsed: false,
            prop_text_extras_expanded: false,
            prop_shape_collapsed: false,
            prop_transform_collapsed: true,
            prop_transitions_collapsed: true,
            prop_details_collapsed: true,
            pending_text_focus_clip_id: None,
            pending_inspector_scroll_top: false,
            pending_effect_reveal: None,
            pending_modifier_search_focus: false,
            text_edit_session: None,
            inline_text_edit: crate::ui_text_edit::InlineTextEditState::new(),
            available_font_families: Vec::new(),
            paint_preview: crate::ui_paint::PaintPreviewState::new(),
            modifier_clipboard: None,
            show_add_modifier_menu: false,
            add_modifier_is_audio: false,
            add_modifier_scroll_y: 0.0,
            modifier_search_edit: TextEditState::new("", false),
            modifier_category_filter: None,
            modifier_popover_selected_idx: 0,
            open_transition_picker: None,
            show_blend_menu: false,
            show_frame_rate_menu: false,
            show_repeat_menu: false,
            show_stabilization_menu: false,
            show_upsampling_menu: false,
            show_media_add_menu: false,
            media_add_anchor: None,
            selected_media_item_idx: None,
            show_easing_menu: None,
            show_header_menu: false,
            project_menu_ui: crate::project_menu::ProjectMenuUiState::default(),
            exit_requested: false,
            show_workspace_menu: false,
            text_letter_spacing: 0.0,
            text_line_height: 1.2,
            editing_header_title: false,
            header_title_edit,
            project_name_edit,
            fps_edit,
            width_edit,
            height_edit,
            clip_name_edit: TextEditState::new("", false),
            clip_text_edit: TextEditState::new("", false),
            text_color_hex_edit: TextEditState::new("#ffffff", false),
            text_outline_color_hex_edit: TextEditState::new("#11111b", false),
            text_shadow_color_hex_edit: TextEditState::new("#000000", false),
            text_box_color_hex_edit: TextEditState::new("#11111b", false),
            shape_fill_hex_edit: TextEditState::new(anakot_core::DEFAULT_SHAPE_FILL, false),
            shape_stroke_hex_edit: TextEditState::new(anakot_core::DEFAULT_SHAPE_STROKE_COLOR, false),
            tts_script_edit: TextEditState::new("Welcome to Anakot Native Studio.", true),
            media_path_edit: TextEditState::new("", false),
            export_path_edit: TextEditState::new("out/anakot-export.mp4", false),
            show_fps_dropdown: false,
            active_modal: ActiveModal::None,
            prev_focused_field: None,
            media_bin,
            media_folders: Vec::new(),
            active_media_folder_id: None,
            creating_media_folder: false,
            new_folder_name_edit: TextEditState::new("", false),
            renaming_media_folder_id: None,
            rename_folder_edit: TextEditState::new("", false),
            moving_media_item_idx: None,
            tts_loading: false,
            tts_status: None,
            tts_rx: None,
            export_loading: false,
            export_status: None,
            export_rx: None,
            media_importing: false,
            file_dialog_rx: None,
            media_import_rx: None,
            stereo_meter: [0.34, 0.29, 0.56, 0.51],
            audio: crate::audio::AudioEngine::new(),
            chat: ChatUiState::new_with_welcome(probe_providers, welcome_scenes),
            updater,
            settings,
            settings_store,
            settings_ui: crate::ui_settings::SettingsUiState::default(),
            shortcuts_ui: crate::shortcuts::ShortcutsUiState::default(),
            system_theme_is_light: None,
            last_timeline_tracks_width: 800.0,
            settings_store_path,
            tts_key_status: anakot_tts::TtsApiKeyStatus {
                configured: false,
                source: anakot_tts::TtsKeySource::None,
                masked_key: None,
            },
            tts_saved_key_present: false,
            tts_secrets_path_override: None,
            #[cfg(test)]
            tts_env_key_override: None,
            // Cached GPU adapter summary for About Anakot modal
            gpu_adapter_summary: None,
            cli_install_status: crate::cli_installer::CliInstallStatus::Unavailable(
                "Not checked yet".to_string(),
            ),

            last_saved_manifest_hash,
            pending_unsaved_action: None,
            pending_after_save_as: None,
            save_as_modal: SaveAsModalState::default(),
            missing_media_items: Vec::new(),
            missing_media_scroll_y: 0.0,
            missing_media_scrollbar_dragging: false,
            missing_media_scrollbar_grab_y: 0.0,
            command_runner: crate::commands::EditorCommandRunner::new(),
            tool_controller: crate::tools::ToolController::default(),
            scene_selection: anakot_core::SceneSelection::default(),
            design_panel: crate::ui_design::DesignPanelState::default(),
            shape_flyout_open: false,
            design_mode_active: false,
            mcp_bridge,
            mcp_client_reports: Vec::new(),
            mcp_status_message: None,
            mcp_last_tool: None,
            mcp_call_count: 0,
            mcp_last_activity_at: None,
        };
        #[cfg(not(test))]
        let mut state = state;
        #[cfg(not(test))]
        {
            state.apply_settings();
            state.apply_ffmpeg_override();
            state.refresh_tts_api_key_status();
        }
        state
    }

    pub fn attach_watcher(&mut self, root: &Path) -> Result<(), String> {
        let (watcher, rx) = ProjectWatcher::start_channel(root, Arc::clone(&self.suppression))
            .map_err(|e| e.to_string())?;
        watcher.sync_baseline(self.manifest.clone());
        self.watcher = Some(watcher);
        self.watch_rx = Some(rx);
        self.project_root = Some(root.to_path_buf());
        self.save_status = ProjectSaveStatus::Saved;
        self.request_missing_waveforms();
        Ok(())
    }

    /// Queue background audio decode + waveform extraction for any clip on the
    /// timeline with a `source_path` that doesn't yet have waveform peaks.
    pub fn request_missing_waveforms(&mut self) {
        let mut to_decode = Vec::new();
        for clip in &self.manifest.clips {
            if !matches!(clip.kind, TrackKind::Video | TrackKind::Audio)
                || clip.motion_path().is_some()
            {
                continue;
            }
            let has_peaks = clip
                .waveform_peaks
                .as_ref()
                .is_some_and(|p| !p.is_empty());
            if has_peaks {
                continue;
            }
            let Some(raw) = clip
                .source_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let resolved = self.resolve_media_path(raw);
            if resolved.is_file() && !is_image_path(&resolved) {
                to_decode.push(resolved);
            }
        }
        for path in to_decode {
            self.audio.ensure_decoded(&path);
        }
    }

    fn sync_audio_playback(&mut self) {
        let root = self.project_root.clone();
        let root_dir = self.manifest.root_dir.clone();
        let clips = crate::audio::collect_audible_clips(
            &self.manifest,
            self.track_solo_id.as_deref(),
            |raw| resolve_media_path_with(root.as_deref(), &root_dir, raw),
        );
        self.audio.sync_playback(
            self.is_playing,
            self.playhead_sec,
            self.playback_speed,
            clips,
        );
    }

    /// Returns `true` when external filesystem watchers or background async jobs
    /// require periodic idle polling in the `winit` event loop.
    pub fn has_background_watchers(&self) -> bool {
        self.watch_rx.is_some()
            || self.mcp_bridge.is_some()
            || self.chat.has_pending_background_work()
            || self.updater.is_busy()
            || self.tts_rx.is_some()
            || self.export_rx.is_some()
            || self.file_dialog_rx.is_some()
            || self.media_import_rx.is_some()
            || self.audio.has_pending_waveforms()
    }

    /// Poll only non-blocking background channels (ProjectWatcher, provider probe,
    /// agent events, TTS, export) without advancing playback clocks. Returns `true`
    /// if any external state changed and a UI redraw is needed.
    pub fn poll_background_events(&mut self) -> bool {
        let mut dirty = false;

        let mut watch_events = Vec::new();
        if let Some(rx) = &self.watch_rx {
            while let Ok(evt) = rx.try_recv() {
                watch_events.push(evt);
            }
        }
        for evt in watch_events {
            self.apply_watch_event(evt);
            dirty = true;
        }

        if self.chat.poll_events(
            self.project_root.as_deref(),
            &self.manifest,
            self.playhead_sec,
            &self.selected_clip_ids,
        ) {
            dirty = true;
        }

        if self.updater.poll_events() {
            if self.updater.modal_open && self.active_modal != ActiveModal::Updater {
                self.open_modal(ActiveModal::Updater);
            }
            dirty = true;
        }

        if self.poll_mcp_bridge() {
            dirty = true;
        }

        if let Some(rx) = &self.tts_rx {
            if let Ok(result) = rx.try_recv() {
                self.tts_loading = false;
                self.tts_rx = None;
                match result {
                    Ok((rel_path, duration, peaks)) => {
                        let _ = self.add_generated_tts_clip(rel_path, duration, peaks);
                    }
                    Err(err) => {
                        self.tts_status = Some(format!("TTS error: {err}"));
                    }
                }
                dirty = true;
            }
        }

        if let Some(rx) = &self.export_rx {
            if let Ok(result) = rx.try_recv() {
                self.export_loading = false;
                self.export_rx = None;
                match result {
                    Ok(out_path) => {
                        self.export_status = Some(format!("Exported → {out_path}"));
                        self.show_toast(format!("Exported {out_path}"));
                    }
                    Err(err) => {
                        self.export_status = Some(format!("Export failed: {err}"));
                    }
                }
                dirty = true;
            }
        }

        // Non-blocking native file/folder picker completion
        let dialog_done = self
            .file_dialog_rx
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(res) => Some(Some(res)),
                Err(mpsc::TryRecvError::Disconnected) => Some(None),
                Err(mpsc::TryRecvError::Empty) => None,
            });
        if let Some(maybe_res) = dialog_done {
            self.file_dialog_rx = None;
            if let Some(res) = maybe_res {
                if !res.paths.is_empty() {
                    match res.target {
                        FileDialogTarget::ImportMediaFiles | FileDialogTarget::ImportMediaFolder => {
                            self.import_media_paths_async(res.paths);
                        }
                        FileDialogTarget::AddImageLayer {
                            track_id,
                            playhead_sec,
                        } => {
                            if let Some(path) = res.paths.into_iter().next() {
                                self.add_image_layer_async(track_id, playhead_sec, path);
                            }
                        }
                        FileDialogTarget::InsertTrackMedia {
                            track_id,
                            expected_kind,
                            playhead_sec,
                        } => {
                            if let Some(path) = res.paths.into_iter().next() {
                                self.import_track_media_async(
                                    track_id,
                                    expected_kind,
                                    playhead_sec,
                                    path,
                                );
                            }
                        }
                        FileDialogTarget::OpenWelcomeProject => {
                            if let Some(dir) = res.paths.into_iter().next() {
                                if let Err(err) = self.open_welcome_project(&dir) {
                                    self.welcome_error = Some(err);
                                }
                            }
                        }
                        FileDialogTarget::OpenStudioProject => {
                            if let Some(dir) = res.paths.into_iter().next() {
                                let _ = self.open_studio_project(&dir);
                            }
                        }
                        FileDialogTarget::PickNewProjectLocation => {
                            if let Some(dir) = res.paths.into_iter().next() {
                                let dir_str = dir.to_string_lossy().into_owned();
                                if self.hub.new_modal.open {
                                    self.hub.new_modal.location_edit.set_text(dir_str);
                                } else if self.hub.open_path_modal_open {
                                    self.hub.open_path_edit.set_text(dir_str);
                                }
                            }
                        }
                        FileDialogTarget::PickSaveAsLocation => {
                            if let Some(dir) = res.paths.into_iter().next() {
                                self.save_as_modal
                                    .location_edit
                                    .set_text(dir.to_string_lossy().into_owned());
                            }
                        }
                        FileDialogTarget::ReplaceClipSource { clip_id } => {
                            if let Some(path) = res.paths.into_iter().next() {
                                if self.active_modal() == ActiveModal::MissingMedia {
                                    self.relink_missing_media(&clip_id, &path);
                                } else {
                                    self.replace_clip_source_path(&clip_id, &path);
                                }
                            }
                        }
                        FileDialogTarget::PickFfmpegBinary => {
                            if let Some(path) = res.paths.into_iter().next() {
                                let p = path.to_string_lossy().into_owned();
                                let _ = self.set_preference(
                                    anakot_settings::PreferenceId::FfmpegBinaryPath,
                                    anakot_settings::PreferenceValue::Text(p),
                                );
                                self.settings_ui
                                    .drafts
                                    .remove(&anakot_settings::PreferenceId::FfmpegBinaryPath);
                                self.settings_ui
                                    .errors
                                    .remove(&anakot_settings::PreferenceId::FfmpegBinaryPath);
                            }
                        }
                        FileDialogTarget::PickTrustedFolder => {
                            if let Some(dir) = res.paths.into_iter().next() {
                                self.trust_folder(&dir, None);
                            }
                        }
                        FileDialogTarget::AttachChatImage => {
                            for p in res.paths {
                                self.attach_chat_image_from_path(&p);
                            }
                        }
                    }
                    dirty = true;
                }
            }
        }

        // Non-blocking background media import completion
        let mut import_events = Vec::new();
        let mut import_disconnected = false;
        if let Some(rx) = &self.media_import_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => import_events.push(ev),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        import_disconnected = true;
                        break;
                    }
                }
            }
        }
        for ev in import_events {
            dirty = true;
            match ev {
                MediaImportOutcome::Media { item } => {
                    self.media_bin.push(item.clone());
                    self.insert_media_bin_item(&item);
                    self.media_path_edit.clear();
                }
                MediaImportOutcome::ImageLayer {
                    track_id,
                    playhead_sec,
                    meta,
                } => {
                    crate::quick_add::complete_image_layer_import(
                        self,
                        &track_id,
                        playhead_sec,
                        meta,
                    );
                }
                MediaImportOutcome::TrackMedia {
                    track_id,
                    expected_kind,
                    playhead_sec,
                    meta,
                } => {
                    let _ = self.complete_track_media_import(
                        &track_id,
                        expected_kind,
                        playhead_sec,
                        meta,
                    );
                }
                MediaImportOutcome::Done {
                    imported,
                    total,
                    last_error,
                } => {
                    self.media_importing = false;
                    self.media_import_rx = None;
                    if imported > 0 {
                        self.show_toast(if imported == 1 {
                            "Imported 1 media file".to_string()
                        } else {
                            format!("Imported {imported} of {total} media files")
                        });
                    } else if let Some(err) = last_error {
                        self.show_toast(format!("Import error: {err}"));
                    }
                }
            }
        }
        if import_disconnected {
            self.media_importing = false;
            self.media_import_rx = None;
        }

        let decoded_audio = self.audio.poll_waveforms();
        if !decoded_audio.is_empty() {
            let root = self.project_root.clone();
            let root_dir = self.manifest.root_dir.clone();
            for meta in decoded_audio {
                if !meta.has_audio || meta.waveform_peaks.is_empty() {
                    continue;
                }
                for clip in &mut self.manifest.clips {
                    let Some(raw) = clip.source_path.as_deref().map(str::trim) else {
                        continue;
                    };
                    if raw.is_empty() {
                        continue;
                    }
                    let resolved = resolve_media_path_with(root.as_deref(), &root_dir, raw);
                    if resolved == meta.path
                        && clip.waveform_peaks.as_ref().is_none_or(|p| p.is_empty())
                    {
                        clip.waveform_peaks = Some(meta.waveform_peaks.clone());
                        dirty = true;
                    }
                }
                for item in &mut self.media_bin {
                    if let Some(raw) = item.path.as_deref() {
                        if resolve_media_path_with(root.as_deref(), &root_dir, raw) == meta.path {
                            item.has_audio = true;
                            if item.waveform_peaks.as_ref().is_none_or(|p| p.is_empty()) {
                                item.waveform_peaks = Some(meta.waveform_peaks.clone());
                            }
                        }
                    }
                }
            }
        }

        dirty
    }

    /// Total timeline duration used by transport scrubber and ruler.
    pub fn total_duration_sec(&self) -> f64 {
        self.manifest.duration_sec().max(10.0)
    }

    pub fn stage_aspect(&self) -> f32 {
        (self.manifest.width.max(1) as f32) / (self.manifest.height.max(1) as f32)
    }

    /// Format a timestamp using `RationalTime` exact frame math.
    pub fn format_timecode(&self, sec: f64) -> String {
        RationalTime::from_seconds(sec.max(0.0)).format_timecode(self.manifest.fps)
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 3.2));
    }

    /// User manually scrubbed/seeked the timeline ruler or transport slider.
    /// Automatically pauses Follow-AI if it was enabled, stops playback when
    /// `timeline_scrub_stops_playback` is on, and syncs playhead-following selection.
    pub fn user_scrub_to(&mut self, time_sec: f64) {
        use anakot_settings::{PreferenceId as P, PreferenceSource};
        self.playhead_sec = time_sec.clamp(0.0, self.total_duration_sec().max(60.0));
        if self.is_playing && self.settings_store.bool(P::TimelineScrubStopsPlayback) {
            self.is_playing = false;
        }
        if self.follow_ai {
            self.follow_ai = false;
            self.follow_ai_paused_by_user = true;
            self.show_toast("Follow AI paused — manual scrub");
        }
        self.sync_selection_to_playhead();
    }

    /// Toggle Follow-AI mode explicitly from the Preview Tool Rail.
    pub fn toggle_follow_ai(&mut self) {
        self.follow_ai = !self.follow_ai;
        if self.follow_ai {
            self.follow_ai_paused_by_user = false;
            self.show_toast("Follow AI enabled — auto-previewing AI scenes");
        } else {
            self.show_toast("Follow AI off");
        }
    }

    /// Jump playhead explicitly from a clickable Scene Landed chip in chat.
    pub fn jump_to_scene_chip(&mut self, time_sec: f64, label: &str) {
        self.playhead_sec = time_sec.max(0.0);
        self.ensure_time_visible(time_sec);
        self.show_toast(format!("Jumped to {label}"));
    }

    pub fn ensure_time_visible(&mut self, time_sec: f64) {
        use anakot_settings::{PlayheadFollowMode, PreferenceId as P, PreferenceSource};
        let mode = self
            .settings_store
            .choice::<PlayheadFollowMode>(P::TimelinePlayheadFollow);
        let pps = self.pixels_per_sec.max(1.0);
        let visible_sec = (self.last_timeline_tracks_width.max(60.0) as f64) / pps;
        let max_sx = (self.total_duration_sec() + 4.0 - visible_sec).max(0.0);
        let t = time_sec.max(0.0);
        match mode {
            PlayheadFollowMode::Off => {}
            PlayheadFollowMode::Edge => {
                let margin = (visible_sec * 0.1).min(0.5);
                if t < self.scroll_x_sec + margin {
                    self.scroll_x_sec = (t - margin).clamp(0.0, max_sx);
                } else if t > self.scroll_x_sec + visible_sec - margin {
                    self.scroll_x_sec = (t - visible_sec + margin).clamp(0.0, max_sx);
                }
            }
            PlayheadFollowMode::Page => {
                if t < self.scroll_x_sec || t >= self.scroll_x_sec + visible_sec {
                    self.scroll_x_sec = (t - visible_sec * 0.05).clamp(0.0, max_sx);
                }
            }
            PlayheadFollowMode::Center => {
                self.scroll_x_sec = (t - visible_sec * 0.5).clamp(0.0, max_sx);
            }
        }
    }

    /// Commit a manifest mutation to undo/redo history and atomically persist
    /// to disk (with self-write suppression) if a project folder is attached.
    pub fn commit_manifest(&mut self, next: ProjectManifest) {
        let mut normalized = next;
        normalize_manifest(&mut normalized);
        self.manifest = normalized.clone();
        self.history.push(normalized.clone());
        self.sync_inspector_fields();
        self.persist_if_disk();
        self.sync_mcp_session();
    }

    /// Active syntax highlighting theme for the AI Co-Editor live code preview.
    pub fn code_theme(&self) -> anakot_settings::CodeTheme {
        use anakot_settings::{CodeTheme, PreferenceId, PreferenceSource};
        self.settings_store
            .choice::<CodeTheme>(PreferenceId::CodeTheme)
    }

    /// Whether Project Trust gating is enabled.
    pub fn require_project_trust(&self) -> bool {
        use anakot_settings::{PreferenceId, PreferenceSource};
        self.settings_store.bool(PreferenceId::RequireProjectTrust)
    }

    /// Returns `true` when Project Trust is disabled, the session is the
    /// in-memory demo project, or the active project folder is trusted.
    pub fn is_active_project_trusted(&self) -> bool {
        if !self.require_project_trust() {
            return true;
        }
        let Some(root) = self.project_root.as_deref() else {
            return true;
        };
        self.settings_store.is_path_trusted(root)
    }

    /// Typed list of user-trusted project folders.
    pub fn trusted_sources(&self) -> Vec<anakot_settings::TrustedSource> {
        self.settings_store.trusted_source_entries()
    }

    /// Add `path` to `trusted_sources` and persist settings.
    pub fn trust_folder(&mut self, path: &Path, label: Option<&str>) -> bool {
        self.ensure_settings_store_synced();
        let added = self.settings_store.trust_path(path, label);
        if added {
            let _ = self.save_settings_store();
            self.show_toast("Trusted project folder");
        }
        added
    }

    /// Trust the active disk-backed project folder.
    pub fn trust_current_project(&mut self) -> bool {
        let Some(root) = self.project_root.clone() else {
            self.show_toast("Demo session has no disk folder to trust");
            return false;
        };
        self.trust_folder(&root, None)
    }

    /// Remove `stored_path` from `trusted_sources` and persist settings.
    pub fn untrust_folder(&mut self, stored_path: &str) -> bool {
        self.ensure_settings_store_synced();
        let removed = self.settings_store.untrust_path(stored_path);
        if removed {
            let _ = self.save_settings_store();
            self.show_toast("Removed trusted folder");
        }
        removed
    }

    /// Remove all typed trusted folders while keeping legacy entries intact.
    pub fn clear_trusted_folders(&mut self) -> bool {
        self.ensure_settings_store_synced();
        let cleared = self.settings_store.clear_trusted_sources();
        if cleared {
            let _ = self.save_settings_store();
            self.show_toast("Cleared trusted folders");
        }
        cleared
    }

    /// Submit the AI Co-Editor composer, gated by Project Trust when enabled.
    pub fn submit_ai_composer(&mut self) -> bool {
        if !self.is_active_project_trusted() {
            self.show_toast("Project folder is untrusted — click Trust Folder to run AI Co-Editor");
            return false;
        }
        let root = self.project_root.clone();
        let manifest = self.manifest.clone();
        let playhead = self.playhead_sec;
        let sel = self.selected_clip_ids.clone();
        let outcome = self
            .chat
            .submit_composer(root.as_deref(), &manifest, playhead, &sel);
        !matches!(
            outcome,
            crate::chat::SubmitOutcome::Ignored | crate::chat::SubmitOutcome::Error(_)
        )
    }

    /// Steer a queued AI prompt immediately, gated by Project Trust when enabled.
    pub fn steer_ai_prompt(&mut self, queued_id: &str) -> bool {
        if !self.is_active_project_trusted() {
            self.show_toast("Project folder is untrusted — click Trust Folder to run AI Co-Editor");
            return false;
        }
        let root = self.project_root.clone();
        let manifest = self.manifest.clone();
        let playhead = self.playhead_sec;
        let sel = self.selected_clip_ids.clone();
        self.chat
            .steer_now(queued_id, root.as_deref(), &manifest, playhead, &sel);
        true
    }

    /// Refresh cached `anakot` CLI symlink status (never called from render).
    pub fn refresh_cli_install_status(&mut self) {
        self.cli_install_status = crate::cli_installer::inspect_cli_install();
    }

    /// Install or update the `~/.local/bin/anakot` symlink.
    pub fn install_anakot_cli(&mut self) {
        match crate::cli_installer::install_cli_symlink() {
            Ok(path) => {
                self.refresh_cli_install_status();
                self.show_toast(format!("Installed CLI symlink at {}", path.display()));
            }
            Err(err) => {
                self.refresh_cli_install_status();
                self.show_toast(err);
            }
        }
    }

    /// Remove the `~/.local/bin/anakot` symlink if owned by Anakot.
    pub fn uninstall_anakot_cli(&mut self) {
        match crate::cli_installer::uninstall_cli_symlink() {
            Ok(true) => {
                self.refresh_cli_install_status();
                self.show_toast("Removed Anakot CLI symlink");
            }
            Ok(false) => {
                self.refresh_cli_install_status();
                self.show_toast("Anakot CLI symlink is not installed");
            }
            Err(err) => {
                self.refresh_cli_install_status();
                self.show_toast(err);
            }
        }
    }

    /// Drain and execute incoming loopback MCP Live Bridge commands from external
    /// AI desktop apps (Antigravity, Claude Desktop, Codex, OpenCode).
    pub fn poll_mcp_bridge(&mut self) -> bool {
        let mut envelopes = Vec::new();
        if let Some(server) = &self.mcp_bridge {
            while let Some(env) = server.try_recv() {
                envelopes.push(env);
            }
        }
        if envelopes.is_empty() {
            return false;
        }

        let mut dirty = false;
        for env in envelopes {
            let reply = self.handle_mcp_command(env.command);
            if reply.ok {
                dirty = true;
            }
            let _ = env.reply_tx.send(reply);
        }
        dirty
    }

    pub(crate) fn handle_mcp_command(
        &mut self,
        cmd: anakot_mcp::bridge::LiveBridgeCommand,
    ) -> anakot_mcp::bridge::BridgeResponse {
        use anakot_mcp::bridge::{
            BridgeResponse, LiveBridgeCommand, LiveProjectPayload, StudioControlAction,
            StudioLiveStatus,
        };
        use serde_json::json;

        const UNTRUSTED_MCP_ERR: &str =
            "Project folder is untrusted (Project Trust is enabled). Trust this folder in Anakot Settings → Trust before allowing MCP edits.";

        match cmd {
            LiveBridgeCommand::Ping => BridgeResponse::ok(json!({ "ok": true })),
            LiveBridgeCommand::GetStudioStatus => {
                let selected_object = self
                    .stage_selected_object
                    .as_ref()
                    .and_then(|s| s.to_selected_object_ref(&self.manifest))
                    .or_else(|| {
                        crate::chat::build_selected_object(&self.manifest, &self.selected_clip_ids)
                    });
                let port = self.mcp_bridge.as_ref().map(|b| b.port()).unwrap_or(0);
                let status = StudioLiveStatus {
                    pid: std::process::id(),
                    port,
                    project_root: self
                        .project_root
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    project_name: if self.welcome_active {
                        None
                    } else {
                        Some(self.manifest.name.clone())
                    },
                    welcome_active: self.welcome_active,
                    playhead_sec: self.playhead_sec,
                    is_playing: self.is_playing,
                    follow_ai: self.follow_ai,
                    width: self.manifest.width,
                    height: self.manifest.height,
                    fps: self.manifest.fps,
                    duration_sec: self.manifest.duration_sec(),
                    selected_clip_ids: self.selected_clip_ids.clone(),
                    selected_object,
                    clip_count: self.manifest.clips.len(),
                    track_count: self.manifest.tracks.len(),
                    motion_scene_paths: self.motion_scenes.keys().cloned().collect(),
                };
                match serde_json::to_value(status) {
                    Ok(val) => BridgeResponse::ok(val),
                    Err(e) => BridgeResponse::err(e.to_string()),
                }
            }
            LiveBridgeCommand::GetProject => {
                let payload = LiveProjectPayload {
                    manifest: self.manifest.clone(),
                    motion_scenes: self.motion_scenes.clone(),
                    project_root: self
                        .project_root
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                };
                match serde_json::to_value(payload) {
                    Ok(val) => BridgeResponse::ok(val),
                    Err(e) => BridgeResponse::err(e.to_string()),
                }
            }
            LiveBridgeCommand::CommitManifest {
                manifest,
                toast,
                pulse_clip_ids,
                focus_time_sec,
                focus_label,
            } => {
                if !self.is_active_project_trusted() {
                    return BridgeResponse::err(UNTRUSTED_MCP_ERR);
                }
                let diff = anakot_project::diff::diff_manifests(&self.manifest, &manifest);
                self.commit_manifest(manifest);

                for id in diff
                    .added_clip_ids
                    .iter()
                    .chain(diff.updated_clip_ids.iter())
                    .chain(pulse_clip_ids.iter())
                {
                    self.ai_pulse_clips.insert(id.clone(), 1.0);
                    if let Some(clip) = self.manifest.clips.iter().find(|c| &c.id == id) {
                        self.chat.record_landed_scene(
                            clip.id.clone(),
                            clip.name.clone(),
                            clip.timeline_start,
                        );
                    }
                }

                if self.follow_ai {
                    let target_t = focus_time_sec.or(diff.latest_scene_time);
                    if let Some(t) = target_t {
                        self.playhead_sec = t.max(0.0);
                        self.ensure_time_visible(t);
                    }
                }
                if let Some(msg) = toast {
                    self.show_toast(msg);
                } else if let Some(lbl) = focus_label.or(diff.latest_scene_label) {
                    self.show_toast(format!("MCP → {lbl}"));
                }
                BridgeResponse::ok(json!({ "committed": true }))
            }
            LiveBridgeCommand::UpsertMotionScene {
                relative_path,
                scene,
            } => {
                if !self.is_active_project_trusted() {
                    return BridgeResponse::err(UNTRUSTED_MCP_ERR);
                }
                if let Some(root) = &self.project_root {
                    let json_text = match serde_json::to_string_pretty(&scene) {
                        Ok(mut s) => {
                            s.push('\n');
                            s
                        }
                        Err(e) => return BridgeResponse::err(e.to_string()),
                    };
                    if let Ok(resolved) =
                        anakot_project::workspace::resolve_motion_path(root, &relative_path)
                    {
                        self.suppression.suppress(&resolved, &json_text);
                    }
                    if let Err(e) =
                        anakot_project::workspace::write_motion_file(root, &relative_path, &json_text)
                    {
                        return BridgeResponse::err(format!("Failed to write motion scene: {e}"));
                    }
                }
                self.motion_scenes.insert(relative_path.clone(), scene);
                let matching: Vec<(String, String, f64)> = self
                    .manifest
                    .clips
                    .iter()
                    .filter(|c| c.motion_path() == Some(relative_path.as_str()))
                    .map(|c| (c.id.clone(), c.name.clone(), c.timeline_start))
                    .collect();
                for (id, name, start) in matching {
                    self.ai_pulse_clips.insert(id.clone(), 1.0);
                    self.chat.record_landed_scene(id, name, start);
                    if self.follow_ai {
                        self.playhead_sec = start;
                        self.ensure_time_visible(start);
                    }
                }
                BridgeResponse::ok(json!({ "saved": true, "relativePath": relative_path }))
            }
            LiveBridgeCommand::OpenProject { project_root } => {
                let path = PathBuf::from(&project_root);
                match self.open_welcome_project(&path) {
                    Ok(()) => BridgeResponse::ok(json!({ "opened": true, "projectRoot": project_root })),
                    Err(e) => BridgeResponse::err(e),
                }
            }
            LiveBridgeCommand::ControlStudio(action) => {
                if !self.is_active_project_trusted() {
                    return BridgeResponse::err(UNTRUSTED_MCP_ERR);
                }
                match action {
                    StudioControlAction::Seek { time_sec } => {
                        self.playhead_sec = time_sec.clamp(0.0, self.total_duration_sec().max(60.0));
                        self.ensure_time_visible(self.playhead_sec);
                    }
                    StudioControlAction::SetPlayback { playing } => {
                        self.is_playing = playing;
                    }
                    StudioControlAction::SelectClips { clip_ids } => {
                        self.selected_clip_ids = clip_ids;
                        self.selected_track_id = None;
                        self.sync_inspector_fields();
                    }
                    StudioControlAction::SetFollowAi { enabled } => {
                        self.follow_ai = enabled;
                        if enabled {
                            self.follow_ai_paused_by_user = false;
                        }
                    }
                    StudioControlAction::Undo => self.undo(),
                    StudioControlAction::Redo => self.redo(),
                    StudioControlAction::ShowToast { message } => self.show_toast(message),
                }
                BridgeResponse::ok(json!({ "ok": true }))
            }
            LiveBridgeCommand::NotifyActivity { tool_name } => {
                self.mcp_call_count = self.mcp_call_count.saturating_add(1);
                self.mcp_last_tool = Some(tool_name);
                self.mcp_last_activity_at = Some(std::time::Instant::now());
                BridgeResponse::ok(json!({ "ok": true }))
            }
            LiveBridgeCommand::ListCommands => {
                let items: Vec<serde_json::Value> = anakot_core::list_commands()
                    .iter()
                    .map(|spec| {
                        json!({
                            "id": spec.id,
                            "category": spec.category,
                            "summary": spec.summary,
                        })
                    })
                    .collect();
                BridgeResponse::ok(json!({ "count": items.len(), "commands": items }))
            }
            LiveBridgeCommand::ExecuteCommand { id, params } => {
                if !self.is_active_project_trusted() {
                    return BridgeResponse::err(UNTRUSTED_MCP_ERR);
                }
                match self.execute_command(&id, params) {
                    Ok(outcome) => BridgeResponse::ok(json!({ "outcome": outcome })),
                    Err(e) => BridgeResponse::err(e.to_string()),
                }
            }
        }
    }

    /// Execute a registered `anakot-core` command via `self.command_runner` with 1 undo entry.
    pub fn execute_command(
        &mut self,
        id: &str,
        params: serde_json::Value,
    ) -> Result<anakot_core::CommandOutcome, anakot_core::CommandError> {
        let mut runner = std::mem::take(&mut self.command_runner);
        let mut sel = std::mem::take(&mut self.scene_selection);
        let res = runner.execute(self, &mut sel, id, params);
        self.scene_selection = sel;
        self.command_runner = runner;
        res
    }

    /// Handle an action emitted by any of the 6 `ui_design` inspector panels.
    pub fn apply_design_action(&mut self, action: crate::ui_design::DesignPanelAction) {
        use crate::tools::ToolId;
        use crate::ui_design::{DesignPanelAction, DesignToolHint};
        match action {
            DesignPanelAction::None => {}
            DesignPanelAction::Command { id, params } => {
                if let Err(err) = self.execute_command(&id, params) {
                    self.show_toast(format!("Command error: {err}"));
                }
            }
            DesignPanelAction::SetTool(hint) => {
                let tool = match hint {
                    DesignToolHint::Move => ToolId::Move,
                    DesignToolHint::Pen => ToolId::Pen,
                    DesignToolHint::Text => ToolId::Text,
                    DesignToolHint::Eyedropper => ToolId::Eyedropper,
                };
                self.tool_controller.set_tool(tool);
                self.design_mode_active = true;
            }
            DesignPanelAction::PickEyedropper {
                node_id,
                target,
                index,
            } => {
                self.scene_selection = anakot_core::SceneSelection::single(node_id);
                self.tool_controller.eyedropper_target = Some((target.as_str(), index));
                self.tool_controller.set_tool(ToolId::Eyedropper);
                self.design_mode_active = true;
                self.show_toast("Eyedropper — click stage to sample color");
            }
            DesignPanelAction::OpenFontSearch { node_id } => {
                self.scene_selection = anakot_core::SceneSelection::single(node_id);
                self.design_panel.font_search_open = true;
            }
            DesignPanelAction::PickImageAsset {
                node_id,
                target: _,
                index: _,
            } => {
                self.scene_selection = anakot_core::SceneSelection::single(node_id);
                self.show_toast("Choose an image asset from Media Bin");
            }
        }
    }

    /// Dispatch a stage pointer event through `self.tool_controller` & `self.command_runner`
    /// without cloning `manifest` or `history`.
    pub fn dispatch_stage_tool_pointer(
        &mut self,
        event: crate::tools::StagePointerEvent,
    ) -> crate::tools::ToolEventOutcome {
        let snap_ctx = crate::tools::SnapContext {
            stage_width: f64::from(self.manifest.width.max(1)),
            stage_height: f64::from(self.manifest.height.max(1)),
            snap_pixel_grid: self.magnet_snap,
            show_thirds: self.show_guides,
            show_safe_area: self.show_guides,
            ..crate::tools::SnapContext::default()
        };
        let outcome = self.tool_controller.handle_pointer_event(
            event,
            &mut self.command_runner,
            &mut self.manifest,
            &mut self.history,
            &mut self.scene_selection,
            &snap_ctx,
        );
        if outcome.committed_undo {
            self.sync_inspector_fields();
            self.persist_if_disk();
            self.sync_mcp_session();
        }
        outcome
    }

    pub fn persist_if_disk(&mut self) {
        let Some(root) = &self.project_root else {
            self.save_status = ProjectSaveStatus::Demo;
            return;
        };
        match suppress_manifest(&self.suppression, &self.manifest) {
            Ok(content) => match write_project_file(root, &content) {
                Ok(()) => {
                    self.last_saved_manifest_hash = anakot_project::content_hash(&content);
                    self.save_status = ProjectSaveStatus::Saved;
                }
                Err(err) => self.save_status = ProjectSaveStatus::Error(err.to_string()),
            },
            Err(err) => {
                self.save_status = ProjectSaveStatus::Error(err.to_string());
            }
        }
        if let Some(watcher) = &self.watcher {
            watcher.sync_baseline(self.manifest.clone());
        }
    }

    pub fn undo(&mut self) {
        self.text_edit_session = None;
        self.pending_text_focus_clip_id = None;
        if let Some(prev) = self.history.undo().cloned() {
            self.manifest = prev;
            self.sync_inspector_fields();
            self.persist_if_disk();
            self.show_toast("Undo");
        }
    }

    pub fn redo(&mut self) {
        self.text_edit_session = None;
        self.pending_text_focus_clip_id = None;
        if let Some(next) = self.history.redo().cloned() {
            self.manifest = next;
            self.sync_inspector_fields();
            self.persist_if_disk();
            self.show_toast("Redo");
        }
    }

    pub fn select_single_clip(&mut self, clip_id: Option<String>) {
        // Commit any active live text draft for the outgoing clip BEFORE switching selection
        // so drafts never leak onto the newly selected clip.
        self.commit_text_draft_if_active();
        self.pending_text_focus_clip_id = None;
        self.selected_clip_ids.clear();
        if let Some(id) = clip_id {
            self.selected_clip_ids.push(id);
            self.selected_track_id = None;
            self.inspector_scroll_y = 0.0;
            // Auto-switch to Text tab for Caption/Text clips, Effect tab otherwise.
            if let Some(c) = self.primary_selected_clip() {
                let is_text = c.kind == TrackKind::Caption || c.text.is_some();
                if is_text {
                    self.clip_tab = InspectorClipTab::Text;
                } else {
                    self.clip_tab = InspectorClipTab::Effect;
                }
            }
        }
        self.sync_inspector_fields();
    }

    pub fn select_track(&mut self, track_id: Option<String>) {
        self.commit_text_draft_if_active();
        self.pending_text_focus_clip_id = None;
        self.selected_clip_ids.clear();
        self.selected_track_id = track_id;
        self.inspector_scroll_y = 0.0;
    }

    /// Relink or replace a clip's media source path in one undoable history step.
    pub fn replace_clip_source_path(&mut self, clip_id: &str, path: &Path) {
        let mut next = self.manifest.clone();
        let Some(clip) = next.clips.iter_mut().find(|c| c.id == clip_id) else {
            return;
        };
        let stored = self
            .project_root
            .as_ref()
            .and_then(|root| path.strip_prefix(root).ok())
            .map(|rel| rel.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        clip.source_path = Some(stored);
        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            clip.name = fname.to_string();
        }
        self.commit_manifest(next);
        self.request_missing_waveforms();
        self.show_toast("Replaced clip source");
    }

    /// Reset only the Playback section (speed = 1.0, fade in/out = 0.0, source_in = 0.0,
    /// frame_rate = Native, repeat_mode = Hold) for `clip_id` without disturbing other sections.
    pub fn reset_clip_playback(&mut self, clip_id: &str) {
        let mut next = self.manifest.clone();
        if let Some(clip) = next.clips.iter_mut().find(|c| c.id == clip_id) {
            clip.source_in = 0.0;
            clip.fade_in = Some(0.0);
            clip.fade_out = Some(0.0);
            clip.frame_rate = None;
            clip.repeat_mode = None;
            if let Some(eff) = clip.effect.as_mut() {
                eff.speed = Some(1.0);
            }
            self.commit_manifest(next);
            self.show_toast("Reset Playback section");
        }
    }

    /// Reset only the Stabilization section (`method = Off`) for `clip_id`.
    pub fn reset_clip_stabilization(&mut self, clip_id: &str) {
        let mut next = self.manifest.clone();
        if let Some(clip) = next.clips.iter_mut().find(|c| c.id == clip_id) {
            clip.stabilization = None;
            self.commit_manifest(next);
            self.show_toast("Reset Stabilization section");
        }
    }

    /// Reset only the Compositing section (visible = true, upsampling = Bicubic,
    /// opacity = 1.0, blend_mode = Normal, clearing opacity keyframes) without disturbing other sections.
    pub fn reset_clip_compositing(&mut self, clip_id: &str) {
        let mut next = self.manifest.clone();
        if let Some(clip) = next.clips.iter_mut().find(|c| c.id == clip_id) {
            clip.muted = Some(false);
            clip.filter = Some(anakot_core::StripFilter::Bicubic);
            clip.transform.opacity = 1.0;
            clip.blend_mode = Some(anakot_core::BlendMode::Normal);
            if let Some(kfs) = clip.keyframes.as_mut() {
                kfs.remove("transform.opacity");
            }
            self.commit_manifest(next);
            self.show_toast("Reset Compositing section");
        }
    }

    /// Reset only the Motion Blur section (`enabled = false, angle = 180°, phase = -90°, samples = 8`).
    pub fn reset_clip_motion_blur(&mut self, clip_id: &str) {
        let mut next = self.manifest.clone();
        if let Some(clip) = next.clips.iter_mut().find(|c| c.id == clip_id) {
            clip.motion_blur = None;
            self.commit_manifest(next);
            self.show_toast("Reset Motion blur section");
        }
    }

    /// Create a new declarative Sequence (MotionScene) in the Media library.
    pub fn create_new_sequence(&mut self) -> String {
        let mut idx = self
            .media_bin
            .iter()
            .filter(|it| it.motion_scene.is_some())
            .count()
            + 1;
        let (seq_name, rel_path) = loop {
            let name = format!("Sequence {idx}");
            let path = format!("motion/sequence-{idx}.motion.json");
            if !self.motion_scenes.contains_key(&path)
                && !self.media_bin.iter().any(|m| m.name == name)
            {
                break (name, path);
            }
            idx += 1;
        };
        let scene = MotionScene {
            version: "1.0".to_string(),
            id: Some(format!("seq-{idx}")),
            name: Some(seq_name.clone()),
            duration: 5.0,
            fps: self.manifest.fps.max(1.0),
            width: self.manifest.width.max(16),
            height: self.manifest.height.max(16),
            background: anakot_core::ColorRgba::new(0.07, 0.07, 0.11, 1.0),
            layers: Vec::new(),
        };
        if let Some(root) = self.project_root.as_ref() {
            let full = root.join(&rel_path);
            if let Some(parent) = full.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(&scene) {
                let _ = std::fs::write(&full, json);
            }
        }
        self.motion_scenes.insert(rel_path.clone(), scene);
        self.media_bin.insert(
            0,
            MediaBinItem {
                name: seq_name.clone(),
                kind: TrackKind::Video,
                duration: 5.0,
                path: None,
                motion_scene: Some(rel_path),
                folder_id: self.active_media_folder_id.clone(),
                has_audio: false,
                waveform_peaks: None,
            },
        );
        self.selected_media_item_idx = Some(0);
        self.show_toast(format!("Created {seq_name}"));
        seq_name
    }

    /// Reset only the Transitions section (clear intro/outro transitions) without
    /// disturbing other clip sections.
    pub fn reset_clip_transitions(&mut self, clip_id: &str) {
        let mut next = self.manifest.clone();
        if let Some(clip) = next.clips.iter_mut().find(|c| c.id == clip_id) {
            clip.transitions = None;
            self.commit_manifest(next);
            self.show_toast("Reset Transitions section");
        }
    }

    /// Reset only the Audio Mix section (volume = 1.0, pan = 0.0, clearing their keyframes)
    /// without disturbing Playback or Audio Effects.
    pub fn reset_clip_audio_mix(&mut self, clip_id: &str) {
        let mut next = self.manifest.clone();
        if let Some(clip) = next.clips.iter_mut().find(|c| c.id == clip_id) {
            clip.volume = 1.0;
            clip.pan = Some(0.0);
            if let Some(kfs) = clip.keyframes.as_mut() {
                kfs.remove("volume");
                kfs.remove("pan");
            }
            self.commit_manifest(next);
            self.show_toast("Reset Audio Mix section");
        }
    }

    /// Reset contextual Text Properties panel to its default expanded/collapsed state.
    pub fn reset_text_panel_defaults(&mut self) {
        self.prop_text_collapsed = false;
        self.prop_text_extras_expanded = false;
        self.prop_transform_collapsed = true;
        self.prop_transitions_collapsed = true;
        self.prop_details_collapsed = true;
        self.inspector_scroll_y = 0.0;
        self.pending_inspector_scroll_top = true;
    }

    /// Reset contextual Shape Properties panel to its default expanded/collapsed state.
    pub fn reset_shape_panel_defaults(&mut self) {
        self.prop_shape_collapsed = false;
        self.prop_transform_collapsed = true;
        self.prop_details_collapsed = true;
        self.inspector_scroll_y = 0.0;
        self.pending_inspector_scroll_top = true;
    }

    /// Update a Text clip's content live during typing without pushing undo entries yet.
    /// Captures the pre-edit baseline manifest on the first keystroke so Escape can revert
    /// cleanly and Enter/blur commits exactly ONE undo step.
    pub fn update_text_draft_live(&mut self, clip_id: &str, new_text: String) {
        let same_session = self
            .text_edit_session
            .as_ref()
            .is_some_and(|s| s.clip_id == clip_id);
        if !same_session {
            self.commit_text_draft_if_active();
            let baseline_text = self
                .manifest
                .clips
                .iter()
                .find(|c| c.id == clip_id)
                .and_then(|c| c.text.as_ref())
                .map(|t| t.text.clone())
                .unwrap_or_default();
            self.text_edit_session = Some(TextEditSession {
                clip_id: clip_id.to_string(),
                baseline_manifest: self.manifest.clone(),
                baseline_text,
            });
        }
        if let Some(clip) = self.manifest.clips.iter_mut().find(|c| c.id == clip_id) {
            let td = clip
                .text
                .get_or_insert_with(crate::quick_add::default_quick_add_text_data);
            td.text = new_text;
        }
    }

    /// Flush any active live text draft session without touching direct edits.
    /// Useful before other manifest-mutating actions so undo entries stay clean and distinct.
    pub fn flush_pending_text_draft(&mut self) -> bool {
        self.commit_text_draft_if_active()
    }

    fn commit_text_draft_if_active(&mut self) -> bool {
        let Some(session) = self.text_edit_session.take() else {
            return false;
        };
        let current_text = self
            .manifest
            .clips
            .iter()
            .find(|c| c.id == session.clip_id)
            .and_then(|c| c.text.as_ref())
            .map(|t| t.text.clone())
            .unwrap_or_default();
        if current_text != session.baseline_text {
            let next = self.manifest.clone();
            self.commit_manifest(next);
            true
        } else {
            self.manifest = session.baseline_manifest;
            false
        }
    }

    /// Commit any pending coalesced Text edit as ONE undo entry (called on Enter or blur).
    /// Also handles direct `clip_text_edit` mutations where `update_text_draft_live` was bypassed.
    pub fn commit_text_draft(&mut self) -> bool {
        if self.text_edit_session.is_some() {
            return self.commit_text_draft_if_active();
        }
        let Some(clip) = self.primary_selected_clip().cloned() else {
            return false;
        };
        let is_text = clip.kind == TrackKind::Caption
            || clip.text.is_some()
            || clip.strip_type == Some(anakot_core::StripType::Text);
        if !is_text {
            return false;
        }
        let edited = self.clip_text_edit.text.clone();
        let current = clip
            .text
            .as_ref()
            .map(|t| t.text.clone())
            .unwrap_or_default();
        if edited == current {
            return false;
        }
        let mut next = self.manifest.clone();
        if let Some(c) = next.clips.iter_mut().find(|c| c.id == clip.id) {
            let td = c
                .text
                .get_or_insert_with(crate::quick_add::default_quick_add_text_data);
            td.text = edited;
        }
        self.commit_manifest(next);
        true
    }

    /// Revert an active live Text edit session on Escape with zero undo entries.
    pub fn cancel_text_draft(&mut self) -> bool {
        if let Some(session) = self.text_edit_session.take() {
            self.manifest = session.baseline_manifest;
            self.clip_text_edit.set_text(&session.baseline_text);
            true
        } else {
            if let Some(clip) = self.primary_selected_clip() {
                let txt = clip
                    .text
                    .as_ref()
                    .map(|t| t.text.clone())
                    .unwrap_or_default();
                self.clip_text_edit.set_text(txt);
            }
            false
        }
    }

    /// Open the searchable Visual effect chooser for the currently selected eligible clip,
    /// without mutating timeline history or changing clip selection.
    pub fn open_effect_chooser_for_selected(&mut self) {
        self.layout_cfg.show_inspector = true;
        self.clip_tab = InspectorClipTab::Effect;
        self.modifiers_collapsed = false;
        self.add_modifier_is_audio = false;
        self.show_add_modifier_menu = true;
        self.add_modifier_scroll_y = 0.0;
        self.modifier_search_edit.clear();
        self.modifier_category_filter = None;
        self.pending_modifier_search_focus = true;
    }

    /// Append one visual modifier by catalog key onto `clip_id`, committing 1 undo entry,
    /// keeping selection unchanged, expanding modifiers on the Visual tab, and scheduling
    /// inspector scroll-to-reveal for the new effect card.
    pub fn append_visual_modifier_and_reveal(
        &mut self,
        clip_id: &str,
        catalog_key: &str,
    ) -> Option<String> {
        let effect = VisualModifierEffect::from_catalog_key(catalog_key)?;
        let mut next = self.manifest.clone();
        let mod_id = add_visual_modifier(&mut next, clip_id, effect).ok()?;
        self.commit_manifest(next);
        self.clip_tab = InspectorClipTab::Effect;
        self.modifiers_collapsed = false;
        self.collapsed_modifiers.remove(&mod_id);
        self.pending_effect_reveal = Some(mod_id.clone());
        self.show_add_modifier_menu = false;
        self.modifier_search_edit.clear();
        self.add_modifier_scroll_y = 0.0;
        self.show_toast(format!("Added effect: {catalog_key}"));
        Some(mod_id)
    }

    pub fn selected_track(&self) -> Option<&Track> {
        let tid = self.selected_track_id.as_deref()?;
        self.manifest.tracks.iter().find(|t| t.id == tid)
    }

    pub fn copy_selected_modifiers(&mut self) {
        let Some(cid) = self.selected_clip_ids.first().cloned() else {
            return;
        };
        if let Ok(cb) = copy_modifiers(&self.manifest, &cid) {
            self.modifier_clipboard = Some(cb);
            self.show_toast("Copied clip modifiers & properties");
        }
    }

    pub fn paste_selected_modifiers(&mut self) {
        let (Some(cid), Some(cb)) = (
            self.selected_clip_ids.first().cloned(),
            self.modifier_clipboard.clone(),
        ) else {
            return;
        };
        let mut next = self.manifest.clone();
        if let Ok(ids) = paste_modifiers(&mut next, &cid, &cb) {
            self.commit_manifest(next);
            self.show_toast(format!("Pasted {} modifier(s)", ids.len()));
        }
    }

    pub fn replace_selected_clip_properties(&mut self) {
        let (Some(cid), Some(cb)) = (
            self.selected_clip_ids.first().cloned(),
            self.modifier_clipboard.clone(),
        ) else {
            return;
        };
        let mut next = self.manifest.clone();
        if replace_clip_properties(&mut next, &cid, &cb).is_ok() {
            self.commit_manifest(next);
            self.show_toast("Replaced clip properties (Ctrl+Shift+V)");
        }
    }

    /// Seed a realistic multi-modifier stack on `clip-scene-1` for `--demo-modifiers`
    /// visual snapshot QA (renders live GPU effects + stacked Inspector modifier cards).
    pub fn seed_demo_modifiers(&mut self) {
        let mut next = self.manifest.clone();
        let _ = add_visual_modifier(
            &mut next,
            "clip-scene-1",
            VisualModifierEffect::ColorCorrection {
                exposure: 0.18,
                brightness: 0.04,
                contrast: 1.18,
                saturation: 1.25,
                temperature: 0.12,
                tint: 0.0,
                hue: 0.0,
            },
        );
        let _ = add_visual_modifier(
            &mut next,
            "clip-scene-1",
            VisualModifierEffect::Vignette {
                intensity: 0.45,
                softness: 0.55,
                roundness: 1.0,
            },
        );
        let _ = add_visual_modifier(
            &mut next,
            "clip-scene-1",
            VisualModifierEffect::GlowBloom {
                threshold: 0.65,
                intensity: 0.55,
                radius: 8.0,
            },
        );
        let _ = set_clip_transitions(
            &mut next,
            "clip-scene-1",
            ClipTransitions {
                intro: TransitionPreset::CrashZoom,
                intro_duration: 0.45,
                intro_easing: EasingType::EaseOut,
                outro: TransitionPreset::Dissolve,
                outro_duration: 0.5,
                outro_easing: EasingType::EaseInOut,
                linked: false,
            },
        );
        self.commit_manifest(next);
        self.select_single_clip(Some("clip-scene-1".to_string()));
        self.clip_tab = InspectorClipTab::Effect;
        self.transitions_collapsed = false;
        // Collapse the 3rd modifier so the first two show crisp live sliders cleanly.
        if let Some(c) = self.primary_selected_clip() {
            if let Some(m3) = c.visual_modifiers.get(2) {
                self.collapsed_modifiers.insert(m3.id.clone());
            }
        }
    }

    pub fn primary_selected_clip(&self) -> Option<&Clip> {
        let id = self.selected_clip_ids.first()?;
        self.manifest.clips.iter().find(|c| &c.id == id)
    }

    pub fn sync_inspector_fields(&mut self) {
        self.header_title_edit.set_text(&self.manifest.name);
        self.project_name_edit.set_text(&self.manifest.name);
        self.fps_edit
            .set_text(format!("{}", self.manifest.fps.round() as i32));
        self.width_edit.set_text(format!("{}", self.manifest.width));
        self.height_edit
            .set_text(format!("{}", self.manifest.height));

        if let Some(clip) = self.primary_selected_clip().cloned() {
            self.clip_name_edit.set_text(&clip.name);
            let txt = clip
                .text
                .as_ref()
                .map(|t| t.text.clone())
                .unwrap_or_default();
            self.clip_text_edit.set_text(txt);
            if let Some(td) = clip.text.as_ref() {
                self.text_color_hex_edit.set_text(&td.color);
                self.text_outline_color_hex_edit.set_text(
                    td.outline
                        .as_ref()
                        .map(|o| o.color.as_str())
                        .unwrap_or("#11111b"),
                );
                self.text_shadow_color_hex_edit.set_text(
                    td.shadow
                        .as_ref()
                        .map(|s| s.color.as_str())
                        .unwrap_or("#000000"),
                );
                self.text_box_color_hex_edit
                    .set_text(td.box_color.as_deref().unwrap_or("#11111b"));
            }
            if let Some(sd) = clip.shape.as_ref() {
                self.shape_fill_hex_edit.set_text(
                    sd.fill
                        .as_deref()
                        .unwrap_or(anakot_core::DEFAULT_SHAPE_FILL),
                );
                self.shape_stroke_hex_edit.set_text(
                    sd.stroke
                        .as_ref()
                        .map(|s| s.color.as_str())
                        .unwrap_or(anakot_core::DEFAULT_SHAPE_STROKE_COLOR),
                );
            }
        }
    }

    /// Apply a live external filesystem event from [`ProjectWatcher`].
    /// Handles incremental scene streaming, mauve AI pulse, and Follow-AI auto-jump!
    pub fn apply_watch_event(&mut self, event: ProjectWatchEvent) {
        match event {
            ProjectWatchEvent::ProjectUpdated { manifest, diff } => {
                self.manifest = manifest.clone();
                self.history.replace_current(manifest);
                self.last_saved_manifest_hash = Self::manifest_content_hash(&self.manifest);
                self.sync_inspector_fields();

                // Reload motion scenes from disk if attached so newly written scenes render immediately.
                if let Some(root) = &self.project_root {
                    if let Ok(scenes) = read_motion_scenes(root) {
                        for (k, v) in scenes {
                            self.motion_scenes.insert(k, v);
                        }
                    }
                }

                if let Some(diff) = diff {
                    for id in diff
                        .added_clip_ids
                        .iter()
                        .chain(diff.updated_clip_ids.iter())
                    {
                        self.ai_pulse_clips.insert(id.clone(), 1.0);
                        if let Some(clip) = self.manifest.clips.iter().find(|c| &c.id == id) {
                            self.chat.record_landed_scene(
                                clip.id.clone(),
                                clip.name.clone(),
                                clip.timeline_start,
                            );
                        }
                    }

                    if self.follow_ai {
                        if let Some(target_t) = diff.latest_scene_time {
                            self.playhead_sec = target_t;
                            self.ensure_time_visible(target_t);
                            let label = diff
                                .latest_scene_label
                                .unwrap_or_else(|| "AI Scene".to_string());
                            self.show_toast(format!("Follow AI → {label}"));
                        }
                    }
                }
            }
            ProjectWatchEvent::MotionSceneChanged {
                relative_path,
                scene,
                ..
            } => {
                self.motion_scenes.insert(relative_path.clone(), scene);
                // Pulse any clip referencing this motion scene and follow if Follow-AI is on.
                let matching: Vec<(String, String, f64)> = self
                    .manifest
                    .clips
                    .iter()
                    .filter(|c| c.motion_path() == Some(relative_path.as_str()))
                    .map(|c| (c.id.clone(), c.name.clone(), c.timeline_start))
                    .collect();
                for (id, name, start) in matching {
                    self.ai_pulse_clips.insert(id.clone(), 1.0);
                    self.chat.record_landed_scene(id, name.clone(), start);
                    if self.follow_ai {
                        self.playhead_sec = start;
                        self.ensure_time_visible(start);
                    }
                }
            }
            ProjectWatchEvent::MotionFileChanged(_) => {}
        }
    }

    /// Advance playback clock, animations, stereo audio meters, watcher events,
    /// AI stream events, TTS/export background jobs. Returns `true` if another
    /// frame redraw should be requested immediately.
    pub fn tick(&mut self, dt_sec: f32) -> bool {
        let dt = dt_sec.clamp(0.0, 0.1);
        self.time_sec += dt;
        let mut animate = self.is_playing || self.chat.is_working();

        if dt > 0.001 {
            let inst_fps = (1.0 / dt).clamp(1.0, 240.0);
            self.live_fps = self.live_fps * 0.9 + inst_fps * 0.1;
            self.frame_time_ms = self.frame_time_ms * 0.85 + (dt * 1000.0) * 0.15;
        }

        if self.is_playing {
            let total = self.total_duration_sec();
            self.playhead_sec += dt as f64 * self.playback_speed;
            if self.playhead_sec >= total {
                self.playhead_sec = 0.0;
            }
            self.ensure_time_visible(self.playhead_sec);
            self.sync_selection_to_playhead();
        }

        // Decay AI scene highlight pulses smoothly.
        if !self.ai_pulse_clips.is_empty() {
            self.ai_pulse_clips.retain(|_, v| {
                *v -= dt * 0.45;
                *v > 0.01
            });
            animate = true;
        }

        // Decay toast timer.
        if let Some((_, rem)) = self.toast.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.toast = None;
            } else {
                animate = true;
            }
        }

        // Poll ProjectWatcher, AI stream, provider probe, TTS, and Export channels.
        if self.poll_background_events() {
            animate = true;
        }
        if self.settings_ui.poll_changes() {
            animate = true;
        }

        // Sync real-time multi-track audio playback with playhead & clip state.
        self.sync_audio_playback();

        // Update stereo dB meter from real audio mixer peaks (or fallback).
        self.update_stereo_meter(dt);

        animate
    }

    fn update_stereo_meter(&mut self, dt: f32) {
        let (target_l, target_r) = if self.is_playing {
            let (real_l, real_r) = self.audio.current_stereo_peaks();
            if real_l > 1e-4 || real_r > 1e-4 {
                (real_l.clamp(0.0, 0.99), real_r.clamp(0.0, 0.99))
            } else {
                (
                    self.stereo_meter[0] * (1.0 - (dt * 6.0).min(0.6)),
                    self.stereo_meter[1] * (1.0 - (dt * 6.0).min(0.6)),
                )
            }
        } else {
            (
                self.stereo_meter[0] * (1.0 - (dt * 4.0).min(0.5)),
                self.stereo_meter[1] * (1.0 - (dt * 4.0).min(0.5)),
            )
        };

        self.stereo_meter[0] = self.stereo_meter[0] * 0.65 + target_l * 0.35;
        self.stereo_meter[1] = self.stereo_meter[1] * 0.65 + target_r * 0.35;
        self.stereo_meter[2] = self.stereo_meter[2].max(self.stereo_meter[0]) - dt * 0.18;
        self.stereo_meter[3] = self.stereo_meter[3].max(self.stereo_meter[1]) - dt * 0.18;
        self.stereo_meter[2] = self.stereo_meter[2].clamp(self.stereo_meter[0], 1.0);
        self.stereo_meter[3] = self.stereo_meter[3].clamp(self.stereo_meter[1], 1.0);
    }

    /// Resolve a clip's `source_path` against `project_root`, `manifest.root_dir`,
    /// or the unsaved demo temp folder used by `import_media_file`.
    pub fn resolve_media_path(&self, raw: &str) -> PathBuf {
        resolve_media_path_with(self.project_root.as_deref(), &self.manifest.root_dir, raw)
    }

    pub(crate) fn compute_clip_transition(
        clip: &Clip,
        local_t: f64,
    ) -> Option<ActiveTransitionPreset> {
        let tr_cfg = ClipTransitions::from_clip(clip);
        if tr_cfg.intro != TransitionPreset::None
            && tr_cfg.intro_duration > 0.001
            && local_t < tr_cfg.intro_duration
        {
            let raw = (local_t / tr_cfg.intro_duration).clamp(0.0, 1.0);
            let eased = anakot_core::eval_easing(tr_cfg.intro_easing, raw).clamp(0.0, 1.0);
            return Some(ActiveTransitionPreset {
                preset: tr_cfg.intro,
                placement: TransitionPlacement::Intro,
                progress: eased as f32,
            });
        }
        if tr_cfg.outro != TransitionPreset::None && tr_cfg.outro_duration > 0.001 {
            let remaining = clip.duration - local_t;
            if remaining < tr_cfg.outro_duration {
                let raw = (remaining / tr_cfg.outro_duration).clamp(0.0, 1.0);
                let eased = anakot_core::eval_easing(tr_cfg.outro_easing, raw).clamp(0.0, 1.0);
                return Some(ActiveTransitionPreset {
                    preset: tr_cfg.outro,
                    placement: TransitionPlacement::Outro,
                    progress: eased as f32,
                });
            }
        }
        None
    }

    /// Resolve the highest-channel visible video clip at `self.playhead_sec`,
    /// supporting both declarative [`MotionScene`]s and imported video/image media.
    pub fn active_stage_visual(&self) -> Option<ActiveStageVisual<'_>> {
        let t = self.playhead_sec;
        let mut best_scene: Option<(i32, &Clip, &MotionScene)> = None;
        let mut best_media: Option<(i32, &Clip, &str)> = None;

        for clip in &self.manifest.clips {
            if clip.kind != TrackKind::Video || clip.muted == Some(true) {
                continue;
            }
            if t < clip.timeline_start || t > clip.timeline_end() {
                continue;
            }
            let Some(track) = self.manifest.tracks.iter().find(|tr| tr.id == clip.track_id) else {
                continue;
            };
            if track.hidden || track.muted {
                continue;
            }
            let ch = anakot_core::channel_of_track(track, &self.manifest.tracks);
            if let Some(path) = clip.motion_path() {
                if let Some(scene) = self.motion_scenes.get(path) {
                    if best_scene.is_none_or(|(best_ch, _, _)| ch > best_ch) {
                        best_scene = Some((ch, clip, scene));
                    }
                    continue;
                }
            }
            if let Some(src) = clip.source_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if best_media.is_none_or(|(best_ch, _, _)| ch > best_ch) {
                    best_media = Some((ch, clip, src));
                }
            }
        }

        let pick_scene = match (best_scene, best_media) {
            (Some((sc_ch, _, _)), Some((md_ch, _, _))) => sc_ch >= md_ch,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => return None,
        };

        if pick_scene {
            let (_, clip, scene) = best_scene?;
            let local_t = (t - clip.timeline_start).clamp(0.0, clip.duration);
            let active_trans = Self::compute_clip_transition(clip, local_t);
            let evaluated_mods = evaluate_visual_modifiers_at(clip, local_t);
            Some(ActiveStageVisual::Scene((
                clip,
                scene,
                local_t,
                active_trans,
                evaluated_mods,
            )))
        } else {
            let (_, clip, src) = best_media?;
            let local_t = (t - clip.timeline_start).clamp(0.0, clip.duration);
            let resolved_path = self.resolve_media_path(src);
            let is_image = is_image_path(&resolved_path);
            let mut source_time_sec = (clip.source_in + local_t).max(0.0);
            if let Some(src_dur) = clip.source_duration {
                if src_dur.is_finite() && src_dur > 0.0 {
                    source_time_sec = source_time_sec.min(src_dur);
                }
            }
            let x = evaluate_clip_property_at(clip, "transform.x", local_t)
                .unwrap_or(clip.transform.x);
            let y = evaluate_clip_property_at(clip, "transform.y", local_t)
                .unwrap_or(clip.transform.y);
            let base_scale = evaluate_clip_property_at(clip, "transform.scale", local_t)
                .unwrap_or(clip.transform.scale);
            let sx = evaluate_clip_property_at(clip, "transform.scaleX", local_t)
                .or_else(|| evaluate_clip_property_at(clip, "transform.scale_x", local_t))
                .or(clip.transform.scale_x)
                .unwrap_or(base_scale);
            let sy = evaluate_clip_property_at(clip, "transform.scaleY", local_t)
                .or_else(|| evaluate_clip_property_at(clip, "transform.scale_y", local_t))
                .or(clip.transform.scale_y)
                .unwrap_or(base_scale);
            let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
            let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
            let rotation_deg = evaluate_clip_property_at(clip, "transform.rotation", local_t)
                .unwrap_or(clip.transform.rotation);
            let opacity = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                .unwrap_or(clip.transform.opacity)
                .clamp(0.0, 1.0);
            let transition = Self::compute_clip_transition(clip, local_t);
            let modifiers = evaluate_visual_modifiers_at(clip, local_t);

            Some(ActiveStageVisual::Media(ActiveStageMedia {
                resolved_path,
                is_image,
                source_time_sec,
                local_time_sec: local_t,
                offset_xy: [x, y],
                scale_xy: [sx * flip_x, sy * flip_y],
                rotation_deg,
                opacity,
                transition,
                modifiers,
            }))
        }
    }

    /// Resolve the highest-channel visible clip with a [`MotionScene`] at
    /// `self.playhead_sec`, along with its local time, active 29-preset transition,
    /// and keyframe-evaluated live GPU [`VisualModifier`] stack.
    pub fn active_stage_scene(&self) -> Option<ActiveStageScene<'_>> {
        match self.active_stage_visual() {
            Some(ActiveStageVisual::Scene(scene)) => Some(scene),
            _ => None,
        }
    }

    // -----------------------------------------------------------------------
    // Timeline editing commands (delegating cleanly to `anakot_core`)
    // -----------------------------------------------------------------------

    pub fn split_at_current_playhead(&mut self) {
        let mut next = self.manifest.clone();
        let filter = if self.selected_clip_ids.is_empty() {
            None
        } else {
            Some(self.selected_clip_ids.as_slice())
        };
        if let Ok(created) = split_at_playhead(&mut next, self.playhead_sec, filter) {
            if !created.is_empty() {
                self.commit_manifest(next);
                self.selected_clip_ids = created;
                self.show_toast("Split clip at playhead");
            }
        }
    }

    pub fn ripple_trim_selected(&mut self, side: RippleTrimSide) {
        let Some(clip_id) = self.selected_clip_ids.first().cloned() else {
            return;
        };
        let mut next = self.manifest.clone();
        if ripple_trim_to_playhead(&mut next, &clip_id, self.playhead_sec, side).is_ok() {
            self.commit_manifest(next);
            let label = if side == RippleTrimSide::Start {
                "Ripple trim start (Q)"
            } else {
                "Ripple trim end (W)"
            };
            self.show_toast(label);
        }
    }

    pub fn delete_selected(&mut self, ripple: bool) {
        if self.selected_clip_ids.is_empty() {
            return;
        }
        let mut next = self.manifest.clone();
        let removed = if ripple {
            ripple_delete(&mut next, &self.selected_clip_ids)
        } else {
            delete_clips(&mut next, &self.selected_clip_ids)
        };
        if !removed.is_empty() {
            self.selected_clip_ids.clear();
            self.commit_manifest(next);
            self.show_toast(if ripple {
                "Ripple deleted clip"
            } else {
                "Deleted clip"
            });
        }
    }

    pub fn duplicate_selected(&mut self) {
        if self.selected_clip_ids.is_empty() {
            return;
        }
        let mut next = self.manifest.clone();
        let created = duplicate_clips(&mut next, &self.selected_clip_ids, None);
        if !created.is_empty() {
            self.selected_clip_ids = created;
            self.commit_manifest(next);
            self.show_toast("Duplicated clip");
        }
    }

    pub fn add_track(&mut self, kind: TrackKind) {
        let mut next = self.manifest.clone();
        let prefix = match kind {
            TrackKind::Video => "V",
            TrackKind::Audio => "A",
            TrackKind::Caption => "T",
            TrackKind::Comment => "C",
        };
        let existing_ids: HashSet<String> = next.tracks.iter().map(|t| t.id.clone()).collect();
        let existing_names: HashSet<String> = next.tracks.iter().map(|t| t.name.clone()).collect();
        let mut idx = next.tracks.iter().filter(|t| t.kind == kind).count() + 1;
        let (track_id, track_name) = loop {
            let cand_id = format!("track-{}-{idx}", prefix.to_ascii_lowercase());
            let cand_name = format!("{prefix}{idx}");
            if !existing_ids.contains(&cand_id) && !existing_names.contains(&cand_name) {
                break (cand_id, cand_name);
            }
            idx += 1;
        };
        let order = if kind == TrackKind::Audio {
            next.tracks.iter().map(|t| t.order).max().unwrap_or(0) + 1
        } else {
            next.tracks.iter().map(|t| t.order).min().unwrap_or(0) - 1
        };
        next.tracks.push(Track {
            id: track_id,
            kind,
            name: track_name.clone(),
            muted: false,
            hidden: false,
            locked: false,
            order,
            channel: None,
        });
        self.commit_manifest(next);
        self.show_toast(format!("Added track {track_name}"));
    }

    /// Quick-add a Text layer clip on `track_id` at the current playhead via `quick_add`.
    pub fn add_text_layer_on_track(&mut self, track_id: &str) {
        crate::quick_add::add_text_layer(self, track_id);
    }

    /// Quick-add a Shape layer clip on `track_id` at the current playhead via `quick_add`.
    pub fn add_shape_layer_on_track(&mut self, track_id: &str) {
        crate::quick_add::add_shape_layer(self, track_id);
    }

    /// Quick-add a Paint layer clip on `track_id` at the current playhead via `quick_add`.
    pub fn add_paint_layer_on_track(&mut self, track_id: &str) {
        crate::quick_add::add_paint_layer(self, track_id);
    }

    /// Quick-add a procedural Background clip on `track_id` at the current playhead via `quick_add`.
    #[allow(dead_code)]
    pub fn add_background_layer_on_track(&mut self, track_id: &str) {
        crate::quick_add::add_background_layer(self, track_id);
    }

    /// Trigger the selection-first Effect quick-add action on `track_id` via `quick_add`.
    #[allow(dead_code)]
    pub fn trigger_effect_quick_add_on_track(&mut self, track_id: &str) {
        crate::quick_add::trigger_effect_quick_add(self, track_id);
    }

    /// Begin the Image quick-add dialog on `track_id`, capturing playhead & target row at click time.
    #[allow(dead_code)]
    pub fn begin_add_image_layer_on_track(&mut self, track_id: &str) {
        crate::quick_add::begin_image_layer_dialog(self, track_id);
    }

    /// Toggle After Effects-style expandable keyframe property lanes beneath `track_id`.
    pub fn toggle_track_keyframes_expanded(&mut self, track_id: &str) {
        if !self.expanded_tracks.remove(track_id) {
            self.expanded_tracks.insert(track_id.to_string());
        }
    }

    /// Return `true` when `track_id` should display expanded keyframe sub-rows on the timeline.
    pub fn is_track_keyframes_expanded(&self, track_id: &str) -> bool {
        self.expanded_tracks.contains(track_id)
            || (self.show_keyframes
                && self.manifest.clips.iter().any(|c| {
                    c.track_id == track_id
                        && (c
                            .keyframes
                            .as_ref()
                            .is_some_and(|m| m.values().any(|v| !v.is_empty()))
                            || c.visual_modifiers
                                .iter()
                                .any(|m| m.keyframes.values().any(|v| !v.is_empty()))
                            || c.audio_modifiers
                                .iter()
                                .any(|m| m.keyframes.values().any(|v| !v.is_empty())))
                }))
    }

    pub fn insert_media_bin_item(&mut self, item: &MediaBinItem) {
        let mut next = self.manifest.clone();
        // Default target track placement:
        // - Video clips land on primary base track V1 (NOT V2/V3 overlay tracks!)
        // - Audio clips land on primary audio track A1
        let target_track = match item.kind {
            TrackKind::Video => next
                .tracks
                .iter()
                .find(|t| {
                    t.kind == TrackKind::Video
                        && !t.locked
                        && (t.id == "track-v1" || t.name.eq_ignore_ascii_case("V1"))
                })
                .or_else(|| {
                    next.tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Video && !t.locked)
                        .max_by_key(|t| t.order)
                })
                .or_else(|| {
                    next.tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Video)
                        .max_by_key(|t| t.order)
                })
                .map(|t| t.id.clone())
                .unwrap_or_else(|| "track-v1".to_string()),
            TrackKind::Audio => next
                .tracks
                .iter()
                .find(|t| {
                    t.kind == TrackKind::Audio
                        && !t.locked
                        && (t.id == "track-a1" || t.name.eq_ignore_ascii_case("A1"))
                })
                .or_else(|| {
                    next.tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio && !t.locked)
                        .min_by_key(|t| t.order)
                })
                .or_else(|| {
                    next.tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio)
                        .min_by_key(|t| t.order)
                })
                .map(|t| t.id.clone())
                .unwrap_or_else(|| "track-a1".to_string()),
            other => next
                .tracks
                .iter()
                .find(|t| t.kind == other && !t.locked)
                .or_else(|| next.tracks.iter().find(|t| t.kind == other))
                .map(|t| t.id.clone())
                .unwrap_or_else(|| "track-v1".to_string()),
        };
        let target_track = pick_unobstructed_track(
            &mut next,
            &target_track,
            self.playhead_sec,
            item.duration,
            false,
        );
        let id = format!("clip-{}", uuid::Uuid::new_v4().simple());
        let has_video_audio = item.kind == TrackKind::Video
            && (item.has_audio || item.waveform_peaks.as_ref().is_some_and(|p| !p.is_empty()));
        let group_id = if has_video_audio {
            Some(format!("grp-{}", uuid::Uuid::new_v4().simple()))
        } else {
            None
        };

        let mut clip = Clip::new(
            id.clone(),
            target_track,
            item.kind,
            item.name.clone(),
            self.playhead_sec,
            item.duration,
        );
        clip.source_path = item.path.clone();
        clip.motion_scene = item.motion_scene.clone();
        clip.waveform_peaks = item.waveform_peaks.clone();
        clip.connected_group_id = group_id.clone();
        clip.strip_type = Some(if item.motion_scene.is_some() {
            anakot_core::StripType::Motion
        } else if item.kind == TrackKind::Audio {
            anakot_core::StripType::Sound
        } else if item
            .path
            .as_deref()
            .is_some_and(|p| is_image_path(Path::new(p)))
        {
            anakot_core::StripType::Image
        } else {
            anakot_core::StripType::Movie
        });
        next.clips.push(clip);

        // Pair video clips that contain audio with a linked audio clip on A1 so
        // the timeline immediately displays a full emerald waveform and lets
        // users mute/adjust/fade the audio independently.
        if has_video_audio {
            let audio_track_id = if let Some(tid) = next
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Audio)
                .min_by_key(|t| t.order)
                .map(|t| t.id.clone())
            {
                tid
            } else {
                let order = next.tracks.iter().map(|t| t.order).max().unwrap_or(0) + 1;
                let tid = "track-a1".to_string();
                next.tracks.push(Track {
                    id: tid.clone(),
                    kind: TrackKind::Audio,
                    name: "A1".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order,
                    channel: Some(1),
                });
                tid
            };
            let audio_track_id = pick_unobstructed_track(
                &mut next,
                &audio_track_id,
                self.playhead_sec,
                item.duration,
                false,
            );
            let audio_id = format!("clip-{}", uuid::Uuid::new_v4().simple());
            let mut audio_clip = Clip::new(
                audio_id,
                audio_track_id,
                TrackKind::Audio,
                format!("{} (Audio)", item.name),
                self.playhead_sec,
                item.duration,
            );
            audio_clip.source_path = item.path.clone();
            audio_clip.waveform_peaks = item.waveform_peaks.clone();
            audio_clip.connected_group_id = group_id;
            next.clips.push(audio_clip);
        }

        self.commit_manifest(next);
        self.request_missing_waveforms();
        self.select_single_clip(Some(id));
        self.show_toast(format!("Inserted {}", item.name));
    }

    /// Apply a preview-stage Select Object selection: sync clip selection,
    /// populate the AI chat Selected Object chip, and auto-fill the composer.
    pub fn select_stage_object(&mut self, selection: StageObjectSelection) {
        let object_name = selection.name.clone();
        let kind_label = selection.kind_label.clone();
        let clip_id = selection.clip_id.clone();
        self.stage_selected_object = Some(selection);
        self.selected_clip_ids = vec![clip_id];
        self.selected_track_id = None;
        self.sync_inspector_fields();
        self.chat.selected_object = self
            .stage_selected_object
            .as_ref()
            .and_then(|sel| sel.to_selected_object_ref(&self.manifest));
        self.chat
            .composer
            .set_text(format!("Edit selected object \"{object_name}\" — "));
        if !self.layout_cfg.fullscreen_preview {
            self.layout_cfg.show_ai_panel = true;
        }
        self.show_toast(format!("Selected {kind_label}: {object_name}"));
    }

    /// Clear the preview-stage Selected Object chip and AI selected-object context.
    pub fn clear_stage_selected_object(&mut self) {
        self.stage_selected_object = None;
        self.stage_selection_rect = None;
        self.chat.selected_object = None;
    }

    /// Pure path-collection helper: expand files/folders into importable media
    /// paths with their inferred track kind.
    pub fn expand_media_import_paths(paths: &[PathBuf]) -> Vec<(PathBuf, TrackKind)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        fn visit(
            path: &Path,
            depth: u8,
            out: &mut Vec<(PathBuf, TrackKind)>,
            seen: &mut HashSet<PathBuf>,
        ) {
            if let Some(kind) = media_kind_for_path(path) {
                let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
                if seen.insert(key) {
                    out.push((path.to_path_buf(), kind));
                }
                return;
            }
            if depth < 4 && path.is_dir() {
                let Ok(read) = std::fs::read_dir(path) else {
                    return;
                };
                let mut children: Vec<PathBuf> = read
                    .filter_map(|entry| entry.ok().map(|e| e.path()))
                    .filter(|p| {
                        !p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with('.'))
                    })
                    .collect();
                children.sort();
                for child in children {
                    visit(&child, depth + 1, out, seen);
                }
            }
        }
        for path in paths {
            visit(path, 0, &mut out, &mut seen);
        }
        out
    }

    /// Open a native OS file or folder dialog on a background thread (via `zenity`
    /// on Linux to avoid GTK3/winit main-thread freezes, with `rfd` fallback).
    pub fn open_file_dialog(&mut self, target: FileDialogTarget) {
        if self.file_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self.project_root.clone();
        let (tx, rx) = mpsc::channel();
        self.file_dialog_rx = Some(rx);

        std::thread::spawn(move || {
            let paths = run_non_blocking_file_dialog(&target, initial_dir.as_deref());
            let _ = tx.send(FileDialogResult { target, paths });
        });
    }

    /// Validate that `track_id` exists, matches `expected_kind`, and is unlocked.
    fn validate_track_insert_target(
        &self,
        track_id: &str,
        expected_kind: TrackKind,
    ) -> Result<String, String> {
        let Some(track) = self.manifest.tracks.iter().find(|t| t.id == track_id) else {
            return Err("Target track no longer exists".to_string());
        };
        if track.locked {
            return Err(format!(
                "Track {} is locked — unlock it before adding content",
                track.name
            ));
        }
        if track.kind != expected_kind {
            return Err(format!(
                "Track {} ({:?}) is incompatible with {:?} clips",
                track.name, track.kind, expected_kind
            ));
        }
        Ok(track.name.clone())
    }

    /// Begin native media/audio picker for a timeline track `+` menu action,
    /// guarding locked or incompatible tracks upfront.
    pub fn begin_track_media_import(&mut self, track_id: &str, expected_kind: TrackKind) -> bool {
        if let Err(err) = self.validate_track_insert_target(track_id, expected_kind) {
            self.show_toast(err);
            return false;
        }
        self.open_file_dialog(FileDialogTarget::InsertTrackMedia {
            track_id: track_id.to_string(),
            expected_kind,
            playhead_sec: self.playhead_sec,
        });
        true
    }

    /// Start the Voiceover / TTS flow targeting a specific audio track at the current playhead.
    pub fn begin_track_voiceover(&mut self, track_id: &str) -> bool {
        let track_name = match self.validate_track_insert_target(track_id, TrackKind::Audio) {
            Ok(name) => name,
            Err(err) => {
                self.show_toast(err);
                return false;
            }
        };
        self.pending_tts_target_track = Some((track_id.to_string(), self.playhead_sec));
        self.select_single_clip(None);
        self.selected_track_id = None;
        self.idle_tab = InspectorIdleTab::Audio;
        self.tts_card_collapsed = false;
        self.layout_cfg.show_inspector = true;
        self.pending_tts_focus = true;
        self.show_toast(format!(
            "Voiceover ready — enter script & click Generate (inserts on {track_name})"
        ));
        true
    }

    /// Import a single media/audio file asynchronously and insert it at `playhead_sec`
    /// onto `track_id` when probing finishes.
    pub fn import_track_media_async(
        &mut self,
        track_id: String,
        expected_kind: TrackKind,
        playhead_sec: f64,
        path: PathBuf,
    ) {
        let root = self
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("anakot-demo"));
        let (tx, rx) = mpsc::channel();
        self.media_importing = true;
        self.media_import_rx = Some(rx);
        self.show_toast("Importing media…");

        std::thread::spawn(move || {
            let inferred_kind = if expected_kind == TrackKind::Audio {
                TrackKind::Audio
            } else {
                TrackKind::Video
            };
            match import_media_files(&root, &path, inferred_kind) {
                Ok(meta) => {
                    let _ = tx.send(MediaImportOutcome::TrackMedia {
                        track_id,
                        expected_kind,
                        playhead_sec,
                        meta,
                    });
                    let _ = tx.send(MediaImportOutcome::Done {
                        imported: 1,
                        total: 1,
                        last_error: None,
                    });
                }
                Err(err) => {
                    let _ = tx.send(MediaImportOutcome::Done {
                        imported: 0,
                        total: 1,
                        last_error: Some(err.to_string()),
                    });
                }
            }
        });
    }

    /// Synchronously import `path` and insert a clip onto `track_id` at `playhead_sec`
    /// in one undoable history entry. Refuses locked or incompatible tracks without
    /// silently mutating another track.
    #[cfg(test)]
    pub fn insert_media_on_track_at(
        &mut self,
        track_id: &str,
        expected_kind: TrackKind,
        playhead_sec: f64,
        path: &Path,
    ) -> Result<String, String> {
        self.validate_track_insert_target(track_id, expected_kind)
            .inspect_err(|err| self.show_toast(err.clone()))?;
        let root = self
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("anakot-demo"));
        let meta = import_media_files(&root, path, expected_kind).map_err(|e| {
            let msg = format!("Import failed: {e}");
            self.show_toast(msg.clone());
            msg
        })?;
        self.complete_track_media_import(track_id, expected_kind, playhead_sec, meta)
    }

    /// Complete insertion of probed media onto `track_id` at `playhead_sec`,
    /// revalidating track lock & compatibility and committing ONE undo entry.
    pub fn complete_track_media_import(
        &mut self,
        track_id: &str,
        expected_kind: TrackKind,
        playhead_sec: f64,
        meta: anakot_core::MediaMetadata,
    ) -> Result<String, String> {
        let track_name = self
            .validate_track_insert_target(track_id, expected_kind)
            .inspect_err(|err| self.show_toast(err.clone()))?;

        // Register in Media Bin (deduplicated by relative path).
        if !self
            .media_bin
            .iter()
            .any(|it| it.path.as_deref() == Some(meta.relative_path.as_str()))
        {
            self.media_bin.push(MediaBinItem {
                name: meta.file_name.clone(),
                kind: expected_kind,
                duration: meta.duration.max(1.0),
                path: Some(meta.relative_path.clone()),
                motion_scene: None,
                folder_id: self.active_media_folder_id.clone(),
                has_audio: meta.has_audio,
                waveform_peaks: meta.waveform_peaks.clone(),
            });
        }

        let fps = self.manifest.fps.max(1.0);
        let start = RationalTime::from_frames((playhead_sec.max(0.0) * fps).round() as i64, fps)
            .to_seconds()
            .max(0.0);
        let duration = meta.duration.max(1.0);
        let clip_id = format!("clip-{}", uuid::Uuid::new_v4().simple());
        let mut clip = Clip::new(
            clip_id.clone(),
            track_id,
            expected_kind,
            meta.file_name.clone(),
            start,
            duration,
        );
        clip.source_path = Some(meta.relative_path.clone());
        clip.source_duration = Some(meta.duration);
        clip.waveform_peaks = meta.waveform_peaks;
        clip.strip_type = Some(if expected_kind == TrackKind::Audio {
            anakot_core::StripType::Sound
        } else if is_image_path(Path::new(&meta.relative_path)) {
            anakot_core::StripType::Image
        } else {
            anakot_core::StripType::Movie
        });

        let mut next = self.manifest.clone();
        next.clips.push(clip);
        self.commit_manifest(next);
        self.select_single_clip(Some(clip_id.clone()));
        self.show_toast(format!("Inserted {} on {track_name}", meta.file_name));
        Ok(clip_id)
    }

    /// Import media files/folders asynchronously in the background (copy + ffprobe +
    /// high-res waveform extraction) so the studio UI never freezes!
    pub fn import_media_paths_async(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let root = self
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("anakot-demo"));
        let folder_id = self.active_media_folder_id.clone();
        let (tx, rx) = mpsc::channel();
        self.media_importing = true;
        self.media_import_rx = Some(rx);
        self.show_toast("Importing media…");

        std::thread::spawn(move || {
            let files = Self::expand_media_import_paths(&paths);
            if files.is_empty() {
                let _ = tx.send(MediaImportOutcome::Done {
                    imported: 0,
                    total: 0,
                    last_error: Some("No supported video/audio files found".to_string()),
                });
                return;
            }
            let total = files.len();
            let mut imported = 0usize;
            let mut last_error: Option<String> = None;
            for (path, kind) in files {
                match import_media_files(&root, &path, kind) {
                    Ok(meta) => {
                        imported += 1;
                        let item = MediaBinItem {
                            name: meta.file_name.clone(),
                            kind: meta.kind,
                            duration: meta.duration.max(1.0),
                            path: Some(meta.relative_path),
                            motion_scene: None,
                            folder_id: folder_id.clone(),
                            has_audio: meta.has_audio,
                            waveform_peaks: meta.waveform_peaks,
                        };
                        let _ = tx.send(MediaImportOutcome::Media { item });
                    }
                    Err(err) => {
                        last_error = Some(err.to_string());
                    }
                }
            }
            let _ = tx.send(MediaImportOutcome::Done {
                imported,
                total,
                last_error,
            });
        });
    }

    /// Asynchronously import and add an Image layer clip onto `track_id` at the
    /// playhead captured when the Image quick-add button was clicked.
    pub fn add_image_layer_async(&mut self, track_id: String, playhead_sec: f64, path: PathBuf) {
        if let Err(err) = crate::quick_add::validate_clicked_track(
            &self.manifest,
            &track_id,
            crate::quick_add::PlacementLayerKind::Image,
        ) {
            self.show_toast(err.format_toast(crate::quick_add::PlacementLayerKind::Image));
            return;
        }
        let root = self
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("anakot-demo"));
        let (tx, rx) = mpsc::channel();
        self.media_importing = true;
        self.media_import_rx = Some(rx);
        self.show_toast("Importing image…");

        std::thread::spawn(move || match import_media_files(&root, &path, TrackKind::Video) {
            Ok(meta) => {
                let _ = tx.send(MediaImportOutcome::ImageLayer {
                    track_id,
                    playhead_sec,
                    meta,
                });
                let _ = tx.send(MediaImportOutcome::Done {
                    imported: 0,
                    total: 1,
                    last_error: None,
                });
            }
            Err(err) => {
                let _ = tx.send(MediaImportOutcome::Done {
                    imported: 0,
                    total: 1,
                    last_error: Some(err.to_string()),
                });
            }
        });
    }

    /// Attach a local image file to the AI Co-Editor chat composer.
    pub fn attach_chat_image_from_path(&mut self, path: &Path) {
        let root = self
            .project_root
            .clone()
            .unwrap_or_else(|| anakot_project::workspace::resolve_project_workspace(&self.manifest.root_dir));
        match self.chat.attach_image_from_path(&root, path) {
            Ok(name) => self.show_toast(format!("Attached image: {name}")),
            Err(err) => self.show_toast(err),
        }
    }

    /// Import one or more files/folders selected from the native OS chooser.
    /// Returns the number of successfully imported media assets.
    pub fn import_media_paths(&mut self, paths: &[PathBuf]) -> usize {
        if paths.is_empty() {
            return 0;
        }
        let files = Self::expand_media_import_paths(paths);
        if files.is_empty() {
            self.show_toast("No supported video/audio files found");
            return 0;
        }
        let total = files.len();
        let mut imported = 0usize;
        let mut last_error: Option<String> = None;
        for (path, kind) in files {
            match self.import_media_file(&path, kind) {
                Ok(()) => imported += 1,
                Err(err) => last_error = Some(err),
            }
        }
        if imported > 0 {
            self.show_toast(if imported == 1 {
                "Imported 1 media file".to_string()
            } else {
                format!("Imported {imported} of {total} media files")
            });
        } else if let Some(err) = last_error {
            self.show_toast(format!("Import error: {err}"));
        }
        imported
    }

    fn import_media_file(&mut self, path: &Path, kind: TrackKind) -> Result<(), String> {
        let root = self
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("anakot-demo"));
        let meta = import_media_files(&root, path, kind).map_err(|e| e.to_string())?;
        let item = MediaBinItem {
            name: meta.file_name.clone(),
            kind: meta.kind,
            duration: meta.duration.max(1.0),
            path: Some(meta.relative_path),
            motion_scene: None,
            folder_id: self.active_media_folder_id.clone(),
            has_audio: meta.has_audio,
            waveform_peaks: meta.waveform_peaks,
        };
        self.media_bin.push(item.clone());
        self.insert_media_bin_item(&item);
        self.media_path_edit.clear();
        Ok(())
    }

    #[allow(dead_code)]
    pub fn import_media_path(&mut self, path_str: &str) {
        let trimmed = path_str.trim();
        if trimmed.is_empty() {
            self.show_toast("Enter a file path to import");
            return;
        }
        let path = PathBuf::from(trimmed);
        if !path.exists() {
            self.show_toast(format!("Import error: media file not found: {trimmed}"));
            return;
        }
        let imported = self.import_media_paths(&[path]);
        if imported == 1 {
            self.show_toast("Imported media file");
        }
    }

    // -----------------------------------------------------------------------
    // Media Bin Folder CRUD & Item Organization
    // -----------------------------------------------------------------------

    /// Create a new Media Bin folder with a unique ID and return its ID.
    pub fn create_media_bin_folder(&mut self, raw_name: &str) -> Option<String> {
        let name = raw_name.trim();
        if name.is_empty() {
            return None;
        }
        let existing: HashSet<&str> = self.media_folders.iter().map(|f| f.id.as_str()).collect();
        let mut idx = self.media_folders.len() + 1;
        let id = loop {
            let cand = format!("folder-{idx}");
            if !existing.contains(cand.as_str()) {
                break cand;
            }
            idx += 1;
        };
        self.media_folders.push(MediaBinFolder {
            id: id.clone(),
            name: name.to_string(),
            collapsed: false,
        });
        self.show_toast(format!("Created folder \"{name}\""));
        Some(id)
    }

    /// Rename an existing Media Bin folder.
    pub fn rename_media_bin_folder(&mut self, folder_id: &str, raw_name: &str) -> bool {
        let name = raw_name.trim();
        if name.is_empty() {
            return false;
        }
        if let Some(folder) = self.media_folders.iter_mut().find(|f| f.id == folder_id) {
            folder.name = name.to_string();
            self.show_toast(format!("Renamed folder → \"{name}\""));
            true
        } else {
            false
        }
    }

    /// Delete a Media Bin folder, moving any contained items safely back to root (`All Media`).
    pub fn delete_media_bin_folder(&mut self, folder_id: &str) -> bool {
        let before = self.media_folders.len();
        self.media_folders.retain(|f| f.id != folder_id);
        if self.media_folders.len() == before {
            return false;
        }
        for item in &mut self.media_bin {
            if item.folder_id.as_deref() == Some(folder_id) {
                item.folder_id = None;
            }
        }
        if self.active_media_folder_id.as_deref() == Some(folder_id) {
            self.active_media_folder_id = None;
        }
        if self.renaming_media_folder_id.as_deref() == Some(folder_id) {
            self.renaming_media_folder_id = None;
        }
        self.show_toast("Deleted folder (items moved to All Media)");
        true
    }

    /// Move a Media Bin item by index into `folder_id` (`None` = root / All Media).
    pub fn move_media_bin_item_to_folder(
        &mut self,
        item_idx: usize,
        folder_id: Option<String>,
    ) -> bool {
        if let Some(ref fid) = folder_id {
            if !self.media_folders.iter().any(|f| f.id == *fid) {
                return false;
            }
        }
        let Some(item) = self.media_bin.get_mut(item_idx) else {
            return false;
        };
        item.folder_id = folder_id;
        true
    }

    /// Fit the entire timeline duration comfortably inside `viewport_w` logical pixels.
    pub fn zoom_timeline_fit(&mut self, viewport_w: f32) {
        let total = self.total_duration_sec().max(2.0);
        let target_pps = ((viewport_w.max(120.0) - 32.0) as f64 / total).clamp(18.0, 420.0);
        self.pixels_per_sec = target_pps;
        self.scroll_x_sec = 0.0;
    }

    pub fn trigger_tts_voiceover(&mut self) {
        if self.tts_loading {
            return;
        }
        self.refresh_tts_api_key_status();
        if !self.tts_key_status.configured {
            self.tts_status =
                Some("TTS error: Gemini API key required — open Settings → Integrations".to_string());
            return;
        }
        let script = self.tts_script_edit.text.trim().to_string();
        if script.is_empty() {
            self.tts_status = Some("Enter voiceover script first".to_string());
            return;
        }
        let root = self
            .project_root
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.manifest.root_dir.clone());
        let (tx, rx) = mpsc::channel();
        self.tts_loading = true;
        self.tts_status = Some("Synthesizing Gemini 3.8 TTS…".to_string());
        self.tts_rx = Some(rx);

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let res = match rt {
                Ok(rt) => rt.block_on(tts_synthesize(TtsSynthesizeRequest {
                    project_root: root,
                    text: script,
                    model: TtsModelId::Gemini38FlashLiteTts,
                    voice: TtsVoiceName::Kore,
                    style_prompt: None,
                })),
                Err(e) => Err(e.to_string()),
            };
            let mapped = res.map(|r| (r.relative_path, r.duration_sec, r.waveform_peaks));
            let _ = tx.send(mapped);
        });
    }

    pub(crate) fn add_generated_tts_clip(
        &mut self,
        rel_path: String,
        duration: f64,
        peaks: Vec<f32>,
    ) -> Result<String, String> {
        let (target_track_id, start_sec) = if let Some((tid, playhead)) =
            self.pending_tts_target_track.take()
        {
            match self.validate_track_insert_target(&tid, TrackKind::Audio) {
                Ok(_) => (tid, playhead),
                Err(err) => {
                    self.show_toast(err.clone());
                    return Err(err);
                }
            }
        } else {
            let Some(tr) = self
                .manifest
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio && !t.locked)
            else {
                let err = "All audio tracks are locked — unlock an audio track to insert voiceover"
                    .to_string();
                self.show_toast(err.clone());
                return Err(err);
            };
            (tr.id.clone(), self.playhead_sec)
        };

        let track_name = self
            .manifest
            .tracks
            .iter()
            .find(|t| t.id == target_track_id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| target_track_id.clone());

        let mut next = self.manifest.clone();
        let clip_id = format!("clip-tts-{}", uuid::Uuid::new_v4().simple());
        let mut clip = Clip::new(
            clip_id.clone(),
            target_track_id,
            TrackKind::Audio,
            "Gemini TTS Voiceover",
            start_sec.max(0.0),
            duration.max(0.5),
        );
        clip.source_path = Some(rel_path);
        clip.waveform_peaks = Some(peaks);
        clip.strip_type = Some(anakot_core::StripType::Sound);
        next.clips.push(clip);
        self.commit_manifest(next);
        self.select_single_clip(Some(clip_id.clone()));
        self.tts_status = Some(format!("Voiceover added to {track_name}"));
        self.show_toast(format!("Voiceover added to {track_name}"));
        Ok(clip_id)
    }

    pub fn trigger_export(&mut self) {
        if self.export_loading {
            return;
        }
        let out_path = self.export_path_edit.text.trim().to_string();
        if out_path.is_empty() {
            self.export_status = Some("Specify an output file path".to_string());
            return;
        }
        let manifest = self.manifest.clone();
        let scenes = self.motion_scenes.clone();
        let root = self
            .project_root
            .clone()
            .unwrap_or_else(|| PathBuf::from(&manifest.root_dir));
        let (tx, rx) = mpsc::channel();
        self.export_loading = true;
        self.export_status = Some("Rendering offscreen wgpu → FFmpeg…".to_string());
        self.export_rx = Some(rx);

        std::thread::spawn(move || {
            let output_file = if Path::new(&out_path).is_absolute() {
                PathBuf::from(&out_path)
            } else {
                root.join(&out_path)
            };
            if let Some(parent) = output_file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut opts = anakot_export::PipeExportOptions::from_manifest(
                &manifest,
                output_file.to_string_lossy().into_owned(),
            );
            opts.project_root = root.to_string_lossy().into_owned();
            let res =
                anakot_export::export_timeline_with_wgpu_pipe(&manifest, &scenes, &opts, |_| {})
                    .map(|_| output_file.to_string_lossy().into_owned())
                    .map_err(|e| e.to_string());
            let _ = tx.send(res);
        });
    }

    /// Snap helper used during timeline drags and trims.
    pub fn snap_time(&mut self, raw_time: f64, exclude_ids: &[String]) -> f64 {
        let radius_px = self.timeline_snap_radius_px();
        let threshold_sec = (radius_px / self.pixels_per_sec.max(10.0)).clamp(0.01, 2.0);
        let res = compute_snap(
            &self.manifest,
            &SnapQuery {
                time_sec: raw_time,
                threshold_sec,
                playhead_sec: self.playhead_sec,
                exclude_clip_ids: exclude_ids.to_vec(),
                snap_to_grid_fps: Some(self.manifest.fps),
                enabled: self.magnet_snap,
            },
        );
        self.active_snap_guide = res.guide_time;
        res.snapped_time
    }

    /// Snap a dragged clip using BOTH its start edge and end edge, picking
    /// whichever magnetic target is closest within threshold.
    pub fn snap_clip_range(
        &mut self,
        raw_start: f64,
        duration: f64,
        exclude_ids: &[String],
    ) -> f64 {
        let radius_px = self.timeline_snap_radius_px();
        let threshold_sec = (radius_px / self.pixels_per_sec.max(10.0)).clamp(0.01, 2.0);
        if !self.magnet_snap || !duration.is_finite() || duration <= 0.0 {
            self.active_snap_guide = None;
            return raw_start.max(0.0);
        }
        let start_res = compute_snap(
            &self.manifest,
            &SnapQuery {
                time_sec: raw_start.max(0.0),
                threshold_sec,
                playhead_sec: self.playhead_sec,
                exclude_clip_ids: exclude_ids.to_vec(),
                snap_to_grid_fps: Some(self.manifest.fps),
                enabled: true,
            },
        );
        let end_res = compute_snap(
            &self.manifest,
            &SnapQuery {
                time_sec: (raw_start + duration).max(0.0),
                threshold_sec,
                playhead_sec: self.playhead_sec,
                exclude_clip_ids: exclude_ids.to_vec(),
                snap_to_grid_fps: Some(self.manifest.fps),
                enabled: true,
            },
        );
        match (start_res.did_snap, end_res.did_snap) {
            (true, false) => {
                self.active_snap_guide = start_res.guide_time;
                start_res.snapped_time.max(0.0)
            }
            (false, true) => {
                self.active_snap_guide = end_res.guide_time;
                (end_res.snapped_time - duration).max(0.0)
            }
            (true, true) => {
                let d_start = (start_res.snapped_time - raw_start.max(0.0)).abs();
                let d_end = (end_res.snapped_time - (raw_start + duration).max(0.0)).abs();
                if d_end < d_start {
                    self.active_snap_guide = end_res.guide_time;
                    (end_res.snapped_time - duration).max(0.0)
                } else {
                    self.active_snap_guide = start_res.guide_time;
                    start_res.snapped_time.max(0.0)
                }
            }
            (false, false) => {
                self.active_snap_guide = None;
                raw_start.max(0.0)
            }
        }
    }

    /// Helper invoked by timeline drag update.
    /// In `CollisionMode::Block`, smoothly edge-clamps dragged clips flush against
    /// adjacent clips on the same track (zero overlap, never feels frozen/stuck!).
    pub fn preview_move_clips(
        &mut self,
        initial: &ProjectManifest,
        clip_ids: &[String],
        delta_sec: f64,
        target_track: Option<&str>,
    ) {
        let effective_delta = if self.collision_mode == CollisionMode::Block {
            clamp_move_delta_non_overlapping(initial, clip_ids, delta_sec, target_track)
        } else {
            delta_sec
        };

        let mut working = initial.clone();
        if move_clips(
            &mut working,
            clip_ids,
            effective_delta,
            target_track,
            self.collision_mode,
        )
        .is_ok()
        {
            self.manifest = working;
        } else if target_track.is_some() && self.collision_mode == CollisionMode::Block {
            // If cross-track landing was completely blocked, still slide smoothly on original track.
            let same_track_delta =
                clamp_move_delta_non_overlapping(initial, clip_ids, delta_sec, None);
            let mut fallback = initial.clone();
            if move_clips(
                &mut fallback,
                clip_ids,
                same_track_delta,
                None,
                self.collision_mode,
            )
            .is_ok()
            {
                self.manifest = fallback;
            }
        }
    }

    pub fn preview_trim_clip(
        &mut self,
        initial: &ProjectManifest,
        clip_id: &str,
        edge: TrimEdge,
        target_time: f64,
    ) {
        let effective_time = if self.collision_mode == CollisionMode::Block {
            clamp_trim_target_non_overlapping(initial, clip_id, edge, target_time)
        } else {
            target_time
        };
        let mut working = initial.clone();
        if trim_clip(&mut working, clip_id, edge, effective_time, self.collision_mode).is_ok() {
            self.manifest = working;
        }
    }

    pub fn preview_transition_handle(
        &mut self,
        initial: &ProjectManifest,
        clip_id: &str,
        placement: TransitionPlacement,
        duration_sec: f64,
    ) {
        let mut working = initial.clone();
        let kind = if duration_sec <= 0.04 {
            TransitionKind::None
        } else {
            TransitionKind::Fade
        };
        if set_intro_outro_transition(&mut working, clip_id, placement, kind, duration_sec).is_ok()
        {
            self.manifest = working;
        }
    }

    pub fn apply_marquee_select(
        &mut self,
        min_time: f64,
        max_time: f64,
        track_ids: &[String],
    ) {
        self.selected_clip_ids = box_select_clips(&self.manifest, min_time, max_time, track_ids);
        self.sync_inspector_fields();
    }
}

/// Smoothly edge-clamp a drag `delta_sec` in `CollisionMode::Block` so dragged clips
/// slide flush against adjacent clips on the same track (zero overlap, never feels stuck).
pub fn clamp_move_delta_non_overlapping(
    initial: &ProjectManifest,
    clip_ids: &[String],
    delta_sec: f64,
    target_track: Option<&str>,
) -> f64 {
    if !delta_sec.is_finite() || clip_ids.is_empty() {
        return 0.0;
    }
    let moving_set: HashSet<&str> = clip_ids.iter().map(String::as_str).collect();
    let moving_clips: Vec<&Clip> = initial
        .clips
        .iter()
        .filter(|c| moving_set.contains(c.id.as_str()))
        .collect();
    if moving_clips.is_empty() {
        return delta_sec;
    }

    // Never allow any moving clip to cross below t = 0.0.
    let min_start = moving_clips
        .iter()
        .map(|c| c.timeline_start)
        .fold(f64::INFINITY, f64::min);
    let mut clamped = delta_sec.max(-min_start);

    // Cross-track single-clip landing: if desired placement overlaps a neighbor on `dest_tid`,
    // snap flush to the closest valid edge on `dest_tid`.
    if moving_clips.len() == 1 {
        let c = moving_clips[0];
        let dest_tid = target_track.unwrap_or(c.track_id.as_str());
        let desired_start = (c.timeline_start + clamped).max(0.0);
        let desired_end = desired_start + c.duration;
        let others: Vec<&Clip> = initial
            .clips
            .iter()
            .filter(|o| o.track_id == dest_tid && !moving_set.contains(o.id.as_str()))
            .collect();
        let overlaps = |s: f64, e: f64| -> bool {
            others
                .iter()
                .any(|o| s < o.timeline_end() - 1e-6 && e > o.timeline_start + 1e-6)
        };
        let started_overlapping = dest_tid == c.track_id && overlaps(c.timeline_start, c.timeline_end());

        if dest_tid != c.track_id || started_overlapping {
            if overlaps(desired_start, desired_end) {
                let mut best_start: Option<(f64, f64)> = None;
                for o in &others {
                    for cand_s in [o.timeline_end(), (o.timeline_start - c.duration).max(0.0)] {
                        if cand_s >= 0.0 && !overlaps(cand_s, cand_s + c.duration) {
                            let dist = (cand_s - desired_start).abs();
                            if best_start.is_none_or(|(bd, _)| dist < bd) {
                                best_start = Some((dist, cand_s));
                            }
                        }
                    }
                }
                if let Some((_, snap_s)) = best_start {
                    return snap_s - c.timeline_start;
                }
            }
            return clamped;
        }
    }

    // Same-track smooth edge clamping (works for both single-clip & multi-clip drags).
    for c in &moving_clips {
        let dest_tid = target_track.unwrap_or(c.track_id.as_str());
        for other in &initial.clips {
            if other.track_id != dest_tid || moving_set.contains(other.id.as_str()) {
                continue;
            }
            if clamped > 0.0 && other.timeline_start >= c.timeline_end() - 1e-6 {
                let max_right = (other.timeline_start - c.timeline_end()).max(0.0);
                clamped = clamped.min(max_right);
            } else if clamped < 0.0 && other.timeline_end() <= c.timeline_start + 1e-6 {
                let max_left = (other.timeline_end() - c.timeline_start).min(0.0);
                clamped = clamped.max(max_left);
            }
        }
    }
    clamped
}

/// Smoothly edge-clamp a trim `target_time` in `CollisionMode::Block` flush against
/// adjacent clips on the same track.
pub fn clamp_trim_target_non_overlapping(
    initial: &ProjectManifest,
    clip_id: &str,
    edge: TrimEdge,
    target_time: f64,
) -> f64 {
    if !target_time.is_finite() {
        return 0.0;
    }
    let Some(clip) = initial.clips.iter().find(|c| c.id == clip_id) else {
        return target_time.max(0.0);
    };
    const MIN_CLIP_DUR: f64 = 0.08;
    match edge {
        TrimEdge::Start => {
            let mut min_t = 0.0_f64;
            for other in &initial.clips {
                if other.id != clip.id
                    && other.track_id == clip.track_id
                    && other.timeline_end() <= clip.timeline_start + 1e-6
                {
                    min_t = min_t.max(other.timeline_end());
                }
            }
            let max_t = (clip.timeline_end() - MIN_CLIP_DUR).max(min_t);
            target_time.clamp(min_t, max_t)
        }
        TrimEdge::End => {
            let mut max_t = f64::INFINITY;
            for other in &initial.clips {
                if other.id != clip.id
                    && other.track_id == clip.track_id
                    && other.timeline_start >= clip.timeline_end() - 1e-6
                {
                    max_t = max_t.min(other.timeline_start);
                }
            }
            let min_t = clip.timeline_start + MIN_CLIP_DUR;
            target_time.clamp(min_t, max_t.max(min_t))
        }
    }
}

/// Choose an unlocked track without any clip overlapping `[start, start + duration)`.
/// Prefers `preferred_track_id`, then other compatible tracks (Video/Caption when
/// `allow_caption_and_video` is true, otherwise same `TrackKind`), and finally
/// allocates a fresh overflow track (`V3`, `V4`, `A2`, ...) if all are occupied.
pub fn pick_unobstructed_track(
    manifest: &mut ProjectManifest,
    preferred_track_id: &str,
    start: f64,
    duration: f64,
    allow_caption_and_video: bool,
) -> String {
    let end = start + duration.max(0.05);
    let has_overlap = |m: &ProjectManifest, tid: &str| -> bool {
        m.clips.iter().any(|c| {
            c.track_id == tid
                && start < c.timeline_end() - 1e-6
                && end > c.timeline_start + 1e-6
        })
    };

    let preferred_kind = manifest
        .tracks
        .iter()
        .find(|t| t.id == preferred_track_id)
        .map(|t| t.kind)
        .unwrap_or(TrackKind::Video);

    if manifest
        .tracks
        .iter()
        .any(|t| t.id == preferred_track_id && !t.locked)
        && !has_overlap(manifest, preferred_track_id)
    {
        return preferred_track_id.to_string();
    }

    let is_compatible = |kind: TrackKind| -> bool {
        if allow_caption_and_video {
            matches!(kind, TrackKind::Video | TrackKind::Caption)
        } else {
            kind == preferred_kind
        }
    };

    // Prefer higher-channel (smaller `order`) unlocked compatible tracks with room.
    let mut candidates: Vec<(i32, String)> = manifest
        .tracks
        .iter()
        .filter(|t| !t.locked && is_compatible(t.kind) && t.id != preferred_track_id)
        .map(|t| (t.order, t.id.clone()))
        .collect();
    candidates.sort_by_key(|(order, _)| *order);
    for (_, tid) in candidates {
        if !has_overlap(manifest, &tid) {
            return tid;
        }
    }

    // All compatible unlocked tracks are occupied at the playhead: create a fresh overflow track.
    let new_kind = if allow_caption_and_video && preferred_kind == TrackKind::Audio {
        TrackKind::Caption
    } else {
        preferred_kind
    };
    let prefix = match new_kind {
        TrackKind::Video => "V",
        TrackKind::Audio => "A",
        TrackKind::Caption => "T",
        TrackKind::Comment => "C",
    };
    let existing_ids: HashSet<String> = manifest.tracks.iter().map(|t| t.id.clone()).collect();
    let existing_names: HashSet<String> = manifest.tracks.iter().map(|t| t.name.clone()).collect();
    let mut idx = manifest.tracks.iter().filter(|t| t.kind == new_kind).count() + 1;
    let (track_id, track_name) = loop {
        let cand_id = format!("track-{}-{idx}", prefix.to_ascii_lowercase());
        let cand_name = format!("{prefix}{idx}");
        if !existing_ids.contains(&cand_id) && !existing_names.contains(&cand_name) {
            break (cand_id, cand_name);
        }
        idx += 1;
    };
    let order = if new_kind == TrackKind::Audio {
        manifest.tracks.iter().map(|t| t.order).max().unwrap_or(0) + 1
    } else {
        manifest.tracks.iter().map(|t| t.order).min().unwrap_or(0) - 1
    };
    manifest.tracks.push(Track {
        id: track_id.clone(),
        kind: new_kind,
        name: track_name,
        muted: false,
        hidden: false,
        locked: false,
        order,
        channel: None,
    });
    track_id
}

fn run_non_blocking_file_dialog(
    target: &FileDialogTarget,
    initial_dir: Option<&Path>,
) -> Vec<PathBuf> {
    // Prefer spawning `zenity` as an independent process on Linux so GTK3 never
    // collides with or freezes the winit/Wayland/X11 main event loop!
    if let Ok(zenity) = which::which("zenity") {
        let mut cmd = std::process::Command::new(zenity);
        cmd.arg("--file-selection");
        match target {
            FileDialogTarget::ImportMediaFiles => {
                cmd.args([
                    "--title=Import Media Files",
                    "--multiple",
                    "--separator=\n",
                    "--file-filter=Video & Audio | *.mp4 *.mov *.mkv *.webm *.avi *.m4v *.mpg *.mpeg *.ts *.flv *.wmv *.wav *.mp3 *.m4a *.ogg *.flac *.aac *.opus *.aiff *.png *.jpg *.jpeg *.webp",
                    "--file-filter=All Files | *",
                ]);
            }
            FileDialogTarget::ImportMediaFolder => {
                cmd.args(["--title=Import Media Folder", "--directory"]);
            }
            FileDialogTarget::AddImageLayer { .. } => {
                cmd.args([
                    "--title=Add Image Layer",
                    "--file-filter=Images | *.png *.jpg *.jpeg *.webp *.bmp *.gif",
                ]);
            }
            FileDialogTarget::InsertTrackMedia { expected_kind, .. } => {
                if *expected_kind == TrackKind::Audio {
                    cmd.args([
                        "--title=Import Audio to Track",
                        "--file-filter=Audio | *.wav *.mp3 *.m4a *.ogg *.flac *.aac *.opus *.aiff",
                        "--file-filter=All Files | *",
                    ]);
                } else {
                    cmd.args([
                        "--title=Import Media to Track",
                        "--file-filter=Video & Image | *.mp4 *.mov *.mkv *.webm *.avi *.m4v *.png *.jpg *.jpeg *.webp *.gif",
                        "--file-filter=All Files | *",
                    ]);
                }
            }
            FileDialogTarget::OpenWelcomeProject | FileDialogTarget::OpenStudioProject => {
                cmd.args(["--title=Open Anakot Project Folder", "--directory"]);
            }
            FileDialogTarget::PickNewProjectLocation => {
                cmd.args(["--title=Choose Projects Location", "--directory"]);
            }
            FileDialogTarget::PickSaveAsLocation => {
                cmd.args(["--title=Choose Save As Location", "--directory"]);
            }
            FileDialogTarget::ReplaceClipSource { .. } => {
                cmd.args([
                    "--title=Replace Clip Source",
                    "--file-filter=Media & Motion | *.mp4 *.mov *.mkv *.webm *.avi *.wav *.mp3 *.m4a *.ogg *.flac *.png *.jpg *.jpeg *.webp *.json",
                    "--file-filter=All Files | *",
                ]);
            }
            FileDialogTarget::PickFfmpegBinary => {
                cmd.args(["--title=Select FFmpeg Executable"]);
            }
            FileDialogTarget::PickTrustedFolder => {
                cmd.args(["--title=Select Trusted Project Folder", "--directory"]);
            }
            FileDialogTarget::AttachChatImage => {
                cmd.args([
                    "--title=Attach Image to AI Chat",
                    "--multiple",
                    "--separator=\n",
                    "--file-filter=Images | *.png *.jpg *.jpeg *.webp *.gif",
                ]);
            }
        }
        if let Some(dir) = initial_dir.filter(|d| d.is_dir()) {
            let mut s = dir.to_string_lossy().into_owned();
            if !s.ends_with('/') {
                s.push('/');
            }
            cmd.arg(format!("--filename={s}"));
        }
        if let Ok(output) = cmd.output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                return text
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .collect();
            }
            return Vec::new();
        }
    }

    // Fallback to `rfd::FileDialog` when `zenity` is unavailable.
    let mut dialog = rfd::FileDialog::new();
    if let Some(dir) = initial_dir.filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    match target {
        FileDialogTarget::ImportMediaFiles => dialog
            .set_title("Import Media Files")
            .add_filter(
                "Video & Audio",
                &[
                    "mp4", "mov", "mkv", "webm", "avi", "m4v", "mpg", "mpeg", "ts", "flv", "wmv",
                    "wav", "mp3", "m4a", "ogg", "flac", "aac", "opus", "aiff",
                ],
            )
            .add_filter("All Files", &["*"])
            .pick_files()
            .unwrap_or_default(),
        FileDialogTarget::ImportMediaFolder => dialog
            .set_title("Import Media Folder")
            .pick_folder()
            .into_iter()
            .collect(),
        FileDialogTarget::AddImageLayer { .. } => dialog
            .set_title("Add Image Layer")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
            .pick_file()
            .into_iter()
            .collect(),
        FileDialogTarget::InsertTrackMedia { expected_kind, .. } => {
            if *expected_kind == TrackKind::Audio {
                dialog
                    .set_title("Import Audio to Track")
                    .add_filter("Audio", &["wav", "mp3", "m4a", "ogg", "flac", "aac", "opus", "aiff"])
                    .add_filter("All Files", &["*"])
                    .pick_file()
                    .into_iter()
                    .collect()
            } else {
                dialog
                    .set_title("Import Media to Track")
                    .add_filter(
                        "Video & Image",
                        &["mp4", "mov", "mkv", "webm", "avi", "m4v", "png", "jpg", "jpeg", "webp", "gif"],
                    )
                    .add_filter("All Files", &["*"])
                    .pick_file()
                    .into_iter()
                    .collect()
            }
        }
        FileDialogTarget::OpenWelcomeProject | FileDialogTarget::OpenStudioProject => dialog
            .set_title("Open Anakot Project Folder")
            .pick_folder()
            .into_iter()
            .collect(),
        FileDialogTarget::PickNewProjectLocation => dialog
            .set_title("Choose Projects Location")
            .pick_folder()
            .into_iter()
            .collect(),
        FileDialogTarget::PickSaveAsLocation => dialog
            .set_title("Choose Save As Location")
            .pick_folder()
            .into_iter()
            .collect(),
        FileDialogTarget::ReplaceClipSource { .. } => dialog
            .set_title("Replace Clip Source")
            .add_filter(
                "Media & Motion",
                &[
                    "mp4", "mov", "mkv", "webm", "avi", "wav", "mp3", "m4a", "ogg", "flac", "png",
                    "jpg", "jpeg", "webp", "json",
                ],
            )
            .add_filter("All Files", &["*"])
            .pick_file()
            .into_iter()
            .collect(),
        FileDialogTarget::PickFfmpegBinary => dialog
            .set_title("Select FFmpeg Executable")
            .pick_file()
            .into_iter()
            .collect(),
        FileDialogTarget::PickTrustedFolder => dialog
            .set_title("Select Trusted Project Folder")
            .pick_folder()
            .into_iter()
            .collect(),
        FileDialogTarget::AttachChatImage => dialog
            .set_title("Attach Image to AI Chat")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
            .pick_files()
            .unwrap_or_default(),
    }
}

fn resolve_media_path_with(project_root: Option<&Path>, manifest_root_dir: &str, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    if let Some(root) = project_root {
        return root.join(p);
    }
    if !manifest_root_dir.trim().is_empty() {
        let candidate = PathBuf::from(manifest_root_dir).join(p);
        if candidate.is_file() {
            return candidate;
        }
    }
    let demo_candidate = std::env::temp_dir().join("anakot-demo").join(p);
    if demo_candidate.is_file() {
        return demo_candidate;
    }
    if !manifest_root_dir.trim().is_empty() {
        return PathBuf::from(manifest_root_dir).join(p);
    }
    p.to_path_buf()
}

fn media_kind_for_path(path: &Path) -> Option<TrackKind> {
    if !path.is_file() {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "wav" | "mp3" | "m4a" | "ogg" | "oga" | "flac" | "aac" | "opus" | "aiff" | "aif" => {
            Some(TrackKind::Audio)
        }
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mpg" | "mpeg" | "ts" | "mts"
        | "m2ts" | "flv" | "wmv" | "3gp" | "ogv" | "png" | "jpg" | "jpeg" | "webp" | "bmp"
        | "tif" | "tiff" => Some(TrackKind::Video),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_project::SceneDiff;

    #[test]
    fn follow_ai_jumps_to_landed_scene_and_auto_pauses_on_manual_scrub() {
        let mut state = EditorState::new_demo(false);
        assert!(state.follow_ai);
        assert!(!state.follow_ai_paused_by_user);

        // External AI scene lands at t=8.5s -> Follow-AI jumps playhead and pulses clip.
        let mut next = state.manifest.clone();
        next.clips.push(Clip::new(
            "clip-ai-3",
            "track-v2",
            TrackKind::Video,
            "Scene 3 · AI CTA",
            8.5,
            3.5,
        ));
        let diff = SceneDiff {
            added_clip_ids: vec!["clip-ai-3".into()],
            updated_clip_ids: Vec::new(),
            removed_clip_ids: Vec::new(),
            latest_scene_time: Some(8.5),
            latest_scene_label: Some("Scene 3 · AI CTA".into()),
        };
        state.apply_watch_event(ProjectWatchEvent::ProjectUpdated {
            manifest: next,
            diff: Some(diff),
        });
        assert!((state.playhead_sec - 8.5).abs() < 1e-6);
        assert!(state.ai_pulse_clips.contains_key("clip-ai-3"));

        // User manually scrubs -> Follow-AI auto-pauses immediately.
        state.user_scrub_to(2.0);
        assert!((state.playhead_sec - 2.0).abs() < 1e-6);
        assert!(!state.follow_ai);
        assert!(state.follow_ai_paused_by_user);

        // Subsequent AI scene landing does NOT hijack user's manual playhead!
        let mut next2 = state.manifest.clone();
        next2.clips.push(Clip::new(
            "clip-ai-4",
            "track-v2",
            TrackKind::Video,
            "Scene 4 · Outro",
            12.0,
            2.5,
        ));
        let diff2 = SceneDiff {
            added_clip_ids: vec!["clip-ai-4".into()],
            updated_clip_ids: Vec::new(),
            removed_clip_ids: Vec::new(),
            latest_scene_time: Some(12.0),
            latest_scene_label: Some("Scene 4 · Outro".into()),
        };
        state.apply_watch_event(ProjectWatchEvent::ProjectUpdated {
            manifest: next2,
            diff: Some(diff2),
        });
        assert!(
            (state.playhead_sec - 2.0).abs() < 1e-6,
            "paused Follow-AI must not hijack playhead"
        );
        assert!(state.ai_pulse_clips.contains_key("clip-ai-4"));
    }
    #[test]
    fn import_paths_scan_folders_dedupe_and_classify_media() {
        use std::fs;
        let tmp = tempfile::tempdir().unwrap();
        let media_dir = tmp.path().join("Media");
        let nested = media_dir.join("nested");
        fs::create_dir_all(nested.join(".hidden")).unwrap();
        fs::write(media_dir.join("clip.mp4"), b"fake").unwrap();
        fs::write(media_dir.join("voice.WAV"), b"fake").unwrap();
        fs::write(nested.join("still.png"), b"fake").unwrap();
        fs::write(nested.join("notes.txt"), b"notes").unwrap();
        fs::write(nested.join(".hidden").join("ignored.mp4"), b"fake").unwrap();

        let expanded = EditorState::expand_media_import_paths(std::slice::from_ref(&media_dir));
        let names: Vec<(String, TrackKind)> = expanded
            .iter()
            .map(|(p, k)| (p.file_name().unwrap().to_string_lossy().into_owned(), *k))
            .collect();
        assert_eq!(names.len(), 3, "expected 3 supported media files, got {names:?}");
        assert!(names.contains(&("clip.mp4".into(), TrackKind::Video)));
        assert!(names.contains(&("voice.WAV".into(), TrackKind::Audio)));
        assert!(names.contains(&("still.png".into(), TrackKind::Video)));
        assert!(!names.iter().any(|(n, _)| n == "notes.txt" || n == "ignored.mp4"));

        // Passing an already-scanned file alongside its parent folder dedupes it.
        let expanded = EditorState::expand_media_import_paths(&[
            media_dir.join("clip.mp4"),
            media_dir.clone(),
        ]);
        assert_eq!(expanded.len(), 3);
        // Non-media files and missing paths yield nothing.
        assert!(EditorState::expand_media_import_paths(&[
            nested.join("notes.txt"),
            tmp.path().join("missing.mp4")
        ])
        .is_empty());
    }

    #[test]
    fn inserting_video_with_audio_creates_linked_audio_clip_and_waveforms() {
        let mut state = EditorState::new_demo(false);
        state.manifest.clips.clear();
        state.playhead_sec = 2.0;

        let peaks = vec![0.25_f32, 0.8, 0.4, 0.9];
        let item = MediaBinItem {
            name: "sample.mp4".into(),
            kind: TrackKind::Video,
            duration: 5.0,
            path: Some("assets/video/sample.mp4".into()),
            motion_scene: None,
            folder_id: None,
            has_audio: true,
            waveform_peaks: Some(peaks.clone()),
        };

        state.insert_media_bin_item(&item);
        assert_eq!(state.manifest.clips.len(), 2, "expected video + linked audio clip");

        let video = state
            .manifest
            .clips
            .iter()
            .find(|c| c.kind == TrackKind::Video)
            .expect("video clip");
        let audio = state
            .manifest
            .clips
            .iter()
            .find(|c| c.kind == TrackKind::Audio)
            .expect("linked audio clip");

        assert_eq!(video.track_id, "track-v1", "video clips must land on V1, not V2/V3");
        assert_eq!(audio.track_id, "track-a1", "linked audio clips must land on A1");
        assert_eq!(video.timeline_start, 2.0);
        assert_eq!(audio.timeline_start, 2.0);
        assert_eq!(video.duration, 5.0);
        assert_eq!(audio.duration, 5.0);
        assert_eq!(video.source_path.as_deref(), Some("assets/video/sample.mp4"));
        assert_eq!(audio.source_path.as_deref(), Some("assets/video/sample.mp4"));
        assert!(video.connected_group_id.is_some());
        assert_eq!(video.connected_group_id, audio.connected_group_id);
        assert_eq!(video.waveform_peaks.as_deref(), Some(peaks.as_slice()));
        assert_eq!(audio.waveform_peaks.as_deref(), Some(peaks.as_slice()));
    }
}
