import type { Clip } from "../types/project";

export type SnapTargetType = "playhead" | "clipStart" | "clipEnd" | "zero";

export interface SnapGuide {
  time: number;
  target: SnapTargetType;
  targetClipId?: string;
  edge: "start" | "end";
}

export interface MagneticSnapOptions {
  /** Id of the dragged clip; excluded from neighbor candidates. */
  clipId: string;
  /** Original timelineStart of the dragged clip before the drag. */
  originalStart: number;
  /** Raw drag delta in seconds. */
  delta: number;
  /** Duration of the dragged clip in seconds. */
  duration: number;
  /** All timeline clips (dragged clip is ignored by id). */
  clips: ReadonlyArray<Pick<Clip, "id" | "timelineStart" | "duration">>;
  playheadTime?: number | null;
  /** Max snap distance in seconds (e.g. pixels / pixelsPerSecond). */
  threshold: number;
  /** Include 0.0s as a snap target (default true). */
  snapToZero?: boolean;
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

  const targets: SnapTarget[] = [];
  if (
    typeof playheadTime === "number" &&
    Number.isFinite(playheadTime)
  ) {
    targets.push({ time: playheadTime, type: "playhead" });
  }
  if (options.snapToZero !== false) {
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
    targets.push({
      time: clip.timelineStart,
      type: "clipStart",
      clipId: clip.id,
    });
    targets.push({
      time: clip.timelineStart + clip.duration,
      type: "clipEnd",
      clipId: clip.id,
    });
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
