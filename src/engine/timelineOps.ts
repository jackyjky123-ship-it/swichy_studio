import type {
  Clip,
  EasingType,
  Keyframe,
  KeyframableProperty,
} from "../types/project";
import { evaluateKeyframes } from "./keyframes";

export const MIN_CLIP_DURATION = 0.05;

const EPSILON = 1e-9;
let fallbackIdCounter = 0;

/**
 * Generate a unique id prefix_uuid. Works in browser, Node and jsdom;
 * falls back to a timestamp/counter/random string if crypto.randomUUID
 * is unavailable.
 */
export function generateId(prefix = "id"): string {
  const cryptoObj =
    typeof globalThis !== "undefined" ? globalThis.crypto : undefined;
  if (cryptoObj && typeof cryptoObj.randomUUID === "function") {
    try {
      return `${prefix}_${cryptoObj.randomUUID()}`;
    } catch {
      // fall through to deterministic fallback
    }
  }
  fallbackIdCounter += 1;
  const random = Math.random().toString(36).slice(2, 10);
  return `${prefix}_${Date.now().toString(36)}_${fallbackIdCounter}_${random}`;
}

function cloneKeyframesMap(
  map?: Partial<Record<KeyframableProperty, Keyframe[]>>
): Partial<Record<KeyframableProperty, Keyframe[]>> | undefined {
  if (!map) return undefined;
  const next: Partial<Record<KeyframableProperty, Keyframe[]>> = {};
  const entries = Object.entries(map) as [
    KeyframableProperty,
    Keyframe[] | undefined,
  ][];
  for (const [property, frames] of entries) {
    if (frames) next[property] = frames.map((kf) => ({ ...kf }));
  }
  return next;
}

/** Deep-enough immutable copy of a clip (transform, props, keyframes, peaks). */
export function cloneClip(clip: Clip): Clip {
  const next: Clip = {
    ...clip,
    transform: { ...clip.transform },
  };
  if (clip.props) next.props = { ...clip.props };
  const keyframes = cloneKeyframesMap(clip.keyframes);
  if (keyframes) next.keyframes = keyframes;
  if (clip.waveformPeaks) next.waveformPeaks = [...clip.waveformPeaks];
  return next;
}

function byTime(a: Keyframe, b: Keyframe): number {
  return a.time - b.time;
}

function propertyFallback(clip: Clip, property: KeyframableProperty): number {
  switch (property) {
    case "x":
      return clip.transform.x;
    case "y":
      return clip.transform.y;
    case "scale":
      return clip.transform.scale;
    case "rotation":
      return clip.transform.rotation;
    case "opacity":
      return clip.transform.opacity;
    case "volume":
      return clip.volume;
    default: {
      if (property.startsWith("prop.")) {
        const value = clip.props?.[property.slice("prop.".length)];
        return typeof value === "number" ? value : 0;
      }
      return 0;
    }
  }
}

export interface SplitResult {
  clips: Clip[];
  /** Original clip id (left half); undefined when no split occurred. */
  leftId?: string;
  /** New right-half clip id; undefined when no split occurred. */
  rightId?: string;
}

function uniqueClipId(clips: Clip[], preferred?: string): string {
  const existing = new Set(clips.map((clip) => clip.id));
  if (preferred && !existing.has(preferred)) return preferred;
  let id = generateId("clip");
  while (existing.has(id)) id = generateId("clip");
  return id;
}

function partitionKeyframes(
  clip: Clip,
  offset: number
): {
  left?: Partial<Record<KeyframableProperty, Keyframe[]>>;
  right?: Partial<Record<KeyframableProperty, Keyframe[]>>;
} {
  if (!clip.keyframes) return {};
  const leftMap: Partial<Record<KeyframableProperty, Keyframe[]>> = {};
  const rightMap: Partial<Record<KeyframableProperty, Keyframe[]>> = {};
  const entries = Object.entries(clip.keyframes) as [
    KeyframableProperty,
    Keyframe[] | undefined,
  ][];

  for (const [property, frames] of entries) {
    if (!frames || frames.length === 0) continue;
    const sorted = [...frames].sort(byTime);
    const exact = sorted.find(
      (kf) => Math.abs(kf.time - offset) <= EPSILON
    );
    const left: Keyframe[] = [];
    const right: Keyframe[] = [];

    if (exact) {
      for (const kf of sorted) {
        if (kf.time <= offset + EPSILON) left.push({ ...kf });
      }
      for (const kf of sorted) {
        if (kf.time >= offset - EPSILON) {
          right.push({
            ...kf,
            id: Math.abs(kf.time - offset) <= EPSILON
              ? generateId("kf")
              : kf.id,
            time: Math.max(0, kf.time - offset),
          });
        }
      }
    } else {
      const boundaryValue = evaluateKeyframes(
        sorted,
        offset,
        propertyFallback(clip, property)
      );
      const previous = [...sorted].reverse().find((kf) => kf.time < offset);
      const boundaryEasing: EasingType = (previous ?? sorted[0]).easing;

      for (const kf of sorted) {
        if (kf.time < offset - EPSILON) left.push({ ...kf });
      }
      left.push({
        id: generateId("kf"),
        time: offset,
        value: boundaryValue,
        easing: boundaryEasing,
      });

      right.push({
        id: generateId("kf"),
        time: 0,
        value: boundaryValue,
        easing: boundaryEasing,
      });
      for (const kf of sorted) {
        if (kf.time > offset + EPSILON) {
          right.push({ ...kf, time: kf.time - offset });
        }
      }
    }

    left.sort(byTime);
    right.sort(byTime);
    if (left.length > 0) leftMap[property] = left;
    if (right.length > 0) rightMap[property] = right;
  }

  return {
    left: Object.keys(leftMap).length > 0 ? leftMap : undefined,
    right: Object.keys(rightMap).length > 0 ? rightMap : undefined,
  };
}

/**
 * Split the clip `clipId` at timeline time `atTime` into two clips.
 * Boundary splits within MIN_CLIP_DURATION of either edge are no-ops that
 * return the original `clips` array and no ids.
 *
 * The left half keeps the original id and timelineStart; the right half gets
 * a new unique id, starts at `timelineStart + offset`, has duration
 * `originalDuration - offset`, and (for media kinds) `sourceIn + offset`.
 * Keyframes are clip-local; they are partitioned and shifted, inserting
 * boundary keyframes where needed so both halves preserve the animated
 * state at the split point.
 */
export function splitClipAtTime(
  clips: Clip[],
  clipId: string,
  atTime: number,
  newClipId?: string
): SplitResult {
  const index = clips.findIndex((clip) => clip.id === clipId);
  if (index < 0) return { clips };

  const clip = clips[index];
  const offset = atTime - clip.timelineStart;
  if (
    !Number.isFinite(offset) ||
    offset < MIN_CLIP_DURATION - EPSILON ||
    clip.duration - offset < MIN_CLIP_DURATION - EPSILON
  ) {
    return { clips };
  }

  const left = cloneClip(clip);
  const right = cloneClip(clip);

  const rightId = uniqueClipId(clips, newClipId);
  left.id = clip.id;
  left.duration = offset;

  right.id = rightId;
  right.timelineStart = clip.timelineStart + offset;
  right.duration = clip.duration - offset;
  if (clip.kind !== "motion_gfx") {
    right.sourceIn = clip.sourceIn + offset;
  }

  const partitioned = partitionKeyframes(clip, offset);
  if (clip.keyframes) {
    if (partitioned.left) left.keyframes = partitioned.left;
    else delete left.keyframes;
    if (partitioned.right) right.keyframes = partitioned.right;
    else delete right.keyframes;
  }

  const nextClips = [
    ...clips.slice(0, index),
    left,
    right,
    ...clips.slice(index + 1),
  ];
  return { clips: nextClips, leftId: left.id, rightId: right.id };
}

/** Remove clips with ids in `clipIds`; returns a new array. */
export function deleteClips(clips: Clip[], clipIds: string[]): Clip[] {
  if (clipIds.length === 0) return clips;
  const remove = new Set(clipIds);
  return clips.filter((clip) => !remove.has(clip.id));
}

export interface TrimOptions {
  /** Minimum resulting duration; defaults to MIN_CLIP_DURATION. */
  minDuration?: number;
}

function clampNumber(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function shiftAndClampKeyframes(
  keyframes: Partial<Record<KeyframableProperty, Keyframe[]>> | undefined,
  shift: number,
  duration: number
): Partial<Record<KeyframableProperty, Keyframe[]>> | undefined {
  if (!keyframes) return undefined;
  const result: Partial<Record<KeyframableProperty, Keyframe[]>> = {};
  const entries = Object.entries(keyframes) as [
    KeyframableProperty,
    Keyframe[] | undefined,
  ][];
  const maxTime = Math.max(0, duration);
  for (const [property, frames] of entries) {
    if (!frames) continue;
    result[property] = frames
      .map((kf) => ({
        ...kf,
        time: clampNumber(kf.time + shift, 0, maxTime),
      }))
      .sort(byTime);
  }
  return result;
}

/**
 * Trim the start or end edge of a clip to `newTime` (a timeline time).
 * - "start": `newTime` is the new timeline start. Clamped to >= 0, >= 0
 *   sourceIn, and so duration stays >= minDuration. timelineStart, duration,
 *   and sourceIn update; keyframes shift and clamp.
 * - "end": `newTime` is the new timeline end. Duration is clamped to
 *   minDuration and `sourceDuration - sourceIn` when sourceDuration is set.
 *   Keyframes are clamped into [0, duration].
 */
export function trimClipEdge(
  clip: Clip,
  edge: "start" | "end",
  newTime: number,
  opts: TrimOptions = {}
): Clip {
  const requestedMin = opts.minDuration ?? MIN_CLIP_DURATION;
  const minDuration = Number.isFinite(requestedMin)
    ? Math.max(0.0001, requestedMin)
    : MIN_CLIP_DURATION;

  if (edge === "start") {
    const oldStart = clip.timelineStart;
    const oldEnd = oldStart + clip.duration;
    const sourceIn = Math.max(0, clip.sourceIn);
    const lower = Math.max(0, oldStart - sourceIn);
    const upper = oldEnd - minDuration;
    if (lower > upper) return cloneClip(clip);

    const requested = Number.isFinite(newTime) ? newTime : oldStart;
    const newStart = clampNumber(requested, lower, upper);
    const delta = newStart - oldStart;
    const newDuration = oldEnd - newStart;

    const next = cloneClip(clip);
    next.timelineStart = newStart;
    next.duration = newDuration;
    next.sourceIn = Math.max(0, sourceIn + delta);
    if (clip.keyframes) {
      next.keyframes = shiftAndClampKeyframes(
        clip.keyframes,
        -delta,
        newDuration
      );
    }
    return next;
  }

  const start = clip.timelineStart;
  const sourceIn = Math.max(0, clip.sourceIn);
  let maxDuration = Number.POSITIVE_INFINITY;
  if (clip.sourceDuration !== undefined) {
    const remaining = clip.sourceDuration - sourceIn;
    if (remaining < minDuration) return cloneClip(clip);
    maxDuration = remaining;
  }

  const minEnd = start + minDuration;
  const maxEnd = Number.isFinite(maxDuration)
    ? start + maxDuration
    : Number.POSITIVE_INFINITY;
  const requested = Number.isFinite(newTime) ? newTime : start + clip.duration;
  const clampedEnd = clampNumber(requested, minEnd, maxEnd);
  const newDuration = clampedEnd - start;

  const next = cloneClip(clip);
  next.sourceIn = sourceIn;
  next.duration = newDuration;
  if (clip.keyframes) {
    next.keyframes = shiftAndClampKeyframes(
      clip.keyframes,
      0,
      newDuration
    );
  }
  return next;
}

/** Move a clip to a new timeline start (clamped >= 0). */
export function moveClip(clip: Clip, newStart: number): Clip {
  const next = cloneClip(clip);
  next.timelineStart = Number.isFinite(newStart)
    ? Math.max(0, newStart)
    : clip.timelineStart;
  return next;
}

/** Insert or replace (by keyframe id) a keyframe; array stays sorted by time. */
export function upsertKeyframe(
  clip: Clip,
  property: KeyframableProperty,
  keyframe: Keyframe
): Clip {
  const next = cloneClip(clip);
  const map = next.keyframes ?? {};
  const frames = map[property] ? [...map[property]!] : [];
  const index = frames.findIndex((kf) => kf.id === keyframe.id);
  if (index >= 0) frames[index] = { ...keyframe };
  else frames.push({ ...keyframe });
  frames.sort(byTime);
  map[property] = frames;
  next.keyframes = map;
  return next;
}

/** Remove a keyframe by id; removes the property entry when it becomes empty. */
export function removeKeyframe(
  clip: Clip,
  property: KeyframableProperty,
  keyframeId: string
): Clip {
  const next = cloneClip(clip);
  if (!next.keyframes || !next.keyframes[property]) return next;
  const frames = next.keyframes[property]!.filter(
    (kf) => kf.id !== keyframeId
  );
  if (frames.length === 0) {
    delete next.keyframes[property];
    if (Object.keys(next.keyframes).length === 0) delete next.keyframes;
  } else {
    frames.sort(byTime);
    next.keyframes[property] = frames;
  }
  return next;
}

/** Change a keyframe's local time; array stays sorted by time. */
export function retimeKeyframe(
  clip: Clip,
  property: KeyframableProperty,
  keyframeId: string,
  newTime: number
): Clip {
  const next = cloneClip(clip);
  const frames = next.keyframes?.[property];
  if (!frames) return next;
  const index = frames.findIndex((kf) => kf.id === keyframeId);
  if (index < 0) return next;
  frames[index] = { ...frames[index], time: newTime };
  frames.sort(byTime);
  return next;
}

/** Maximum (timelineStart + duration) across clips, or 0 when empty. */
export function getTimelineDuration(clips: Clip[]): number {
  let max = 0;
  for (const clip of clips) {
    const end = clip.timelineStart + clip.duration;
    if (Number.isFinite(end) && end > max) max = end;
  }
  return max;
}
