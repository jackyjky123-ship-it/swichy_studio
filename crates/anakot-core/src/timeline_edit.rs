//! Timeline editing tools, collision modes, and pure editing operations.

use crate::modifiers::TransitionPreset;
use crate::project::{
    normalize_manifest, Clip, EasingType, Keyframe, ProjectManifest, Track, TrackKind, Transition,
    TransitionKind, TransitionPlacement,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use thiserror::Error;

/// Minimum allowable clip duration after a trim or split (seconds).
pub const MIN_CLIP_DURATION: f64 = 0.05;
const EPS: f64 = 1e-6;

/// Active timeline interaction tool on the far-left Shrimply tool rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimelineTool {
    #[default]
    Pointer,
    Cut,
    BoxSelect,
}

/// Track overlap resolution strategy during move or trim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollisionMode {
    #[default]
    Overwrite,
    Block,
    NewTrack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimEdge {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RippleTrimSide {
    /// Trim clip head to playhead and shift remaining clips left (`Q`).
    Start,
    /// Trim clip tail to playhead and shift downstream clips left (`W`).
    End,
}

#[derive(Debug, Error, PartialEq)]
pub enum TimelineEditError {
    #[error("clip `{0}` not found")]
    ClipNotFound(String),
    #[error("track `{0}` not found")]
    TrackNotFound(String),
    #[error("clip or track is locked")]
    Locked,
    #[error("invalid edit operation: {0}")]
    InvalidOperation(String),
}

fn is_clip_locked(manifest: &ProjectManifest, clip: &Clip) -> bool {
    if clip.locked == Some(true) {
        return true;
    }
    manifest
        .tracks
        .iter()
        .find(|t| t.id == clip.track_id)
        .is_some_and(|t| t.locked)
}

fn intervals_overlap(a_start: f64, a_end: f64, b_start: f64, b_end: f64) -> bool {
    a_start < b_end - EPS && b_start < a_end - EPS
}

fn next_unique_clip_id(manifest: &ProjectManifest, base: &str) -> String {
    let existing: HashSet<&str> = manifest.clips.iter().map(|c| c.id.as_str()).collect();
    for suffix in 1_u32.. {
        let candidate = format!("{base}_{suffix}");
        if !existing.contains(candidate.as_str()) {
            return candidate;
        }
    }
    format!("{base}_{}", uuid::Uuid::new_v4().simple())
}

fn create_overflow_track(manifest: &mut ProjectManifest, kind: TrackKind) -> String {
    let prefix = match kind {
        TrackKind::Video => "V",
        TrackKind::Audio => "A",
        TrackKind::Caption => "T",
        TrackKind::Comment => "C",
    };
    let same_kind_count = manifest.tracks.iter().filter(|t| t.kind == kind).count() + 1;
    let existing_ids: HashSet<String> = manifest.tracks.iter().map(|t| t.id.clone()).collect();
    let mut idx = same_kind_count;
    let id = loop {
        let candidate = format!("track-{}-{idx}", prefix.to_ascii_lowercase());
        if !existing_ids.contains(&candidate) {
            break candidate;
        }
        idx += 1;
    };
    let max_channel = manifest
        .tracks
        .iter()
        .filter_map(|t| t.channel)
        .max()
        .unwrap_or(manifest.tracks.len() as i32);
    let min_order = manifest.tracks.iter().map(|t| t.order).min().unwrap_or(0);
    let order = if kind == TrackKind::Audio {
        manifest.tracks.iter().map(|t| t.order).max().unwrap_or(0) + 1
    } else {
        min_order - 1
    };
    manifest.tracks.push(Track {
        id: id.clone(),
        kind,
        name: format!("{prefix}{idx}"),
        muted: false,
        hidden: false,
        locked: false,
        order,
        channel: Some(max_channel + 1),
    });
    id
}

fn allocate_unique_id(used_ids: &mut HashSet<String>, base: &str) -> String {
    for suffix in 1_u32.. {
        let candidate = format!("{base}_{suffix}");
        if used_ids.insert(candidate.clone()) {
            return candidate;
        }
    }
    let fallback = format!("{base}_{}", uuid::Uuid::new_v4().simple());
    used_ids.insert(fallback.clone());
    fallback
}

/// Resolve overlaps on `track_id` caused by `placed` clips under `Overwrite`.
fn apply_overwrite_collisions(
    manifest: &mut ProjectManifest,
    placed_ids: &HashSet<String>,
) {
    let placed_windows: Vec<(String, f64, f64)> = manifest
        .clips
        .iter()
        .filter(|c| placed_ids.contains(&c.id))
        .map(|c| (c.track_id.clone(), c.timeline_start, c.timeline_end()))
        .collect();

    let mut used_ids: HashSet<String> = manifest.clips.iter().map(|c| c.id.clone()).collect();
    let mut keep: Vec<Clip> = Vec::with_capacity(manifest.clips.len());

    for clip in std::mem::take(&mut manifest.clips) {
        if placed_ids.contains(&clip.id) || is_clip_locked(manifest, &clip) {
            keep.push(clip);
            continue;
        }

        let mut fragments = vec![clip];
        for (track_id, p_start, p_end) in &placed_windows {
            let mut next_fragments = Vec::new();
            for mut frag in fragments {
                if &frag.track_id != track_id
                    || !intervals_overlap(frag.timeline_start, frag.timeline_end(), *p_start, *p_end)
                {
                    next_fragments.push(frag);
                    continue;
                }
                let f_start = frag.timeline_start;
                let f_end = frag.timeline_end();
                let has_left = *p_start > f_start + MIN_CLIP_DURATION;
                let has_right = *p_end < f_end - MIN_CLIP_DURATION;

                // Left surviving portion
                if has_left {
                    let mut left = frag.clone();
                    left.duration = *p_start - f_start;
                    left.outro_transition = None;
                    next_fragments.push(left);
                }

                // Right surviving portion — pushed back into `next_fragments` so
                // subsequent placed clips in a batch move also carve it cleanly!
                if has_right {
                    let cut_offset = *p_end - f_start;
                    frag.timeline_start = *p_end;
                    frag.duration = f_end - *p_end;
                    frag.source_in += cut_offset;
                    frag.intro_transition = None;
                    if has_left {
                        let base = format!("{}_r", frag.id);
                        frag.id = allocate_unique_id(&mut used_ids, &base);
                    }
                    next_fragments.push(frag);
                }
            }
            fragments = next_fragments;
        }
        keep.extend(fragments);
    }

    manifest.clips = keep;
}

/// Move one or more clips by `delta_sec` and optionally onto `target_track_id`.
pub fn move_clips(
    manifest: &mut ProjectManifest,
    clip_ids: &[String],
    delta_sec: f64,
    target_track_id: Option<&str>,
    collision_mode: CollisionMode,
) -> Result<(), TimelineEditError> {
    if !delta_sec.is_finite() {
        return Err(TimelineEditError::InvalidOperation(
            "move delta must be finite".to_string(),
        ));
    }
    if clip_ids.is_empty() {
        return Ok(());
    }
    if let Some(tid) = target_track_id {
        let track = manifest
            .tracks
            .iter()
            .find(|t| t.id == tid)
            .ok_or_else(|| TimelineEditError::TrackNotFound(tid.to_string()))?;
        if track.locked {
            return Err(TimelineEditError::Locked);
        }
    }

    let id_set: HashSet<String> = clip_ids.iter().cloned().collect();
    let mut found_any = false;
    for clip in &manifest.clips {
        if id_set.contains(&clip.id) {
            found_any = true;
            if is_clip_locked(manifest, clip) {
                return Err(TimelineEditError::Locked);
            }
        }
    }
    if !found_any {
        return Err(TimelineEditError::ClipNotFound(clip_ids[0].clone()));
    }

    // Clamp delta so no selected clip goes below t=0.
    let min_start = manifest
        .clips
        .iter()
        .filter(|c| id_set.contains(&c.id))
        .map(|c| c.timeline_start)
        .fold(f64::INFINITY, f64::min);
    let clamped_delta = if min_start + delta_sec < 0.0 {
        -min_start
    } else {
        delta_sec
    };

    // Determine target track(s) and check collisions for Block / NewTrack.
    let target_kind = target_track_id.and_then(|tid| {
        manifest
            .tracks
            .iter()
            .find(|t| t.id == tid)
            .map(|t| t.kind)
    });

    match collision_mode {
        CollisionMode::Block => {
            // Check whether any moved clip would collide with an unselected clip.
            for clip in &manifest.clips {
                if !id_set.contains(&clip.id) {
                    continue;
                }
                let dest_track = target_track_id.unwrap_or(&clip.track_id);
                let new_start = (clip.timeline_start + clamped_delta).max(0.0);
                let new_end = new_start + clip.duration;
                let collides = manifest.clips.iter().any(|other| {
                    !id_set.contains(&other.id)
                        && other.track_id == dest_track
                        && intervals_overlap(
                            new_start,
                            new_end,
                            other.timeline_start,
                            other.timeline_end(),
                        )
                });
                if collides {
                    return Err(TimelineEditError::InvalidOperation(
                        "move blocked by existing clip on target track".to_string(),
                    ));
                }
            }
            for clip in &mut manifest.clips {
                if id_set.contains(&clip.id) {
                    clip.timeline_start = (clip.timeline_start + clamped_delta).max(0.0);
                    if let Some(tid) = target_track_id {
                        clip.track_id = tid.to_string();
                        if let Some(kind) = target_kind {
                            clip.kind = kind;
                        }
                    }
                }
            }
        }
        CollisionMode::NewTrack => {
            // For each track that experiences a collision, allocate one fresh overflow track.
            let mut overflow_map: HashMap<String, (String, TrackKind)> = HashMap::new();
            let snapshot = manifest.clips.clone();
            for clip in &snapshot {
                if !id_set.contains(&clip.id) {
                    continue;
                }
                let dest_track = target_track_id.unwrap_or(&clip.track_id).to_string();
                let new_start = (clip.timeline_start + clamped_delta).max(0.0);
                let new_end = new_start + clip.duration;
                let collides = snapshot.iter().any(|other| {
                    !id_set.contains(&other.id)
                        && other.track_id == dest_track
                        && intervals_overlap(
                            new_start,
                            new_end,
                            other.timeline_start,
                            other.timeline_end(),
                        )
                });
                if collides && !overflow_map.contains_key(&dest_track) {
                    let kind = target_kind.unwrap_or(clip.kind);
                    let new_tid = create_overflow_track(manifest, kind);
                    overflow_map.insert(dest_track, (new_tid, kind));
                }
            }
            for clip in &mut manifest.clips {
                if id_set.contains(&clip.id) {
                    clip.timeline_start = (clip.timeline_start + clamped_delta).max(0.0);
                    let base_dest = target_track_id.unwrap_or(&clip.track_id).to_string();
                    if let Some((overflow_tid, kind)) = overflow_map.get(&base_dest) {
                        clip.track_id = overflow_tid.clone();
                        clip.kind = *kind;
                    } else if let Some(tid) = target_track_id {
                        clip.track_id = tid.to_string();
                        if let Some(kind) = target_kind {
                            clip.kind = kind;
                        }
                    }
                }
            }
        }
        CollisionMode::Overwrite => {
            for clip in &mut manifest.clips {
                if id_set.contains(&clip.id) {
                    clip.timeline_start = (clip.timeline_start + clamped_delta).max(0.0);
                    if let Some(tid) = target_track_id {
                        clip.track_id = tid.to_string();
                        if let Some(kind) = target_kind {
                            clip.kind = kind;
                        }
                    }
                }
            }
            apply_overwrite_collisions(manifest, &id_set);
        }
    }

    normalize_manifest(manifest);
    Ok(())
}

/// Trim either the start or end edge of a single clip to `new_time_sec`.
pub fn trim_clip(
    manifest: &mut ProjectManifest,
    clip_id: &str,
    edge: TrimEdge,
    new_time_sec: f64,
    collision_mode: CollisionMode,
) -> Result<(), TimelineEditError> {
    if !new_time_sec.is_finite() {
        return Err(TimelineEditError::InvalidOperation(
            "trim target time must be finite".to_string(),
        ));
    }

    let idx = manifest
        .clips
        .iter()
        .position(|c| c.id == clip_id)
        .ok_or_else(|| TimelineEditError::ClipNotFound(clip_id.to_string()))?;

    if is_clip_locked(manifest, &manifest.clips[idx]) {
        return Err(TimelineEditError::Locked);
    }

    let clip = manifest.clips[idx].clone();
    let old_start = clip.timeline_start;
    let old_end = clip.timeline_end();

    let (mut new_start, mut new_end, mut new_source_in) = match edge {
        TrimEdge::Start => {
            let mut clamped = new_time_sec.max(0.0).min(old_end - MIN_CLIP_DURATION);
            // Respect source_in >= 0 when extending left on media clips.
            let delta = clamped - old_start;
            let src_in = clip.source_in + delta;
            if src_in < 0.0 && clip.source_path.is_some() {
                clamped = old_start - clip.source_in;
                (clamped.max(0.0), old_end, 0.0)
            } else {
                (clamped, old_end, src_in.max(0.0))
            }
        }
        TrimEdge::End => {
            let mut clamped = new_time_sec.max(old_start + MIN_CLIP_DURATION);
            if let Some(src_dur) = clip.source_duration {
                let max_dur = (src_dur - clip.source_in).max(MIN_CLIP_DURATION);
                clamped = clamped.min(old_start + max_dur);
            }
            (old_start, clamped, clip.source_in)
        }
    };

    if collision_mode == CollisionMode::Block {
        for other in &manifest.clips {
            if other.id == clip_id || other.track_id != clip.track_id {
                continue;
            }
            if intervals_overlap(new_start, new_end, other.timeline_start, other.timeline_end()) {
                match edge {
                    TrimEdge::Start => {
                        new_start = new_start.max(other.timeline_end());
                        new_source_in = (clip.source_in + (new_start - old_start)).max(0.0);
                    }
                    TrimEdge::End => {
                        new_end = new_end.min(other.timeline_start);
                    }
                }
            }
        }
    }

    let new_duration = new_end - new_start;
    if new_duration < MIN_CLIP_DURATION - EPS {
        return Err(TimelineEditError::InvalidOperation(
            "trimmed duration below minimum".to_string(),
        ));
    }

    let start_shift = new_start - old_start;
    {
        let target = &mut manifest.clips[idx];
        target.timeline_start = new_start;
        target.duration = new_duration;
        target.source_in = new_source_in;

        // Shift clip-local keyframes when trimming the start edge.
        if edge == TrimEdge::Start && start_shift.abs() > EPS {
            if let Some(kf_map) = &mut target.keyframes {
                for list in kf_map.values_mut() {
                    for kf in list.iter_mut() {
                        kf.time = (kf.time - start_shift).max(0.0);
                    }
                }
            }
        }
    }

    if collision_mode == CollisionMode::Overwrite {
        let mut set = HashSet::new();
        set.insert(clip_id.to_string());
        apply_overwrite_collisions(manifest, &set);
    } else if collision_mode == CollisionMode::NewTrack {
        let trimmed_track = manifest.clips[idx].track_id.clone();
        let trimmed_kind = manifest.clips[idx].kind;
        let collides = manifest.clips.iter().any(|other| {
            other.id != clip_id
                && other.track_id == trimmed_track
                && intervals_overlap(
                    new_start,
                    new_end,
                    other.timeline_start,
                    other.timeline_end(),
                )
        });
        if collides {
            let overflow_tid = create_overflow_track(manifest, trimmed_kind);
            if let Some(target) = manifest.clips.iter_mut().find(|c| c.id == clip_id) {
                target.track_id = overflow_tid;
            }
        }
    }

    normalize_manifest(manifest);
    Ok(())
}

/// Ripple-trim (`Q` = Start / `W` = End) a clip to `playhead_sec` and close the
/// created gap by shifting subsequent clips on the same track left.
pub fn ripple_trim_to_playhead(
    manifest: &mut ProjectManifest,
    clip_id: &str,
    playhead_sec: f64,
    side: RippleTrimSide,
) -> Result<(), TimelineEditError> {
    if !playhead_sec.is_finite() || playhead_sec < 0.0 {
        return Err(TimelineEditError::InvalidOperation(
            "playhead time must be finite and non-negative".to_string(),
        ));
    }

    let idx = manifest
        .clips
        .iter()
        .position(|c| c.id == clip_id)
        .ok_or_else(|| TimelineEditError::ClipNotFound(clip_id.to_string()))?;

    let clip = manifest.clips[idx].clone();
    if is_clip_locked(manifest, &clip) {
        return Err(TimelineEditError::Locked);
    }

    let start = clip.timeline_start;
    let end = clip.timeline_end();
    if playhead_sec <= start + MIN_CLIP_DURATION || playhead_sec >= end - MIN_CLIP_DURATION {
        return Err(TimelineEditError::InvalidOperation(
            "playhead must lie strictly inside the clip with room for minimum duration".to_string(),
        ));
    }

    let track_id = clip.track_id.clone();

    match side {
        RippleTrimSide::Start => {
            let cut_len = playhead_sec - start;
            let target = &mut manifest.clips[idx];
            target.duration = end - playhead_sec;
            target.source_in += cut_len;
            target.intro_transition = None;
            if let Some(kf_map) = &mut target.keyframes {
                for list in kf_map.values_mut() {
                    for kf in list.iter_mut() {
                        kf.time = (kf.time - cut_len).max(0.0);
                    }
                }
            }
            // Ripple: shift every unlocked clip after `start` on the same track left by `cut_len`.
            for other in &mut manifest.clips {
                if other.track_id == track_id
                    && other.id != clip_id
                    && other.timeline_start >= end - EPS
                    && other.locked != Some(true)
                {
                    other.timeline_start = (other.timeline_start - cut_len).max(0.0);
                }
            }
        }
        RippleTrimSide::End => {
            let cut_len = end - playhead_sec;
            let target = &mut manifest.clips[idx];
            target.duration = playhead_sec - start;
            target.outro_transition = None;
            for other in &mut manifest.clips {
                if other.track_id == track_id
                    && other.id != clip_id
                    && other.timeline_start >= end - EPS
                    && other.locked != Some(true)
                {
                    other.timeline_start = (other.timeline_start - cut_len).max(0.0);
                }
            }
        }
    }

    normalize_manifest(manifest);
    Ok(())
}

/// Split all unlocked clips spanning `playhead_sec` (or only `target_clip_ids`
/// when provided). Returns the newly created right-half clip IDs.
pub fn split_at_playhead(
    manifest: &mut ProjectManifest,
    playhead_sec: f64,
    target_clip_ids: Option<&[String]>,
) -> Result<Vec<String>, TimelineEditError> {
    if !playhead_sec.is_finite() || playhead_sec < 0.0 {
        return Err(TimelineEditError::InvalidOperation(
            "playhead must be a finite non-negative time".to_string(),
        ));
    }

    let filter: Option<HashSet<&str>> =
        target_clip_ids.map(|ids| ids.iter().map(String::as_str).collect());

    let mut new_clips = Vec::new();
    let mut created_ids = Vec::new();
    let existing_ids: HashSet<String> = manifest.clips.iter().map(|c| c.id.clone()).collect();
    let mut allocated_ids = existing_ids;

    let locked_tracks: HashSet<String> = manifest
        .tracks
        .iter()
        .filter(|t| t.locked)
        .map(|t| t.id.clone())
        .collect();

    for clip in &mut manifest.clips {
        if let Some(ref set) = filter {
            if !set.contains(clip.id.as_str()) {
                continue;
            }
        }
        if clip.locked == Some(true) || locked_tracks.contains(&clip.track_id) {
            continue;
        }
        let left_dur = playhead_sec - clip.timeline_start;
        let right_dur = clip.timeline_end() - playhead_sec;
        if left_dur < MIN_CLIP_DURATION || right_dur < MIN_CLIP_DURATION {
            continue;
        }

        let mut right = clip.clone();
        let mut suffix = 1_u32;
        let right_id = loop {
            let candidate = format!("{}_split_{suffix}", clip.id);
            if allocated_ids.insert(candidate.clone()) {
                break candidate;
            }
            suffix += 1;
        };
        right.id = right_id.clone();
        right.timeline_start = playhead_sec;
        right.duration = right_dur;
        right.source_in = clip.source_in + left_dur;
        right.intro_transition = None;
        if let Some(t) = &mut right.outro_transition {
            t.linked = false;
        }
        if let Some(tr) = &mut right.transitions {
            tr.linked = false;
            tr.intro = TransitionPreset::None;
            tr.intro_duration = 0.0;
            tr.clamp_for_duration(right_dur);
        }

        clip.duration = left_dur;
        clip.outro_transition = None;
        if let Some(t) = &mut clip.intro_transition {
            t.linked = false;
        }
        if let Some(tr) = &mut clip.transitions {
            tr.linked = false;
            tr.outro = TransitionPreset::None;
            tr.outro_duration = 0.0;
            tr.clamp_for_duration(left_dur);
        }

        // Partition and remap clip-local keyframes cleanly.
        if let Some(kf_map) = &mut clip.keyframes {
            let right_kf_map = partition_keyframe_map(kf_map, left_dur);
            if kf_map.is_empty() {
                clip.keyframes = None;
            }
            right.keyframes = if right_kf_map.is_empty() {
                None
            } else {
                Some(right_kf_map)
            };
        }

        // Partition and rebase modifier keyframes across the split point.
        for (l_vm, r_vm) in clip
            .visual_modifiers
            .iter_mut()
            .zip(right.visual_modifiers.iter_mut())
        {
            r_vm.keyframes = partition_keyframe_map(&mut l_vm.keyframes, left_dur);
        }
        for (l_am, r_am) in clip
            .audio_modifiers
            .iter_mut()
            .zip(right.audio_modifiers.iter_mut())
        {
            r_am.keyframes = partition_keyframe_map(&mut l_am.keyframes, left_dur);
        }

        created_ids.push(right_id);
        new_clips.push(right);
    }

    manifest.clips.extend(new_clips);
    normalize_manifest(manifest);
    Ok(created_ids)
}

fn partition_keyframe_map(
    left_map: &mut BTreeMap<String, Vec<Keyframe>>,
    split_local_time: f64,
) -> BTreeMap<String, Vec<Keyframe>> {
    let mut right_map = BTreeMap::new();
    let mut empty_keys = Vec::new();
    for (prop, list) in left_map.iter_mut() {
        let mut left_list = Vec::new();
        let mut right_list = Vec::new();
        for kf in list.drain(..) {
            if kf.time <= split_local_time + EPS {
                left_list.push(kf);
            } else {
                let mut shifted = kf;
                shifted.time = (shifted.time - split_local_time).max(0.0);
                right_list.push(shifted);
            }
        }
        if left_list.is_empty() {
            empty_keys.push(prop.clone());
        } else {
            *list = left_list;
        }
        if !right_list.is_empty() {
            right_map.insert(prop.clone(), right_list);
        }
    }
    for key in empty_keys {
        left_map.remove(&key);
    }
    right_map
}

/// Delete unlocked clips matching `clip_ids`. Returns removed clip IDs.
pub fn delete_clips(manifest: &mut ProjectManifest, clip_ids: &[String]) -> Vec<String> {
    let target: HashSet<&str> = clip_ids.iter().map(String::as_str).collect();
    let locked_tracks: HashSet<String> = manifest
        .tracks
        .iter()
        .filter(|t| t.locked)
        .map(|t| t.id.clone())
        .collect();

    let mut removed = Vec::new();
    manifest.clips.retain(|clip| {
        if target.contains(clip.id.as_str())
            && clip.locked != Some(true)
            && !locked_tracks.contains(&clip.track_id)
        {
            removed.push(clip.id.clone());
            false
        } else {
            true
        }
    });
    removed
}

/// Ripple-delete clips: removes unlocked clips and shifts downstream clips on
/// each affected track left by the removed duration.
pub fn ripple_delete(manifest: &mut ProjectManifest, clip_ids: &[String]) -> Vec<String> {
    let target: HashSet<&str> = clip_ids.iter().map(String::as_str).collect();
    let locked_tracks: HashSet<String> = manifest
        .tracks
        .iter()
        .filter(|t| t.locked)
        .map(|t| t.id.clone())
        .collect();

    let mut removed_spans: Vec<(String, f64, f64)> = Vec::new();
    let mut removed_ids = Vec::new();

    manifest.clips.retain(|clip| {
        if target.contains(clip.id.as_str())
            && clip.locked != Some(true)
            && !locked_tracks.contains(&clip.track_id)
        {
            removed_ids.push(clip.id.clone());
            removed_spans.push((clip.track_id.clone(), clip.timeline_start, clip.duration));
            false
        } else {
            true
        }
    });

    // Apply shifts in descending timeline order per track so multiple deletions accumulate cleanly.
    removed_spans.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (track_id, removed_start, removed_dur) in removed_spans {
        for clip in &mut manifest.clips {
            if clip.track_id == track_id
                && clip.timeline_start >= removed_start + removed_dur - EPS
                && clip.locked != Some(true)
            {
                clip.timeline_start = (clip.timeline_start - removed_dur).max(0.0);
            }
        }
    }

    normalize_manifest(manifest);
    removed_ids
}

/// Duplicate selected clips, placing copies immediately after the selection end
/// (or offset by `offset_sec` when provided). Returns the new clip IDs.
pub fn duplicate_clips(
    manifest: &mut ProjectManifest,
    clip_ids: &[String],
    offset_sec: Option<f64>,
) -> Vec<String> {
    let target: HashSet<&str> = clip_ids.iter().map(String::as_str).collect();
    let selected: Vec<Clip> = manifest
        .clips
        .iter()
        .filter(|c| target.contains(c.id.as_str()))
        .cloned()
        .collect();
    if selected.is_empty() {
        return Vec::new();
    }

    let min_start = selected
        .iter()
        .map(|c| c.timeline_start)
        .fold(f64::INFINITY, f64::min);
    let max_end = selected
        .iter()
        .map(Clip::timeline_end)
        .fold(0.0_f64, f64::max);
    let shift = offset_sec.unwrap_or_else(|| (max_end - min_start).max(MIN_CLIP_DURATION));

    let mut created_ids = Vec::new();
    for mut copy in selected {
        let new_id = next_unique_clip_id(manifest, &format!("{}_copy", copy.id));
        copy.id = new_id.clone();
        copy.timeline_start = (copy.timeline_start + shift).max(0.0);
        created_ids.push(new_id);
        manifest.clips.push(copy);
    }

    normalize_manifest(manifest);
    created_ids
}

/// Set or clear a clip's intro, outro, or cut transition (clamping duration to
/// half the clip's duration).
pub fn set_intro_outro_transition(
    manifest: &mut ProjectManifest,
    clip_id: &str,
    placement: TransitionPlacement,
    kind: TransitionKind,
    duration: f64,
) -> Result<(), TimelineEditError> {
    if !duration.is_finite() {
        return Err(TimelineEditError::InvalidOperation(
            "transition duration must be finite".to_string(),
        ));
    }

    let idx = manifest
        .clips
        .iter()
        .position(|c| c.id == clip_id)
        .ok_or_else(|| TimelineEditError::ClipNotFound(clip_id.to_string()))?;

    if is_clip_locked(manifest, &manifest.clips[idx]) {
        return Err(TimelineEditError::Locked);
    }

    let clip = &mut manifest.clips[idx];
    let clamped = if duration.is_finite() {
        duration.clamp(0.0, clip.duration * 0.5)
    } else {
        0.0
    };
    let preset = if kind == TransitionKind::None || clamped <= EPS {
        TransitionPreset::None
    } else {
        TransitionPreset::from(kind)
    };
    let next = if preset == TransitionPreset::None {
        None
    } else {
        Some(Transition {
            kind,
            placement,
            duration: clamped,
            easing: EasingType::EaseInOut,
            preset: Some(preset),
            linked: false,
        })
    };

    match placement {
        TransitionPlacement::Intro => {
            clip.intro_transition = next;
            if let Some(t) = &mut clip.outro_transition {
                t.linked = false;
            }
            if let Some(tr) = &mut clip.transitions {
                tr.linked = false;
                tr.intro = preset;
                tr.intro_duration = if preset == TransitionPreset::None {
                    0.0
                } else {
                    clamped
                };
                tr.intro_easing = EasingType::EaseInOut;
            }
        }
        TransitionPlacement::Outro => {
            clip.outro_transition = next;
            if let Some(t) = &mut clip.intro_transition {
                t.linked = false;
            }
            if let Some(tr) = &mut clip.transitions {
                tr.linked = false;
                tr.outro = preset;
                tr.outro_duration = if preset == TransitionPreset::None {
                    0.0
                } else {
                    clamped
                };
                tr.outro_easing = EasingType::EaseInOut;
            }
        }
        TransitionPlacement::Cut => clip.cut_transition = next,
    }
    Ok(())
}

/// Return clip IDs intersecting a timeline box-selection marquee.
pub fn box_select_clips(
    manifest: &ProjectManifest,
    min_time: f64,
    max_time: f64,
    track_ids: &[String],
) -> Vec<String> {
    let (lo, hi) = if min_time <= max_time {
        (min_time, max_time)
    } else {
        (max_time, min_time)
    };
    let tracks: HashSet<&str> = track_ids.iter().map(String::as_str).collect();
    manifest
        .clips
        .iter()
        .filter(|clip| {
            tracks.contains(clip.track_id.as_str())
                && intervals_overlap(clip.timeline_start, clip.timeline_end(), lo, hi)
        })
        .map(|clip| clip.id.clone())
        .collect()
}

// ---------------------------------------------------------------------------
// Shrimply-Style Frame-Grid Track Add Pipeline (`prepare_track_add`)
// ---------------------------------------------------------------------------

/// The four Video-track generated clip creation actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackAddAction {
    Text,
    Shape,
    Paint,
    Background,
}

impl TrackAddAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Shape => "Shape",
            Self::Paint => "Paint",
            Self::Background => "Background",
        }
    }

    pub const fn default_clip_name(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Shape => "Shape",
            Self::Paint => "Paint",
            Self::Background => "Background",
        }
    }

    pub const fn supports_track_kind(self, kind: TrackKind) -> bool {
        match self {
            Self::Text => matches!(kind, TrackKind::Video | TrackKind::Caption),
            Self::Shape | Self::Paint | Self::Background => matches!(kind, TrackKind::Video),
        }
    }
}

/// Pure validated insertion window produced by [`prepare_track_add`].
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedTrackAdd {
    pub track_id: String,
    pub track_name: String,
    pub track_kind: TrackKind,
    pub track_hidden: bool,
    pub start: f64,
    pub duration: f64,
}

/// Strict refusal reasons when a track add cannot proceed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TrackAddError {
    #[error("target track `{0}` not found")]
    TrackNotFound(String),
    #[error("track `{track_name}` is locked")]
    TrackLocked {
        track_id: String,
        track_name: String,
    },
    #[error("cannot add {} to track `{track_name}`", action.label())]
    IncompatibleTrackKind {
        track_name: String,
        track_kind: TrackKind,
        action: TrackAddAction,
    },
    #[error("position on track `{track_name}` is already occupied")]
    PositionOccupied {
        track_id: String,
        track_name: String,
    },
    #[error("not enough free space on track `{track_name}`")]
    InsufficientSpace {
        track_id: String,
        track_name: String,
    },
}

/// Snap a timeline timestamp (seconds) onto the project frame grid (`1 / fps`).
pub fn snap_time_to_frame_grid(time_sec: f64, fps: f64) -> f64 {
    let safe_t = if time_sec.is_finite() {
        time_sec.max(0.0)
    } else {
        0.0
    };
    let safe_fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        30.0
    };
    (safe_t * safe_fps).round() / safe_fps
}

/// Strict Shrimply-style track insertion validator and frame-grid planner:
/// 1. Validates track exists, is unlocked, and `action` is valid for `track.kind`.
/// 2. Snaps `raw_start_sec` to the project frame grid (`1 / fps`).
/// 3. Rejects with [`TrackAddError::PositionOccupied`] if any clip on `track_id`
///    already occupies the snapped start time.
/// 4. Computes `end = snap(start + default_duration_sec)` and clamps `end` to the
///    earliest subsequent clip's `timeline_start` on `track_id`.
/// 5. Never creates overflow tracks or mutates the manifest.
pub fn prepare_track_add(
    manifest: &ProjectManifest,
    track_id: &str,
    raw_start_sec: f64,
    default_duration_sec: f64,
    action: TrackAddAction,
) -> Result<PreparedTrackAdd, TrackAddError> {
    let Some(track) = manifest.tracks.iter().find(|t| t.id == track_id) else {
        return Err(TrackAddError::TrackNotFound(track_id.to_string()));
    };
    if track.locked {
        return Err(TrackAddError::TrackLocked {
            track_id: track.id.clone(),
            track_name: track.name.clone(),
        });
    }
    if !action.supports_track_kind(track.kind) {
        return Err(TrackAddError::IncompatibleTrackKind {
            track_name: track.name.clone(),
            track_kind: track.kind,
            action,
        });
    }

    let fps = if manifest.fps.is_finite() && manifest.fps > 0.0 {
        manifest.fps
    } else {
        30.0
    };
    let frame_step = 1.0 / fps;
    let start = snap_time_to_frame_grid(raw_start_sec, fps);

    // Reject if the snapped start position is already occupied by a clip on this track.
    let occupied = manifest.clips.iter().any(|clip| {
        clip.track_id == track.id
            && clip.timeline_start <= start + EPS
            && start < clip.timeline_end() - EPS
    });
    if occupied {
        return Err(TrackAddError::PositionOccupied {
            track_id: track.id.clone(),
            track_name: track.name.clone(),
        });
    }

    let default_dur = if default_duration_sec.is_finite() && default_duration_sec > 0.0 {
        default_duration_sec
    } else {
        4.0
    };
    let mut end = snap_time_to_frame_grid(start + default_dur, fps).max(start + frame_step);

    // Clamp end to the earliest clip starting strictly after `start` on this track.
    if let Some(next_start) = manifest
        .clips
        .iter()
        .filter(|clip| clip.track_id == track.id && clip.timeline_start > start + EPS)
        .map(|clip| clip.timeline_start)
        .fold(None, |acc: Option<f64>, s| Some(acc.map_or(s, |cur| cur.min(s))))
    {
        if next_start < end {
            // Floor to frame grid without exceeding next_start.
            let snapped_cap = ((next_start * fps).floor() / fps).min(next_start);
            end = if snapped_cap > start + EPS {
                snapped_cap
            } else {
                next_start
            };
        }
    }

    let duration = end - start;
    if duration < MIN_CLIP_DURATION.min(frame_step * 0.5) {
        return Err(TrackAddError::InsufficientSpace {
            track_id: track.id.clone(),
            track_name: track.name.clone(),
        });
    }

    Ok(PreparedTrackAdd {
        track_id: track.id.clone(),
        track_name: track.name.clone(),
        track_kind: track.kind,
        track_hidden: track.hidden,
        start,
        duration,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Keyframe;
    use std::collections::BTreeMap;

    fn sample_manifest() -> ProjectManifest {
        ProjectManifest {
            version: "2.0.0".to_string(),
            id: "proj-test".to_string(),
            name: "Edit Test".to_string(),
            root_dir: "/tmp/edit-test".to_string(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: vec![
                Track {
                    id: "v1".to_string(),
                    kind: TrackKind::Video,
                    name: "V1".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 0,
                    channel: Some(2),
                },
                Track {
                    id: "a1".to_string(),
                    kind: TrackKind::Audio,
                    name: "A1".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 1,
                    channel: Some(1),
                },
            ],
            clips: vec![
                Clip::new("c1", "v1", TrackKind::Video, "Clip 1", 0.0, 4.0),
                Clip::new("c2", "v1", TrackKind::Video, "Clip 2", 4.0, 4.0),
            ],
            templates: Vec::new(),
            markers: None,
            start_frame: None,
            end_frame: None,
            preview_range: None,
            color_management: None,
            default_font_family: None,
            scene: crate::scene::SceneStore::default(),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn move_clips_respects_overwrite_block_and_new_track_modes() {
        // Overwrite trims overlapping clip
        let mut m = sample_manifest();
        move_clips(&mut m, &["c1".into()], 2.0, None, CollisionMode::Overwrite).unwrap();
        let c1 = m.clips.iter().find(|c| c.id == "c1").unwrap();
        let c2 = m.clips.iter().find(|c| c.id == "c2").unwrap();
        assert!((c1.timeline_start - 2.0).abs() < 1e-6);
        assert!((c2.timeline_start - 6.0).abs() < 1e-6);
        assert!((c2.duration - 2.0).abs() < 1e-6);

        // Block rejects colliding move
        let mut m_block = sample_manifest();
        assert!(move_clips(&mut m_block, &["c1".into()], 2.0, None, CollisionMode::Block).is_err());

        // NewTrack creates a new Video track on collision
        let mut m_new = sample_manifest();
        move_clips(&mut m_new, &["c1".into()], 2.0, None, CollisionMode::NewTrack).unwrap();
        assert_eq!(m_new.tracks.len(), 3);
        let moved = m_new.clips.iter().find(|c| c.id == "c1").unwrap();
        assert_ne!(moved.track_id, "v1");
    }

    #[test]
    fn split_at_playhead_splits_clip_and_remaps_keyframes() {
        let mut m = sample_manifest();
        let mut kfs = BTreeMap::new();
        kfs.insert(
            "opacity".to_string(),
            vec![
                Keyframe {
                    id: "k1".into(),
                    time: 0.5,
                    value: 0.0,
                    easing: EasingType::Linear,
                },
                Keyframe {
                    id: "k2".into(),
                    time: 3.0,
                    value: 1.0,
                    easing: EasingType::EaseOut,
                },
            ],
        );
        m.clips[0].keyframes = Some(kfs);

        let created = split_at_playhead(&mut m, 2.0, None).unwrap();
        assert_eq!(created.len(), 1);
        let left = m.clips.iter().find(|c| c.id == "c1").unwrap();
        let right = m.clips.iter().find(|c| c.id == created[0]).unwrap();
        assert!((left.duration - 2.0).abs() < 1e-6);
        assert!((right.timeline_start - 2.0).abs() < 1e-6);
        assert!((right.source_in - 2.0).abs() < 1e-6);
        assert_eq!(left.keyframes.as_ref().unwrap()["opacity"].len(), 1);
        assert!((right.keyframes.as_ref().unwrap()["opacity"][0].time - 1.0).abs() < 1e-6);
    }

    #[test]
    fn ripple_trim_q_and_w_close_gaps_cleanly() {
        let mut m = sample_manifest();
        ripple_trim_to_playhead(&mut m, "c1", 1.5, RippleTrimSide::Start).unwrap();
        let c1 = m.clips.iter().find(|c| c.id == "c1").unwrap();
        let c2 = m.clips.iter().find(|c| c.id == "c2").unwrap();
        assert!((c1.duration - 2.5).abs() < 1e-6);
        assert!((c1.source_in - 1.5).abs() < 1e-6);
        assert!((c2.timeline_start - 2.5).abs() < 1e-6);

        let mut m2 = sample_manifest();
        ripple_trim_to_playhead(&mut m2, "c1", 2.5, RippleTrimSide::End).unwrap();
        let c1 = m2.clips.iter().find(|c| c.id == "c1").unwrap();
        let c2 = m2.clips.iter().find(|c| c.id == "c2").unwrap();
        assert!((c1.duration - 2.5).abs() < 1e-6);
        assert!((c2.timeline_start - 2.5).abs() < 1e-6);
    }

    #[test]
    fn ripple_delete_duplicate_transitions_and_box_select_work() {
        let mut m = sample_manifest();
        let removed = ripple_delete(&mut m, &["c1".into()]);
        assert_eq!(removed, vec!["c1"]);
        assert_eq!(m.clips.len(), 1);
        assert!((m.clips[0].timeline_start - 0.0).abs() < 1e-6);

        let duped = duplicate_clips(&mut m, &["c2".into()], None);
        assert_eq!(duped.len(), 1);
        assert_eq!(m.clips.len(), 2);
        assert!((m.clips[1].timeline_start - 4.0).abs() < 1e-6);

        set_intro_outro_transition(
            &mut m,
            "c2",
            TransitionPlacement::Intro,
            TransitionKind::SlideLeft,
            10.0,
        )
        .unwrap();
        assert_eq!(m.clips[0].intro_transition.as_ref().unwrap().duration, 2.0);

        let selected = box_select_clips(&m, 3.5, 5.0, &["v1".into()]);
        assert_eq!(selected.len(), 2);
    }

    #[test]
    fn review1_medium1_nan_rejected_batch_overwrite_splits_all_and_trim_new_track() {
        // 1. NaN playhead in ripple_trim_to_playhead fails cleanly without mutating clips.
        let mut m_nan = sample_manifest();
        let before = m_nan.clone();
        assert!(matches!(
            ripple_trim_to_playhead(&mut m_nan, "c1", f64::NAN, RippleTrimSide::Start),
            Err(TimelineEditError::InvalidOperation(_))
        ));
        assert!(matches!(
            ripple_trim_to_playhead(&mut m_nan, "c1", f64::INFINITY, RippleTrimSide::End),
            Err(TimelineEditError::InvalidOperation(_))
        ));
        assert_eq!(m_nan, before);

        // 2. Batch overwrite splits a long clip into 3 non-overlapping segments with unique IDs.
        let mut m_ow = sample_manifest();
        m_ow.tracks.push(Track {
            id: "v2".into(),
            kind: TrackKind::Video,
            name: "V2".into(),
            muted: false,
            hidden: false,
            locked: false,
            order: -1,
            channel: Some(3),
        });
        m_ow.clips = vec![
            Clip::new("long", "v1", TrackKind::Video, "Long", 0.0, 20.0),
            Clip::new("p1", "v2", TrackKind::Video, "P1", 2.0, 2.0),
            Clip::new("p2", "v2", TrackKind::Video, "P2", 8.0, 2.0),
        ];
        move_clips(
            &mut m_ow,
            &["p1".into(), "p2".into()],
            0.0,
            Some("v1"),
            CollisionMode::Overwrite,
        )
        .unwrap();

        let mut v1_clips: Vec<(f64, f64, String)> = m_ow
            .clips
            .iter()
            .filter(|c| c.track_id == "v1")
            .map(|c| (c.timeline_start, c.timeline_end(), c.id.clone()))
            .collect();
        v1_clips.sort_by(|a, b| a.0.total_cmp(&b.0));

        assert_eq!(v1_clips.len(), 5, "expected 3 split fragments + p1 + p2, got {v1_clips:?}");
        // Verify zero overlaps and globally unique IDs.
        let unique_ids: HashSet<&str> = v1_clips.iter().map(|(_, _, id)| id.as_str()).collect();
        assert_eq!(unique_ids.len(), 5);
        for pair in v1_clips.windows(2) {
            assert!(
                pair[0].1 <= pair[1].0 + 1e-6,
                "overlapping clips after batch overwrite: {v1_clips:?}"
            );
        }

        // 3. trim_clip with CollisionMode::NewTrack moves the trimmed clip to a fresh overflow track.
        let mut m_trim = sample_manifest();
        let initial_tracks = m_trim.tracks.len();
        trim_clip(&mut m_trim, "c1", TrimEdge::End, 6.0, CollisionMode::NewTrack).unwrap();
        assert_eq!(m_trim.tracks.len(), initial_tracks + 1);
        let c1 = m_trim.clips.iter().find(|c| c.id == "c1").unwrap();
        assert_ne!(c1.track_id, "v1");
        assert!((c1.duration - 6.0).abs() < 1e-6);
    }

    #[test]
    fn phase6_review1_high1_transitions_sync_and_split_modifier_keyframes() {
        use crate::modifiers::{
            add_audio_modifier, add_visual_modifier, evaluate_clip_property_at,
            set_clip_transitions, toggle_property_keyframe, AudioModifierEffect, ClipTransitions,
            TransitionPreset, VisualModifierEffect,
        };

        let mut m = sample_manifest();
        set_clip_transitions(
            &mut m,
            "c1",
            ClipTransitions {
                intro: TransitionPreset::CrashZoom,
                intro_duration: 0.6,
                intro_easing: EasingType::EaseOut,
                outro: TransitionPreset::Pixelate,
                outro_duration: 0.5,
                outro_easing: EasingType::EaseIn,
                linked: false,
            },
        )
        .unwrap();

        // 1. set_intro_outro_transition must synchronize clip.transitions as well.
        set_intro_outro_transition(&mut m, "c1", TransitionPlacement::Intro, TransitionKind::SlideLeft, 0.4)
            .unwrap();
        let tr = ClipTransitions::from_clip(&m.clips[0]);
        assert_eq!(tr.intro, TransitionPreset::SlideLeft);
        assert!((tr.intro_duration - 0.4).abs() < 1e-6);
        assert_eq!(tr.outro, TransitionPreset::Pixelate);
        assert!((tr.outro_duration - 0.5).abs() < 1e-6);

        // 2. Add keyframed visual & audio modifiers, then split at t=1.5s.
        let vmod_id = add_visual_modifier(
            &mut m,
            "c1",
            VisualModifierEffect::Pixelate { block_size: 10.0 },
        )
        .unwrap();
        let amod_id = add_audio_modifier(&mut m, "c1", AudioModifierEffect::Gain { db: 0.0 }).unwrap();

        let v_path = format!("modifier.{vmod_id}.block_size");
        toggle_property_keyframe(&mut m, "c1", &v_path, 0.5, 4.0, EasingType::Linear).unwrap();
        toggle_property_keyframe(&mut m, "c1", &v_path, 2.5, 24.0, EasingType::Linear).unwrap();
        let a_path = format!("modifier.{amod_id}.db");
        toggle_property_keyframe(&mut m, "c1", &a_path, 0.4, -3.0, EasingType::Linear).unwrap();
        toggle_property_keyframe(&mut m, "c1", &a_path, 2.5, 6.0, EasingType::Linear).unwrap();

        let created = split_at_playhead(&mut m, 1.5, Some(&["c1".into()])).unwrap();
        assert_eq!(created.len(), 1);
        let left = m.clips.iter().find(|c| c.id == "c1").unwrap();
        let right = m.clips.iter().find(|c| c.id == created[0]).unwrap();

        // Split clears left.outro and right.intro on BOTH legacy and clip.transitions.
        let left_tr = ClipTransitions::from_clip(left);
        let right_tr = ClipTransitions::from_clip(right);
        assert_eq!(left_tr.intro, TransitionPreset::SlideLeft);
        assert_eq!(left_tr.outro, TransitionPreset::None);
        assert_eq!(left_tr.outro_duration, 0.0);
        assert!(!left_tr.linked);
        assert_eq!(right_tr.intro, TransitionPreset::None);
        assert_eq!(right_tr.intro_duration, 0.0);
        assert_eq!(right_tr.outro, TransitionPreset::Pixelate);
        assert!(!right_tr.linked);

        // Modifier keyframes are cleanly partitioned and shifted onto right half (2.5 - 1.5 = 1.0s).
        let l_vkfs = &left.visual_modifiers[0].keyframes["block_size"];
        let r_vkfs = &right.visual_modifiers[0].keyframes["block_size"];
        assert_eq!(l_vkfs.len(), 1);
        assert!((l_vkfs[0].time - 0.5).abs() < 1e-6);
        assert_eq!(r_vkfs.len(), 1);
        assert!((r_vkfs[0].time - 1.0).abs() < 1e-6);
        assert!((evaluate_clip_property_at(right, &v_path, 1.0).unwrap() - 24.0).abs() < 1e-4);

        let l_akfs = &left.audio_modifiers[0].keyframes["db"];
        let r_akfs = &right.audio_modifiers[0].keyframes["db"];
        assert_eq!(l_akfs.len(), 1);
        assert!((l_akfs[0].time - 0.4).abs() < 1e-6);
        assert_eq!(r_akfs.len(), 1);
        assert!((r_akfs[0].time - 1.0).abs() < 1e-6);
    }

    #[test]
    fn prepare_track_add_snaps_clamps_and_rejects_occupied_or_locked() {
        let mut m = sample_manifest();
        m.clips.push(Clip::new("c3", "v1", TrackKind::Video, "Clip 3", 10.0, 2.0));

        // 1. Occupied start position is strictly rejected (no overflow).
        let err = prepare_track_add(&m, "v1", 1.2, 4.0, TrackAddAction::Background).unwrap_err();
        assert!(matches!(err, TrackAddError::PositionOccupied { .. }));

        // 2. Gap [8..10] snaps start to 30fps grid and clamps 4s default to 2s gap!
        let prep = prepare_track_add(&m, "v1", 8.01, 4.0, TrackAddAction::Background).unwrap();
        assert!((prep.start - 8.0).abs() < 1e-6);
        assert!((prep.duration - 2.0).abs() < 1e-6);

        // 3. Incompatible track kind (Background on Audio) rejected.
        let err_audio = prepare_track_add(&m, "a1", 0.0, 4.0, TrackAddAction::Background).unwrap_err();
        assert!(matches!(err_audio, TrackAddError::IncompatibleTrackKind { .. }));

        // 4. Locked track rejected.
        m.tracks[0].locked = true;
        let err_lock = prepare_track_add(&m, "v1", 14.0, 4.0, TrackAddAction::Shape).unwrap_err();
        assert!(matches!(err_lock, TrackAddError::TrackLocked { .. }));
    }
}
