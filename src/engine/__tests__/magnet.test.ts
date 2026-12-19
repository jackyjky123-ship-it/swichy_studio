import { describe, expect, it } from "vitest";
import {
  computeMagneticSnap,
  pixelThresholdToSeconds,
  type MagneticSnapOptions,
} from "../magnet";
import {
  DEFAULT_CLIP_TRANSFORM,
  type Clip,
} from "../../types/project";

function makeClip(
  id: string,
  timelineStart: number,
  duration: number
): Clip {
  return {
    id,
    trackId: "track-bcut",
    kind: "b_cut",
    name: id,
    timelineStart,
    duration,
    sourceIn: 0,
    transform: { ...DEFAULT_CLIP_TRANSFORM },
    volume: 1,
  };
}

function baseOptions(
  overrides: Partial<MagneticSnapOptions> = {}
): MagneticSnapOptions {
  return {
    clipId: "dragged",
    originalStart: 5,
    delta: 0,
    duration: 2,
    clips: [],
    playheadTime: null,
    threshold: 0.25,
    ...overrides,
  };
}

describe("computeMagneticSnap", () => {
  it("snaps dragged start edge to the playhead", () => {
    const result = computeMagneticSnap(
      baseOptions({ originalStart: 5, delta: 2.9, playheadTime: 8 })
    );
    expect(result.snapped).toBe(true);
    expect(result.edge).toBe("start");
    expect(result.targetType).toBe("playhead");
    expect(result.guideTime).toBe(8);
    expect(result.start).toBeCloseTo(8, 9);
    expect(result.delta).toBeCloseTo(3, 9);
    expect(result.guides).toHaveLength(1);
  });

  it("snaps dragged end edge to the playhead", () => {
    const result = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 2,
        duration: 2,
        playheadTime: 9.1,
      })
    );
    expect(result.snapped).toBe(true);
    expect(result.edge).toBe("end");
    expect(result.targetType).toBe("playhead");
    expect(result.start).toBeCloseTo(7.1, 9);
  });

  it("snaps to neighbor clip start and end edges", () => {
    const neighbor = makeClip("neighbor", 10, 4);
    const toStart = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 4.9,
        clips: [neighbor],
      })
    );
    expect(toStart.snapped).toBe(true);
    expect(toStart.targetType).toBe("clipStart");
    expect(toStart.targetClipId).toBe("neighbor");
    expect(toStart.guideTime).toBe(10);
    expect(toStart.start).toBeCloseTo(10, 9);

    const toEnd = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 7,
        duration: 2,
        clips: [neighbor],
      })
    );
    // end edge at 5+7+2 = 14 -> neighbor end 14
    expect(toEnd.snapped).toBe(true);
    expect(toEnd.edge).toBe("end");
    expect(toEnd.targetType).toBe("clipEnd");
    expect(toEnd.targetClipId).toBe("neighbor");
    expect(toEnd.start).toBeCloseTo(12, 9);
  });

  it("snaps to 0.0s", () => {
    const result = computeMagneticSnap(
      baseOptions({ originalStart: 0.2, delta: -0.1 })
    );
    expect(result.snapped).toBe(true);
    expect(result.targetType).toBe("zero");
    expect(result.guideTime).toBe(0);
    expect(result.start).toBeCloseTo(0, 9);
    expect(result.delta).toBeCloseTo(-0.2, 9);
  });

  it("does not snap to itself when its own edge is the only candidate", () => {
    const dragged = makeClip("dragged", 5, 2);
    const result = computeMagneticSnap(
      baseOptions({
        clipId: "dragged",
        originalStart: 5,
        delta: 0.02,
        clips: [dragged],
        threshold: 0.1,
        snapToZero: false,
      })
    );
    expect(result.snapped).toBe(false);
    expect(result.delta).toBe(0.02);
    expect(result.start).toBeCloseTo(5.02, 9);
  });

  it("ignores other clips and does not snap to own edges even in clip list", () => {
    const dragged = makeClip("dragged", 5, 2);
    const result = computeMagneticSnap(
      baseOptions({
        clipId: "dragged",
        originalStart: 5,
        delta: 0.01,
        clips: [dragged],
        threshold: 1,
        snapToZero: false,
      })
    );
    // If it snapped to itself, delta would become 0 and snapped true.
    expect(result.snapped).toBe(false);
    expect(result.delta).toBe(0.01);
  });

  it("chooses the nearest candidate when multiple are within threshold", () => {
    const neighbor = makeClip("neighbor", 10, 2);
    const result = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 4.8, // start at 9.8; neighbor start 10 (dist .2), playhead 9.9 (dist .1)
        clips: [neighbor],
        playheadTime: 9.9,
        threshold: 0.5,
      })
    );
    expect(result.targetType).toBe("playhead");
    expect(result.guideTime).toBe(9.9);
    expect(result.start).toBeCloseTo(9.9, 9);
  });

  it("returns the original delta and no guides when nothing is within threshold", () => {
    const neighbor = makeClip("neighbor", 20, 2);
    const result = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 1.234,
        clips: [neighbor],
        playheadTime: 12,
        threshold: 0.1,
      })
    );
    expect(result.snapped).toBe(false);
    expect(result.delta).toBe(1.234);
    expect(result.start).toBeCloseTo(6.234, 9);
    expect(result.edge).toBeNull();
    expect(result.guideTime).toBeNull();
    expect(result.targetType).toBeNull();
    expect(result.guides).toEqual([]);
  });

  it("respects the threshold boundary", () => {
    const atThreshold = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 0.25,
        playheadTime: 5.5,
        threshold: 0.25,
      })
    );
    expect(atThreshold.snapped).toBe(true);
    expect(atThreshold.start).toBeCloseTo(5.5, 9);

    const outside = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 0.8,
        playheadTime: 5.5,
        threshold: 0.25,
        snapToZero: false,
      })
    );
    expect(outside.snapped).toBe(false);
  });

  it("can disable zero snapping", () => {
    const result = computeMagneticSnap(
      baseOptions({
        originalStart: 0.1,
        delta: 0,
        snapToZero: false,
      })
    );
    expect(result.snapped).toBe(false);
  });

  it("snaps to marker times when markers are enabled", () => {
    const markers = [{ id: "m1", name: "Beat", time: 7.5 }];
    const snapped = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 2.4,
        markers,
        snapToMarkers: true,
        snapToZero: false,
      })
    );
    expect(snapped.snapped).toBe(true);
    expect(snapped.targetType).toBe("marker");
    expect(snapped.guideTime).toBeCloseTo(7.5, 9);
    expect(snapped.start).toBeCloseTo(7.5, 9);

    const disabled = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 2.4,
        markers,
        snapToMarkers: false,
        snapToZero: false,
      })
    );
    expect(disabled.snapped).toBe(false);
  });

  it("emits currentFrame target type when snapToCurrentFrame is true", () => {
    const result = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 2.9,
        playheadTime: 8,
        snapToCurrentFrame: true,
      })
    );
    expect(result.snapped).toBe(true);
    expect(result.targetType).toBe("currentFrame");
    expect(result.guideTime).toBe(8);
  });

  it("snaps to timeline frame range start (0) and end", () => {
    const neighbor = makeClip("n", 4, 8); // end at 12
    const toStart = computeMagneticSnap(
      baseOptions({
        originalStart: 0.15,
        delta: 0,
        clips: [neighbor],
        snapToFrameRange: true,
      })
    );
    expect(toStart.snapped).toBe(true);
    expect(toStart.targetType).toBe("frameRange");
    expect(toStart.guideTime).toBe(0);

    const toEnd = computeMagneticSnap(
      baseOptions({
        originalStart: 9.8,
        delta: 0,
        duration: 2.1, // end at 11.9 -> frameEnd 12
        clips: [neighbor],
        snapToFrameRange: true,
        threshold: 0.25,
      })
    );
    expect(toEnd.snapped).toBe(true);
    expect(toEnd.edge).toBe("end");
    expect(toEnd.targetType).toBe("frameRange");
    expect(toEnd.guideTime).toBe(12);
  });

  it("restricts candidates to the same channel when allChannels is false", () => {
    const sameTrack: Clip = { ...makeClip("same", 15, 2), trackId: "track-a" };
    const otherTrack: Clip = { ...makeClip("other", 8, 2), trackId: "track-b" };
    const dragged: Clip = { ...makeClip("dragged", 5, 2), trackId: "track-a" };

    const sameOnly = computeMagneticSnap(
      baseOptions({
        clipId: "dragged",
        originalStart: 5,
        delta: 2.9, // start at 7.9, end at 9.9 (near otherTrack 8, far from sameTrack 15)
        clips: [dragged, sameTrack, otherTrack],
        allChannels: false,
        snapToZero: false,
      })
    );
    expect(sameOnly.snapped).toBe(false);

    const allCh = computeMagneticSnap(
      baseOptions({
        clipId: "dragged",
        originalStart: 5,
        delta: 2.9,
        clips: [dragged, sameTrack, otherTrack],
        allChannels: true,
        snapToZero: false,
      })
    );
    expect(allCh.snapped).toBe(true);
    expect(allCh.targetClipId).toBe("other");
  });

  it("ignores muted and sound clips when requested", () => {
    const mutedClip: Clip = { ...makeClip("muted", 8, 2), muted: true };
    const soundClip: Clip = {
      ...makeClip("sound", 8.1, 2),
      kind: "voice",
      stripType: "sound",
    };

    const skipMuted = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 2.9,
        clips: [mutedClip],
        ignoreMuted: true,
        snapToZero: false,
      })
    );
    expect(skipMuted.snapped).toBe(false);

    const skipSound = computeMagneticSnap(
      baseOptions({
        originalStart: 5,
        delta: 3,
        clips: [soundClip],
        ignoreSound: true,
        snapToZero: false,
      })
    );
    expect(skipSound.snapped).toBe(false);
  });
});

describe("pixelThresholdToSeconds", () => {
  it("converts pixels to seconds using zoom and guards invalid zoom", () => {
    expect(pixelThresholdToSeconds(12, 120)).toBeCloseTo(0.1, 9);
    expect(pixelThresholdToSeconds(10, 0)).toBe(0);
    expect(pixelThresholdToSeconds(10, -5)).toBe(0);
  });
});
