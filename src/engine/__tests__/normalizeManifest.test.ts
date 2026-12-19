import { describe, expect, it } from "vitest";
import {
  channelOfTrack,
  inferStripType,
  normalizeManifest,
} from "../normalizeManifest";
import {
  DEFAULT_CLIP_TRANSFORM,
  type BlendMode,
  type Clip,
  type EffectStripType,
  type ProjectManifest,
  type StripColorTag,
  type StripFilter,
  type StripModifierType,
  type StripType,
  type Track,
} from "../../types/project";

function makeLegacyTracks(): Track[] {
  return [
    {
      id: "track-motion",
      kind: "motion_gfx",
      name: "Motion GFX",
      muted: false,
      hidden: false,
      locked: false,
      order: 0,
    },
    {
      id: "track-bcut",
      kind: "b_cut",
      name: "B-Cut",
      muted: false,
      hidden: false,
      locked: false,
      order: 1,
    },
    {
      id: "track-acut",
      kind: "a_cut",
      name: "A-Cut",
      muted: false,
      hidden: false,
      locked: false,
      order: 2,
    },
    {
      id: "track-voice",
      kind: "voice",
      name: "Voice",
      muted: false,
      hidden: false,
      locked: false,
      order: 3,
    },
  ];
}

function makeClip(overrides: Partial<Clip> & Pick<Clip, "id" | "trackId" | "kind">): Clip {
  return {
    name: overrides.id,
    timelineStart: 0,
    duration: 2,
    sourceIn: 0,
    transform: { ...DEFAULT_CLIP_TRANSFORM },
    volume: 1,
    ...overrides,
  };
}

function makeManifest(overrides: Partial<ProjectManifest> = {}): ProjectManifest {
  return {
    version: "1.0.0",
    id: "proj-test",
    name: "Test",
    rootDir: "/tmp/test",
    width: 1920,
    height: 1080,
    fps: 30,
    tracks: makeLegacyTracks(),
    clips: [],
    templates: [],
    createdAt: "2026-12-19T00:00:00Z",
    updatedAt: "2026-12-19T00:00:00Z",
    ...overrides,
  };
}

describe("channelOfTrack", () => {
  it("derives bottom-up channels from legacy order (voice=1, a_cut=2, b_cut=3, motion_gfx=4)", () => {
    const tracks = makeLegacyTracks();
    expect(channelOfTrack(tracks[0], tracks)).toBe(4);
    expect(channelOfTrack(tracks[1], tracks)).toBe(3);
    expect(channelOfTrack(tracks[2], tracks)).toBe(2);
    expect(channelOfTrack(tracks[3], tracks)).toBe(1);
  });

  it("prefers explicit positive integer channel over order derivation", () => {
    const tracks = makeLegacyTracks();
    tracks[2] = { ...tracks[2], channel: 9 };
    expect(channelOfTrack(tracks[2], tracks)).toBe(9);
  });

  it("falls back to derivation when explicit channel is invalid", () => {
    const tracks = makeLegacyTracks();
    tracks[3] = { ...tracks[3], channel: 0 };
    expect(channelOfTrack(tracks[3], tracks)).toBe(1);
  });
});

describe("inferStripType", () => {
  it("maps legacy kinds and image extensions to strip types", () => {
    expect(inferStripType({ kind: "motion_gfx" })).toBe("motion");
    expect(inferStripType({ kind: "voice" })).toBe("sound");
    expect(
      inferStripType({ kind: "b_cut", sourcePath: "assets/b-cut/still.PNG" })
    ).toBe("image");
    expect(
      inferStripType({ kind: "a_cut", sourcePath: "assets/a-cut/video.mp4" })
    ).toBe("movie");
    expect(inferStripType({ kind: "channel" })).toBe("movie");
  });
});

describe("normalizeManifest", () => {
  it("assigns unique positive channels and bumps duplicates", () => {
    const manifest = makeManifest({
      tracks: [
        { ...makeLegacyTracks()[0], id: "t-1", channel: 2 },
        { ...makeLegacyTracks()[1], id: "t-2", channel: 2 },
        { ...makeLegacyTracks()[2], id: "t-3", channel: 0 },
      ],
    });

    const normalized = normalizeManifest(manifest);
    expect(normalized.tracks.map((t) => t.channel)).toEqual([2, 3, 1]);
  });

  it("infers stripType for legacy clips while leaving unset optional fields absent", () => {
    const manifest = makeManifest({
      clips: [
        makeClip({ id: "m", trackId: "track-motion", kind: "motion_gfx" }),
        makeClip({
          id: "i",
          trackId: "track-bcut",
          kind: "b_cut",
          sourcePath: "assets/b-cut/cover.webp",
        }),
        makeClip({
          id: "v",
          trackId: "track-acut",
          kind: "a_cut",
          sourcePath: "assets/a-cut/main.mov",
        }),
        makeClip({ id: "a", trackId: "track-voice", kind: "voice" }),
      ],
    });

    const originalSnapshot = structuredClone(manifest);
    const normalized = normalizeManifest(manifest);

    // Does not mutate input
    expect(manifest).toEqual(originalSnapshot);

    expect(normalized.tracks.map((t) => t.channel)).toEqual([4, 3, 2, 1]);
    expect(normalized.clips.map((c) => c.stripType)).toEqual([
      "motion",
      "image",
      "movie",
      "sound",
    ]);
    expect(normalized.clips[0].blendMode).toBeUndefined();
    expect(normalized.clips[0].modifiers).toBeUndefined();
    expect(normalized.markers).toBeUndefined();
  });

  it("drops unknown enum values back to defaults instead of throwing", () => {
    const manifest = makeManifest({
      clips: [
        makeClip({
          id: "bad-enums",
          trackId: "track-acut",
          kind: "a_cut",
          stripType: "multicam" as StripType,
          blendMode: "linear_burn" as BlendMode,
          filter: "lanczos" as StripFilter,
          colorTag: "pink" as StripColorTag,
          effect: { type: "unknown_fx" as EffectStripType, blur: 50 },
          modifiers: [
            {
              id: "bad-mod",
              type: "equalizer" as StripModifierType,
              enabled: true,
            },
            {
              id: "ok-mod",
              type: "blur",
              enabled: true,
              blur: 4,
            },
          ],
          text: {
            text: "Hi",
            size: 40,
            color: "#FFFFFF",
            align: "justify" as "left",
            valign: "baseline" as "top",
          },
        }),
      ],
    });

    const normalized = normalizeManifest(manifest);
    const clip = normalized.clips[0];
    expect(clip.stripType).toBe("movie");
    expect(clip.blendMode).toBeUndefined();
    expect(clip.filter).toBeUndefined();
    expect(clip.colorTag).toBeUndefined();
    expect(clip.effect).toBeUndefined();
    expect(clip.modifiers).toEqual([
      { id: "ok-mod", type: "blur", enabled: true, blur: 4 },
    ]);
    expect(clip.text?.align).toBe("left");
    expect(clip.text?.valign).toBeUndefined();
  });

  it("clamps numeric fields and stably sorts markers with time >= 0", () => {
    const manifest = makeManifest({
      clips: [
        makeClip({
          id: "clamped",
          trackId: "track-acut",
          kind: "a_cut",
          duration: -3,
          transform: { x: 10, y: 20, scale: -2, rotation: 15, opacity: 1.8 },
          saturation: -0.5,
          multiply: -2,
          effect: { type: "gaussian_blur", blur: 150 },
          modifiers: [
            {
              id: "bc",
              type: "brightness_contrast",
              enabled: true,
              brightness: -5,
              contrast: 250,
            },
            {
              id: "bl",
              type: "blur",
              enabled: true,
              blur: -10,
            },
          ],
        }),
      ],
      markers: [
        { id: "m-3", name: "Late", time: 5 },
        { id: "m-1", name: "Neg A", time: -3 },
        { id: "m-2", name: "Neg B", time: 0 },
        { id: "m-4", name: "Mid", time: 2 },
      ],
    });

    const normalized = normalizeManifest(manifest);
    const clip = normalized.clips[0];
    expect(clip.duration).toBeGreaterThan(0);
    expect(clip.transform.scale).toBeGreaterThan(0);
    expect(clip.transform.opacity).toBe(1);
    expect(clip.saturation).toBe(0);
    expect(clip.multiply).toBe(0);
    expect(clip.effect?.blur).toBe(100);
    expect(clip.modifiers?.[0].brightness).toBe(-1);
    expect(clip.modifiers?.[0].contrast).toBe(100);
    expect(clip.modifiers?.[1].blur).toBe(0);
    expect(normalized.markers?.map((m) => [m.id, m.time])).toEqual([
      ["m-1", 0],
      ["m-2", 0],
      ["m-4", 2],
      ["m-3", 5],
    ]);
  });

  it("is idempotent and preserves clip ordering", () => {
    const manifest = makeManifest({
      clips: [
        makeClip({ id: "c-2", trackId: "track-bcut", kind: "b_cut", timelineStart: 5 }),
        makeClip({ id: "c-1", trackId: "track-acut", kind: "a_cut", timelineStart: 0 }),
      ],
      markers: [
        { id: "mk-b", name: "B", time: 4 },
        { id: "mk-a", name: "A", time: 1 },
      ],
    });

    const once = normalizeManifest(manifest);
    const twice = normalizeManifest(once);
    expect(twice).toEqual(once);
    expect(once.clips.map((c) => c.id)).toEqual(["c-2", "c-1"]);
  });
});
