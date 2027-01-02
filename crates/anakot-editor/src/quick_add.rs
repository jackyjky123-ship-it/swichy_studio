//! Quick-add track header action pipeline:
//! - Track-kind button visibility rules (Video = 4 icons, Caption = Text only, Audio = none)
//! - Pure placement resolution (prefer clicked track, elevate Shape/Image above active base visual,
//!   never cross track families, refuse locked tracks, warn on hidden tracks, create overflow tracks)
//! - Selection-first Effect eligibility validation (never creates fake Effect Layer clips)
//! - Unified Text, Shape, Effect, and Image quick-add executors with single undo commits.

use crate::state::{EditorState, FileDialogTarget, InspectorClipTab, MediaBinItem};
use anakot_core::{
    channel_of_track, infer_strip_type, prepare_track_add, BackgroundStripData, Clip,
    MediaMetadata, PreparedTrackAdd, ProjectManifest, ShapeStripData, StripType, TextAlign,
    TextOutline, TextShadow, TextStripData, TextValign, Track, TrackAddAction, TrackAddError,
    TrackKind,
};
use anakot_media::import_media_files;
use std::collections::HashSet;
use std::path::Path;

/// Standard default duration (seconds) for quick-added Text, Shape, Paint, and Image layers.
#[allow(dead_code)]
pub const DEFAULT_QUICK_ADD_DURATION_SEC: f64 = 5.0;

const OVERLAP_EPSILON: f64 = 1e-6;

/// Quick-add action buttons metadata (retained for unit tests).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickAddKind {
    Text,
    Shape,
    Paint,
    Background,
}

#[cfg(test)]
impl QuickAddKind {
    /// Visible quick-add buttons for a track row by [`TrackKind`]:
    /// - Video rows: Text, Shape, Paint, Background
    /// - Caption rows: Text only
    /// - Audio / Comment rows: none
    pub const fn track_header_buttons(kind: TrackKind) -> &'static [Self] {
        match kind {
            TrackKind::Video => &[Self::Text, Self::Shape, Self::Paint, Self::Background],
            TrackKind::Caption => &[Self::Text],
            TrackKind::Audio | TrackKind::Comment => &[],
        }
    }
}

fn format_track_add_error(err: &TrackAddError, action: TrackAddAction) -> String {
    match err {
        TrackAddError::TrackNotFound(_) => "Target track no longer exists".to_string(),
        TrackAddError::TrackLocked { track_name, .. } => {
            format!("Track {track_name} is locked — unlock to add {}", action.label())
        }
        TrackAddError::IncompatibleTrackKind { track_name, .. } => {
            format!("Cannot add {} to track {track_name}", action.label())
        }
        TrackAddError::PositionOccupied { track_name, .. } => format!(
            "{track_name} is occupied at playhead — move playhead to an empty slot or pick another track"
        ),
        TrackAddError::InsufficientSpace { track_name, .. } => {
            format!("Not enough free space on {track_name} to add {}", action.label())
        }
    }
}

fn format_track_add_toast(prep: &PreparedTrackAdd, label: &str) -> String {
    let mut msg = format!("Added {label} to {}", prep.track_name);
    if prep.track_hidden {
        msg.push_str(" (warning: track is hidden)");
    }
    msg
}

/// Layer type that creates a new clip via shared quick-add placement rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementLayerKind {
    Text,
    Shape,
    Image,
}

impl PlacementLayerKind {
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Shape => "Shape",
            Self::Image => "Image",
        }
    }

    pub const fn default_layer_name(self) -> &'static str {
        match self {
            Self::Text => "Text Layer",
            Self::Shape => "Shape Layer",
            Self::Image => "Image Layer",
        }
    }

    pub const fn requires_above_base_visual(self) -> bool {
        matches!(self, Self::Shape | Self::Image)
    }

    pub const fn supports_track_kind(self, kind: TrackKind) -> bool {
        match self {
            Self::Text => matches!(kind, TrackKind::Video | TrackKind::Caption),
            Self::Shape | Self::Image => matches!(kind, TrackKind::Video),
        }
    }
}

/// Reason a quick-added clip moved away from the clicked track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementMoveReason {
    Occupied,
    BelowBaseVisual,
    OccupiedAndBelowBaseVisual,
}

/// Pure result of resolving placement for a new quick-added clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementDecision {
    pub dest_track_id: String,
    pub dest_track_name: String,
    pub dest_track_kind: TrackKind,
    pub dest_is_hidden: bool,
    pub created_overflow_track: bool,
    pub clicked_track_name: String,
    pub moved_reason: Option<PlacementMoveReason>,
}

impl PlacementDecision {
    /// Format a clear user-facing toast message naming the actual destination
    /// when moved and warning whenever the destination track is hidden.
    pub fn format_toast(&self, layer_label: &str) -> String {
        let mut msg = format!("Added {layer_label} to {}", self.dest_track_name);
        if let Some(reason) = self.moved_reason {
            match reason {
                PlacementMoveReason::Occupied
                | PlacementMoveReason::OccupiedAndBelowBaseVisual => {
                    msg.push_str(&format!("; {} was occupied", self.clicked_track_name));
                }
                PlacementMoveReason::BelowBaseVisual => {
                    msg.push_str(&format!(
                        "; {} was below active visual",
                        self.clicked_track_name
                    ));
                }
            }
        }
        if self.dest_is_hidden {
            msg.push_str(" (warning: track is hidden)");
        }
        msg
    }
}

/// Refusal reasons when quick-add placement cannot proceed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacementError {
    TrackNotFound(String),
    TrackLocked {
        track_id: String,
        track_name: String,
    },
    IncompatibleTrackKind {
        track_name: String,
        track_kind: TrackKind,
        layer_kind: PlacementLayerKind,
    },
}

impl PlacementError {
    pub fn format_toast(&self, layer_kind: PlacementLayerKind) -> String {
        match self {
            Self::TrackNotFound(_) => "Target track no longer exists".to_string(),
            Self::TrackLocked { track_name, .. } => format!(
                "Track {track_name} is locked — unlock to add {}",
                layer_kind.short_label()
            ),
            Self::IncompatibleTrackKind { track_name, .. } => format!(
                "Cannot add {} to track {track_name}",
                layer_kind.short_label()
            ),
        }
    }
}

/// Refusal reasons for the selection-first Effect quick-add button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectIneligibleReason {
    TrackNotFound,
    TrackLocked {
        track_name: String,
    },
    UnsupportedTrackKind {
        track_name: String,
    },
    NoSelection {
        track_name: String,
    },
    SelectionOnDifferentTrack {
        clicked_track_name: String,
        selected_track_name: String,
    },
    ClipLocked {
        clip_name: String,
    },
    UnsupportedClipType {
        clip_name: String,
        strip_type: StripType,
    },
}

impl EffectIneligibleReason {
    pub fn format_toast(&self) -> String {
        match self {
            Self::TrackNotFound => "Target track no longer exists".to_string(),
            Self::TrackLocked { track_name } => {
                format!("Track {track_name} is locked — unlock to add effects")
            }
            Self::UnsupportedTrackKind { track_name } => {
                format!("Effects only apply to Video tracks (not {track_name})")
            }
            Self::NoSelection { track_name } => {
                format!("Select a video, image, or motion clip on {track_name} first")
            }
            Self::SelectionOnDifferentTrack {
                clicked_track_name,
                selected_track_name,
            } => format!(
                "Selected clip is on {selected_track_name} — select a clip on {clicked_track_name} to add an effect"
            ),
            Self::ClipLocked { clip_name } => {
                format!("\"{clip_name}\" is locked — unlock to add effects")
            }
            Self::UnsupportedClipType {
                clip_name,
                strip_type,
            } => match strip_type {
                StripType::Text => {
                    format!("Effects cannot be added to Text layer \"{clip_name}\"")
                }
                StripType::Shape => {
                    format!("Effects cannot be added to Shape layer \"{clip_name}\"")
                }
                StripType::Sound => {
                    format!("Effects cannot be added to Audio clip \"{clip_name}\"")
                }
                _ => format!(
                    "Effects only apply to video, image, or motion layers (not \"{clip_name}\")"
                ),
            },
        }
    }
}

/// Returns `true` if any clip on `track_id` overlaps `[start, end)`.
pub fn track_is_occupied(manifest: &ProjectManifest, track_id: &str, start: f64, end: f64) -> bool {
    manifest.clips.iter().any(|clip| {
        clip.track_id == track_id
            && start < clip.timeline_end() - OVERLAP_EPSILON
            && end > clip.timeline_start + OVERLAP_EPSILON
    })
}

/// Effective [`StripType`] for a clip, respecting explicit `strip_type` or falling back to inference.
pub fn effective_strip_type(clip: &Clip) -> StripType {
    clip.strip_type.unwrap_or_else(|| infer_strip_type(clip))
}

/// Returns `true` when `clip` is a renderable base visual (Movie, Image, or Motion)
/// on a Video track — i.e., NOT Text, Shape, Audio, or Effect.
pub fn is_renderable_base_visual(clip: &Clip) -> bool {
    if clip.kind != TrackKind::Video || clip.text.is_some() || clip.shape.is_some() {
        return false;
    }
    matches!(
        effective_strip_type(clip),
        StripType::Movie | StripType::Image | StripType::Motion
    )
}

/// Highest channel among active (visible, unmuted) base visuals overlapping `[start, end)`.
pub fn highest_active_base_visual_channel(
    manifest: &ProjectManifest,
    start: f64,
    end: f64,
) -> Option<i32> {
    let mut max_ch: Option<i32> = None;
    for clip in &manifest.clips {
        if clip.muted == Some(true) || !is_renderable_base_visual(clip) {
            continue;
        }
        if !(start < clip.timeline_end() - OVERLAP_EPSILON
            && end > clip.timeline_start + OVERLAP_EPSILON)
        {
            continue;
        }
        let Some(track) = manifest.tracks.iter().find(|t| t.id == clip.track_id) else {
            continue;
        };
        if track.hidden || track.muted {
            continue;
        }
        let ch = channel_of_track(track, &manifest.tracks);
        max_ch = Some(max_ch.map_or(ch, |cur| cur.max(ch)));
    }
    max_ch
}

/// Check whether clicking the Effect quick-add button on `clicked_track_id` is eligible.
///
/// Selection-first contract:
/// - Clicked track must exist, be unlocked, and be a Video track.
/// - Primary selected clip must exist, be on `clicked_track_id`, be unlocked, and be a
///   renderable Video / Image / Motion layer (not Text, not Shape, not Audio, not Effect).
pub fn check_effect_eligibility(
    manifest: &ProjectManifest,
    selected_clip_ids: &[String],
    clicked_track_id: &str,
) -> Result<String, EffectIneligibleReason> {
    let Some(track) = manifest.tracks.iter().find(|t| t.id == clicked_track_id) else {
        return Err(EffectIneligibleReason::TrackNotFound);
    };
    if track.locked {
        return Err(EffectIneligibleReason::TrackLocked {
            track_name: track.name.clone(),
        });
    }
    if track.kind != TrackKind::Video {
        return Err(EffectIneligibleReason::UnsupportedTrackKind {
            track_name: track.name.clone(),
        });
    }

    let Some(clip) = selected_clip_ids
        .first()
        .and_then(|id| manifest.clips.iter().find(|c| &c.id == id))
    else {
        return Err(EffectIneligibleReason::NoSelection {
            track_name: track.name.clone(),
        });
    };

    if clip.track_id != clicked_track_id {
        let selected_track_name = manifest
            .tracks
            .iter()
            .find(|t| t.id == clip.track_id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| clip.track_id.clone());
        return Err(EffectIneligibleReason::SelectionOnDifferentTrack {
            clicked_track_name: track.name.clone(),
            selected_track_name,
        });
    }

    if clip.locked == Some(true) {
        return Err(EffectIneligibleReason::ClipLocked {
            clip_name: clip.name.clone(),
        });
    }

    if !is_renderable_base_visual(clip) {
        return Err(EffectIneligibleReason::UnsupportedClipType {
            clip_name: clip.name.clone(),
            strip_type: effective_strip_type(clip),
        });
    }

    Ok(clip.id.clone())
}

/// Validate that a clicked track can start a quick-add action (e.g., before opening
/// the Image file chooser) without mutating the manifest.
pub fn validate_clicked_track(
    manifest: &ProjectManifest,
    clicked_track_id: &str,
    layer_kind: PlacementLayerKind,
) -> Result<Track, PlacementError> {
    let Some(track) = manifest
        .tracks
        .iter()
        .find(|t| t.id == clicked_track_id)
        .cloned()
    else {
        return Err(PlacementError::TrackNotFound(clicked_track_id.to_string()));
    };
    if track.locked {
        return Err(PlacementError::TrackLocked {
            track_id: track.id,
            track_name: track.name,
        });
    }
    if !layer_kind.supports_track_kind(track.kind) {
        return Err(PlacementError::IncompatibleTrackKind {
            track_name: track.name,
            track_kind: track.kind,
            layer_kind,
        });
    }
    Ok(track)
}

/// Resolve destination track for a new clip at `[start, start + duration)` using the
/// shared quick-add placement contract, creating a same-family overflow track only when
/// no free compatible track is available.
///
/// Rules:
/// 1. Refuses locked or incompatible tracks immediately with zero mutation.
/// 2. Prefers the clicked track when unoccupied (and, for Shape/Image, not below an active base visual).
/// 3. For Shape and Image: if clicked lane is occupied OR sits below an active base visual at
///    `[start, start + duration)`, chooses the nearest free unlocked Video track strictly ABOVE
///    the highest active base visual, or creates a new overflow Video track above all tracks.
/// 4. Never crosses track families (Video stays Video; Caption stays Caption).
pub fn resolve_and_prepare_placement(
    manifest: &mut ProjectManifest,
    clicked_track_id: &str,
    start: f64,
    duration: f64,
    layer_kind: PlacementLayerKind,
) -> Result<PlacementDecision, PlacementError> {
    let clicked = validate_clicked_track(manifest, clicked_track_id, layer_kind)?;
    let start = start.max(0.0);
    let end = start + duration.max(0.05);

    let clicked_occupied = track_is_occupied(manifest, &clicked.id, start, end);
    let clicked_ch = channel_of_track(&clicked, &manifest.tracks);
    let highest_base_ch = if layer_kind.requires_above_base_visual() {
        highest_active_base_visual_channel(manifest, start, end)
    } else {
        None
    };
    let clicked_below_base = highest_base_ch.is_some_and(|base_ch| clicked_ch < base_ch);

    if !clicked_occupied && !clicked_below_base {
        return Ok(PlacementDecision {
            dest_track_id: clicked.id,
            dest_track_name: clicked.name.clone(),
            dest_track_kind: clicked.kind,
            dest_is_hidden: clicked.hidden,
            created_overflow_track: false,
            clicked_track_name: clicked.name,
            moved_reason: None,
        });
    }

    let moved_reason = match (clicked_occupied, clicked_below_base) {
        (true, true) => Some(PlacementMoveReason::OccupiedAndBelowBaseVisual),
        (true, false) => Some(PlacementMoveReason::Occupied),
        (false, true) => Some(PlacementMoveReason::BelowBaseVisual),
        (false, false) => None,
    };

    // Candidate search: strictly SAME track family (`t.kind == clicked.kind`), unlocked, unoccupied.
    // For Shape/Image with an active base visual, candidate channel MUST be strictly ABOVE `base_ch`.
    let mut candidates: Vec<(bool, i32, bool, i32, Track)> = manifest
        .tracks
        .iter()
        .filter(|t| {
            t.id != clicked.id
                && !t.locked
                && t.kind == clicked.kind
                && !track_is_occupied(manifest, &t.id, start, end)
        })
        .filter_map(|t| {
            let ch = channel_of_track(t, &manifest.tracks);
            if let Some(base_ch) = highest_base_ch {
                if ch <= base_ch {
                    return None;
                }
            }
            let dist = (ch - clicked_ch).abs();
            // Prefer visible tracks, then closest distance, then tracks above clicked, then lowest channel.
            let below_clicked = ch <= clicked_ch;
            Some((t.hidden, dist, below_clicked, ch, t.clone()))
        })
        .collect();

    candidates.sort_by_key(|(hidden, dist, below_clicked, ch, _)| {
        (*hidden, *dist, *below_clicked, *ch)
    });

    if let Some((_, _, _, _, dest)) = candidates.into_iter().next() {
        return Ok(PlacementDecision {
            dest_track_id: dest.id,
            dest_track_name: dest.name,
            dest_track_kind: dest.kind,
            dest_is_hidden: dest.hidden,
            created_overflow_track: false,
            clicked_track_name: clicked.name,
            moved_reason,
        });
    }

    // No free compatible track exists — allocate a fresh overflow track of the same family at the top.
    let overflow = create_overflow_track(manifest, clicked.kind);
    Ok(PlacementDecision {
        dest_track_id: overflow.id,
        dest_track_name: overflow.name,
        dest_track_kind: overflow.kind,
        dest_is_hidden: overflow.hidden,
        created_overflow_track: true,
        clicked_track_name: clicked.name,
        moved_reason,
    })
}

fn create_overflow_track(manifest: &mut ProjectManifest, kind: TrackKind) -> Track {
    let prefix = match kind {
        TrackKind::Video => "V",
        TrackKind::Audio => "A",
        TrackKind::Caption => "T",
        TrackKind::Comment => "C",
    };
    let existing_ids: HashSet<String> = manifest.tracks.iter().map(|t| t.id.clone()).collect();
    let existing_names: HashSet<String> = manifest.tracks.iter().map(|t| t.name.clone()).collect();
    let mut idx = manifest.tracks.iter().filter(|t| t.kind == kind).count() + 1;
    let (track_id, track_name) = loop {
        let cand_id = format!("track-{}-{idx}", prefix.to_ascii_lowercase());
        let cand_name = format!("{prefix}{idx}");
        if !existing_ids.contains(&cand_id) && !existing_names.contains(&cand_name) {
            break (cand_id, cand_name);
        }
        idx += 1;
    };
    let order = if kind == TrackKind::Audio {
        manifest.tracks.iter().map(|t| t.order).max().unwrap_or(0) + 1
    } else {
        manifest.tracks.iter().map(|t| t.order).min().unwrap_or(0) - 1
    };
    let max_channel = manifest
        .tracks
        .iter()
        .map(|t| channel_of_track(t, &manifest.tracks))
        .max()
        .unwrap_or(0);
    let channel = if kind == TrackKind::Audio {
        None
    } else {
        Some(max_channel + 1)
    };
    let track = Track {
        id: track_id,
        kind,
        name: track_name,
        muted: false,
        hidden: false,
        locked: false,
        order,
        channel,
    };
    manifest.tracks.push(track.clone());
    track
}

// ---------------------------------------------------------------------------
// State Action Executors
// ---------------------------------------------------------------------------

/// Default styling for newly created quick-add Text layers.
pub fn default_quick_add_text_data() -> TextStripData {
    TextStripData {
        text: "New Text Layer".to_string(),
        size: 56.0,
        color: "#ffffff".to_string(),
        align: TextAlign::Center,
        valign: Some(TextValign::Middle),
        wrap_width: None,
        outline: Some(TextOutline {
            width: 2.0,
            color: "#11111b".to_string(),
        }),
        shadow: Some(TextShadow {
            dx: 0.0,
            dy: 3.0,
            blur: 8.0,
            color: "#000000".to_string(),
        }),
        font_family: Some("Sans-Serif".to_string()),
        bold: Some(true),
        italic: Some(false),
        box_enabled: Some(false),
        box_color: None,
        box_margin: None,
        ..TextStripData::default()
    }
}

/// Default styling for newly created quick-add Text layers driven by user preferences.
/// Caption tracks auto-enable `box_enabled` with `caption_background_color`; Video text
/// tracks pre-seed `box_color` while keeping `box_enabled = false`.
pub fn quick_add_text_data_for_state(state: &EditorState, track_kind: TrackKind) -> TextStripData {
    TextStripData {
        text: "New Text Layer".to_string(),
        size: state.caption_font_size() as f64,
        color: "#ffffff".to_string(),
        align: TextAlign::Center,
        valign: Some(TextValign::Middle),
        wrap_width: None,
        outline: Some(TextOutline {
            width: 2.0,
            color: "#11111b".to_string(),
        }),
        shadow: Some(TextShadow {
            dx: 0.0,
            dy: 3.0,
            blur: 8.0,
            color: "#000000".to_string(),
        }),
        font_family: Some(state.default_text_font_family().to_string()),
        bold: Some(true),
        italic: Some(false),
        box_enabled: Some(track_kind == TrackKind::Caption),
        box_color: Some(state.caption_background_color_hex()),
        box_margin: None,
        ..TextStripData::default()
    }
}

/// Quick-add a new frame-grid-snapped Text clip on `track_id` at the current playhead.
/// Uses strict Shrimply insertion rules: rejects occupied/locked tracks, clamps to next clip,
/// creates exactly 1 undo entry on success.
pub fn add_text_layer(state: &mut EditorState, track_id: &str) -> Option<String> {
    state.flush_pending_text_draft();
    let default_dur = state.default_visual_duration_sec();
    let mut next = state.manifest.clone();
    let prep = match prepare_track_add(
        &next,
        track_id,
        state.playhead_sec,
        default_dur,
        TrackAddAction::Text,
    ) {
        Ok(p) => p,
        Err(err) => {
            state.show_toast(format_track_add_error(&err, TrackAddAction::Text));
            return None;
        }
    };

    let id = format!("clip-txt-{}", uuid::Uuid::new_v4().simple());
    let mut clip = Clip::new(
        id.clone(),
        prep.track_id.clone(),
        prep.track_kind,
        PlacementLayerKind::Text.default_layer_name(),
        prep.start,
        prep.duration,
    );
    clip.strip_type = Some(StripType::Text);
    clip.text = Some(quick_add_text_data_for_state(state, prep.track_kind));
    clip.intro_transition = None;
    clip.outro_transition = None;
    clip.fade_in = None;
    clip.fade_out = None;
    clip.transitions = None;
    next.clips.push(clip);

    state.commit_manifest(next);
    state.select_single_clip(Some(id.clone()));
    state.clip_tab = InspectorClipTab::Text;
    state.reset_text_panel_defaults();
    state.pending_text_focus_clip_id = Some(id.clone());
    state.show_toast(format_track_add_toast(
        &prep,
        PlacementLayerKind::Text.default_layer_name(),
    ));
    Some(id)
}

/// Quick-add a new frame-grid-snapped Shape clip (`StripType::Shape`) on a Video row
/// at the current playhead using strict Shrimply insertion rules.
pub fn add_shape_layer(state: &mut EditorState, track_id: &str) -> Option<String> {
    state.flush_pending_text_draft();
    let default_dur = state.default_visual_duration_sec();
    let mut next = state.manifest.clone();
    let prep = match prepare_track_add(
        &next,
        track_id,
        state.playhead_sec,
        default_dur,
        TrackAddAction::Shape,
    ) {
        Ok(p) => p,
        Err(err) => {
            state.show_toast(format_track_add_error(&err, TrackAddAction::Shape));
            return None;
        }
    };

    let id = format!("clip-shp-{}", uuid::Uuid::new_v4().simple());
    let mut clip = Clip::new(
        id.clone(),
        prep.track_id.clone(),
        TrackKind::Video,
        PlacementLayerKind::Shape.default_layer_name(),
        prep.start,
        prep.duration,
    );
    clip.strip_type = Some(StripType::Shape);
    clip.shape = Some(ShapeStripData::default_for_canvas(
        state.manifest.width,
        state.manifest.height,
    ));
    clip.intro_transition = None;
    clip.outro_transition = None;
    clip.fade_in = None;
    clip.fade_out = None;
    clip.transitions = None;
    next.clips.push(clip);

    state.commit_manifest(next);
    state.select_single_clip(Some(id.clone()));
    state.clip_tab = InspectorClipTab::Effect;
    state.reset_shape_panel_defaults();
    state.show_toast(format_track_add_toast(
        &prep,
        PlacementLayerKind::Shape.default_layer_name(),
    ));
    Some(id)
}

/// Quick-add a new frame-grid-snapped Paint clip (`StripType::Paint`) on a Video row
/// at the current playhead using strict Shrimply insertion rules.
pub fn add_paint_layer(state: &mut EditorState, track_id: &str) -> Option<String> {
    state.flush_pending_text_draft();
    let default_dur = state.default_visual_duration_sec();
    let mut next = state.manifest.clone();
    let prep = match prepare_track_add(
        &next,
        track_id,
        state.playhead_sec,
        default_dur,
        TrackAddAction::Paint,
    ) {
        Ok(p) => p,
        Err(err) => {
            state.show_toast(format_track_add_error(&err, TrackAddAction::Paint));
            return None;
        }
    };

    let id = format!("clip-pnt-{}", uuid::Uuid::new_v4().simple());
    let mut clip = Clip::new(
        id.clone(),
        prep.track_id.clone(),
        TrackKind::Video,
        "Paint Layer",
        prep.start,
        prep.duration,
    );
    clip.strip_type = Some(StripType::Paint);
    clip.paint = Some(anakot_core::PaintStripData::default());
    clip.intro_transition = None;
    clip.outro_transition = None;
    clip.fade_in = None;
    clip.fade_out = None;
    clip.transitions = None;
    next.clips.push(clip);

    state.commit_manifest(next);
    state.select_single_clip(Some(id.clone()));
    state.clip_tab = InspectorClipTab::Effect;
    state.inspector_scroll_y = 0.0;
    state.pending_inspector_scroll_top = true;
    state.show_toast(format_track_add_toast(&prep, "Paint Layer"));
    Some(id)
}

/// Quick-add a new frame-grid-snapped procedural Background clip (`StripType::Background`)
/// on a Video row at the current playhead using strict Shrimply insertion rules.
#[allow(dead_code)]
pub fn add_background_layer(state: &mut EditorState, track_id: &str) -> Option<String> {
    state.flush_pending_text_draft();
    let default_dur = state.default_visual_duration_sec();
    let mut next = state.manifest.clone();
    let prep = match prepare_track_add(
        &next,
        track_id,
        state.playhead_sec,
        default_dur,
        TrackAddAction::Background,
    ) {
        Ok(p) => p,
        Err(err) => {
            state.show_toast(format_track_add_error(&err, TrackAddAction::Background));
            return None;
        }
    };

    let id = format!("clip-bg-{}", uuid::Uuid::new_v4().simple());
    let mut clip = Clip::new(
        id.clone(),
        prep.track_id.clone(),
        TrackKind::Video,
        "Background",
        prep.start,
        prep.duration,
    );
    clip.strip_type = Some(StripType::Background);
    clip.background = Some(BackgroundStripData::default());
    clip.intro_transition = None;
    clip.outro_transition = None;
    clip.fade_in = None;
    clip.fade_out = None;
    clip.transitions = None;
    next.clips.push(clip);

    state.commit_manifest(next);
    state.select_single_clip(Some(id.clone()));
    state.clip_tab = InspectorClipTab::Effect;
    state.inspector_scroll_y = 0.0;
    state.pending_inspector_scroll_top = true;
    state.show_toast(format_track_add_toast(&prep, "Background"));
    Some(id)
}

/// Trigger the selection-first Effect quick-add action on `track_id`.
/// Never creates a fake Effect Layer clip; opens the searchable effect chooser only
/// when the primary selected clip is on `track_id` and is a renderable video/image/motion layer.
pub fn trigger_effect_quick_add(state: &mut EditorState, track_id: &str) -> bool {
    match check_effect_eligibility(&state.manifest, &state.selected_clip_ids, track_id) {
        Ok(_clip_id) => {
            state.open_effect_chooser_for_selected();
            true
        }
        Err(reason) => {
            state.show_toast(reason.format_toast());
            false
        }
    }
}

/// Begin the Image quick-add flow on `track_id`: validates track lock/family first,
/// captures BOTH `track_id` and `playhead_sec` at click time, and opens the native image picker.
#[allow(dead_code)]
pub fn begin_image_layer_dialog(state: &mut EditorState, track_id: &str) -> bool {
    match validate_clicked_track(&state.manifest, track_id, PlacementLayerKind::Image) {
        Ok(_) => {
            state.open_file_dialog(FileDialogTarget::AddImageLayer {
                track_id: track_id.to_string(),
                playhead_sec: state.playhead_sec.max(0.0),
            });
            true
        }
        Err(err) => {
            state.show_toast(err.format_toast(PlacementLayerKind::Image));
            false
        }
    }
}

/// Complete an imported Image layer using the `track_id` and `playhead_sec` captured when
/// the Image button was clicked. Revalidates lock & occupancy, applies shared placement rules,
/// adds the asset to the media bin once, selects the new layer, and opens the Visual tab at top.
pub fn complete_image_layer_import(
    state: &mut EditorState,
    track_id: &str,
    playhead_sec: f64,
    meta: MediaMetadata,
) -> Option<String> {
    state.flush_pending_text_draft();
    let default_dur = state.default_visual_duration_sec();
    let mut next = state.manifest.clone();
    let start = playhead_sec.max(0.0);
    let decision = match resolve_and_prepare_placement(
        &mut next,
        track_id,
        start,
        default_dur,
        PlacementLayerKind::Image,
    ) {
        Ok(d) => d,
        Err(err) => {
            state.show_toast(err.format_toast(PlacementLayerKind::Image));
            return None;
        }
    };

    let id = format!("clip-img-{}", uuid::Uuid::new_v4().simple());
    let mut clip = Clip::new(
        id.clone(),
        decision.dest_track_id.clone(),
        TrackKind::Video,
        meta.file_name.clone(),
        start,
        default_dur,
    );
    clip.strip_type = Some(StripType::Image);
    clip.source_path = Some(meta.relative_path.clone());
    clip.intro_transition = None;
    clip.outro_transition = None;
    clip.fade_in = None;
    clip.fade_out = None;
    clip.transitions = None;
    next.clips.push(clip);

    // Add asset to media bin ONCE (deduplicated by relative path).
    let already_in_bin = state
        .media_bin
        .iter()
        .any(|item| item.path.as_deref() == Some(meta.relative_path.as_str()));
    if !already_in_bin {
        state.media_bin.push(MediaBinItem {
            name: meta.file_name.clone(),
            kind: TrackKind::Video,
            duration: default_dur,
            path: Some(meta.relative_path),
            motion_scene: None,
            folder_id: state.active_media_folder_id.clone(),
            has_audio: false,
            waveform_peaks: None,
        });
    }

    state.commit_manifest(next);
    state.select_single_clip(Some(id.clone()));
    state.clip_tab = InspectorClipTab::Effect;
    state.inspector_scroll_y = 0.0;
    state.pending_inspector_scroll_top = true;
    let label = format!("Image Layer ({})", meta.file_name);
    state.show_toast(decision.format_toast(&label));
    Some(id)
}

/// Synchronous helper for adding an Image layer from a file path at `playhead_sec`
/// (used by tests and synchronous callers). Failure creates zero history entries
/// and leaves selection/panel unchanged.
#[allow(dead_code)]
pub fn add_image_layer_from_path_at(
    state: &mut EditorState,
    track_id: &str,
    playhead_sec: f64,
    path: &Path,
) -> Option<String> {
    if let Err(err) = validate_clicked_track(&state.manifest, track_id, PlacementLayerKind::Image) {
        state.show_toast(err.format_toast(PlacementLayerKind::Image));
        return None;
    }
    let root = state
        .project_root
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("anakot-demo"));
    let meta = match import_media_files(&root, path, TrackKind::Video) {
        Ok(m) => m,
        Err(err) => {
            state.show_toast(format!("Failed to import image: {err}"));
            return None;
        }
    };
    complete_image_layer_import(state, track_id, playhead_sec, meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::{create_demo_project, normalize_manifest};

    fn make_manifest(tracks: Vec<Track>, clips: Vec<Clip>) -> ProjectManifest {
        let mut m = ProjectManifest {
            version: "2.0.0".into(),
            id: "test".into(),
            name: "Test".into(),
            root_dir: "test".into(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks,
            clips,
            templates: Vec::new(),
            markers: None,
            start_frame: None,
            end_frame: None,
            preview_range: None,
            color_management: None,
            default_font_family: None,
            scene: anakot_core::SceneStore::default(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        normalize_manifest(&mut m);
        m
    }

    fn track(id: &str, kind: TrackKind, name: &str, order: i32, channel: i32) -> Track {
        Track {
            id: id.into(),
            kind,
            name: name.into(),
            muted: false,
            hidden: false,
            locked: false,
            order,
            channel: Some(channel),
        }
    }

    #[test]
    fn track_header_buttons_match_track_kind_contract() {
        assert_eq!(
            QuickAddKind::track_header_buttons(TrackKind::Video),
            &[
                QuickAddKind::Text,
                QuickAddKind::Shape,
                QuickAddKind::Paint,
                QuickAddKind::Background,
            ]
        );
        assert_eq!(
            QuickAddKind::track_header_buttons(TrackKind::Caption),
            &[QuickAddKind::Text]
        );
        assert!(QuickAddKind::track_header_buttons(TrackKind::Audio).is_empty());
        assert!(QuickAddKind::track_header_buttons(TrackKind::Comment).is_empty());
    }

    #[test]
    fn placement_prefers_clicked_track_when_free_and_not_below_base_visual() {
        let mut m = make_manifest(
            vec![
                track("track-v2", TrackKind::Video, "V2", 0, 4),
                track("track-v1", TrackKind::Video, "V1", 1, 3),
            ],
            vec![Clip::new("c1", "track-v1", TrackKind::Video, "Base", 0.0, 6.0)],
        );

        let d = resolve_and_prepare_placement(&mut m, "track-v2", 1.0, 4.0, PlacementLayerKind::Shape)
            .unwrap();
        assert_eq!(d.dest_track_id, "track-v2");
        assert_eq!(d.moved_reason, None);
        assert!(!d.created_overflow_track);
        assert_eq!(d.format_toast("Shape Layer"), "Added Shape Layer to V2");
    }

    #[test]
    fn shape_and_image_elevate_above_active_base_visual_even_when_clicked_lane_is_free() {
        let mut m = make_manifest(
            vec![
                track("track-v3", TrackKind::Video, "V3", 0, 5),
                track("track-v2", TrackKind::Video, "V2", 1, 4),
                track("track-v1", TrackKind::Video, "V1", 2, 3),
            ],
            vec![{
                let mut c = Clip::new("c-base", "track-v2", TrackKind::Video, "Motion", 0.0, 5.0);
                c.strip_type = Some(StripType::Motion);
                c
            }],
        );

        // V1 is completely empty at t=1..5s, but V2 (channel 4) has an active base visual!
        let d_shape =
            resolve_and_prepare_placement(&mut m, "track-v1", 1.0, 4.0, PlacementLayerKind::Shape)
                .unwrap();
        assert_eq!(d_shape.dest_track_id, "track-v3");
        assert_eq!(d_shape.moved_reason, Some(PlacementMoveReason::BelowBaseVisual));
        assert!(!d_shape.created_overflow_track);
        assert!(d_shape.format_toast("Shape Layer").contains("to V3"));

        let d_img =
            resolve_and_prepare_placement(&mut m, "track-v1", 1.0, 4.0, PlacementLayerKind::Image)
                .unwrap();
        assert_eq!(d_img.dest_track_id, "track-v3");
        assert_eq!(d_img.moved_reason, Some(PlacementMoveReason::BelowBaseVisual));
    }

    #[test]
    fn shape_creates_overflow_video_track_when_no_free_track_above_base_visual() {
        let mut m = make_manifest(
            vec![
                track("track-v2", TrackKind::Video, "V2", 0, 4),
                track("track-v1", TrackKind::Video, "V1", 1, 3),
            ],
            vec![
                Clip::new("c-v2", "track-v2", TrackKind::Video, "Scene", 0.0, 5.0),
                Clip::new("c-v1", "track-v1", TrackKind::Video, "Base", 0.0, 8.0),
            ],
        );

        let d = resolve_and_prepare_placement(&mut m, "track-v2", 1.0, 4.0, PlacementLayerKind::Shape)
            .unwrap();
        assert!(d.created_overflow_track);
        assert_eq!(d.dest_track_name, "V3");
        assert_eq!(d.dest_track_kind, TrackKind::Video);
        assert_eq!(d.moved_reason, Some(PlacementMoveReason::Occupied));
        assert_eq!(
            d.format_toast("Shape Layer"),
            "Added Shape Layer to V3; V2 was occupied"
        );
        // Verify overflow track has higher channel and smaller order than V2.
        let v3 = m.tracks.iter().find(|t| t.id == d.dest_track_id).unwrap();
        let v2 = m.tracks.iter().find(|t| t.id == "track-v2").unwrap();
        assert!(v3.order < v2.order);
        assert!(channel_of_track(v3, &m.tracks) > channel_of_track(v2, &m.tracks));
    }

    #[test]
    fn locked_track_refuses_without_mutating_or_relocating() {
        let mut t_v2 = track("track-v2", TrackKind::Video, "V2", 0, 4);
        t_v2.locked = true;
        let mut m = make_manifest(
            vec![t_v2, track("track-v1", TrackKind::Video, "V1", 1, 3)],
            vec![],
        );
        let tracks_before = m.tracks.clone();

        for kind in [
            PlacementLayerKind::Text,
            PlacementLayerKind::Shape,
            PlacementLayerKind::Image,
        ] {
            let err = resolve_and_prepare_placement(&mut m, "track-v2", 0.0, 4.0, kind).unwrap_err();
            assert_eq!(
                err,
                PlacementError::TrackLocked {
                    track_id: "track-v2".into(),
                    track_name: "V2".into(),
                }
            );
            assert!(err.format_toast(kind).contains("locked"));
        }
        assert_eq!(m.tracks, tracks_before, "locked track must never create overflow tracks");
    }

    #[test]
    fn hidden_track_allows_placement_with_warning_toast() {
        let mut t_v2 = track("track-v2", TrackKind::Video, "V2", 0, 4);
        t_v2.hidden = true;
        let mut m = make_manifest(vec![t_v2], vec![]);

        let d = resolve_and_prepare_placement(&mut m, "track-v2", 1.0, 4.0, PlacementLayerKind::Text)
            .unwrap();
        assert_eq!(d.dest_track_id, "track-v2");
        assert!(d.dest_is_hidden);
        assert!(d.format_toast("Text Layer").contains("hidden"));
    }

    #[test]
    fn never_crosses_track_families_between_video_and_caption() {
        // Video track V1 is occupied; Caption track T1 is free -> Text on V1 MUST create V2, NOT use T1!
        let mut m = make_manifest(
            vec![
                track("track-t1", TrackKind::Caption, "T1", 0, 4),
                track("track-v1", TrackKind::Video, "V1", 1, 3),
            ],
            vec![Clip::new("c1", "track-v1", TrackKind::Video, "Movie", 0.0, 6.0)],
        );

        let d_vid =
            resolve_and_prepare_placement(&mut m, "track-v1", 1.0, 4.0, PlacementLayerKind::Text)
                .unwrap();
        assert_eq!(d_vid.dest_track_kind, TrackKind::Video);
        assert_eq!(d_vid.dest_track_name, "V2");
        assert!(d_vid.created_overflow_track);

        // Conversely: Caption track T1 is occupied; Video track V2 is free -> Text on T1 MUST create T2, NOT use V2!
        m.clips.push(Clip::new(
            "c-cap",
            "track-t1",
            TrackKind::Caption,
            "Cap",
            0.0,
            6.0,
        ));
        let d_cap =
            resolve_and_prepare_placement(&mut m, "track-t1", 1.0, 4.0, PlacementLayerKind::Text)
                .unwrap();
        assert_eq!(d_cap.dest_track_kind, TrackKind::Caption);
        assert_eq!(d_cap.dest_track_name, "T2");
        assert!(d_cap.created_overflow_track);

        // Shape and Image reject Caption tracks.
        let err_shape =
            resolve_and_prepare_placement(&mut m, "track-t1", 10.0, 4.0, PlacementLayerKind::Shape)
                .unwrap_err();
        assert!(matches!(err_shape, PlacementError::IncompatibleTrackKind { .. }));
    }

    #[test]
    fn effect_eligibility_enforces_selection_row_type_and_lock_rules() {
        let demo = create_demo_project();
        let mut m = demo.manifest;
        // Add a Movie clip, an Image clip, a Text clip, and a Caption track for comprehensive checks.
        m.tracks.push(track("track-t1", TrackKind::Caption, "T1", -1, 5));
        let mut movie = Clip::new("clip-movie-1", "track-v1", TrackKind::Video, "B-Roll", 9.0, 4.0);
        movie.strip_type = Some(StripType::Movie);
        movie.source_path = Some("assets/video/broll.mp4".into());
        let mut img = Clip::new("clip-img", "track-v2", TrackKind::Video, "Still", 5.0, 4.0);
        img.strip_type = Some(StripType::Image);
        let mut txt = Clip::new("clip-txt", "track-v2", TrackKind::Video, "Title", 9.0, 4.0);
        txt.strip_type = Some(StripType::Text);
        txt.text = Some(default_quick_add_text_data());
        m.clips.push(movie);
        m.clips.push(img);
        m.clips.push(txt);

        // 1. Unselected -> ineligible
        assert!(matches!(
            check_effect_eligibility(&m, &[], "track-v2"),
            Err(EffectIneligibleReason::NoSelection { .. })
        ));

        // 2. Motion clip on clicked row -> eligible
        assert_eq!(
            check_effect_eligibility(&m, &["clip-scene-1".into()], "track-v2"),
            Ok("clip-scene-1".into())
        );

        // 3. Movie clip on clicked row -> eligible
        assert_eq!(
            check_effect_eligibility(&m, &["clip-movie-1".into()], "track-v1"),
            Ok("clip-movie-1".into())
        );

        // 4. Image clip on clicked row -> eligible
        assert_eq!(
            check_effect_eligibility(&m, &["clip-img".into()], "track-v2"),
            Ok("clip-img".into())
        );

        // 5. Selected clip on DIFFERENT row -> ineligible
        assert!(matches!(
            check_effect_eligibility(&m, &["clip-scene-1".into()], "track-v1"),
            Err(EffectIneligibleReason::SelectionOnDifferentTrack { .. })
        ));

        // 6. Text clip on clicked row -> ineligible
        assert!(matches!(
            check_effect_eligibility(&m, &["clip-txt".into()], "track-v2"),
            Err(EffectIneligibleReason::UnsupportedClipType {
                strip_type: StripType::Text,
                ..
            })
        ));

        // 7. Audio track -> ineligible
        assert!(matches!(
            check_effect_eligibility(&m, &["clip-voice-1".into()], "track-a1"),
            Err(EffectIneligibleReason::UnsupportedTrackKind { .. })
        ));

        // 8. Caption track -> ineligible
        assert!(matches!(
            check_effect_eligibility(&m, &[], "track-t1"),
            Err(EffectIneligibleReason::UnsupportedTrackKind { .. })
        ));

        // 9. Locked clip -> ineligible
        m.clips
            .iter_mut()
            .find(|c| c.id == "clip-img")
            .unwrap()
            .locked = Some(true);
        assert!(matches!(
            check_effect_eligibility(&m, &["clip-img".into()], "track-v2"),
            Err(EffectIneligibleReason::ClipLocked { .. })
        ));

        // 10. Locked track -> ineligible
        m.tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .locked = true;
        assert!(matches!(
            check_effect_eligibility(&m, &["clip-scene-1".into()], "track-v2"),
            Err(EffectIneligibleReason::TrackLocked { .. })
        ));
    }

    #[test]
    fn add_text_layer_creates_no_transition_single_undo_and_preserves_family() {
        let mut state = EditorState::new_demo(false);
        state.manifest.tracks.push(track("track-t1", TrackKind::Caption, "T1", -1, 5));
        state.playhead_sec = 5.0;
        let undo_before = state.history.undo_len();

        // Add on Caption track -> kind == Caption, StripType::Text, 5s, caption box auto-enabled, no transition/fade, 1 undo.
        let id = add_text_layer(&mut state, "track-t1").expect("created caption text");
        assert_eq!(state.history.undo_len(), undo_before + 1);
        let clip = state.manifest.clips.iter().find(|c| c.id == id).unwrap();
        assert_eq!(clip.kind, TrackKind::Caption);
        assert_eq!(clip.strip_type, Some(StripType::Text));
        assert!((clip.duration - 5.0).abs() < 1e-6);
        assert_eq!(clip.text.as_ref().unwrap().box_enabled, Some(true));
        assert!(clip.intro_transition.is_none());
        assert!(clip.outro_transition.is_none());
        assert!(clip.fade_in.is_none());
        assert!(clip.fade_out.is_none());
        assert_eq!(state.pending_text_focus_clip_id.as_deref(), Some(id.as_str()));
        assert!(state.pending_inspector_scroll_top);
        assert!(!state.prop_text_collapsed);
        assert!(state.prop_transform_collapsed);
        assert!(state.prop_transitions_collapsed);
        assert!(state.prop_details_collapsed);

        // Clicking Text again at the same occupied playhead strictly rejects without creating overflow tracks!
        let tracks_before = state.manifest.tracks.len();
        let undo_after_first = state.history.undo_len();
        assert!(add_text_layer(&mut state, "track-t1").is_none());
        assert_eq!(state.manifest.tracks.len(), tracks_before);
        assert_eq!(state.history.undo_len(), undo_after_first);

        // Moving playhead to a free slot creates a second Text clip cleanly!
        state.playhead_sec = 10.0;
        let id2 = add_text_layer(&mut state, "track-t1").expect("created second caption text");
        assert_ne!(id, id2);
        let clip2 = state.manifest.clips.iter().find(|c| c.id == id2).unwrap();
        assert_eq!(clip2.kind, TrackKind::Caption);
        assert_eq!(clip2.track_id, "track-t1");
    }

    #[test]
    fn add_shape_paint_and_background_enforce_strict_frame_grid_insertion() {
        let mut state = EditorState::new_demo(false);
        // Demo has clip-scene-1 on V2 (0..4.5s) and clip-scene-2 on V2 (4.5..8.5s).
        // Attempting to add Shape at occupied t=1.25s on V2 is strictly rejected!
        state.playhead_sec = 1.25;
        let undo_before = state.history.undo_len();
        let tracks_before = state.manifest.tracks.len();
        assert!(add_shape_layer(&mut state, "track-v2").is_none());
        assert_eq!(state.history.undo_len(), undo_before);
        assert_eq!(state.manifest.tracks.len(), tracks_before);
        assert!(state.toast.as_ref().unwrap().0.contains("occupied"));

        // At free playhead t=10.0s, adding Background creates StripType::Background with SolidColor defaults.
        state.playhead_sec = 10.0;
        let bg_id = add_background_layer(&mut state, "track-v2").expect("created background");
        assert_eq!(state.history.undo_len(), undo_before + 1);
        let bg_clip = state.manifest.clips.iter().find(|c| c.id == bg_id).unwrap();
        assert_eq!(bg_clip.strip_type, Some(StripType::Background));
        assert_eq!(bg_clip.background, Some(BackgroundStripData::default()));
        assert!((bg_clip.timeline_start - 10.0).abs() < 1e-6);
        assert!((bg_clip.duration - 5.0).abs() < 1e-6);

        // Add Paint at t=15.0s -> creates StripType::Paint!
        state.playhead_sec = 15.0;
        let pnt_id = add_paint_layer(&mut state, "track-v2").expect("created paint");
        let pnt_clip = state.manifest.clips.iter().find(|c| c.id == pnt_id).unwrap();
        assert_eq!(pnt_clip.strip_type, Some(StripType::Paint));

        // Add Shape in the 1.5s gap [8.5..10.0] on V2 -> clamps duration to 1.5s!
        state.playhead_sec = 8.5;
        let shp_id = add_shape_layer(&mut state, "track-v2").expect("created clamped shape");
        let shp_clip = state.manifest.clips.iter().find(|c| c.id == shp_id).unwrap();
        assert_eq!(shp_clip.strip_type, Some(StripType::Shape));
        assert!((shp_clip.duration - 1.5).abs() < 1e-4);
    }

    #[test]
    fn effect_quick_add_opens_chooser_without_mutating_and_append_reveals_card() {
        let mut state = EditorState::new_demo(false);
        state.select_single_clip(Some("clip-scene-1".into()));
        let clips_before = state.manifest.clips.len();
        let undo_before = state.history.undo_len();

        // Eligible motion clip on clicked row V2 -> opens searchable chooser with 0 mutations.
        assert!(trigger_effect_quick_add(&mut state, "track-v2"));
        assert!(state.show_add_modifier_menu);
        assert!(!state.add_modifier_is_audio);
        assert!(state.pending_modifier_search_focus);
        assert_eq!(state.clip_tab, InspectorClipTab::Effect);
        assert_eq!(state.manifest.clips.len(), clips_before);
        assert_eq!(state.history.undo_len(), undo_before);
        assert_eq!(state.selected_clip_ids, vec!["clip-scene-1".to_string()]);

        // Picking an effect appends 1 modifier, keeps selection, sets pending_effect_reveal, 1 undo.
        let mod_id = state
            .append_visual_modifier_and_reveal("clip-scene-1", "gaussian_blur")
            .expect("appended visual modifier");
        assert_eq!(state.history.undo_len(), undo_before + 1);
        assert_eq!(state.selected_clip_ids, vec!["clip-scene-1".to_string()]);
        assert_eq!(state.clip_tab, InspectorClipTab::Effect);
        assert!(!state.modifiers_collapsed);
        assert!(!state.collapsed_modifiers.contains(&mod_id));
        assert_eq!(state.pending_effect_reveal.as_deref(), Some(mod_id.as_str()));
        assert!(!state.show_add_modifier_menu);
        let clip = state.primary_selected_clip().unwrap();
        assert_eq!(clip.visual_modifiers.len(), 1);
    }

    #[test]
    fn image_import_uses_captured_playhead_revalidates_lock_and_dedupes_media_bin() {
        let mut state = EditorState::new_demo(false);
        let captured_playhead = 6.25;
        state.playhead_sec = 0.5; // Playhead moved after click!
        let undo_before = state.history.undo_len();
        let bin_before = state.media_bin.len();

        let meta = MediaMetadata {
            asset_path: "/tmp/logo.png".into(),
            relative_path: "assets/video/logo.png".into(),
            file_name: "logo.png".into(),
            kind: TrackKind::Video,
            duration: 0.04,
            width: Some(640),
            height: Some(360),
            fps: None,
            video_codec: Some("png".into()),
            audio_codec: None,
            has_audio: false,
            has_video: true,
            waveform_peaks: None,
        };

        // At t=6.25..10.25s, V2 has clip-scene-2 (4.5..8.5s) -> V2 is occupied -> elevates to V3!
        let img_id = complete_image_layer_import(&mut state, "track-v2", captured_playhead, meta.clone())
            .expect("completed image import");
        assert_eq!(state.history.undo_len(), undo_before + 1);
        assert_eq!(state.media_bin.len(), bin_before + 1);
        let clip = state.manifest.clips.iter().find(|c| c.id == img_id).unwrap();
        assert_eq!(clip.strip_type, Some(StripType::Image));
        assert!((clip.timeline_start - captured_playhead).abs() < 1e-6);
        assert!((clip.duration - 5.0).abs() < 1e-6);
        assert!(clip.intro_transition.is_none());
        assert_eq!(state.selected_clip_ids, vec![img_id.clone()]);
        assert_eq!(state.clip_tab, InspectorClipTab::Effect);
        assert!(state.pending_inspector_scroll_top);

        // Importing the same relative_path again does NOT duplicate the Media Bin entry.
        let img_id2 = complete_image_layer_import(&mut state, "track-v2", 12.0, meta.clone())
            .expect("second image import");
        assert_ne!(img_id, img_id2);
        assert_eq!(state.media_bin.len(), bin_before + 1);

        // If target track was locked before import finished -> revalidation refuses with 0 mutations!
        state
            .manifest
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .locked = true;
        let undo_locked = state.history.undo_len();
        let clips_locked = state.manifest.clips.len();
        let sel_locked = state.selected_clip_ids.clone();
        assert!(complete_image_layer_import(&mut state, "track-v2", 16.0, meta).is_none());
        assert_eq!(state.history.undo_len(), undo_locked);
        assert_eq!(state.manifest.clips.len(), clips_locked);
        assert_eq!(state.selected_clip_ids, sel_locked);

        // Import failure (nonexistent image path) creates 0 history entries and leaves selection/tab unchanged!
        state
            .manifest
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .locked = false;
        state.clip_tab = InspectorClipTab::Info;
        let undo_fail = state.history.undo_len();
        let clips_fail = state.manifest.clips.len();
        let sel_fail = state.selected_clip_ids.clone();
        let missing = Path::new("/tmp/anakot-does-not-exist-quick-add-test.png");
        assert!(add_image_layer_from_path_at(&mut state, "track-v2", 20.0, missing).is_none());
        assert_eq!(state.history.undo_len(), undo_fail);
        assert_eq!(state.manifest.clips.len(), clips_fail);
        assert_eq!(state.selected_clip_ids, sel_fail);
        assert_eq!(state.clip_tab, InspectorClipTab::Info);
    }

    #[test]
    fn coalesced_text_editing_commits_once_reverts_on_escape_and_syncs_on_selection_change() {
        let mut state = EditorState::new_demo(false);
        state.playhead_sec = 9.0;
        let id_a = add_text_layer(&mut state, "track-v2").unwrap();
        state.playhead_sec = 14.0;
        let id_b = add_text_layer(&mut state, "track-v2").unwrap();

        // Select clip A and type multiple characters live -> 0 undo entries until commit!
        state.select_single_clip(Some(id_a.clone()));
        let undo_before = state.history.undo_len();
        state.update_text_draft_live(&id_a, "Hel".into());
        state.update_text_draft_live(&id_a, "Hello".into());
        assert_eq!(state.history.undo_len(), undo_before);
        assert_eq!(
            state.primary_selected_clip().unwrap().text.as_ref().unwrap().text,
            "Hello"
        );

        // Escape reverts live edit with 0 undo entries!
        assert!(state.cancel_text_draft());
        assert_eq!(state.history.undo_len(), undo_before);
        assert_eq!(
            state.primary_selected_clip().unwrap().text.as_ref().unwrap().text,
            "New Text Layer"
        );
        assert_eq!(state.clip_text_edit.text, "New Text Layer");

        // Type again and commit -> EXACTLY ONE undo entry!
        state.update_text_draft_live(&id_a, "Final Title".into());
        assert!(state.commit_text_draft());
        assert_eq!(state.history.undo_len(), undo_before + 1);
        assert_eq!(
            state.primary_selected_clip().unwrap().text.as_ref().unwrap().text,
            "Final Title"
        );

        // Type live on clip A, then switch selection to clip B -> commits A cleanly and loads B without leak!
        let undo_before_switch = state.history.undo_len();
        state.update_text_draft_live(&id_a, "Switched Title".into());
        state.select_single_clip(Some(id_b.clone()));
        assert_eq!(state.history.undo_len(), undo_before_switch + 1);
        let clip_a = state.manifest.clips.iter().find(|c| c.id == id_a).unwrap();
        let clip_b = state.manifest.clips.iter().find(|c| c.id == id_b).unwrap();
        assert_eq!(clip_a.text.as_ref().unwrap().text, "Switched Title");
        assert_eq!(clip_b.text.as_ref().unwrap().text, "New Text Layer");
        assert_eq!(state.clip_text_edit.text, "New Text Layer");
    }
}
