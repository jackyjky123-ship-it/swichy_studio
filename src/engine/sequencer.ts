import {
  BLEND_MODES,
  EFFECT_STRIP_TYPES,
  STRIP_FILTERS,
  STRIP_TYPES,
  type BlendMode,
  type Clip,
  type EffectStripType,
  type ProjectManifest,
  type PropValue,
  type StripCrop,
  type StripFilter,
  type StripType,
  type TextStripData,
  type Track,
} from "../types/project";
import { resolveClipStateAtTime, type ResolvedClipState } from "./keyframes";
import { channelOfTrack, inferStripType } from "./normalizeManifest";

/** Half-open boundary epsilon shared with preview and export evaluation. */
export const BOUNDARY_EPSILON = 1e-9;

/**
 * Single-input effect strips from Blender `SEQUENCER_MT_add_effect`
 * (`space_sequencer.py`). Each requires 1 strip on a lower channel.
 */
export const SINGLE_INPUT_EFFECT_TYPES: readonly EffectStripType[] = [
  "glow",
  "gaussian_blur",
  "speed",
] as const;

/**
 * Two-input effect strips from Blender `SEQUENCER_MT_add_effect`
 * (`space_sequencer.py`). Each requires 2 strips on lower channels.
 */
export const TWO_INPUT_EFFECT_TYPES: readonly EffectStripType[] = [
  "crossfade",
  "gamma_cross",
  "wipe",
  "add",
  "subtract",
  "multiply",
  "alpha_over",
  "alpha_under",
  "color_mix",
] as const;

const STRIP_TYPE_SET = new Set<string>(STRIP_TYPES);
const EFFECT_TYPE_SET = new Set<string>(EFFECT_STRIP_TYPES);
const BLEND_MODE_SET = new Set<string>(BLEND_MODES);
const FILTER_SET = new Set<string>(STRIP_FILTERS);
const SINGLE_INPUT_SET = new Set<string>(SINGLE_INPUT_EFFECT_TYPES);
const TWO_INPUT_SET = new Set<string>(TWO_INPUT_EFFECT_TYPES);

const DEFAULT_CROP: StripCrop = { left: 0, right: 0, top: 0, bottom: 0 };

/** Evaluated effect parameters attached to an effect layer. */
export interface ResolvedEffect {
  type: EffectStripType;
  /** Progress normalized to `[0, 1]` over the effect strip's own duration. */
  progress: number;
  power?: number;
  angle?: number;
  transition?: NonNullable<Clip["effect"]>["transition"];
  blur?: number;
  speed?: number;
}

/** Fully evaluated visual, adjustment, or effect layer for one frame. */
export interface EvaluatedLayer {
  stripId: string;
  trackId: string;
  channel: number;
  kind: "visual" | "adjustment" | "effect";
  stripType: StripType;
  /** Clip-local time (`time - timelineStart`). */
  localTime: number;
  /** Keyframe-resolved transform, volume, and props. */
  state: ResolvedClipState;
  /** Compositing opacity (`state.transform.opacity`, Blender `blend_alpha`). */
  opacity: number;
  blendMode: BlendMode;
  transform: { x: number; y: number; scale: number; rotation: number };
  crop: StripCrop;
  flipX: boolean;
  flipY: boolean;
  filter: StripFilter;
  colorMatrix: { saturation: number; multiply: number };
  /** Composed CSS/Canvas2D filter string (e.g. `"brightness(1.1) blur(4px)"` or `"none"`). */
  canvasFilter: string;
  effect?: ResolvedEffect;
  sources?: { input1?: EvaluatedLayer; input2?: EvaluatedLayer };
  /** True when the strip itself is muted (visuals keep `track.muted` separate). */
  muted: boolean;
  sourcePath?: string;
  motionModule?: string;
  text?: TextStripData;
  color?: string;
  props?: Record<string, PropValue>;
}

/** Timeline marker decorated with whether it is active at the evaluated frame. */
export interface EvaluatedMarker {
  id: string;
  name: string;
  time: number;
  color?: string;
  active: boolean;
}

/** Channel bucket paired with its clips for effect-input resolution. */
export interface ChannelClips {
  track: Track;
  channel: number;
  clips: readonly Clip[];
}

/** Non-fatal evaluation diagnostic tied to a strip. */
export interface SequencerDiagnostic {
  stripId: string;
  message: string;
}

/** Output of {@link resolveEffectInputs}. */
export interface ResolvedEffectInputs {
  input1?: Clip;
  input2?: Clip;
  required: 1 | 2;
  satisfied: boolean;
  diagnostics: SequencerDiagnostic[];
}

/** Pure, deterministic description of a single rendered timeline frame. */
export interface EvaluatedFrame {
  time: number;
  channels: Array<{ track: Track; channel: number; layers: EvaluatedLayer[] }>;
  markers: EvaluatedMarker[];
  diagnostics: SequencerDiagnostic[];
}

function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.min(max, Math.max(min, value));
}

function formatFilterNumber(value: number): string {
  if (!Number.isFinite(value)) return "0";
  const rounded = Number(value.toFixed(4));
  return Object.is(rounded, -0) ? "0" : String(rounded);
}

function safeDuration(clip: Clip): number {
  return Number.isFinite(clip.duration) && clip.duration > 0
    ? clip.duration
    : 0;
}

function safeStart(clip: Clip): number {
  return Number.isFinite(clip.timelineStart) ? clip.timelineStart : 0;
}

function safeCrop(crop: StripCrop | undefined): StripCrop {
  if (!crop || typeof crop !== "object") {
    return { ...DEFAULT_CROP };
  }
  return {
    left: Number.isFinite(crop.left) ? clamp(crop.left, 0, 1) : 0,
    right: Number.isFinite(crop.right) ? clamp(crop.right, 0, 1) : 0,
    top: Number.isFinite(crop.top) ? clamp(crop.top, 0, 1) : 0,
    bottom: Number.isFinite(crop.bottom) ? clamp(crop.bottom, 0, 1) : 0,
  };
}

function safeBlendMode(blendMode: BlendMode | undefined): BlendMode {
  return typeof blendMode === "string" && BLEND_MODE_SET.has(blendMode)
    ? (blendMode as BlendMode)
    : "normal";
}

function safeFilter(filter: StripFilter | undefined): StripFilter {
  return typeof filter === "string" && FILTER_SET.has(filter)
    ? (filter as StripFilter)
    : "bilinear";
}

function safeTransform(transform: ResolvedClipState["transform"]) {
  return {
    x: Number.isFinite(transform.x) ? transform.x : 0,
    y: Number.isFinite(transform.y) ? transform.y : 0,
    scale: Number.isFinite(transform.scale) && transform.scale > 0
      ? transform.scale
      : 1,
    rotation: Number.isFinite(transform.rotation) ? transform.rotation : 0,
  };
}

function safeColorMatrix(clip: Clip): { saturation: number; multiply: number } {
  const saturation =
    typeof clip.saturation === "number" && Number.isFinite(clip.saturation)
      ? Math.max(0, clip.saturation)
      : 1;
  const multiply =
    typeof clip.multiply === "number" && Number.isFinite(clip.multiply)
      ? Math.max(0, clip.multiply)
      : 1;
  return { saturation, multiply };
}

function compareClipsByStartThenId(a: Clip, b: Clip): number {
  const startDiff = safeStart(a) - safeStart(b);
  if (startDiff !== 0) return startDiff;
  return String(a.id ?? "").localeCompare(String(b.id ?? ""));
}

/**
 * Return tracks sorted by Blender sequencer channel ascending (bottom -> top),
 * so higher channels composite later/on top. Uses {@link channelOfTrack} to
 * preserve legacy `order`-derived channels when explicit `channel` is absent.
 */
export function orderedChannels(manifest: ProjectManifest): Track[] {
  const tracks = Array.isArray(manifest?.tracks) ? manifest.tracks : [];
  if (tracks.length === 0) return [];

  return tracks
    .filter((track): track is Track => Boolean(track && typeof track === "object"))
    .map((track) => ({ track, channel: channelOfTrack(track, tracks) }))
    .sort((a, b) => {
      if (a.channel !== b.channel) return a.channel - b.channel;
      const orderA = Number.isFinite(a.track.order) ? a.track.order : 0;
      const orderB = Number.isFinite(b.track.order) ? b.track.order : 0;
      if (orderA !== orderB) return orderA - orderB;
      return String(a.track.id ?? "").localeCompare(String(b.track.id ?? ""));
    })
    .map((entry) => entry.track);
}

/**
 * Return the explicit `stripType` when valid, or infer a legacy default via
 * {@link inferStripType}.
 */
export function stripTypeOf(clip: Clip): StripType {
  if (
    clip &&
    typeof clip.stripType === "string" &&
    STRIP_TYPE_SET.has(clip.stripType)
  ) {
    return clip.stripType as StripType;
  }
  return inferStripType({
    kind: clip?.kind ?? "b_cut",
    sourcePath: clip?.sourcePath,
  });
}

/** True for strips that contribute to the visual composite stack. */
export function isVisualStrip(clip: Clip): boolean {
  if (!clip) return false;
  return stripTypeOf(clip) !== "sound";
}

/** True for strips that contribute audio (`sound`, or `movie` with audio). */
export function isAudioStrip(clip: Clip): boolean {
  if (!clip) return false;
  const type = stripTypeOf(clip);
  return type === "sound" || type === "movie";
}

/**
 * True when `time` falls within the strip's half-open active interval
 * `[timelineStart, timelineStart + duration)` using {@link BOUNDARY_EPSILON}.
 */
export function isStripActive(clip: Clip, time: number): boolean {
  if (!clip || typeof time !== "number" || !Number.isFinite(time)) return false;
  const start = clip.timelineStart;
  const duration = clip.duration;
  if (!Number.isFinite(start) || !Number.isFinite(duration) || duration <= 0) {
    return false;
  }
  const end = start + duration;
  return time >= start - BOUNDARY_EPSILON && time < end - BOUNDARY_EPSILON;
}

/**
 * Return clips active on the timeline at `time` using half-open interval rules.
 */
export function resolveActiveClips(
  clips: readonly Clip[],
  time: number
): Clip[] {
  if (!Array.isArray(clips) || clips.length === 0) return [];
  if (typeof time !== "number" || !Number.isFinite(time)) return [];
  const active: Clip[] = [];
  for (const clip of clips) {
    if (isStripActive(clip, time)) {
      active.push(clip);
    }
  }
  return active;
}

/** Return `true` when `type` is a single-input Blender effect strip. */
export function isSingleInputEffect(type: EffectStripType): boolean {
  return SINGLE_INPUT_SET.has(type);
}

/** Return `true` when `type` is a two-input Blender effect strip. */
export function isTwoInputEffect(type: EffectStripType): boolean {
  return TWO_INPUT_SET.has(type);
}

/** Number of lower-channel input strips required by `type`. */
export function requiredEffectInputs(type: EffectStripType): 1 | 2 {
  return SINGLE_INPUT_SET.has(type) ? 1 : 2;
}

/**
 * Normalized progress in `[0, 1]` over an effect strip's own duration.
 */
export function effectProgress(effectClip: Clip, time: number): number {
  const duration = safeDuration(effectClip);
  if (duration <= 0 || typeof time !== "number" || !Number.isFinite(time)) {
    return 0;
  }
  return clamp((time - safeStart(effectClip)) / duration, 0, 1);
}

/**
 * Map timeline `time` to source-local time for a `speed` effect strip:
 * `sourceLocalTime = (time - effectClip.timelineStart) * speed`.
 */
export function resolveEffectSourceTime(effectClip: Clip, time: number): number {
  if (!effectClip || typeof time !== "number" || !Number.isFinite(time)) {
    return 0;
  }
  const start = safeStart(effectClip);
  const rawSpeed = effectClip.effect?.speed;
  const speed =
    typeof rawSpeed === "number" && Number.isFinite(rawSpeed) ? rawSpeed : 1;
  const local = (time - start) * speed;
  return Object.is(local, -0) ? 0 : local;
}

/**
 * Resolve input strips for an effect strip following Blender's lower-channel
 * stacking rules (`SEQUENCER_MT_add_effect`):
 * 1. Explicit `effect.input1`/`input2` IDs referencing strips on strictly lower
 *    channels are honored first.
 * 2. Remaining input slots pick the nearest (highest lower channel) active
 *    strip below the effect strip; sound crossfades pick audio strips.
 * 3. Missing required inputs record diagnostics without throwing.
 */
export function resolveEffectInputs(
  effectClip: Clip,
  channels: readonly ChannelClips[],
  time?: number
): ResolvedEffectInputs {
  const stripId = effectClip?.id ?? "";
  const diagnostics: SequencerDiagnostic[] = [];
  const effectType = effectClip?.effect?.type;

  if (typeof effectType !== "string" || !EFFECT_TYPE_SET.has(effectType)) {
    diagnostics.push({
      stripId,
      message: `Effect strip "${stripId}" has missing or unknown effect type`,
    });
    return { required: 1, satisfied: false, diagnostics };
  }

  const typedEffect = effectType as EffectStripType;
  const required = requiredEffectInputs(typedEffect);

  const safeChannels: readonly ChannelClips[] = Array.isArray(channels)
    ? channels
    : [];
  const effectChannelEntry = safeChannels.find(
    (entry) =>
      entry.track?.id === effectClip.trackId ||
      entry.clips.some((clip) => clip.id === effectClip.id)
  );

  if (!effectChannelEntry) {
    diagnostics.push({
      stripId,
      message: `Effect strip "${stripId}" track "${effectClip.trackId}" not found in channel stack`,
    });
    return { required, satisfied: false, diagnostics };
  }

  const effectChannel = effectChannelEntry.channel;

  // Lower channels sorted highest-channel first (nearest directly below).
  const lowerClips: Clip[] = [];
  const lowerById = new Map<string, Clip>();
  const lowerChannelsDesc = safeChannels
    .filter((entry) => entry.channel < effectChannel)
    .sort((a, b) => b.channel - a.channel);

  for (const entry of lowerChannelsDesc) {
    const orderedClips = [...entry.clips].sort(compareClipsByStartThenId);
    for (const clip of orderedClips) {
      if (!clip || clip.id === effectClip.id) continue;
      lowerClips.push(clip);
      lowerById.set(clip.id, clip);
    }
  }

  let input1: Clip | undefined;
  let input2: Clip | undefined;

  const explicit1 =
    typeof effectClip.effect?.input1 === "string" &&
    effectClip.effect.input1.trim().length > 0
      ? effectClip.effect.input1
      : undefined;
  const explicit2 =
    required === 2 &&
    typeof effectClip.effect?.input2 === "string" &&
    effectClip.effect.input2.trim().length > 0
      ? effectClip.effect.input2
      : undefined;

  if (explicit1) {
    const found = lowerById.get(explicit1);
    if (found) {
      input1 = found;
    } else {
      diagnostics.push({
        stripId,
        message: `Effect "${typedEffect}" input1 "${explicit1}" not found on lower channels`,
      });
    }
  }

  if (explicit2) {
    const found = lowerById.get(explicit2);
    if (found) {
      input2 = found;
    } else {
      diagnostics.push({
        stripId,
        message: `Effect "${typedEffect}" input2 "${explicit2}" not found on lower channels`,
      });
    }
  }

  const needAuto1 = !explicit1 && !input1;
  const needAuto2 = required === 2 && !explicit2 && !input2;

  if (needAuto1 || needAuto2) {
    const activeLower =
      time === undefined
        ? lowerClips
        : lowerClips.filter((clip) => isStripActive(clip, time));

    const isCrossfade =
      typedEffect === "crossfade" || typedEffect === "gamma_cross";
    const isVoiceEffect =
      effectChannelEntry.track?.kind === "voice" || effectClip.kind === "voice";

    let candidates: Clip[];
    if (isCrossfade && isVoiceEffect) {
      candidates = activeLower.filter((clip) => stripTypeOf(clip) === "sound");
    } else {
      candidates = activeLower.filter((clip) => isVisualStrip(clip));
      if (isCrossfade && candidates.length === 0) {
        const soundCandidates = activeLower.filter(
          (clip) => stripTypeOf(clip) === "sound"
        );
        candidates =
          soundCandidates.length > 0
            ? soundCandidates
            : activeLower.filter((clip) => isAudioStrip(clip));
      }
    }

    const usedIds = new Set<string>();
    if (input1) usedIds.add(input1.id);
    if (input2) usedIds.add(input2.id);

    const pickNext = (): Clip | undefined => {
      const next = candidates.find((clip) => !usedIds.has(clip.id));
      if (next) usedIds.add(next.id);
      return next;
    };

    if (needAuto1) {
      input1 = pickNext();
    }
    if (needAuto2) {
      input2 = pickNext();
    }
  }

  const satisfied =
    required === 1 ? Boolean(input1) : Boolean(input1 && input2);

  if (!input1 && !explicit1) {
    diagnostics.push({
      stripId,
      message: `Effect "${typedEffect}" is missing input1 on lower channels`,
    });
  }
  if (required === 2 && !input2 && !explicit2) {
    diagnostics.push({
      stripId,
      message: `Effect "${typedEffect}" is missing input2 on lower channels`,
    });
  }

  return {
    ...(input1 ? { input1 } : {}),
    ...(input2 ? { input2 } : {}),
    required,
    satisfied,
    diagnostics,
  };
}

/**
 * Compose the Canvas2D / CSS filter string for a strip's enabled modifiers
 * (in stack order) plus `colorMatrix.saturation`.
 *
 * Formulas (mirrored by the FFmpeg exporter in Task 05):
 * - `brightness_contrast`: `brightness(1 + brightness) contrast(1 + contrast / 100)`
 * - `blur`: `blur(Npx)`
 * - saturation: `saturate(s)`
 *
 * Returns `"none"` when no non-identity filter terms apply so callers can
 * safely assign `ctx.filter = layer.canvasFilter`.
 */
export function canvasFilterFor(
  clip: Clip,
  _state?: ResolvedClipState
): string {
  const parts: string[] = [];

  if (Array.isArray(clip?.modifiers)) {
    for (const mod of clip.modifiers) {
      if (!mod || !mod.enabled) continue;
      if (mod.type === "brightness_contrast") {
        const b =
          typeof mod.brightness === "number" && Number.isFinite(mod.brightness)
            ? clamp(mod.brightness, -1, 1)
            : 0;
        const c =
          typeof mod.contrast === "number" && Number.isFinite(mod.contrast)
            ? clamp(mod.contrast, -100, 100)
            : 0;
        if (Math.abs(b) > 1e-6) {
          parts.push(`brightness(${formatFilterNumber(1 + b)})`);
        }
        if (Math.abs(c) > 1e-6) {
          parts.push(`contrast(${formatFilterNumber(1 + c / 100)})`);
        }
      } else if (mod.type === "blur") {
        const radius =
          typeof mod.blur === "number" && Number.isFinite(mod.blur)
            ? clamp(mod.blur, 0, 100)
            : 0;
        if (radius > 1e-6) {
          parts.push(`blur(${formatFilterNumber(radius)}px)`);
        }
      }
    }
  }

  const { saturation } = safeColorMatrix(clip);
  if (Math.abs(saturation - 1) > 1e-6) {
    parts.push(`saturate(${formatFilterNumber(saturation)})`);
  }

  return parts.length > 0 ? parts.join(" ") : "none";
}

/**
 * Return manifest markers sorted ascending by `time`, flagging markers within
 * half a frame of `time` as `active`. Does not mutate the manifest.
 */
export function markersAt(
  manifest: ProjectManifest,
  time: number
): EvaluatedMarker[] {
  const markers = Array.isArray(manifest?.markers) ? manifest.markers : [];
  if (markers.length === 0) return [];

  const fps =
    typeof manifest?.fps === "number" &&
    Number.isFinite(manifest.fps) &&
    manifest.fps > 0
      ? manifest.fps
      : 30;
  const halfFrame = 0.5 / fps;
  const validTime = typeof time === "number" && Number.isFinite(time);

  return markers
    .filter((marker) => Boolean(marker && typeof marker === "object"))
    .map((marker) => {
      const markerTime = Number.isFinite(marker.time)
        ? Math.max(0, marker.time)
        : 0;
      const active =
        validTime && Math.abs(markerTime - time) <= halfFrame + BOUNDARY_EPSILON;
      const evaluated: EvaluatedMarker = {
        id: String(marker.id ?? ""),
        name: String(marker.name ?? ""),
        time: markerTime,
        active,
      };
      if (typeof marker.color === "string" && marker.color.length > 0) {
        evaluated.color = marker.color;
      }
      return evaluated;
    })
    .sort((a, b) => a.time - b.time || a.id.localeCompare(b.id));
}

function resolveLayerState(clip: Clip, localTime: number): ResolvedClipState {
  const safeLocal = Number.isFinite(localTime)
    ? Object.is(localTime, -0)
      ? 0
      : localTime
    : 0;
  return resolveClipStateAtTime(
    {
      ...clip,
      transform: clip.transform ?? {
        x: 0,
        y: 0,
        scale: 1,
        rotation: 0,
        opacity: 1,
      },
      volume:
        typeof clip.volume === "number" && Number.isFinite(clip.volume)
          ? clip.volume
          : 1,
      keyframes: clip.keyframes && typeof clip.keyframes === "object"
        ? clip.keyframes
        : undefined,
      props: clip.props && typeof clip.props === "object"
        ? clip.props
        : undefined,
    },
    safeLocal
  );
}

function buildEvaluatedLayer(
  clip: Clip,
  channel: number,
  time: number,
  channelStack: readonly ChannelClips[],
  channelByTrackId: ReadonlyMap<string, number>,
  diagnostics: SequencerDiagnostic[],
  visiting: Set<string>,
  overrideLocalTime?: number
): EvaluatedLayer | null {
  const stripType = stripTypeOf(clip);
  const rawLocal =
    overrideLocalTime !== undefined
      ? overrideLocalTime
      : time - safeStart(clip);
  const localTime = Number.isFinite(rawLocal)
    ? Object.is(rawLocal, -0)
      ? 0
      : rawLocal
    : 0;

  const state = resolveLayerState(clip, localTime);
  const opacity = clamp(state.transform.opacity, 0, 1);
  const transform = safeTransform(state.transform);
  const colorMatrix = safeColorMatrix(clip);
  const canvasFilter = canvasFilterFor(clip, state);

  let kind: EvaluatedLayer["kind"] = "visual";
  if (stripType === "adjustment") kind = "adjustment";
  else if (stripType === "effect") kind = "effect";

  const layer: EvaluatedLayer = {
    stripId: clip.id,
    trackId: clip.trackId,
    channel,
    kind,
    stripType,
    localTime,
    state,
    opacity,
    blendMode: safeBlendMode(clip.blendMode),
    transform,
    crop: safeCrop(clip.crop),
    flipX: Boolean(clip.flipX),
    flipY: Boolean(clip.flipY),
    filter: safeFilter(clip.filter),
    colorMatrix,
    canvasFilter,
    muted: Boolean(clip.muted),
    ...(typeof clip.sourcePath === "string"
      ? { sourcePath: clip.sourcePath }
      : {}),
    ...(typeof clip.motionModule === "string"
      ? { motionModule: clip.motionModule }
      : {}),
    ...(clip.text && typeof clip.text === "object" ? { text: clip.text } : {}),
    ...(typeof clip.color === "string" ? { color: clip.color } : {}),
    ...(Object.keys(state.props).length > 0 ? { props: state.props } : {}),
  };

  if (stripType !== "effect") {
    return layer;
  }

  if (visiting.has(clip.id)) {
    diagnostics.push({
      stripId: clip.id,
      message: `Circular effect input reference detected at "${clip.id}"`,
    });
    return null;
  }

  const resolvedInputs = resolveEffectInputs(clip, channelStack, time);
  diagnostics.push(...resolvedInputs.diagnostics);

  if (!resolvedInputs.satisfied || !clip.effect?.type) {
    return null;
  }

  const effect: ResolvedEffect = {
    type: clip.effect.type,
    progress: effectProgress(clip, time),
    ...(typeof clip.effect.power === "number" && Number.isFinite(clip.effect.power)
      ? { power: clip.effect.power }
      : {}),
    ...(typeof clip.effect.angle === "number" && Number.isFinite(clip.effect.angle)
      ? { angle: clip.effect.angle }
      : {}),
    ...(clip.effect.transition !== undefined
      ? { transition: clip.effect.transition }
      : {}),
    ...(typeof clip.effect.blur === "number" && Number.isFinite(clip.effect.blur)
      ? { blur: clip.effect.blur }
      : {}),
    ...(typeof clip.effect.speed === "number" && Number.isFinite(clip.effect.speed)
      ? { speed: clip.effect.speed }
      : {}),
  };

  visiting.add(clip.id);
  const sources: NonNullable<EvaluatedLayer["sources"]> = {};

  if (resolvedInputs.input1) {
    const input1Channel =
      channelByTrackId.get(resolvedInputs.input1.trackId) ?? 1;
    const speedLocalTime =
      effect.type === "speed"
        ? resolveEffectSourceTime(clip, time)
        : undefined;
    const evaluated1 = buildEvaluatedLayer(
      resolvedInputs.input1,
      input1Channel,
      time,
      channelStack,
      channelByTrackId,
      diagnostics,
      visiting,
      speedLocalTime
    );
    if (evaluated1) {
      sources.input1 = evaluated1;
    }
  }

  if (resolvedInputs.input2) {
    const input2Channel =
      channelByTrackId.get(resolvedInputs.input2.trackId) ?? 1;
    const evaluated2 = buildEvaluatedLayer(
      resolvedInputs.input2,
      input2Channel,
      time,
      channelStack,
      channelByTrackId,
      diagnostics,
      visiting
    );
    if (evaluated2) {
      sources.input2 = evaluated2;
    }
  }

  visiting.delete(clip.id);

  const inputsSatisfied =
    resolvedInputs.required === 1
      ? Boolean(sources.input1)
      : Boolean(sources.input1 && sources.input2);

  if (!inputsSatisfied) {
    return null;
  }

  layer.effect = effect;
  layer.sources = sources;
  return layer;
}

/**
 * Pure, deterministic evaluation of a `ProjectManifest` at timeline `time`.
 * Orders renderable (non-hidden) channels bottom -> top (ascending channel),
 * resolves active strips and lower-channel effect inputs, evaluates keyframes
 * and modifier filters, and attaches marker states and diagnostics.
 */
export function evaluateFrame(
  manifest: ProjectManifest,
  time: number
): EvaluatedFrame {
  const safeTime = typeof time === "number" && Number.isFinite(time) ? time : 0;
  const tracks = Array.isArray(manifest?.tracks) ? manifest.tracks : [];
  const clips = Array.isArray(manifest?.clips) ? manifest.clips : [];

  const sortedTracks = orderedChannels(manifest);
  const channelByTrackId = new Map<string, number>();
  const clipsByTrackId = new Map<string, Clip[]>();

  for (const clip of clips) {
    if (!clip || typeof clip !== "object" || typeof clip.trackId !== "string") {
      continue;
    }
    const existing = clipsByTrackId.get(clip.trackId);
    if (existing) existing.push(clip);
    else clipsByTrackId.set(clip.trackId, [clip]);
  }

  // Only non-hidden channels participate in visual rendering and effect input lookup.
  const renderableChannels: ChannelClips[] = [];
  for (const track of sortedTracks) {
    const channel = channelOfTrack(track, tracks);
    channelByTrackId.set(track.id, channel);
    if (track.hidden) continue;
    const trackClips = (clipsByTrackId.get(track.id) ?? []).slice().sort(
      compareClipsByStartThenId
    );
    renderableChannels.push({ track, channel, clips: trackClips });
  }

  const diagnostics: SequencerDiagnostic[] = [];
  const evaluatedChannels: EvaluatedFrame["channels"] = [];

  for (const entry of renderableChannels) {
    const layers: EvaluatedLayer[] = [];
    for (const clip of entry.clips) {
      if (!isStripActive(clip, safeTime)) continue;
      if (!isVisualStrip(clip)) continue;
      const layer = buildEvaluatedLayer(
        clip,
        entry.channel,
        safeTime,
        renderableChannels,
        channelByTrackId,
        diagnostics,
        new Set<string>()
      );
      if (layer) {
        layers.push(layer);
      }
    }
    evaluatedChannels.push({
      track: entry.track,
      channel: entry.channel,
      layers,
    });
  }

  return {
    time: safeTime,
    channels: evaluatedChannels,
    markers: markersAt(manifest, safeTime),
    diagnostics,
  };
}
