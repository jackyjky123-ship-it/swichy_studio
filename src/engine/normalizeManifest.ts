import {
  BLEND_MODES,
  EFFECT_STRIP_TYPES,
  STRIP_COLOR_TAGS,
  STRIP_FILTERS,
  STRIP_MODIFIER_TYPES,
  STRIP_TYPES,
  TEXT_ALIGNS,
  TEXT_VALIGNS,
  WIPE_TRANSITIONS,
  type BlendMode,
  type Clip,
  type EffectStripType,
  type Marker,
  type ProjectManifest,
  type StripColorTag,
  type StripEffect,
  type StripFilter,
  type StripModifier,
  type StripModifierType,
  type StripType,
  type TextAlign,
  type TextStripData,
  type TextValign,
  type Track,
  type WipeTransition,
} from "../types/project";

const STRIP_TYPE_SET = new Set<string>(STRIP_TYPES);
const EFFECT_TYPE_SET = new Set<string>(EFFECT_STRIP_TYPES);
const BLEND_MODE_SET = new Set<string>(BLEND_MODES);
const MODIFIER_TYPE_SET = new Set<string>(STRIP_MODIFIER_TYPES);
const FILTER_SET = new Set<string>(STRIP_FILTERS);
const COLOR_TAG_SET = new Set<string>(STRIP_COLOR_TAGS);
const WIPE_TRANSITION_SET = new Set<string>(WIPE_TRANSITIONS);
const TEXT_ALIGN_SET = new Set<string>(TEXT_ALIGNS);
const TEXT_VALIGN_SET = new Set<string>(TEXT_VALIGNS);

const IMAGE_EXTENSIONS = [
  ".png",
  ".jpg",
  ".jpeg",
  ".webp",
  ".gif",
  ".bmp",
  ".svg",
  ".tif",
  ".tiff",
  ".avif",
  ".ico",
] as const;

const MIN_DURATION = 0.001;
const MIN_SCALE = 0.001;

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function isPositiveInt(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isFinite(value) &&
    Number.isInteger(value) &&
    value >= 1
  );
}

function hasImageExtension(sourcePath: string | undefined): boolean {
  if (!sourcePath) return false;
  const clean = sourcePath.split(/[?#]/, 1)[0].toLowerCase();
  return IMAGE_EXTENSIONS.some((ext) => clean.endsWith(ext));
}

/**
 * Infer the default Blender-style `stripType` for a legacy clip that lacks one:
 * `motion_gfx` -> `"motion"`, `voice` -> `"sound"`, image `sourcePath` -> `"image"`,
 * otherwise `"movie"`.
 */
export function inferStripType(
  clip: Pick<Clip, "kind" | "sourcePath">
): StripType {
  if (clip.kind === "motion_gfx") return "motion";
  if (clip.kind === "voice") return "sound";
  if (hasImageExtension(clip.sourcePath)) return "image";
  return "movie";
}

function legacyDerivedChannels(tracks: readonly Track[]): Map<string, number> {
  const indexed = tracks.map((track, index) => ({ track, index }));
  indexed.sort((a, b) => {
    const orderA = Number.isFinite(a.track.order) ? a.track.order : 0;
    const orderB = Number.isFinite(b.track.order) ? b.track.order : 0;
    if (orderA !== orderB) return orderA - orderB;
    return a.index - b.index;
  });

  const result = new Map<string, number>();
  const total = indexed.length;
  for (let i = 0; i < total; i++) {
    result.set(indexed[i].track.id, total - i);
  }
  return result;
}

/**
 * Return the 1-based sequencer channel for `track`.
 * Explicit positive integer `channel` always wins; otherwise channels are
 * derived from `order` ascending so the top track gets the highest channel
 * (for default tracks: voice=1, a_cut=2, b_cut=3, motion_gfx=4).
 */
export function channelOfTrack(track: Track, tracks: readonly Track[]): number {
  if (typeof track.channel === "number" && Number.isFinite(track.channel)) {
    const floored = Math.floor(track.channel);
    if (floored >= 1) return floored;
  }

  const indexed = tracks.map((item, index) => ({ item, index }));
  indexed.sort((a, b) => {
    const orderA = Number.isFinite(a.item.order) ? a.item.order : 0;
    const orderB = Number.isFinite(b.item.order) ? b.item.order : 0;
    if (orderA !== orderB) return orderA - orderB;
    return a.index - b.index;
  });

  const foundIndex = indexed.findIndex(
    (entry) => entry.item === track || entry.item.id === track.id
  );
  if (foundIndex === -1) return 1;
  return indexed.length - foundIndex;
}

function normalizeTracks(tracks: readonly Track[]): Track[] {
  const derived = legacyDerivedChannels(tracks);
  const used = new Set<number>();
  const assigned = new Array<number>(tracks.length);

  // Pass 1: honor explicit valid channels first, bumping duplicates to next free integer.
  for (let i = 0; i < tracks.length; i++) {
    const raw = tracks[i].channel;
    if (typeof raw === "number" && Number.isFinite(raw) && Math.floor(raw) >= 1) {
      let candidate = Math.floor(raw);
      while (used.has(candidate)) {
        candidate += 1;
      }
      used.add(candidate);
      assigned[i] = candidate;
    }
  }

  // Pass 2: assign legacy-derived channels to tracks without an explicit one.
  for (let i = 0; i < tracks.length; i++) {
    if (isPositiveInt(assigned[i])) continue;
    let candidate = derived.get(tracks[i].id) ?? tracks.length - i;
    if (candidate < 1) candidate = 1;
    while (used.has(candidate)) {
      candidate += 1;
    }
    used.add(candidate);
    assigned[i] = candidate;
  }

  return tracks.map((track, i) => ({
    ...track,
    channel: assigned[i],
  }));
}

function normalizeEffect(effect: StripEffect | undefined): StripEffect | undefined {
  if (!effect || typeof effect !== "object") return undefined;
  if (typeof effect.type !== "string" || !EFFECT_TYPE_SET.has(effect.type)) {
    return undefined;
  }

  const normalized: StripEffect = {
    ...effect,
    type: effect.type as EffectStripType,
  };

  if (effect.transition !== undefined) {
    if (
      typeof effect.transition === "string" &&
      WIPE_TRANSITION_SET.has(effect.transition)
    ) {
      normalized.transition = effect.transition as WipeTransition;
    } else {
      delete normalized.transition;
    }
  }

  if (effect.blur !== undefined) {
    normalized.blur = Number.isFinite(effect.blur)
      ? clamp(effect.blur, 0, 100)
      : 0;
  }

  return normalized;
}

function normalizeText(text: TextStripData | undefined): TextStripData | undefined {
  if (!text || typeof text !== "object") return undefined;

  const normalized: TextStripData = {
    ...text,
    align:
      typeof text.align === "string" && TEXT_ALIGN_SET.has(text.align)
        ? (text.align as TextAlign)
        : "left",
  };

  if (text.valign !== undefined) {
    if (typeof text.valign === "string" && TEXT_VALIGN_SET.has(text.valign)) {
      normalized.valign = text.valign as TextValign;
    } else {
      delete normalized.valign;
    }
  }

  return normalized;
}

function normalizeModifiers(
  modifiers: readonly StripModifier[] | undefined
): StripModifier[] | undefined {
  if (!Array.isArray(modifiers)) return undefined;

  const kept: StripModifier[] = [];
  for (const mod of modifiers) {
    if (!mod || typeof mod !== "object") continue;
    if (typeof mod.type !== "string" || !MODIFIER_TYPE_SET.has(mod.type)) {
      continue;
    }
    const next: StripModifier = {
      ...mod,
      type: mod.type as StripModifierType,
    };
    if (next.brightness !== undefined) {
      next.brightness = Number.isFinite(next.brightness)
        ? clamp(next.brightness, -1, 1)
        : 0;
    }
    if (next.contrast !== undefined) {
      next.contrast = Number.isFinite(next.contrast)
        ? clamp(next.contrast, -100, 100)
        : 0;
    }
    if (next.blur !== undefined) {
      next.blur = Number.isFinite(next.blur) ? clamp(next.blur, 0, 100) : 0;
    }
    kept.push(next);
  }

  if (modifiers.length === 0) return [];
  return kept.length > 0 ? kept : undefined;
}

function normalizeClip(clip: Clip): Clip {
  const next: Clip = { ...clip };

  // Duration > 0
  next.duration =
    Number.isFinite(clip.duration) && clip.duration > 0
      ? clip.duration
      : MIN_DURATION;

  // Transform clamping (opacity 0..1, scale > 0)
  const transform = clip.transform ?? {
    x: 0,
    y: 0,
    scale: 1,
    rotation: 0,
    opacity: 1,
  };
  next.transform = {
    ...transform,
    scale: Number.isFinite(transform.scale)
      ? Math.max(MIN_SCALE, transform.scale)
      : 1,
    opacity: Number.isFinite(transform.opacity)
      ? clamp(transform.opacity, 0, 1)
      : 1,
  };

  // Enum validation / fallback
  if (
    typeof clip.stripType === "string" &&
    STRIP_TYPE_SET.has(clip.stripType)
  ) {
    next.stripType = clip.stripType as StripType;
  } else {
    next.stripType = inferStripType(clip);
  }

  if (clip.blendMode !== undefined) {
    if (
      typeof clip.blendMode === "string" &&
      BLEND_MODE_SET.has(clip.blendMode)
    ) {
      next.blendMode = clip.blendMode as BlendMode;
    } else {
      delete next.blendMode;
    }
  }

  if (clip.filter !== undefined) {
    if (typeof clip.filter === "string" && FILTER_SET.has(clip.filter)) {
      next.filter = clip.filter as StripFilter;
    } else {
      delete next.filter;
    }
  }

  if (clip.colorTag !== undefined) {
    if (typeof clip.colorTag === "string" && COLOR_TAG_SET.has(clip.colorTag)) {
      next.colorTag = clip.colorTag as StripColorTag;
    } else {
      delete next.colorTag;
    }
  }

  if (clip.effect !== undefined) {
    const effect = normalizeEffect(clip.effect);
    if (effect) next.effect = effect;
    else delete next.effect;
  }

  if (clip.text !== undefined) {
    const text = normalizeText(clip.text);
    if (text) next.text = text;
    else delete next.text;
  }

  if (clip.modifiers !== undefined) {
    const modifiers = normalizeModifiers(clip.modifiers);
    if (modifiers !== undefined) next.modifiers = modifiers;
    else delete next.modifiers;
  }

  if (clip.saturation !== undefined) {
    next.saturation = Number.isFinite(clip.saturation)
      ? Math.max(0, clip.saturation)
      : 1;
  }

  if (clip.multiply !== undefined) {
    next.multiply = Number.isFinite(clip.multiply)
      ? Math.max(0, clip.multiply)
      : 1;
  }

  return next;
}

function normalizeMarkers(
  markers: readonly Marker[] | undefined
): Marker[] | undefined {
  if (!Array.isArray(markers)) return undefined;
  return markers
    .map((marker) => ({
      ...marker,
      time: Number.isFinite(marker.time) ? Math.max(0, marker.time) : 0,
    }))
    .sort((a, b) => a.time - b.time);
}

/**
 * Return a normalized copy of `manifest` without mutating the input.
 * Safe to run repeatedly: `normalizeManifest(normalizeManifest(m))` deep-equals
 * `normalizeManifest(m)`.
 */
export function normalizeManifest(manifest: ProjectManifest): ProjectManifest {
  const next: ProjectManifest = {
    ...manifest,
    tracks: normalizeTracks(manifest.tracks),
    clips: manifest.clips.map(normalizeClip),
  };

  if (manifest.markers !== undefined) {
    const markers = normalizeMarkers(manifest.markers);
    if (markers !== undefined) next.markers = markers;
    else delete next.markers;
  }

  return next;
}
