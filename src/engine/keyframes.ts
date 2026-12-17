import type {
  Clip,
  ClipTransform,
  EasingType,
  Keyframe,
  KeyframableProperty,
  PropValue,
} from "../types/project";

/**
 * Resolved per-clip state at a local clip time.
 * `props` contains the clip's static props with keyframed `prop.<key>`
 * values overriding them.
 */
export interface ResolvedClipState {
  transform: ClipTransform;
  volume: number;
  props: Record<string, PropValue>;
}

function clamp01(t: number): number {
  if (!Number.isFinite(t)) return t > 0 ? 1 : 0;
  return Math.min(1, Math.max(0, t));
}

/**
 * Apply one of the 5 supported easing curves to a normalized progress value.
 * Input `t` is clamped to [0, 1]. All curves return 0 at t=0 and 1 at t=1
 * (except future curves); `spring` may overshoot 1 in between.
 */
export function applyEasing(easing: EasingType, t: number): number {
  const c = clamp01(t);
  switch (easing) {
    case "linear":
      return c;
    case "easeIn":
      return c * c * c;
    case "easeOut": {
      const inv = 1 - c;
      return 1 - inv * inv * inv;
    }
    case "easeInOut":
      return c < 0.5
        ? 4 * c * c * c
        : 1 - Math.pow(-2 * c + 2, 3) / 2;
    case "spring": {
      // Deterministic under-damped spring: starts at 0, overshoots 1,
      // settles asymptotically; pinned to exactly 1 at the end.
      if (c <= 0) return 0;
      if (c >= 1) return 1;
      return 1 - Math.exp(-6 * c) * Math.cos(10 * c);
    }
    default:
      return c;
  }
}

function sortKeyframes(keyframes: Keyframe[]): Keyframe[] {
  // Stable sort preserving original order for equal timestamps.
  return keyframes
    .map((kf, index) => ({ kf, index }))
    .sort((a, b) => a.kf.time - b.kf.time || a.index - b.index)
    .map((entry) => entry.kf);
}

/**
 * Evaluate a keyframe track at `time` (clip-local seconds).
 * - Empty/no keyframes returns `fallback`.
 * - Unsorted input is handled (sorted copy, inputs are not mutated).
 * - Before the first / after the last keyframe the endpoint value is held.
 * - Segment easing comes from the starting keyframe.
 */
export function evaluateKeyframes(
  keyframes: Keyframe[],
  time: number,
  fallback: number
): number {
  if (!keyframes || keyframes.length === 0) return fallback;
  if (keyframes.length === 1) return keyframes[0].value;

  const sorted = sortKeyframes(keyframes);
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  if (time <= first.time) return first.value;
  if (time >= last.time) return last.value;

  for (let i = 0; i < sorted.length - 1; i++) {
    const a = sorted[i];
    const b = sorted[i + 1];
    if (time < a.time || time > b.time) continue;
    if (time === a.time) return a.value;
    if (time === b.time) return b.value;
    const span = b.time - a.time;
    if (span <= 0) return b.value;
    const u = (time - a.time) / span;
    const eased = applyEasing(a.easing, u);
    return a.value + (b.value - a.value) * eased;
  }
  return fallback;
}

/**
 * Find a keyframe within `toleranceSec` of `time`.
 * Returns the nearest candidate (first encountered on ties), or undefined.
 */
export function findKeyframeAtTime(
  keyframes: Keyframe[],
  time: number,
  toleranceSec = 0.05
): Keyframe | undefined {
  if (!keyframes || keyframes.length === 0) return undefined;
  const tolerance = Number.isFinite(toleranceSec) ? Math.max(0, toleranceSec) : 0;
  let best: Keyframe | undefined;
  let bestDistance = Number.POSITIVE_INFINITY;
  for (const kf of keyframes) {
    const distance = Math.abs(kf.time - time);
    if (distance <= tolerance + 1e-9 && distance < bestDistance) {
      best = kf;
      bestDistance = distance;
    }
  }
  return best;
}

function resolveTransform(clip: Clip, localTime: number): ClipTransform {
  const keyframes = clip.keyframes ?? {};
  const base = clip.transform;
  return {
    x: evaluateKeyframes(keyframes.x ?? [], localTime, base.x),
    y: evaluateKeyframes(keyframes.y ?? [], localTime, base.y),
    scale: evaluateKeyframes(keyframes.scale ?? [], localTime, base.scale),
    rotation: evaluateKeyframes(keyframes.rotation ?? [], localTime, base.rotation),
    opacity: evaluateKeyframes(keyframes.opacity ?? [], localTime, base.opacity),
  };
}

/**
 * Resolve a clip's transform, volume, and props at a clip-local time.
 * Built-in transform properties and volume come from keyframe tracks when
 * present (falling back to static clip values). `prop.<key>` keyframe tracks
 * override the corresponding value in `clip.props`.
 */
export function resolveClipStateAtTime(
  clip: Clip,
  localTime: number
): ResolvedClipState {
  const transform = resolveTransform(clip, localTime);
  const keyframes = clip.keyframes ?? {};
  const volume = evaluateKeyframes(
    keyframes.volume ?? [],
    localTime,
    typeof clip.volume === "number" ? clip.volume : 1
  );

  const props: Record<string, PropValue> = { ...(clip.props ?? {}) };
  const entries = Object.entries(keyframes) as [
    KeyframableProperty,
    Keyframe[] | undefined,
  ][];
  for (const [property, frames] of entries) {
    if (!property.startsWith("prop.") || !frames || frames.length === 0) continue;
    const key = property.slice("prop.".length);
    if (!key) continue;
    const existing = props[key];
    const fallback = typeof existing === "number" ? existing : 0;
    props[key] = evaluateKeyframes(frames, localTime, fallback);
  }

  return { transform, volume, props };
}
