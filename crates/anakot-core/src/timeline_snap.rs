//! Magnetic timeline snapping engine for clip edges, playhead, markers, and frame grid.

use crate::project::ProjectManifest;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapTargetKind {
    Zero,
    Playhead,
    ClipStart,
    ClipEnd,
    Marker,
    Grid,
}

#[derive(Debug, Clone)]
pub struct SnapQuery {
    pub time_sec: f64,
    pub threshold_sec: f64,
    pub playhead_sec: f64,
    pub exclude_clip_ids: Vec<String>,
    /// Optional frame rate for frame-grid snapping (e.g. `Some(manifest.fps)`).
    pub snap_to_grid_fps: Option<f64>,
    pub enabled: bool,
}

impl Default for SnapQuery {
    fn default() -> Self {
        Self {
            time_sec: 0.0,
            threshold_sec: 0.15,
            playhead_sec: 0.0,
            exclude_clip_ids: Vec::new(),
            snap_to_grid_fps: None,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnapResult {
    pub snapped_time: f64,
    pub did_snap: bool,
    pub guide_time: Option<f64>,
    pub target_kind: Option<SnapTargetKind>,
    pub target_id: Option<String>,
}

/// Compute the best magnetic snap point for `query.time_sec`.
pub fn compute_snap(manifest: &ProjectManifest, query: &SnapQuery) -> SnapResult {
    let raw = if query.time_sec.is_finite() {
        query.time_sec.max(0.0)
    } else {
        0.0
    };
    if !query.enabled || !query.threshold_sec.is_finite() || query.threshold_sec <= 0.0 {
        return SnapResult {
            snapped_time: raw,
            did_snap: false,
            guide_time: None,
            target_kind: None,
            target_id: None,
        };
    }

    let exclude: HashSet<&str> = query.exclude_clip_ids.iter().map(String::as_str).collect();
    let mut best_dist = query.threshold_sec;
    let mut best: Option<(f64, SnapTargetKind, Option<String>)> = None;

    let mut consider = |candidate: f64, kind: SnapTargetKind, id: Option<String>| {
        if !candidate.is_finite() || candidate < 0.0 {
            return;
        }
        let dist = (raw - candidate).abs();
        if dist <= best_dist {
            best_dist = dist;
            best = Some((candidate, kind, id));
        }
    };

    consider(0.0, SnapTargetKind::Zero, None);
    consider(query.playhead_sec.max(0.0), SnapTargetKind::Playhead, None);

    for clip in &manifest.clips {
        if exclude.contains(clip.id.as_str()) {
            continue;
        }
        consider(clip.timeline_start, SnapTargetKind::ClipStart, Some(clip.id.clone()));
        consider(clip.timeline_end(), SnapTargetKind::ClipEnd, Some(clip.id.clone()));
    }

    if let Some(markers) = &manifest.markers {
        for marker in markers {
            consider(marker.time, SnapTargetKind::Marker, Some(marker.id.clone()));
        }
    }

    drop(consider);

    if best.is_none() {
        if let Some(fps) = query.snap_to_grid_fps.filter(|f| f.is_finite() && *f > 0.0) {
            let grid_time = (raw * fps).round() / fps;
            if grid_time.is_finite() && grid_time >= 0.0 && (raw - grid_time).abs() <= best_dist {
                best = Some((grid_time, SnapTargetKind::Grid, None));
            }
        }
    }

    match best {
        Some((snapped_time, kind, target_id)) => SnapResult {
            snapped_time,
            did_snap: true,
            guide_time: Some(snapped_time),
            target_kind: Some(kind),
            target_id,
        },
        None => SnapResult {
            snapped_time: raw,
            did_snap: false,
            guide_time: None,
            target_kind: None,
            target_id: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Clip, Marker, Track, TrackKind};

    #[test]
    fn snaps_to_closest_clip_edge_playhead_or_marker() {
        let manifest = ProjectManifest {
            version: "2.0.0".into(),
            id: "p".into(),
            name: "Snap".into(),
            root_dir: "/tmp/s".into(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: vec![Track {
                id: "v1".into(),
                kind: TrackKind::Video,
                name: "V1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: Some(1),
            }],
            clips: vec![Clip::new("c1", "v1", TrackKind::Video, "Intro", 2.0, 3.0)],
            templates: Vec::new(),
            markers: Some(vec![Marker {
                id: "m1".into(),
                name: "Drop".into(),
                time: 7.5,
                color: None,
            }]),
            start_frame: None,
            end_frame: None,
            preview_range: None,
            color_management: None,
            default_font_family: None,
            scene: crate::scene::SceneStore::default(),
            created_at: String::new(),
            updated_at: String::new(),
        };

        let r1 = compute_snap(
            &manifest,
            &SnapQuery {
                time_sec: 4.92,
                threshold_sec: 0.15,
                playhead_sec: 1.0,
                ..Default::default()
            },
        );
        assert!(r1.did_snap);
        assert_eq!(r1.snapped_time, 5.0);
        assert_eq!(r1.target_kind, Some(SnapTargetKind::ClipEnd));
        assert_eq!(r1.target_id.as_deref(), Some("c1"));

        let r2 = compute_snap(
            &manifest,
            &SnapQuery {
                time_sec: 7.45,
                threshold_sec: 0.15,
                playhead_sec: 1.0,
                ..Default::default()
            },
        );
        assert!(r2.did_snap);
        assert_eq!(r2.target_kind, Some(SnapTargetKind::Marker));
        assert_eq!(r2.snapped_time, 7.5);

        let r_off = compute_snap(
            &manifest,
            &SnapQuery {
                time_sec: 4.92,
                threshold_sec: 0.15,
                enabled: false,
                ..Default::default()
            },
        );
        assert!(!r_off.did_snap);
        assert_eq!(r_off.snapped_time, 4.92);
    }
}
