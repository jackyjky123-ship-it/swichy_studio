import { beforeEach, describe, expect, it } from "vitest";
import {
  DEFAULT_ZOOM,
  MAX_ZOOM,
  MIN_ZOOM,
  useEditorStore,
} from "../useEditorStore";
import {
  DEFAULT_CLIP_TRANSFORM,
  TRACK_KIND_ORDER,
  type Clip,
  type EasingType,
  type Keyframe,
  type ProjectManifest,
  type Track,
} from "../../types/project";

function makeClip(overrides: Partial<Clip> = {}): Clip {
  return {
    id: "clip-1",
    trackId: "track-bcut",
    kind: "b_cut",
    name: "Clip 1",
    timelineStart: 0,
    duration: 4,
    sourceIn: 0,
    sourceDuration: 20,
    transform: { ...DEFAULT_CLIP_TRANSFORM },
    volume: 1,
    ...overrides,
  };
}

function makeManifest(clips: Clip[] = [makeClip()]): ProjectManifest {
  const tracks: Track[] = TRACK_KIND_ORDER.map((kind, index) => ({
    id: `track-${kind === "motion_gfx" ? "motion" : kind === "b_cut" ? "bcut" : kind === "a_cut" ? "acut" : "voice"}`,
    kind,
    name: kind,
    muted: false,
    hidden: false,
    locked: false,
    order: index,
  }));
  return {
    version: "1.0.0",
    id: "proj-test",
    name: "Test Project",
    rootDir: "/tmp/project",
    width: 1920,
    height: 1080,
    fps: 30,
    tracks,
    clips,
    templates: [],
    createdAt: "2026-12-14T00:00:00Z",
    updatedAt: "2026-12-14T00:00:00Z",
  };
}

function kf(
  id: string,
  time: number,
  value: number,
  easing: EasingType = "linear"
): Keyframe {
  return { id, time, value, easing };
}

function load(clips: Clip[] = [makeClip()]): ProjectManifest {
  const manifest = makeManifest(clips);
  useEditorStore.getState().loadProject(manifest);
  return manifest;
}

beforeEach(() => {
  useEditorStore.getState().reset();
});

describe("project lifecycle", () => {
  it("loadProject / initialize populate state and reset transient state", () => {
    const manifest = makeManifest([
      makeClip({ id: "a", timelineStart: 0, duration: 3 }),
      makeClip({ id: "b", timelineStart: 4, duration: 2 }),
    ]);
    useEditorStore.getState().initialize(manifest);
    const state = useEditorStore.getState();
    expect(state.manifest?.id).toBe("proj-test");
    expect(state.projectRoot).toBe("/tmp/project");
    expect(state.duration).toBe(6);
    expect(state.currentTime).toBe(0);
    expect(state.isPlaying).toBe(false);
    expect(state.selectedClipIds).toEqual([]);
    expect(state.selectedKeyframe).toBeNull();
    expect(state.canUndo()).toBe(false);
    expect(state.canRedo()).toBe(false);
  });

  it("clones manifest input so external mutation does not affect store", () => {
    const manifest = makeManifest();
    useEditorStore.getState().loadProject(manifest);
    manifest.clips[0].name = "Mutated";
    expect(useEditorStore.getState().manifest?.clips[0].name).toBe("Clip 1");
  });
});

describe("playback, transport and UI state", () => {
  it("clamps currentTime to duration and supports seek", () => {
    load([makeClip({ duration: 5 })]);
    const store = useEditorStore.getState();
    store.setCurrentTime(2.5);
    expect(useEditorStore.getState().currentTime).toBe(2.5);
    useEditorStore.getState().setCurrentTime(99);
    expect(useEditorStore.getState().currentTime).toBe(5);
    useEditorStore.getState().setCurrentTime(-10);
    expect(useEditorStore.getState().currentTime).toBe(0);
    useEditorStore.getState().seek(3);
    expect(useEditorStore.getState().currentTime).toBe(3);
  });

  it("play/pause/togglePlayback/stop", () => {
    load();
    useEditorStore.getState().play();
    expect(useEditorStore.getState().isPlaying).toBe(true);
    useEditorStore.getState().pause();
    expect(useEditorStore.getState().isPlaying).toBe(false);
    useEditorStore.getState().togglePlayback();
    expect(useEditorStore.getState().isPlaying).toBe(true);
    useEditorStore.getState().setCurrentTime(2);
    useEditorStore.getState().stop();
    expect(useEditorStore.getState().isPlaying).toBe(false);
    expect(useEditorStore.getState().currentTime).toBe(0);
  });

  it("loop, volume, mute, and tool mode setters", () => {
    load();
    useEditorStore.getState().toggleLoop();
    expect(useEditorStore.getState().loop).toBe(true);
    useEditorStore.getState().setLoop(false);
    expect(useEditorStore.getState().loop).toBe(false);

    useEditorStore.getState().setVolume(1.5);
    expect(useEditorStore.getState().volume).toBe(1);
    useEditorStore.getState().setVolume(-0.5);
    expect(useEditorStore.getState().volume).toBe(0);
    useEditorStore.getState().setVolume(0.4);
    expect(useEditorStore.getState().volume).toBe(0.4);
    useEditorStore.getState().toggleMute();
    expect(useEditorStore.getState().muted).toBe(true);
    useEditorStore.getState().setMuted(false);
    expect(useEditorStore.getState().muted).toBe(false);

    useEditorStore.getState().setToolMode("split");
    expect(useEditorStore.getState().toolMode).toBe("split");
  });

  it("magnet, keyframes toggles and zoom controls", () => {
    load([makeClip({ duration: 10 })]);
    const initialMagnet = useEditorStore.getState().magnetEnabled;
    useEditorStore.getState().toggleMagnet();
    expect(useEditorStore.getState().magnetEnabled).toBe(!initialMagnet);
    useEditorStore.getState().toggleMagnet(true);
    expect(useEditorStore.getState().magnetEnabled).toBe(true);

    const initialKf = useEditorStore.getState().showKeyframes;
    useEditorStore.getState().toggleKeyframes();
    expect(useEditorStore.getState().showKeyframes).toBe(!initialKf);
    useEditorStore.getState().toggleKeyframes(true);
    expect(useEditorStore.getState().showKeyframes).toBe(true);

    expect(useEditorStore.getState().zoom).toBe(DEFAULT_ZOOM);
    useEditorStore.getState().zoomIn();
    expect(useEditorStore.getState().zoom).toBeGreaterThan(DEFAULT_ZOOM);
    useEditorStore.getState().zoomOut();
    expect(useEditorStore.getState().zoom).toBeCloseTo(DEFAULT_ZOOM, 9);
    useEditorStore.getState().setZoom(99999);
    expect(useEditorStore.getState().zoom).toBe(MAX_ZOOM);
    useEditorStore.getState().setZoom(0);
    expect(useEditorStore.getState().zoom).toBe(MIN_ZOOM);

    useEditorStore.getState().zoomFit(1000);
    const fitZoom = useEditorStore.getState().zoom;
    expect(fitZoom).toBeGreaterThanOrEqual(MIN_ZOOM);
    expect(fitZoom).toBeLessThanOrEqual(MAX_ZOOM);
    expect(fitZoom).toBeCloseTo((1000 - 24) / 10, 6);
  });
});

describe("selection", () => {
  function loadTwo(): void {
    load([
      makeClip({ id: "a", timelineStart: 0, duration: 3 }),
      makeClip({ id: "b", timelineStart: 4, duration: 3 }),
      makeClip({ id: "c", timelineStart: 8, duration: 2 }),
    ]);
  }

  it("selectClip replaces, additive adds, filters unknown ids, and does not record history", () => {
    loadTwo();
    useEditorStore.getState().selectClip("a");
    expect(useEditorStore.getState().selectedClipIds).toEqual(["a"]);
    useEditorStore.getState().selectClip("b", true);
    expect(useEditorStore.getState().selectedClipIds).toEqual(["a", "b"]);
    useEditorStore.getState().selectClip(["b", "c", "ghost"]);
    expect(useEditorStore.getState().selectedClipIds).toEqual(["b", "c"]);
    expect(useEditorStore.getState().canUndo()).toBe(false);
    useEditorStore.getState().clearSelection();
    expect(useEditorStore.getState().selectedClipIds).toEqual([]);
    expect(useEditorStore.getState().selectedKeyframe).toBeNull();
  });

  it("selectKeyframe supports positional, object, and null arguments", () => {
    load([
      makeClip({
        keyframes: { x: [kf("k1", 0, 0), kf("k2", 1, 10)] },
      }),
    ]);
    useEditorStore.getState().selectKeyframe("clip-1", "x", "k2");
    expect(useEditorStore.getState().selectedKeyframe).toEqual({
      clipId: "clip-1",
      property: "x",
      keyframeId: "k2",
    });
    useEditorStore.getState().selectKeyframe({
      clipId: "clip-1",
      property: "x",
      keyframeId: "k1",
    });
    expect(useEditorStore.getState().selectedKeyframe?.keyframeId).toBe("k1");
    useEditorStore.getState().selectKeyframe(null);
    expect(useEditorStore.getState().selectedKeyframe).toBeNull();
  });

  it("clears selectedKeyframe if its clip is no longer selected", () => {
    loadTwo();
    useEditorStore.getState().selectClip("a");
    useEditorStore.getState().selectKeyframe("a", "x", "kf");
    useEditorStore.getState().selectClip("b");
    expect(useEditorStore.getState().selectedKeyframe).toBeNull();
  });
});

describe("split, delete, trim, move, update with undo/redo", () => {
  it("splitClip updates manifest, clamps/prunes compile and supports undo/redo", () => {
    load([
      makeClip({
        id: "clip-1",
        timelineStart: 0,
        duration: 4,
        sourceIn: 0,
        keyframes: { x: [kf("k1", 0, 0), kf("k2", 3, 30)] },
      }),
    ]);
    useEditorStore.getState().selectClip("clip-1");
    useEditorStore.getState().selectKeyframe("clip-1", "x", "k2");
    useEditorStore.getState().splitClip("clip-1", 1);

    let state = useEditorStore.getState();
    expect(state.manifest?.clips).toHaveLength(2);
    expect(state.manifest?.clips[0].duration).toBe(1);
    expect(state.manifest?.clips[1].timelineStart).toBe(1);
    expect(state.manifest?.clips[1].sourceIn).toBe(1);
    expect(state.duration).toBe(4);
    expect(state.canUndo()).toBe(true);
    // k2 moved to right clip; selection keyed to left clip is stale and pruned
    expect(state.selectedKeyframe).toBeNull();
    expect(state.selectedClipIds).toEqual(["clip-1"]);

    state.undo();
    state = useEditorStore.getState();
    expect(state.manifest?.clips).toHaveLength(1);
    expect(state.canRedo()).toBe(true);
    state.redo();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(2);
  });

  it("split no-op near boundaries does not create history", () => {
    load([makeClip({ id: "clip-1", timelineStart: 2, duration: 4 })]);
    useEditorStore.getState().splitClip("clip-1", 2.01);
    const state = useEditorStore.getState();
    expect(state.manifest?.clips).toHaveLength(1);
    expect(state.canUndo()).toBe(false);
  });

  it("splitAtPlayhead splits selected clips when selection exists, otherwise all clips under playhead", () => {
    load([
      makeClip({ id: "a", timelineStart: 0, duration: 4 }),
      makeClip({ id: "b", timelineStart: 0, duration: 4 }),
    ]);
    useEditorStore.getState().setCurrentTime(2);
    // No selection: both clips split
    useEditorStore.getState().splitAtPlayhead();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(4);
    expect(useEditorStore.getState().duration).toBe(4);
    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(2);

    // With selection: only selected clip split
    useEditorStore.getState().selectClip("a");
    useEditorStore.getState().splitAtPlayhead();
    const ids = useEditorStore.getState().manifest?.clips.map((c) => c.id);
    expect(ids).toHaveLength(3);
    expect(ids?.filter((id) => id === "b")).toHaveLength(1);
  });

  it("deleteSelected deletes clips, prunes selection/keyframe, and is undoable", () => {
    load([
      makeClip({
        id: "a",
        timelineStart: 0,
        duration: 4,
        keyframes: { x: [kf("k1", 0, 5)] },
      }),
      makeClip({ id: "b", timelineStart: 5, duration: 2 }),
    ]);
    useEditorStore.getState().selectClip("a");
    useEditorStore.getState().selectKeyframe("a", "x", "k1");
    useEditorStore.getState().deleteSelected();

    let state = useEditorStore.getState();
    expect(state.manifest?.clips.map((c) => c.id)).toEqual(["b"]);
    expect(state.selectedClipIds).toEqual([]);
    expect(state.selectedKeyframe).toBeNull();
    expect(state.duration).toBe(7); // b at 5 + 2
    expect(state.canUndo()).toBe(true);

    state.undo();
    state = useEditorStore.getState();
    expect(state.manifest?.clips).toHaveLength(2);
    expect(state.manifest?.clips[0].keyframes?.x?.[0].id).toBe("k1");
    state.redo();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(1);
  });

  it("deleteSelected removes selected keyframe when no clips are selected", () => {
    load([
      makeClip({
        id: "a",
        keyframes: { opacity: [kf("o1", 0, 0), kf("o2", 2, 1)] },
      }),
    ]);
    useEditorStore.getState().selectKeyframe("a", "opacity", "o1");
    useEditorStore.getState().deleteSelected();
    expect(
      useEditorStore.getState().manifest?.clips[0].keyframes?.opacity
    ).toHaveLength(1);
    expect(useEditorStore.getState().selectedKeyframe).toBeNull();
    useEditorStore.getState().undo();
    expect(
      useEditorStore.getState().manifest?.clips[0].keyframes?.opacity
    ).toHaveLength(2);
  });

  it("moveClip clamps to >= 0 and supports undo/redo", () => {
    load([makeClip({ id: "a", timelineStart: 2, duration: 3 })]);
    useEditorStore.getState().moveClip("a", 4.5);
    expect(useEditorStore.getState().manifest?.clips[0].timelineStart).toBe(4.5);
    expect(useEditorStore.getState().duration).toBe(7.5);
    useEditorStore.getState().moveClip("a", -3);
    expect(useEditorStore.getState().manifest?.clips[0].timelineStart).toBe(0);
    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest?.clips[0].timelineStart).toBe(4.5);
    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest?.clips[0].timelineStart).toBe(2);
  });

  it("trimClip clamps to MIN_CLIP_DURATION/sourceDuration and is undoable", () => {
    load([
      makeClip({
        id: "a",
        timelineStart: 2,
        duration: 3,
        sourceIn: 1,
        sourceDuration: 5,
        keyframes: { x: [kf("k1", 0, 0), kf("k2", 2, 10)] },
      }),
    ]);
    useEditorStore.getState().trimClip("a", "start", 3);
    let clip = useEditorStore.getState().manifest!.clips[0];
    expect(clip.timelineStart).toBe(3);
    expect(clip.duration).toBe(2);
    expect(clip.sourceIn).toBe(2);
    expect(clip.keyframes?.x?.map((k) => k.time)).toEqual([0, 1]);

    useEditorStore.getState().trimClip("a", "end", 100);
    clip = useEditorStore.getState().manifest!.clips[0];
    expect(clip.duration).toBe(3); // sourceDuration 5 - sourceIn 2

    useEditorStore.getState().trimClip("a", "end", 3);
    clip = useEditorStore.getState().manifest!.clips[0];
    expect(clip.duration).toBeCloseTo(0.05, 9);

    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest!.clips[0].duration).toBe(3);
  });

  it("updateClipTransform and updateClipProp are undoable and no-op updates are ignored", () => {
    load([makeClip({ id: "a" })]);
    useEditorStore.getState().updateClipTransform("a", { x: 12, opacity: 0.5 });
    expect(useEditorStore.getState().manifest!.clips[0].transform).toMatchObject({
      x: 12,
      opacity: 0.5,
      y: 0,
    });
    useEditorStore.getState().updateClipTransform("a", { x: 12 });
    // Only one history entry so far (second update had no change)
    expect(useEditorStore.getState().history.past).toHaveLength(1);

    useEditorStore.getState().updateClipProp("a", "headline", "Hello");
    expect(useEditorStore.getState().manifest!.clips[0].props).toEqual({
      headline: "Hello",
    });
    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest!.clips[0].props).toBeUndefined();
    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest!.clips[0].transform.x).toBe(0);
  });

  it("updateClip supports patch and updater function", () => {
    load([makeClip({ id: "a", name: "Old" })]);
    useEditorStore.getState().updateClip("a", { name: "New", duration: 5 });
    expect(useEditorStore.getState().manifest!.clips[0]).toMatchObject({
      name: "New",
      duration: 5,
    });
    useEditorStore.getState().updateClip("a", (clip) => ({
      ...clip,
      volume: 0.5,
    }));
    expect(useEditorStore.getState().manifest!.clips[0].volume).toBe(0.5);
    expect(useEditorStore.getState().duration).toBe(5);
  });

  it("commit / withHistory can apply custom manifest updates", () => {
    load([makeClip({ id: "a" })]);
    useEditorStore.getState().withHistory((manifest) => ({
      ...manifest,
      name: "Renamed",
    }));
    expect(useEditorStore.getState().manifest?.name).toBe("Renamed");
    expect(useEditorStore.getState().canUndo()).toBe(true);
    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest?.name).toBe("Test Project");
  });
});

describe("keyframe actions", () => {
  it("add/retime/remove keyframes update state, selection and history", () => {
    load([makeClip({ id: "a", duration: 5 })]);
    const created = useEditorStore
      .getState()
      .addKeyframeForProperty("a", "x", { time: 2, value: 100 });
    expect(created).not.toBeNull();
    expect(created!.id).toBeTruthy();
    expect(created!.easing).toBe("linear");

    useEditorStore.getState().addKeyframeForProperty("a", "x", {
      time: 0,
      value: 0,
      easing: "easeIn",
    });
    let frames = useEditorStore.getState().manifest!.clips[0].keyframes!.x!;
    expect(frames.map((f) => f.time)).toEqual([0, 2]);

    useEditorStore.getState().selectKeyframe("a", "x", created!.id);
    useEditorStore.getState().retimeKeyframe("a", "x", created!.id, -1);
    frames = useEditorStore.getState().manifest!.clips[0].keyframes!.x!;
    expect(frames.map((f) => f.time)).toEqual([-1, 0]);
    expect(useEditorStore.getState().selectedKeyframe?.keyframeId).toBe(
      created!.id
    );

    useEditorStore.getState().removeSelectedKeyframe();
    frames = useEditorStore.getState().manifest!.clips[0].keyframes!.x!;
    expect(frames).toHaveLength(1);
    expect(frames[0].time).toBe(0);
    expect(useEditorStore.getState().selectedKeyframe).toBeNull();

    useEditorStore.getState().undo();
    expect(
      useEditorStore.getState().manifest!.clips[0].keyframes!.x
    ).toHaveLength(2);
  });

  it("removes empty keyframe property maps", () => {
    load([
      makeClip({
        id: "a",
        keyframes: { x: [kf("k1", 0, 5)] },
      }),
    ]);
    useEditorStore.getState().removeKeyframe("a", "x", "k1");
    expect(useEditorStore.getState().manifest!.clips[0].keyframes).toBeUndefined();
  });
});

describe("clipboard cut/paste", () => {
  function loadForClipboard(): void {
    load([
      makeClip({
        id: "a",
        trackId: "track-bcut",
        timelineStart: 1,
        duration: 2,
        sourceIn: 1,
        keyframes: { x: [kf("ka", 0, 0), kf("kb", 1, 10)] },
      }),
      makeClip({
        id: "b",
        trackId: "track-bcut",
        timelineStart: 4,
        duration: 2,
        sourceIn: 0,
      }),
      makeClip({
        id: "long",
        trackId: "track-motion",
        kind: "motion_gfx",
        timelineStart: 0,
        duration: 10,
      }),
    ]);
  }

  it("cutSelected removes clips undoably, fills clipboard, and prunes selection", () => {
    loadForClipboard();
    useEditorStore.getState().selectClip(["a", "b"]);
    useEditorStore.getState().selectKeyframe("a", "x", "ka");
    useEditorStore.getState().cutSelected();

    let state = useEditorStore.getState();
    expect(state.manifest?.clips.map((c) => c.id)).toEqual(["long"]);
    expect(state.clipboard.map((c) => c.id)).toEqual(["a", "b"]);
    expect(state.selectedClipIds).toEqual([]);
    expect(state.selectedKeyframe).toBeNull();
    expect(state.canUndo()).toBe(true);

    state.undo();
    state = useEditorStore.getState();
    expect(state.manifest?.clips.map((c) => c.id)).toEqual(["a", "b", "long"]);
    // Clipboard remains available after undo
    expect(state.clipboard).toHaveLength(2);
  });

  it("pasteClipboard pastes at playhead preserving offsets, new ids, and selects pasted clips", () => {
    loadForClipboard();
    useEditorStore.getState().selectClip(["a", "b"]);
    useEditorStore.getState().cutSelected();
    useEditorStore.getState().setCurrentTime(2.5);
    useEditorStore.getState().pasteClipboard();

    let state = useEditorStore.getState();
    const pasted = state.manifest!.clips.filter(
      (c) => c.id !== "long"
    );
    expect(pasted).toHaveLength(2);
    // Original relative offsets 1 and 4 (diff 3) now anchored at 2.5
    expect(pasted[0].timelineStart).toBeCloseTo(2.5, 9);
    expect(pasted[1].timelineStart).toBeCloseTo(5.5, 9);
    expect(pasted[0].id).not.toBe("a");
    expect(pasted[1].id).not.toBe("b");
    expect(state.selectedClipIds).toEqual(pasted.map((c) => c.id));
    expect(state.selectedKeyframe).toBeNull();
    expect(pasted[0].keyframes?.x?.map((k) => k.id)).not.toContain("ka");
    expect(state.clipboard).toHaveLength(2);
  });

  it("paste can happen multiple times and clipboard survives pastes", () => {
    loadForClipboard();
    useEditorStore.getState().selectClip("a");
    useEditorStore.getState().cutSelected();
    useEditorStore.getState().setCurrentTime(2);
    useEditorStore.getState().pasteClipboard();
    useEditorStore.getState().setCurrentTime(6);
    useEditorStore.getState().pasteClipboard();

    const state = useEditorStore.getState();
    const ids = state.manifest!.clips.map((c) => c.id);
    expect(ids).toHaveLength(4); // long + b + 2 pasted copies of a
    expect(new Set(ids).size).toBe(ids.length);
    expect(state.clipboard).toHaveLength(1);
  });

  it("paste routes to a matching track by kind when track id is missing", () => {
    loadForClipboard();
    const stray = makeClip({
      id: "stray",
      trackId: "deleted-track",
      kind: "voice",
      timelineStart: 1,
      duration: 2,
    });
    useEditorStore.setState({
      clipboard: [stray],
      currentTime: 3,
    });
    useEditorStore.getState().pasteClipboard();
    const pasted = useEditorStore
      .getState()
      .manifest!.clips.find((c) => c.id !== "stray" && c.kind === "voice");
    expect(pasted).toBeDefined();
    expect(pasted!.trackId).toBe("track-voice");
    expect(pasted!.timelineStart).toBe(3);
  });

  it("copySelected copies without deleting and paste is undoable", () => {
    loadForClipboard();
    useEditorStore.getState().selectClip("b");
    useEditorStore.getState().copySelected();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(3);
    expect(useEditorStore.getState().canUndo()).toBe(false);
    useEditorStore.getState().setCurrentTime(7);
    useEditorStore.getState().pasteClipboard();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(4);
    useEditorStore.getState().undo();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(3);
  });
});

describe("applyExternalManifest reconciliation", () => {
  it("preserves selection of still-existing clips, prunes missing ones and clamps currentTime", () => {
    load([
      makeClip({ id: "a", timelineStart: 0, duration: 4 }),
      makeClip({ id: "b", timelineStart: 5, duration: 3 }),
    ]);
    useEditorStore.getState().setCurrentTime(7.5);
    useEditorStore.getState().selectClip(["a", "b"]);
    useEditorStore.getState().selectKeyframe("a", "x", "kf");

    const external = makeManifest([
      makeClip({ id: "a", timelineStart: 0, duration: 2 }),
      makeClip({ id: "c", timelineStart: 2, duration: 2 }),
    ]);
    external.updatedAt = "2026-12-15T00:00:00Z";
    useEditorStore.getState().applyExternalManifest(external);

    let state = useEditorStore.getState();
    expect(state.manifest?.clips.map((c) => c.id)).toEqual(["a", "c"]);
    expect(state.selectedClipIds).toEqual(["a"]);
    expect(state.selectedKeyframe).toBeNull(); // keyframe no longer exists on a
    expect(state.currentTime).toBe(4); // clamped to new duration (a ends 2, c ends 4)
    expect(state.duration).toBe(4);
    expect(state.canUndo()).toBe(true);

    state.undo();
    state = useEditorStore.getState();
    expect(state.manifest?.clips.map((c) => c.id)).toEqual(["a", "b"]);
    expect(state.currentTime).toBe(4); // clamped to restored duration 8? current was 7.5 before undo? state current clamped to 4 remains 4
    expect(state.canRedo()).toBe(true);
    state.redo();
    expect(useEditorStore.getState().manifest?.clips.map((c) => c.id)).toEqual([
      "a",
      "c",
    ]);
  });

  it("ignores identical content including updatedAt-only differences (no feedback loop)", () => {
    const manifest = load([makeClip({ id: "a", duration: 4 })]);
    const updatedAtOnly = {
      ...JSON.parse(JSON.stringify(manifest)),
      updatedAt: "2030-01-01T00:00:00Z",
    } as ProjectManifest;
    useEditorStore.getState().applyExternalManifest(updatedAtOnly);
    expect(useEditorStore.getState().canUndo()).toBe(false);
  });

  it("initializes when store has no manifest and does not push history", () => {
    useEditorStore.getState().applyExternalManifest(
      makeManifest([makeClip({ id: "a", duration: 3 })])
    );
    const state = useEditorStore.getState();
    expect(state.manifest?.clips).toHaveLength(1);
    expect(state.duration).toBe(3);
    expect(state.canUndo()).toBe(false);
  });

  it("retains a still-valid selectedKeyframe and clamps playhead on equal-length updates", () => {
    load([
      makeClip({
        id: "a",
        duration: 4,
        keyframes: { opacity: [kf("o1", 0, 0), kf("o2", 2, 1)] },
      }),
    ]);
    useEditorStore.getState().selectClip("a");
    useEditorStore.getState().selectKeyframe("a", "opacity", "o2");
    useEditorStore.getState().setCurrentTime(1);

    const external = makeManifest([
      makeClip({
        id: "a",
        duration: 4,
        name: "AI renamed",
        keyframes: { opacity: [kf("o1", 0, 0), kf("o2", 2, 1)] },
      }),
    ]);
    useEditorStore.getState().applyExternalManifest(external);
    const state = useEditorStore.getState();
    expect(state.manifest?.clips[0].name).toBe("AI renamed");
    expect(state.selectedClipIds).toEqual(["a"]);
    expect(state.selectedKeyframe).toEqual({
      clipId: "a",
      property: "opacity",
      keyframeId: "o2",
    });
    expect(state.currentTime).toBe(1);
  });
});
