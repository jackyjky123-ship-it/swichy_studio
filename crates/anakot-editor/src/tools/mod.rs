//! Interactive stage tools, handles, snapping, pen/vector edit, and GPU overlay rendering.

pub mod handles;
pub mod overlay;
pub mod pen;
pub mod pointer;
pub mod snap;

pub use overlay::render_tool_overlay;
pub use pointer::{PointerPhase, StageModifiers, StagePointerEvent, ToolController, ToolEventOutcome};
pub use snap::SnapContext;

use crate::state::CursorKind;
use serde::{Deserialize, Serialize};

/// First-ship interactive stage tool identifiers (`ShapeBuilder` stays gated for Phase 8b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolId {
    #[default]
    Move,
    Hand,
    Frame,
    Rectangle,
    Ellipse,
    Polygon,
    Star,
    Line,
    Arrow,
    Pen,
    Pencil,
    Text,
    Paint,
    Eyedropper,
    /// Deferred Phase 8b tool (disabled unless explicitly flagged on).
    ShapeBuilder,
}

impl ToolId {
    /// All first-parity tools shipped in Phase 8 (zero dead controls).
    pub const FIRST_SHIP: [Self; 14] = [
        Self::Move,
        Self::Hand,
        Self::Frame,
        Self::Rectangle,
        Self::Ellipse,
        Self::Polygon,
        Self::Star,
        Self::Line,
        Self::Arrow,
        Self::Pen,
        Self::Pencil,
        Self::Text,
        Self::Paint,
        Self::Eyedropper,
    ];

    pub fn is_enabled(self, shape_builder_enabled: bool) -> bool {
        self != Self::ShapeBuilder || shape_builder_enabled
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Move => "Move",
            Self::Hand => "Hand",
            Self::Frame => "Frame",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Polygon => "Polygon",
            Self::Star => "Star",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
            Self::Pen => "Pen",
            Self::Pencil => "Pencil",
            Self::Text => "Text",
            Self::Paint => "Paint",
            Self::Eyedropper => "Eyedropper",
            Self::ShapeBuilder => "Shape Builder",
        }
    }

    pub fn shortcut_key(self) -> Option<&'static str> {
        match self {
            Self::Move => Some("V"),
            Self::Hand => Some("H"),
            Self::Frame => Some("F"),
            Self::Rectangle => Some("R"),
            Self::Ellipse => Some("O"),
            Self::Polygon => None,
            Self::Star => None,
            Self::Line => Some("L"),
            Self::Arrow => Some("Shift+L"),
            Self::Pen => Some("P"),
            Self::Pencil => Some("Shift+P"),
            Self::Text => Some("T"),
            Self::Paint => Some("B"),
            Self::Eyedropper => Some("I"),
            Self::ShapeBuilder => None,
        }
    }

    pub fn default_cursor(self) -> ToolCursor {
        match self {
            Self::Move => ToolCursor::Default,
            Self::Hand => ToolCursor::Grab,
            Self::Text => ToolCursor::Text,
            Self::Eyedropper => ToolCursor::Eyedropper,
            Self::ShapeBuilder => ToolCursor::Crosshair,
            Self::Frame
            | Self::Rectangle
            | Self::Ellipse
            | Self::Polygon
            | Self::Star
            | Self::Line
            | Self::Arrow
            | Self::Pen
            | Self::Pencil
            | Self::Paint => ToolCursor::Crosshair,
        }
    }
}

/// Extended cursor hints emitted by stage tools.
///
/// Maps onto existing `crate::state::CursorKind` until Wave 3B expands `CursorKind`
/// with `Grab`, `Grabbing`, `Crosshair`, `Text`, `NwseResize`, `NeswResize`, and `Eyedropper`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToolCursor {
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

impl ToolCursor {
    pub fn to_editor_cursor(self) -> CursorKind {
        match self {
            Self::Default => CursorKind::Default,
            Self::ColResize => CursorKind::ColResize,
            Self::RowResize => CursorKind::RowResize,
            Self::NwseResize => CursorKind::NwseResize,
            Self::NeswResize => CursorKind::NeswResize,
            Self::Move => CursorKind::Move,
            Self::Grab => CursorKind::Grab,
            Self::Grabbing => CursorKind::Grabbing,
            Self::Crosshair => CursorKind::Crosshair,
            Self::Text => CursorKind::Text,
            Self::Eyedropper => CursorKind::Eyedropper,
        }
    }
}
