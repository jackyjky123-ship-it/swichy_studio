import { describe, expect, it } from "vitest";
import {
  applyEasing,
  evaluateKeyframes,
  findKeyframeAtTime,
  resolveClipStateAtTime,
} from "../keyframes";
import {
  DEFAULT_CLIP_TRANSFORM,
  EASING_TYPES,
  type Clip,
  type EasingType,
  type Keyframe,
} from "../../types/project";

function kf(
  id: string,
  time: number,
  value: number,
  easing: EasingType = "linear"
): Keyframe {
  return { id, time, value, easing };
}

function makeClip(overrides: Partial<Clip> = {}): Clip {
  return {
    id: "clip-1",
    trackId: "track-motion",
    kind: "motion_gfx",
    name: "Test Clip",
    timelineStart: 0,
    duration: 5,
    sourceIn: 0,
    transform: { ...DEFAULT_CLIP_TRANSFORM },
    volume: 1,
    ...overrides,
  };
}

describe("applyEasing", () => {
  it("returns 0 at t=0 and 1 at t=1 for all five easings", () => {
    for (const easing of EASING_TYPES) {
      expect(applyEasing(easing, 0)).toBeCloseTo(0, 6);
      expect(applyEasing(easing, 1)).toBeCloseTo(1, 6);
    }
  });

  it("clamps t below 0 and above 1", () => {
    for (const easing of EASING_TYPES) {
      expect(applyEasing(easing, -2)).toBeCloseTo(0, 6);
      expect(applyEasing(easing, 2)).toBeCloseTo(1, 6);
    }
  });

  it("linear is identity", () => {
    expect(applyEasing("linear", 0.25)).toBeCloseTo(0.25, 6);
    expect(applyEasing("linear", 0.75)).toBeCloseTo(0.75, 6);
  });

  it("easeIn starts slow and easeOut starts fast", () => {
    expect(applyEasing("easeIn", 0.5)).toBeLessThan(0.5);
    expect(applyEasing("easeOut", 0.5)).toBeGreaterThan(0.5);
    // Symmetric around 0.5 for cubic curves
    expect(applyEasing("easeIn", 0.5) + applyEasing("easeOut", 0.5)).toBeCloseTo(
      1,
      6
    );
  });

  it("easeInOut is slow-fast-slow and symmetric", () => {
    expect(applyEasing("easeInOut", 0.25)).toBeLessThan(0.25);
    expect(applyEasing("easeInOut", 0.5)).toBeCloseTo(0.5, 6);
    expect(applyEasing("easeInOut", 0.75)).toBeGreaterThan(0.75);
    expect(applyEasing("easeInOut", 0.25) + applyEasing("easeInOut", 0.75)).toBeCloseTo(
      1,
      6
    );
  });

  it("spring overshoots past 1 in the middle and settles exactly at 1", () => {
    let peak = 0;
    for (let i = 0; i <= 100; i++) {
      const value = applyEasing("spring", i / 100);
      peak = Math.max(peak, value);
    }
    expect(peak).toBeGreaterThan(1);
    expect(applyEasing("spring", 1)).toBe(1);
    expect(applyEasing("spring", 0)).toBe(0);
  });

  it("is deterministic for identical inputs", () => {
    for (const easing of EASING_TYPES) {
      expect(applyEasing(easing, 0.37)).toBe(applyEasing(easing, 0.37));
    }
  });
});

describe("evaluateKeyframes", () => {
  it("returns fallback when empty", () => {
    expect(evaluateKeyframes([], 1, 42)).toBe(42);
  });

  it("returns the only keyframe's value regardless of time", () => {
    const frames = [kf("a", 1, 7)];
    expect(evaluateKeyframes(frames, -5, 0)).toBe(7);
    expect(evaluateKeyframes(frames, 1, 0)).toBe(7);
    expect(evaluateKeyframes(frames, 99, 0)).toBe(7);
  });

  it("holds first value before first and last after last", () => {
    const frames = [kf("a", 1, 10), kf("b", 2, 20)];
    expect(evaluateKeyframes(frames, 0, -1)).toBe(10);
    expect(evaluateKeyframes(frames, 5, -1)).toBe(20);
  });

  it("interpolates with the starting keyframe's easing", () => {
    const frames = [
      kf("a", 0, 0, "linear"),
      kf("b", 1, 10, "easeIn"),
      kf("c", 2, 20, "linear"),
    ];
    expect(evaluateKeyframes(frames, 0.5, 0)).toBeCloseTo(5, 6);
    expect(evaluateKeyframes(frames, 1.5, 0)).toBeCloseTo(
      10 + 10 * applyEasing("easeIn", 0.5),
      6
    );
    expect(evaluateKeyframes(frames, 1.99, 0)).toBeCloseTo(
      10 + 10 * applyEasing("easeIn", 0.99),
      6
    );
  });

  it("handles unsorted keyframes without mutating input", () => {
    const frames = [kf("c", 2, 20), kf("a", 0, 0), kf("b", 1, 10)];
    const originalOrder = frames.map((f) => f.id);
    expect(evaluateKeyframes(frames, 0.5, 0)).toBeCloseTo(5, 6);
    expect(frames.map((f) => f.id)).toEqual(originalOrder);
  });

  it("returns exact keyframe values at keyframe times", () => {
    const frames = [
      kf("a", 0, 0, "spring"),
      kf("b", 1, 100, "spring"),
      kf("c", 2, -5, "linear"),
    ];
    expect(evaluateKeyframes(frames, 0, 99)).toBe(0);
    expect(evaluateKeyframes(frames, 1, 99)).toBe(100);
    expect(evaluateKeyframes(frames, 2, 99)).toBe(-5);
  });

  it("handles duplicate-timestamp keyframes without NaN", () => {
    const frames = [kf("a", 0, 0), kf("b", 0, 5), kf("c", 1, 10)];
    const value = evaluateKeyframes(frames, 0, 0);
    expect(Number.isFinite(value)).toBe(true);
    expect(evaluateKeyframes(frames, 0.5, 0)).toBeCloseTo(
      evaluateKeyframes([kf("b", 0, 5), kf("c", 1, 10)], 0.5, 0),
      6
    );
  });
});

describe("resolveClipStateAtTime", () => {
  it("falls back to static transform, volume, and props with no keyframes", () => {
    const clip = makeClip({
      transform: { x: 10, y: 20, scale: 1.5, rotation: 45, opacity: 0.5 },
      volume: 0.8,
      props: { headline: "Hello", accentWidth: 8, showSubtitle: true },
    });
    const state = resolveClipStateAtTime(clip, 1);
    expect(state.transform).toEqual({
      x: 10,
      y: 20,
      scale: 1.5,
      rotation: 45,
      opacity: 0.5,
    });
    expect(state.volume).toBe(0.8);
    expect(state.props).toEqual({
      headline: "Hello",
      accentWidth: 8,
      showSubtitle: true,
    });
  });

  it("evaluates built-in transform and volume keyframe tracks", () => {
    const clip = makeClip({
      transform: { ...DEFAULT_CLIP_TRANSFORM, x: 100 },
      volume: 0.2,
      keyframes: {
        x: [kf("x1", 0, 0), kf("x2", 2, 100)],
        opacity: [kf("o1", 0, 0, "easeOut"), kf("o2", 1, 1)],
        volume: [kf("v1", 0, 1), kf("v2", 4, 0)],
      },
    });
    const state = resolveClipStateAtTime(clip, 1);
    expect(state.transform.x).toBeCloseTo(50, 6);
    expect(state.transform.opacity).toBeCloseTo(
      applyEasing("easeOut", 1),
      6
    );
    expect(state.volume).toBeCloseTo(0.75, 6);
    // Un-keyframed properties keep static values
    expect(state.transform.y).toBe(0);
    expect(state.transform.scale).toBe(1);
  });

  it("overrides clip.props with keyframed prop.<key> values while keeping others", () => {
    const clip = makeClip({
      props: { accentWidth: 8, headline: "Title", showSubtitle: true },
      keyframes: {
        "prop.accentWidth": [
          kf("p1", 0, 0),
          kf("p2", 2, 16),
        ],
        "prop.count": [kf("c1", 0, 5), kf("c2", 2, 15)],
      },
    });
    const state = resolveClipStateAtTime(clip, 1);
    expect(state.props.accentWidth).toBe(8);
    expect(state.props["count" as keyof typeof state.props]).toBe(10);
    expect(state.props.headline).toBe("Title");
    expect(state.props.showSubtitle).toBe(true);
  });

  it("does not mutate the clip", () => {
    const keyframes = {
      x: [kf("x1", 0, 0), kf("x2", 1, 100)],
      "prop.accentWidth": [kf("p1", 0, 4), kf("p2", 1, 12)],
    };
    const clip = makeClip({ props: { accentWidth: 8 }, keyframes });
    const snapshot = JSON.stringify(clip);
    resolveClipStateAtTime(clip, 0.5);
    expect(JSON.stringify(clip)).toBe(snapshot);
  });
});

describe("findKeyframeAtTime", () => {
  const frames = [kf("a", 0.5, 1), kf("b", 1.0, 2), kf("c", 1.04, 3)];

  it("finds the nearest keyframe within tolerance", () => {
    expect(findKeyframeAtTime(frames, 0.52, 0.05)?.id).toBe("a");
    expect(findKeyframeAtTime(frames, 0.98, 0.05)?.id).toBe("b");
    // c is closer to 1.03 than b
    expect(findKeyframeAtTime(frames, 1.03, 0.05)?.id).toBe("c");
  });

  it("returns undefined when nothing is within tolerance or empty", () => {
    expect(findKeyframeAtTime(frames, 3, 0.05)).toBeUndefined();
    expect(findKeyframeAtTime([], 0, 1)).toBeUndefined();
  });

  it("finds exact matches with zero tolerance", () => {
    expect(findKeyframeAtTime(frames, 1.0, 0)?.id).toBe("b");
    expect(findKeyframeAtTime(frames, 1.0001, 0)).toBeUndefined();
  });

  it("uses a sensible default tolerance", () => {
    expect(findKeyframeAtTime(frames, 1.01)?.id).toBe("b");
    expect(findKeyframeAtTime(frames, 1.5)).toBeUndefined();
  });
});
