//! Unified keyboard shortcuts registry, global dispatcher, and searchable
//! read-only Keyboard Shortcuts modal.

use crate::state::{ActiveModal, EditorState};
use anakot_core::{CollisionMode, RationalTime, RippleTrimSide, TimelineTool};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_settings::matches_words;
use anakot_ui::theme;
use anakot_ui::{
    draw_icon, draw_icon_button, draw_modal_frame, draw_scrollbar, draw_settings_section_header,
    draw_text_button, draw_text_input_ex, ButtonTone, HitMap, Icon, InputState, KeyAction,
    Modifiers, TextAlign, TextEditState, TextRenderer, TextStyle,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutCategory {
    PlaybackNavigation,
    ToolsPreview,
    TimelineEditing,
    WorkspaceModals,
    ProjectsHub,
}

impl ShortcutCategory {
    pub const ALL: [Self; 5] = [
        Self::PlaybackNavigation,
        Self::ToolsPreview,
        Self::TimelineEditing,
        Self::WorkspaceModals,
        Self::ProjectsHub,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlaybackNavigation => "Playback & Navigation",
            Self::ToolsPreview => "Tools & Preview",
            Self::TimelineEditing => "Timeline & Editing",
            Self::WorkspaceModals => "Workspace & Modals",
            Self::ProjectsHub => "Projects Hub",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutScope {
    Global,
    Studio,
    Hub,
    SettingsModal,
    ShortcutsModal,
}

impl ShortcutScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Studio => "Studio",
            Self::Hub => "Projects Hub",
            Self::SettingsModal => "Settings",
            Self::ShortcutsModal => "Shortcuts",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyTrigger {
    Char(&'static str),
    Space,
    Escape,
    ArrowLeft,
    ArrowRight,
    Delete,
    Backspace,
    PointerHint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModifierSpec {
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
    /// When `true`, `shift` is ignored (used for shifted punctuation like `?`).
    pub ignore_shift: bool,
}

impl ModifierSpec {
    pub const NONE: Self = Self {
        primary: false,
        shift: false,
        alt: false,
        ignore_shift: false,
    };
    pub const SHIFT: Self = Self {
        primary: false,
        shift: true,
        alt: false,
        ignore_shift: false,
    };
    pub const PRIMARY: Self = Self {
        primary: true,
        shift: false,
        alt: false,
        ignore_shift: false,
    };
    pub const PRIMARY_SHIFT: Self = Self {
        primary: true,
        shift: true,
        alt: false,
        ignore_shift: false,
    };
    pub const ALT: Self = Self {
        primary: false,
        shift: false,
        alt: true,
        ignore_shift: false,
    };
    pub const ANY_SHIFT: Self = Self {
        primary: false,
        shift: false,
        alt: false,
        ignore_shift: true,
    };

    pub fn matches(self, mods: Modifiers) -> bool {
        if self.primary != mods.primary() || self.alt != mods.alt {
            return false;
        }
        self.ignore_shift || self.shift == mods.shift
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutBinding {
    pub trigger: KeyTrigger,
    pub modifiers: ModifierSpec,
}

impl ShortcutBinding {
    pub const fn new(trigger: KeyTrigger, modifiers: ModifierSpec) -> Self {
        Self { trigger, modifiers }
    }

    pub fn matches(self, key: &KeyAction, mods: Modifiers) -> bool {
        if self.trigger == KeyTrigger::PointerHint {
            return false;
        }
        if !self.modifiers.matches(mods) {
            return false;
        }
        match (self.trigger, key) {
            (KeyTrigger::Char(expected), KeyAction::Character(actual)) => {
                actual.eq_ignore_ascii_case(expected)
            }
            (KeyTrigger::Space, KeyAction::Space) => true,
            (KeyTrigger::Escape, KeyAction::Escape) => true,
            (KeyTrigger::ArrowLeft, KeyAction::ArrowLeft) => true,
            (KeyTrigger::ArrowRight, KeyAction::ArrowRight) => true,
            (KeyTrigger::Delete, KeyAction::Delete) => true,
            (KeyTrigger::Backspace, KeyAction::Backspace) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    None,
    EscapeModal,
    TogglePlayPause,
    TogglePlayResetSpeed,
    PlaybackSlow,
    PlaybackFast,
    PlaybackNormalSpeed,
    StepFrameBack,
    StepFrameForward,
    ToolPointer,
    ToolCut,
    ToggleSelectObject,
    ToggleRuler,
    ToggleFullscreenPreview,
    ToggleMagnetSnap,
    SplitAtPlayhead,
    RippleTrimStart,
    RippleTrimEnd,
    DeleteSelected,
    RippleDeleteSelected,
    DuplicateSelected,
    Undo,
    Redo,
    CopyClipProperties,
    ReplaceClipProperties,
    ToggleKeyframes,
    CollisionOverwrite,
    CollisionBlock,
    CollisionNewTrack,
    ToggleInspectorPane,
    ToggleTimelinePane,
    ToggleAiPane,
    ToggleExportModal,
    ToggleSettingsModal,
    FocusSettingsSearch,
    ToggleShortcutsModal,
    FocusShortcutsSearch,
    SaveProject,
    SaveProjectAs,
    StudioNewProject,
    StudioOpenProject,
    QuitApp,
    HubNewProject,
    HubOpenProject,
    HubFocusSearch,
}

#[derive(Debug, Clone, Copy)]
pub struct ShortcutDef {
    #[cfg_attr(not(test), allow(dead_code))]
    pub id: &'static str,
    pub keys_display: &'static str,
    pub description: &'static str,
    pub category: ShortcutCategory,
    pub scope: ShortcutScope,
    pub bindings: &'static [ShortcutBinding],
    pub action: ShortcutAction,
    pub keywords: &'static [&'static str],
}

impl ShortcutDef {
    pub fn matches_query(&self, query: &str) -> bool {
        let mut fields = Vec::with_capacity(4 + self.keywords.len());
        fields.push(self.keys_display);
        fields.push(self.description);
        fields.push(self.category.label());
        fields.push(self.scope.label());
        fields.extend_from_slice(self.keywords);
        matches_words(query, &fields)
    }
}

use KeyTrigger as T;
use ModifierSpec as M;
use ShortcutAction as A;
use ShortcutBinding as B;
use ShortcutCategory as C;
use ShortcutScope as S;

/// Single source of truth for all Anakot keyboard shortcuts.
pub const SHORTCUTS: &[ShortcutDef] = &[
    // ---- Playback & Navigation ----
    ShortcutDef {
        id: "playback.toggle",
        keys_display: "Space",
        description: "Play / Pause preview",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::Space, M::ANY_SHIFT)],
        action: A::TogglePlayPause,
        keywords: &["play", "pause", "playback", "transport"],
    },
    ShortcutDef {
        id: "playback.toggle_reset",
        keys_display: "K",
        description: "Play / Pause & reset speed to 1x",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::Char("k"), M::NONE)],
        action: A::TogglePlayResetSpeed,
        keywords: &["play", "pause", "reset", "1x", "jkl"],
    },
    ShortcutDef {
        id: "playback.slow",
        keys_display: "J",
        description: "Slow playback (0.5x)",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::Char("j"), M::ANY_SHIFT)],
        action: A::PlaybackSlow,
        keywords: &["slow", "half", "speed", "jkl"],
    },
    ShortcutDef {
        id: "playback.fast",
        keys_display: "L",
        description: "Fast playback (2x)",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::Char("l"), M::ANY_SHIFT)],
        action: A::PlaybackFast,
        keywords: &["fast", "double", "speed", "jkl"],
    },
    ShortcutDef {
        id: "playback.normal",
        keys_display: "1",
        description: "Reset playback speed to 1x",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::Char("1"), M::NONE)],
        action: A::PlaybackNormalSpeed,
        keywords: &["speed", "normal", "1x"],
    },
    ShortcutDef {
        id: "playback.step_back",
        keys_display: "Left",
        description: "Step 1 frame back",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::ArrowLeft, M::ANY_SHIFT)],
        action: A::StepFrameBack,
        keywords: &["frame", "back", "previous", "nudge", "arrow"],
    },
    ShortcutDef {
        id: "playback.step_forward",
        keys_display: "Right",
        description: "Step 1 frame forward",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::ArrowRight, M::ANY_SHIFT)],
        action: A::StepFrameForward,
        keywords: &["frame", "forward", "next", "nudge", "arrow"],
    },
    ShortcutDef {
        id: "timeline.zoom_hint",
        keys_display: "Ctrl+Scroll",
        description: "Zoom timeline in / out",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::PointerHint, M::PRIMARY)],
        action: A::None,
        keywords: &["zoom", "wheel", "mouse", "scale"],
    },
    ShortcutDef {
        id: "timeline.pan_hint",
        keys_display: "Shift+Scroll",
        description: "Pan timeline horizontally",
        category: C::PlaybackNavigation,
        scope: S::Studio,
        bindings: &[B::new(T::PointerHint, M::SHIFT)],
        action: A::None,
        keywords: &["pan", "scroll", "wheel", "horizontal"],
    },
    // ---- Tools & Preview ----
    ShortcutDef {
        id: "tool.pointer",
        keys_display: "V",
        description: "Pointer (Select) tool",
        category: C::ToolsPreview,
        scope: S::Studio,
        bindings: &[B::new(T::Char("v"), M::ANY_SHIFT)],
        action: A::ToolPointer,
        keywords: &["select", "cursor", "move"],
    },
    ShortcutDef {
        id: "tool.cut",
        keys_display: "C",
        description: "Cut (Razor) tool",
        category: C::ToolsPreview,
        scope: S::Studio,
        bindings: &[B::new(T::Char("c"), M::ANY_SHIFT)],
        action: A::ToolCut,
        keywords: &["razor", "blade", "slice", "split"],
    },
    ShortcutDef {
        id: "tool.select_object",
        keys_display: "O",
        description: "Toggle Select Object region mode",
        category: C::ToolsPreview,
        scope: S::Studio,
        bindings: &[B::new(T::Char("o"), M::ANY_SHIFT)],
        action: A::ToggleSelectObject,
        keywords: &["object", "region", "stage", "preview"],
    },
    ShortcutDef {
        id: "tool.ruler",
        keys_display: "R",
        description: "Toggle Ruler & measure overlay",
        category: C::ToolsPreview,
        scope: S::Studio,
        bindings: &[B::new(T::Char("r"), M::ANY_SHIFT)],
        action: A::ToggleRuler,
        keywords: &["measure", "angle", "distance", "overlay"],
    },
    ShortcutDef {
        id: "preview.fullscreen",
        keys_display: "F",
        description: "Toggle Fullscreen preview",
        category: C::ToolsPreview,
        scope: S::Studio,
        bindings: &[B::new(T::Char("f"), M::ANY_SHIFT)],
        action: A::ToggleFullscreenPreview,
        keywords: &["fullscreen", "workspace", "stage", "expand"],
    },
    ShortcutDef {
        id: "timeline.snap",
        keys_display: "N",
        description: "Toggle magnetic snap",
        category: C::ToolsPreview,
        scope: S::Studio,
        bindings: &[B::new(T::Char("n"), M::ANY_SHIFT)],
        action: A::ToggleMagnetSnap,
        keywords: &["magnet", "snap", "align"],
    },
    // ---- Timeline & Editing ----
    ShortcutDef {
        id: "edit.split",
        keys_display: "S / Ctrl+K",
        description: "Split clip at playhead",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[
            B::new(T::Char("s"), M::ANY_SHIFT),
            B::new(T::Char("k"), M::PRIMARY),
        ],
        action: A::SplitAtPlayhead,
        keywords: &["split", "cut", "slice", "playhead"],
    },
    ShortcutDef {
        id: "edit.ripple_trim_start",
        keys_display: "Q",
        description: "Ripple trim clip start to playhead",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("q"), M::ANY_SHIFT)],
        action: A::RippleTrimStart,
        keywords: &["ripple", "trim", "start", "in"],
    },
    ShortcutDef {
        id: "edit.ripple_trim_end",
        keys_display: "W",
        description: "Ripple trim clip end to playhead",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("w"), M::ANY_SHIFT)],
        action: A::RippleTrimEnd,
        keywords: &["ripple", "trim", "end", "out"],
    },
    ShortcutDef {
        id: "edit.delete",
        keys_display: "Del / Backspace",
        description: "Delete selected clips",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[
            B::new(T::Delete, M::NONE),
            B::new(T::Backspace, M::NONE),
        ],
        action: A::DeleteSelected,
        keywords: &["remove", "erase", "clip"],
    },
    ShortcutDef {
        id: "edit.ripple_delete",
        keys_display: "Shift+Del",
        description: "Ripple delete selected clips",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[
            B::new(T::Delete, M::SHIFT),
            B::new(T::Backspace, M::SHIFT),
        ],
        action: A::RippleDeleteSelected,
        keywords: &["ripple", "delete", "gap", "close"],
    },
    ShortcutDef {
        id: "edit.duplicate",
        keys_display: "Ctrl+D",
        description: "Duplicate selected clip",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("d"), M::PRIMARY)],
        action: A::DuplicateSelected,
        keywords: &["clone", "copy", "duplicate"],
    },
    ShortcutDef {
        id: "edit.undo",
        keys_display: "Ctrl+Z",
        description: "Undo last edit",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("z"), M::PRIMARY)],
        action: A::Undo,
        keywords: &["undo", "history", "revert"],
    },
    ShortcutDef {
        id: "edit.redo",
        keys_display: "Ctrl+Y / Ctrl+Shift+Z",
        description: "Redo last undone edit",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[
            B::new(T::Char("y"), M::PRIMARY),
            B::new(T::Char("z"), M::PRIMARY_SHIFT),
        ],
        action: A::Redo,
        keywords: &["redo", "history", "restore"],
    },
    ShortcutDef {
        id: "edit.copy_props",
        keys_display: "Ctrl+Shift+C",
        description: "Copy selected clip modifiers & properties",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("c"), M::PRIMARY_SHIFT)],
        action: A::CopyClipProperties,
        keywords: &["copy", "modifiers", "effects", "properties"],
    },
    ShortcutDef {
        id: "edit.replace_props",
        keys_display: "Ctrl+Shift+V",
        description: "Replace selected clip properties",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("v"), M::PRIMARY_SHIFT)],
        action: A::ReplaceClipProperties,
        keywords: &["paste", "replace", "modifiers", "effects", "properties"],
    },
    ShortcutDef {
        id: "timeline.keyframes",
        keys_display: "Shift+K",
        description: "Toggle Keyframes lane",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("k"), M::SHIFT)],
        action: A::ToggleKeyframes,
        keywords: &["keyframes", "animation", "curve", "lane"],
    },
    ShortcutDef {
        id: "collision.overwrite",
        keys_display: "Alt+O",
        description: "Collision mode: Overwrite",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("o"), M::ALT)],
        action: A::CollisionOverwrite,
        keywords: &["collision", "overwrite", "drag"],
    },
    ShortcutDef {
        id: "collision.block",
        keys_display: "Alt+B",
        description: "Collision mode: Block",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("b"), M::ALT)],
        action: A::CollisionBlock,
        keywords: &["collision", "block", "prevent", "drag"],
    },
    ShortcutDef {
        id: "collision.new_track",
        keys_display: "Alt+N",
        description: "Collision mode: New Track",
        category: C::TimelineEditing,
        scope: S::Studio,
        bindings: &[B::new(T::Char("n"), M::ALT)],
        action: A::CollisionNewTrack,
        keywords: &["collision", "new track", "stack", "drag"],
    },
    // ---- Workspace & Modals ----
    ShortcutDef {
        id: "pane.inspector",
        keys_display: "Ctrl+1",
        description: "Toggle Inspector pane",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("1"), M::PRIMARY)],
        action: A::ToggleInspectorPane,
        keywords: &["panel", "left", "inspector", "media"],
    },
    ShortcutDef {
        id: "pane.timeline",
        keys_display: "Ctrl+2",
        description: "Toggle Timeline pane",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("2"), M::PRIMARY)],
        action: A::ToggleTimelinePane,
        keywords: &["panel", "bottom", "timeline", "tracks"],
    },
    ShortcutDef {
        id: "pane.ai",
        keys_display: "Ctrl+3",
        description: "Toggle AI Co-Editor pane",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("3"), M::PRIMARY)],
        action: A::ToggleAiPane,
        keywords: &["panel", "right", "ai", "chat", "co-editor"],
    },
    ShortcutDef {
        id: "modal.export",
        keys_display: "Ctrl+E",
        description: "Toggle Export modal",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("e"), M::PRIMARY)],
        action: A::ToggleExportModal,
        keywords: &["export", "render", "mp4", "video"],
    },
    ShortcutDef {
        id: "modal.settings",
        keys_display: "Ctrl+,",
        description: "Toggle Settings modal",
        category: C::WorkspaceModals,
        scope: S::Global,
        bindings: &[B::new(T::Char(","), M::PRIMARY)],
        action: A::ToggleSettingsModal,
        keywords: &["preferences", "settings", "config", "options"],
    },
    ShortcutDef {
        id: "settings.search",
        keys_display: "Ctrl+F",
        description: "Focus Settings search box",
        category: C::WorkspaceModals,
        scope: S::SettingsModal,
        bindings: &[B::new(T::Char("f"), M::PRIMARY)],
        action: A::FocusSettingsSearch,
        keywords: &["search", "find", "filter", "settings"],
    },
    ShortcutDef {
        id: "modal.shortcuts",
        keys_display: "?",
        description: "Toggle Keyboard Shortcuts panel",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("?"), M::ANY_SHIFT)],
        action: A::ToggleShortcutsModal,
        keywords: &["help", "keys", "shortcuts", "hotkeys", "bindings"],
    },
    ShortcutDef {
        id: "shortcuts.search",
        keys_display: "Ctrl+F",
        description: "Focus Shortcuts search box",
        category: C::WorkspaceModals,
        scope: S::ShortcutsModal,
        bindings: &[B::new(T::Char("f"), M::PRIMARY)],
        action: A::FocusShortcutsSearch,
        keywords: &["search", "find", "filter", "shortcuts"],
    },
    ShortcutDef {
        id: "project.new",
        keys_display: "Ctrl+N",
        description: "New project",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("n"), M::PRIMARY)],
        action: A::StudioNewProject,
        keywords: &["create", "new", "project"],
    },
    ShortcutDef {
        id: "project.open",
        keys_display: "Ctrl+O",
        description: "Open project folder",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("o"), M::PRIMARY)],
        action: A::StudioOpenProject,
        keywords: &["open", "browse", "folder", "project"],
    },
    ShortcutDef {
        id: "project.save",
        keys_display: "Ctrl+S",
        description: "Save project",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("s"), M::PRIMARY)],
        action: A::SaveProject,
        keywords: &["save", "write", "disk", "project"],
    },
    ShortcutDef {
        id: "project.save_as",
        keys_display: "Ctrl+Shift+S",
        description: "Save project as…",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("s"), M::PRIMARY_SHIFT)],
        action: A::SaveProjectAs,
        keywords: &["save as", "copy", "duplicate", "folder", "project"],
    },
    ShortcutDef {
        id: "app.quit",
        keys_display: "Ctrl+Q",
        description: "Quit Anakot Studio",
        category: C::WorkspaceModals,
        scope: S::Studio,
        bindings: &[B::new(T::Char("q"), M::PRIMARY)],
        action: A::QuitApp,
        keywords: &["exit", "close", "quit"],
    },
    ShortcutDef {
        id: "global.escape",
        keys_display: "Esc",
        description: "Close modal / menu / fullscreen",
        category: C::WorkspaceModals,
        scope: S::Global,
        bindings: &[B::new(T::Escape, M::ANY_SHIFT)],
        action: A::EscapeModal,
        keywords: &["cancel", "dismiss", "close", "escape"],
    },
    // ---- Projects Hub ----
    ShortcutDef {
        id: "hub.new_project",
        keys_display: "Ctrl+N",
        description: "New project",
        category: C::ProjectsHub,
        scope: S::Hub,
        bindings: &[B::new(T::Char("n"), M::PRIMARY)],
        action: A::HubNewProject,
        keywords: &["create", "new", "project", "hub"],
    },
    ShortcutDef {
        id: "hub.open_project",
        keys_display: "Ctrl+O",
        description: "Open project folder",
        category: C::ProjectsHub,
        scope: S::Hub,
        bindings: &[B::new(T::Char("o"), M::PRIMARY)],
        action: A::HubOpenProject,
        keywords: &["open", "browse", "folder", "project", "hub"],
    },
    ShortcutDef {
        id: "hub.search",
        keys_display: "Ctrl+F",
        description: "Search recent projects",
        category: C::ProjectsHub,
        scope: S::Hub,
        bindings: &[B::new(T::Char("f"), M::PRIMARY)],
        action: A::HubFocusSearch,
        keywords: &["search", "filter", "recent", "hub"],
    },
];

/// Return the first shortcut matching `key` and `mods` whose scope passes `scope_filter`.
pub fn match_binding(
    scope_filter: impl Fn(ShortcutScope) -> bool,
    key: &KeyAction,
    mods: Modifiers,
) -> Option<&'static ShortcutDef> {
    SHORTCUTS
        .iter()
        .find(|def| scope_filter(def.scope) && def.bindings.iter().any(|b| b.matches(key, mods)))
}

/// Filter `SHORTCUTS` by tokenized case-insensitive query.
pub fn search_shortcuts(query: &str) -> Vec<&'static ShortcutDef> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return SHORTCUTS.iter().collect();
    }
    SHORTCUTS
        .iter()
        .filter(|def| def.matches_query(trimmed))
        .collect()
}

/// Dispatch one key event while the Projects Hub is active.
pub fn dispatch_hub_shortcut(
    state: &mut EditorState,
    input: &mut InputState,
    key: &KeyAction,
    mods: Modifiers,
) -> bool {
    let modal = state.active_modal();
    let def = match_binding(
        |scope| match scope {
            ShortcutScope::SettingsModal => modal == ActiveModal::Settings,
            ShortcutScope::ShortcutsModal => modal == ActiveModal::Shortcuts,
            ShortcutScope::Hub => modal == ActiveModal::None,
            ShortcutScope::Global => {
                // In Hub, Ctrl+, only toggles Settings when closed (existing behavior).
                modal == ActiveModal::None
            }
            ShortcutScope::Studio => false,
        },
        key,
        mods,
    );
    // Always allow Escape even when a modal is open.
    if *key == KeyAction::Escape {
        state.hub.overflow_entry_id = None;
        state.hub.overflow_anchor = None;
        state.hub.renaming_entry_id = None;
        if modal == ActiveModal::Settings {
            state.handle_settings_escape();
        } else if modal == ActiveModal::Shortcuts {
            state.handle_shortcuts_escape();
        } else {
            state.close_modal();
        }
        return true;
    }

    let Some(def) = def else {
        return false;
    };
    execute_action(state, input, def.action);
    true
}

/// Dispatch one key event while Studio mode is active.
pub fn dispatch_studio_shortcut(
    state: &mut EditorState,
    input: &mut InputState,
    key: &KeyAction,
    mods: Modifiers,
) -> bool {
    let modal = state.active_modal();
    let def = match_binding(
        |scope| match scope {
            ShortcutScope::SettingsModal => modal == ActiveModal::Settings,
            ShortcutScope::ShortcutsModal => modal == ActiveModal::Shortcuts,
            ShortcutScope::Global | ShortcutScope::Studio => true,
            ShortcutScope::Hub => false,
        },
        key,
        mods,
    );
    let Some(def) = def else {
        if let Some(cmd_id) = crate::commands::match_command_shortcut(key, mods) {
            let ids: Vec<anakot_core::VectorNodeId> = if !state.scene_selection.node_ids.is_empty()
            {
                state.scene_selection.node_ids.clone()
            } else if let Some(vid) = state.primary_selected_clip().and_then(|c| c.vector) {
                vec![vid]
            } else {
                state.show_toast("Select a vector node first");
                return true;
            };
            let params = match cmd_id {
                "node.group" => serde_json::json!({ "nodeIds": ids }),
                "node.ungroup" | "shape.outline_stroke" | "shape.flatten" | "layout.enable" => {
                    serde_json::json!({ "nodeId": ids[0] })
                }
                _ => serde_json::json!({}),
            };
            if let Err(err) = state.execute_command(cmd_id, params) {
                state.show_toast(format!("{cmd_id}: {err}"));
            }
            return true;
        }
        return false;
    };
    execute_action(state, input, def.action);
    true
}

fn execute_action(state: &mut EditorState, input: &mut InputState, action: ShortcutAction) {
    match action {
        A::None => {}
        A::EscapeModal => {
            match state.active_modal() {
                ActiveModal::Settings => state.handle_settings_escape(),
                ActiveModal::Shortcuts => state.handle_shortcuts_escape(),
                ActiveModal::None => {}
                _ => state.close_modal(),
            }
            state.close_all_popovers();
            state.shape_flyout_open = false;
            if state.design_mode_active
                && matches!(
                    state.tool_controller.gesture,
                    crate::tools::pointer::GestureState::Idle
                )
                && !state.tool_controller.vector_edit.is_active()
            {
                state.design_mode_active = false;
                state.tool_controller.set_tool(crate::tools::ToolId::Move);
            }
            state.select_object_mode = false;
            if state.layout_cfg.fullscreen_preview {
                state.toggle_preview_workspace();
            }
        }
        A::TogglePlayPause => {
            state.is_playing = !state.is_playing;
        }
        A::TogglePlayResetSpeed => {
            let was_non_normal = (state.playback_speed - 1.0).abs() > 0.05;
            if was_non_normal {
                state.playback_speed = 1.0;
                state.show_toast("Playback speed reset to 1x");
            }
            state.is_playing = !state.is_playing;
        }
        A::PlaybackSlow => {
            state.playback_speed = 0.5;
            state.is_playing = true;
            state.show_toast("Playback: 0.5x (press 1 or K for 1x)");
        }
        A::PlaybackFast => {
            state.playback_speed = 2.0;
            state.is_playing = true;
            state.show_toast("Playback: 2x (press 1 or K for 1x)");
        }
        A::PlaybackNormalSpeed => {
            state.playback_speed = 1.0;
            state.show_toast("Playback speed: 1x");
        }
        A::StepFrameBack => {
            let frame = RationalTime::from_frames(1, state.manifest.fps).to_seconds();
            let next = (state.playhead_sec - frame).max(0.0);
            state.user_scrub_to(next);
        }
        A::StepFrameForward => {
            let frame = RationalTime::from_frames(1, state.manifest.fps).to_seconds();
            let next = (state.playhead_sec + frame).min(state.total_duration_sec());
            state.user_scrub_to(next);
        }
        A::ToolPointer => {
            state.active_tool = TimelineTool::Pointer;
            state.select_object_mode = false;
            state.show_ruler = false;
            state.ruler_measure = None;
        }
        A::ToolCut => {
            state.active_tool = TimelineTool::Cut;
            state.select_object_mode = false;
            state.show_ruler = false;
            state.ruler_measure = None;
        }
        A::ToggleSelectObject => {
            state.select_object_mode = !state.select_object_mode;
            if state.select_object_mode {
                state.active_tool = TimelineTool::Pointer;
                state.show_ruler = false;
                state.ruler_measure = None;
                state.show_toast("Select Object — drag a region over the preview");
            }
        }
        A::ToggleRuler => {
            state.show_ruler = !state.show_ruler;
            if !state.show_ruler {
                state.ruler_measure = None;
                state.show_toast("Ruler hidden");
            } else {
                state.select_object_mode = false;
                state.show_toast("Ruler ON (R) — drag on preview to measure px & angle");
            }
        }
        A::ToggleFullscreenPreview => {
            state.toggle_preview_workspace();
        }
        A::ToggleMagnetSnap => {
            state.magnet_snap = !state.magnet_snap;
        }
        A::SplitAtPlayhead => {
            state.split_at_current_playhead();
        }
        A::RippleTrimStart => {
            state.ripple_trim_selected(RippleTrimSide::Start);
        }
        A::RippleTrimEnd => {
            state.ripple_trim_selected(RippleTrimSide::End);
        }
        A::DeleteSelected => {
            state.delete_selected(false);
        }
        A::RippleDeleteSelected => {
            state.delete_selected(true);
        }
        A::DuplicateSelected => {
            state.duplicate_selected();
        }
        A::Undo => {
            state.undo();
        }
        A::Redo => {
            state.redo();
        }
        A::CopyClipProperties => {
            state.copy_selected_modifiers();
        }
        A::ReplaceClipProperties => {
            state.replace_selected_clip_properties();
        }
        A::ToggleKeyframes => {
            state.show_keyframes = !state.show_keyframes;
        }
        A::CollisionOverwrite => {
            state.collision_mode = CollisionMode::Overwrite;
            state.show_toast("Collision: Overwrite (Alt+O)");
        }
        A::CollisionBlock => {
            state.collision_mode = CollisionMode::Block;
            state.show_toast("Collision: Block (Alt+B)");
        }
        A::CollisionNewTrack => {
            state.collision_mode = CollisionMode::NewTrack;
            state.show_toast("Collision: New Track (Alt+N)");
        }
        A::ToggleInspectorPane => {
            state.toggle_inspector_pane();
        }
        A::ToggleTimelinePane => {
            state.toggle_timeline_pane();
        }
        A::ToggleAiPane => {
            state.toggle_ai_pane();
        }
        A::ToggleExportModal => {
            if state.active_modal() == ActiveModal::Export {
                state.close_modal();
            } else {
                state.open_modal(ActiveModal::Export);
            }
        }
        A::ToggleSettingsModal => {
            if state.active_modal() == ActiveModal::Settings {
                state.close_modal();
            } else {
                state.open_settings();
            }
        }
        A::FocusSettingsSearch => {
            state.settings_ui.pending_focus_field = Some("settings:search".to_string());
        }
        A::ToggleShortcutsModal => {
            if state.active_modal() == ActiveModal::Shortcuts {
                state.close_modal();
            } else {
                state.open_shortcuts_modal();
            }
        }
        A::FocusShortcutsSearch => {
            state.shortcuts_ui.pending_focus_search = true;
        }
        A::SaveProject => {
            state.save_project_now();
        }
        A::SaveProjectAs => {
            state.open_save_as_modal();
        }
        A::StudioNewProject => {
            state.request_new_project_studio();
        }
        A::StudioOpenProject => {
            state.request_open_project_studio();
        }
        A::QuitApp => {
            state.request_exit();
        }
        A::HubNewProject => {
            state.open_new_project_modal();
        }
        A::HubOpenProject => {
            state.open_file_dialog(crate::state::FileDialogTarget::OpenWelcomeProject);
        }
        A::HubFocusSearch => {
            input.focus("hub:search");
        }
    }
}

/// Interactive state for the searchable Keyboard Shortcuts modal.
#[derive(Debug, Clone)]
pub struct ShortcutsUiState {
    pub search_edit: TextEditState,
    pub scroll_y: f32,
    pub scrollbar_dragging: bool,
    pub scrollbar_drag_grab_y: f32,
    pub pending_focus_search: bool,
    last_search_text: String,
}

impl Default for ShortcutsUiState {
    fn default() -> Self {
        Self {
            search_edit: TextEditState::new("", false),
            scroll_y: 0.0,
            scrollbar_dragging: false,
            scrollbar_drag_grab_y: 0.0,
            pending_focus_search: false,
            last_search_text: String::new(),
        }
    }
}

impl ShortcutsUiState {
    pub fn on_open(&mut self) {
        self.scroll_y = 0.0;
        self.scrollbar_dragging = false;
        self.pending_focus_search = false;
    }

    pub fn clear_search(&mut self) {
        self.search_edit.set_text("");
        self.last_search_text.clear();
        self.scroll_y = 0.0;
    }
}

/// Render the searchable read-only Keyboard Shortcuts panel on `overlay`.
pub fn render_shortcuts_modal(
    state: &mut EditorState,
    win: UiRect,
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &mut InputState,
) {
    if state.active_modal() != ActiveModal::Shortcuts {
        return;
    }

    if state.shortcuts_ui.pending_focus_search {
        state.shortcuts_ui.pending_focus_search = false;
        input.focus("shortcuts:search");
    }

    // Intercept `Ctrl+F` inside Shortcuts even when another control is focused.
    if input.modifiers.primary()
        && input.keys_pressed.iter().any(|k| {
            matches!(k, KeyAction::Character(ch) if ch.eq_ignore_ascii_case("f"))
        })
    {
        input.keys_pressed.retain(|k| {
            !matches!(k, KeyAction::Character(ch) if ch.eq_ignore_ascii_case("f"))
        });
        input.focus("shortcuts:search");
    }

    let frame = draw_modal_frame(
        overlay,
        text,
        hits,
        input,
        "shortcuts",
        win,
        720.0,
        520.0,
        Icon::CodeBrackets,
        "Keyboard Shortcuts",
        58,
    );
    if frame.close_clicked || frame.backdrop_clicked {
        state.close_modal();
        return;
    }

    let body = frame.body;
    let content_x = body.x + 16.0;
    let content_w = (body.w - 32.0).max(200.0);
    let search_r = UiRect::new(content_x, body.y + 12.0, content_w, 32.0);
    let has_query = !state.shortcuts_ui.search_edit.text.is_empty();

    let search_res = draw_text_input_ex(
        overlay,
        text,
        hits,
        input,
        "shortcuts:search",
        search_r,
        &mut state.shortcuts_ui.search_edit,
        "Search shortcuts… (Ctrl+F)",
        false,
        false,
        false,
        false,
        state.time_sec,
        62,
    );
    if search_res.cancelled {
        if has_query {
            state.shortcuts_ui.clear_search();
        } else {
            input.blur();
            state.close_modal();
            return;
        }
    }
    if has_query {
        let clear_r = UiRect::new(search_r.x + search_r.w - 28.0, search_r.y + 4.0, 24.0, 24.0);
        if draw_icon_button(
            overlay,
            text,
            hits,
            input,
            "shortcuts:search_clear",
            clear_r,
            Icon::Close,
            ButtonTone::Subtle,
            64,
        )
        .clicked
        {
            state.shortcuts_ui.clear_search();
        }
    } else {
        draw_icon(
            overlay,
            text,
            Icon::Search,
            UiRect::new(search_r.x + search_r.w - 23.0, search_r.y + 9.0, 14.0, 14.0),
            theme::active_theme().text_muted,
        );
    }

    if state.shortcuts_ui.search_edit.text != state.shortcuts_ui.last_search_text {
        state.shortcuts_ui.last_search_text = state.shortcuts_ui.search_edit.text.clone();
        state.shortcuts_ui.scroll_y = 0.0;
    }

    let footer_h = 46.0;
    let footer_y = body.y + body.h - footer_h;
    let viewport = UiRect::new(
        content_x,
        search_r.y + search_r.h + 10.0,
        content_w,
        (footer_y - 8.0 - (search_r.y + search_r.h + 10.0)).max(60.0),
    );

    let query = state.shortcuts_ui.search_edit.text.clone();
    let matches = search_shortcuts(&query);
    let mut grouped: Vec<(ShortcutCategory, Vec<&'static ShortcutDef>)> = Vec::new();
    for cat in ShortcutCategory::ALL {
        let items: Vec<_> = matches.iter().copied().filter(|d| d.category == cat).collect();
        if !items.is_empty() {
            grouped.push((cat, items));
        }
    }

    let row_h = 30.0_f32;
    let mut total_h = 0.0_f32;
    if !grouped.is_empty() {
        for (gi, (_, items)) in grouped.iter().enumerate() {
            if gi > 0 {
                total_h += 10.0;
            }
            total_h += 24.0;
            total_h += items.len() as f32 * row_h;
        }
        total_h += 6.0;
    }

    let scroll_reserve = if total_h > viewport.h + 0.5 { 12.0 } else { 0.0 };
    let row_w = (viewport.w - scroll_reserve).max(120.0);
    let max_scroll = (total_h - viewport.h).max(0.0);
    state.shortcuts_ui.scroll_y = state.shortcuts_ui.scroll_y.clamp(0.0, max_scroll);
    let mut y = viewport.y - state.shortcuts_ui.scroll_y;

    let row_interactive = viewport.contains(input.mouse_pos[0], input.mouse_pos[1]);
    let mut row_input = input.clone();
    if !row_interactive {
        row_input.mouse_pressed = false;
        row_input.mouse_down = false;
    }

    overlay.push_clip(viewport);

    if grouped.is_empty() {
        let cy = viewport.y + viewport.h * 0.36;
        text.draw_label(
            overlay,
            UiRect::new(viewport.x, cy, viewport.w, 24.0),
            "No matching shortcuts",
            TextStyle::ui_bold(13.0, theme::active_theme().text_secondary)
                .with_align(TextAlign::Center),
        );
        let btn_w = 128.0;
        if draw_text_button(
            overlay,
            text,
            hits,
            &row_input,
            "shortcuts:search_empty_clear",
            UiRect::new(viewport.x + (viewport.w - btn_w) * 0.5, cy + 32.0, btn_w, 30.0),
            "Clear Search",
            Some(Icon::Close),
            ButtonTone::Filled,
            theme::active_theme().radius_control,
            64,
        )
        .clicked
        {
            state.shortcuts_ui.clear_search();
        }
    } else {
        let th = theme::active_theme();
        for (gi, (cat, items)) in grouped.iter().enumerate() {
            if gi > 0 {
                y += 10.0;
            }
            draw_settings_section_header(
                overlay,
                text,
                UiRect::new(viewport.x, y, row_w, 22.0),
                cat.label(),
            );
            y += 24.0;

            for (ri, def) in items.iter().enumerate() {
                let rr = UiRect::new(viewport.x, y, row_w, row_h);
                if rr.y + rr.h <= viewport.y || rr.y >= viewport.y + viewport.h {
                    y += row_h;
                    continue;
                }
                if ri % 2 == 1 {
                    overlay.push_rounded_rect(
                        rr,
                        theme::with_alpha(th.bg_elevated, 0.35),
                        4.0,
                        [0.0; 4],
                        0.0,
                    );
                }

                let key_style = TextStyle::mono(10.5, th.accent_hover);
                let (kw, _) = text.measure_line(def.keys_display, key_style);
                let pill_w = (kw + 16.0).clamp(42.0, 176.0);
                let pill_r = UiRect::new(rr.x + rr.w - pill_w - 6.0, rr.y + 4.0, pill_w, 22.0);
                overlay.push_rounded_rect(pill_r, th.bg_elevated, 5.0, th.border_subtle, 1.0);
                text.draw_label(
                    overlay,
                    pill_r,
                    def.keys_display,
                    key_style.with_align(TextAlign::Center),
                );

                let scope_tag = match def.scope {
                    ShortcutScope::SettingsModal | ShortcutScope::ShortcutsModal => {
                        Some(def.scope.label())
                    }
                    _ => None,
                };
                let mut desc_right = pill_r.x - 10.0;
                if let Some(tag) = scope_tag {
                    let st = TextStyle::ui(9.5, th.text_muted);
                    let (tw, _) = text.measure_line(tag, st);
                    let bw = tw + 12.0;
                    let br = UiRect::new(desc_right - bw, rr.y + 7.0, bw, 16.0);
                    overlay.push_rounded_rect(br, th.bg_input, 4.0, [0.0; 4], 0.0);
                    text.draw_label(overlay, br, tag, st.with_align(TextAlign::Center));
                    desc_right -= bw + 8.0;
                }

                text.draw_label(
                    overlay,
                    UiRect::new(rr.x + 8.0, rr.y, (desc_right - (rr.x + 8.0)).max(40.0), rr.h),
                    def.description,
                    TextStyle::ui(11.5, th.text_primary),
                );

                y += row_h;
            }
        }
    }

    overlay.pop_clip();

    if row_interactive {
        input.focused_field = row_input.focused_field;
    }

    let sb = draw_scrollbar(
        overlay,
        hits,
        input,
        "shortcuts:scrollbar",
        viewport,
        total_h,
        state.shortcuts_ui.scroll_y,
        state.shortcuts_ui.scrollbar_dragging,
        &mut state.shortcuts_ui.scrollbar_drag_grab_y,
        68,
    );
    state.shortcuts_ui.scroll_y = sb.scroll_y;
    state.shortcuts_ui.scrollbar_dragging = sb.dragging;

    // Footer bar.
    overlay.push_line(
        [content_x, footer_y],
        [content_x + content_w, footer_y],
        1.0,
        theme::active_theme().border_subtle,
    );
    let count_label = format!(
        "{} {}",
        matches.len(),
        if matches.len() == 1 {
            "shortcut"
        } else {
            "shortcuts"
        }
    );
    text.draw_label(
        overlay,
        UiRect::new(content_x, footer_y + 8.0, 180.0, 30.0),
        &count_label,
        TextStyle::ui(10.5, theme::active_theme().text_muted),
    );

    if draw_text_button(
        overlay,
        text,
        hits,
        input,
        "shortcuts:done",
        UiRect::new(content_x + content_w - 86.0, footer_y + 8.0, 86.0, 30.0),
        "Done",
        None,
        ButtonTone::Accent,
        theme::active_theme().radius_control,
        70,
    )
    .clicked
    {
        state.close_modal();
    }
}

#[cfg(test)]
mod command_shortcut_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn studio_command_shortcuts_build_node_params_for_group_and_flatten() {
        let mut state = EditorState::new_demo(false);
        let mut input = InputState::new();
        let ctrl_g = Modifiers {
            ctrl: true,
            shift: false,
            alt: false,
            meta: false,
        };
        let ctrl_shift_f = Modifiers {
            ctrl: true,
            shift: true,
            alt: false,
            meta: false,
        };

        // Empty selection shows guidance toast instead of InvalidParams error.
        assert!(dispatch_studio_shortcut(
            &mut state,
            &mut input,
            &KeyAction::Character("g".into()),
            ctrl_g
        ));
        assert!(state
            .toast
            .as_ref()
            .is_some_and(|(m, _)| m.contains("Select a vector node")));

        // Group two rects via Ctrl+G.
        let r1 = state
            .execute_command("node.create", json!({ "x": 0.0, "y": 0.0, "width": 40.0, "height": 40.0 }))
            .unwrap()
            .created_ids[0];
        let r2 = state
            .execute_command("node.create", json!({ "x": 50.0, "y": 0.0, "width": 40.0, "height": 40.0 }))
            .unwrap()
            .created_ids[0];
        state.scene_selection.node_ids = vec![r1, r2];
        assert!(dispatch_studio_shortcut(
            &mut state,
            &mut input,
            &KeyAction::Character("g".into()),
            ctrl_g
        ));
        assert_eq!(state.scene_selection.node_ids.len(), 1);
        let group_id = state.scene_selection.node_ids[0];
        assert!(matches!(
            state.manifest.scene.get(group_id).map(|n| &n.kind),
            Some(anakot_core::NodeKind::Group)
        ));

        // Flatten single rect via Ctrl+Shift+F.
        state.scene_selection.node_ids = vec![r1];
        assert!(dispatch_studio_shortcut(
            &mut state,
            &mut input,
            &KeyAction::Character("f".into()),
            ctrl_shift_f
        ));
        assert!(matches!(
            state.manifest.scene.get(r1).map(|n| &n.kind),
            Some(anakot_core::NodeKind::Vector { .. })
        ));
    }
}
