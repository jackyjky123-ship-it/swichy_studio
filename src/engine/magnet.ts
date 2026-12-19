import type { Clip, Marker } from "../types/project";

export type SnapTargetType =
  | "playhead"
  | "clipStart"
  | "clipEnd"
  | "zero"
  | "marker"
  | "currentFrame"
  | "frameRange";

export interface SnapGuide {
  time: number;
  target: SnapTargetType;
  targetClipId?: string;
  edge: "start" | "end";
}

export type SnapCandidateClip = Pick<Clip, "id" | "timelineStart" | "duration"> &
  Partial<Pick<Clip, "trackId" | "kind" | "stripType" | "muted">>;

export interface MagneticSnapOptions {
  /** Id of the dragged clip; excluded from neighbor candidates. */
  clipId: string;
  /** Optional track id of the dragged clip (used when `allChannels` is false). */
  trackId?: string;
  /** Original timelineStart of the dragged clip before the drag. */
  originalStart: number;
  /** Raw drag delta in seconds. */
  delta: number;
  /** Duration of the dragged clip in seconds. */
  duration: number;
  /** All timeline clips (dragged clip is ignored by id). */
  clips: ReadonlyArray<SnapCandidateClip>;
  playheadTime?: number | null;
  /** Max snap distance in seconds (e.g. pixels / pixelsPerSecond). */
  threshold: number;
  /** Include 0.0s as a snap target (default true). */
  snapToZero?: boolean;
  /** Timeline markers eligible for marker snapping. */
  markers?: readonly Marker[];
  /** Snap to marker times when markers are provided (default true when markers passed). */
  snapToMarkers?: boolean;
  /** Emit playhead snap candidates as `"currentFrame"` (default false -> `"playhead"`). */
  snapToCurrentFrame?: boolean;
  /** Snap to timeline range start (0) and end (default false). */
  snapToFrameRange?: boolean;
  /** Skip muted clips as snap candidates (default false). */
  ignoreMuted?: boolean;
  /** Skip sound strips as snap candidates (default false). */
  ignoreSound?: boolean;
  /**
   * When explicitly `false`, only snap to clips on the same channel (`trackId`).
   * When `true` or omitted (default), snap to clips on all channels.
   */
  allChannels?: boolean;
}

export interface MagneticSnapResult {
  /** Delta to apply (equals input delta when not snapped). */
  delta: number;
  /** Resulting timelineStart = originalStart + delta. */
  start: number;
  snapped: boolean;
  /** Which edge of the dragged clip snapped. */
  edge: "start" | "end" | null;
  guideTime: number | null;
  targetType: SnapTargetType | null;
  targetClipId: string | null;
  guides: SnapGuide[];
}

interface SnapTarget {
  time: number;
  type: SnapTargetType;
  clipId?: string;
}

/**
 * Compute magnetic snapping for a dragged clip's left/right edges against
 * the playhead, neighbor clip start/end edges (excluding the dragged clip),
 * and 0.0s. Chooses the nearest candidate within `threshold` seconds.
 * When nothing is in range, returns the original delta unchanged.
 */
export function computeMagneticSnap(options: MagneticSnapOptions): MagneticSnapResult {
  const {
    clipId,
    originalStart,
    delta,
    duration,
    clips,
    playheadTime,
    threshold,
  } = options;

  const rawStart = originalStart + delta;
  const maxDistance = Number.isFinite(threshold) ? Math.max(0, threshold) : 0;

  const draggedTrackId =
    options.trackId ??
    clips.find((clip) => clip.id === clipId)?.trackId;

  const targets: SnapTarget[] = [];
  if (typeof playheadTime === "number" && Number.isFinite(playheadTime)) {
    targets.push({
      time: playheadTime,
      type: options.snapToCurrentFrame ? "currentFrame" : "playhead",
    });
  }

  let frameEnd = 0;
  for (const clip of clips) {
    if (clip.id === clipId) continue;
    if (
      !Number.isFinite(clip.timelineStart) ||
      !Number.isFinite(clip.duration)
    ) {
      continue;
    }
    const end = clip.timelineStart + clip.duration;
    if (end > frameEnd) frameEnd = end;
  }

  if (options.snapToFrameRange) {
    targets.push({ time: 0, type: "frameRange" });
    if (frameEnd > 0) {
      targets.push({ time: frameEnd, type: "frameRange" });
    }
  } else if (options.snapToZero !== false) {
    targets.push({ time: 0, type: "zero" });
  }

  for (const clip of clips) {
    if (clip.id === clipId) continue;
    if (
      !Number.isFinite(clip.timelineStart) ||
      !Number.isFinite(clip.duration)
    ) {
      continue;
    }
    const end = clip.timelineStart + clip.duration;

    if (options.ignoreMuted && clip.muted) continue;
    if (options.ignoreSound) {
      const isSound =
        clip.stripType === "sound" || (!clip.stripType && clip.kind === "voice");
      if (isSound) continue;
    }
    if (
      options.allChannels === false &&
      draggedTrackId !== undefined &&
      clip.trackId !== draggedTrackId
    ) {
      continue;
    }

    targets.push({
      time: clip.timelineStart,
      type: "clipStart",
      clipId: clip.id,
    });
    targets.push({
      time: end,
      type: "clipEnd",
      clipId: clip.id,
    });
  }

  if (options.snapToMarkers !== false && Array.isArray(options.markers)) {
    for (const marker of options.markers) {
      if (!marker || !Number.isFinite(marker.time)) continue;
      targets.push({ time: marker.time, type: "marker" });
    }
  }

  const edges: Array<{ edge: "start" | "end"; offset: number }> = [
    { edge: "start", offset: 0 },
    { edge: "end", offset: duration },
  ];

  interface BestSnap {
    edge: "start" | "end";
    target: SnapTarget;
    diff: number;
    distance: number;
  }

  let best: BestSnap | null = null;
  for (const candidateEdge of edges) {
    const edgeTime = rawStart + candidateEdge.offset;
    for (const target of targets) {
      const diff = target.time - edgeTime;
      const distance = Math.abs(diff);
      if (distance > maxDistance + 1e-9) continue;
      if (!best || distance < best.distance - 1e-12) {
        best = {
          edge: candidateEdge.edge,
          target,
          diff,
          distance,
        };
      }
    }
  }

  if (!best) {
    return {
      delta,
      start: rawStart,
      snapped: false,
      edge: null,
      guideTime: null,
      targetType: null,
      targetClipId: null,
      guides: [],
    };
  }

  const snappedDelta = delta + best.diff;
  const start = originalStart + snappedDelta;
  const guide: SnapGuide = {
    time: best.target.time,
    target: best.target.type,
    edge: best.edge,
    ...(best.target.clipId ? { targetClipId: best.target.clipId } : {}),
  };

  return {
    delta: snappedDelta,
    start,
    snapped: true,
    edge: best.edge,
    guideTime: best.target.time,
    targetType: best.target.type,
    targetClipId: best.target.clipId ?? null,
    guides: [guide],
  };
}

/** Convert a pixel snap radius into seconds given the timeline zoom. */
export function pixelThresholdToSeconds(
  pixelThreshold: number,
  pixelsPerSecond: number
): number {
  if (!Number.isFinite(pixelsPerSecond) || pixelsPerSecond <= 0) return 0;
  if (!Number.isFinite(pixelThreshold)) return 0;
  return Math.max(0, pixelThreshold) / pixelsPerSecond;
}
