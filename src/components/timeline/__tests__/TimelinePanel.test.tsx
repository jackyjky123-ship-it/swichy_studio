import "@testing-library/jest-dom/vitest";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  DEFAULT_CLIP_TRANSFORM,
  type Clip,
  type ProjectManifest,
  type TrackKind,
} from "../../../types/project";
import { useEditorStore } from "../../../store/useEditorStore";
import { TimelinePanel } from "../TimelinePanel";
import { computeTickInterval } from "../TimeRuler";

function makeManifest(clips: Clip[] = []): ProjectManifest {
  return {
    version: "1.0.0",
    id: "proj-timeline-test",
    name: "Timeline Test",
    rootDir: "/tmp/timeline-test",
    width: 1920,
    height: 1080,
    fps: 30,
    tracks: [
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
    ],
    clips,
    templates: [],
    createdAt: "2026-12-17T00:00:00Z",
    updatedAt: "2026-12-17T00:00:00Z",
  };
}

function makeClip(
  overrides: Partial<Clip> & { id: string; trackId: string; kind: TrackKind }
): Clip {
  return {
    name: `Clip ${overrides.id}`,
    timelineStart: 0,
    duration: 2,
    sourceIn: 0,
    transform: { ...DEFAULT_CLIP_TRANSFORM },
    volume: 1,
    ...overrides,
  };
}

function loadProject(clips: Clip[] = []): ProjectManifest {
  const manifest = makeManifest(clips);
  useEditorStore.getState().loadProject(manifest);
  return manifest;
}

function clickMenu(menuLabel: string, itemName: string | RegExp) {
  fireEvent.click(screen.getByRole("button", { name: menuLabel }));
  fireEvent.click(screen.getByRole("menuitem", { name: itemName }));
}

function clickClipInSelectMode(
  clipEl: HTMLElement,
  init: MouseEventInit = {}
) {
  const clientX = init.clientX ?? 0;
  fireEvent.mouseDown(clipEl, { button: 0, clientX, ...init });
  fireEvent.mouseUp(window, { clientX });
  fireEvent.click(clipEl, { clientX });
}

function currentClips(): Clip[] {
  return useEditorStore.getState().manifest?.clips ?? [];
}

beforeEach(() => {
  useEditorStore.getState().reset();
});

describe("TimelinePanel", () => {
  it("renders the toolbar, ruler, and four canonical tracks with fallback tracks when no project is loaded", () => {
    render(<TimelinePanel />);
    expect(screen.getByTestId("time-ruler")).toBeInTheDocument();
    expect(screen.getByTestId("track-row-motion_gfx")).toBeInTheDocument();
    expect(screen.getByTestId("track-row-b_cut")).toBeInTheDocument();
    expect(screen.getByTestId("track-row-a_cut")).toBeInTheDocument();
    expect(screen.getByTestId("track-row-voice")).toBeInTheDocument();
    expect(screen.getByText("Motion GFX")).toBeInTheDocument();
    expect(screen.getByText("B-Cut")).toBeInTheDocument();
    expect(screen.getByText("A-Cut")).toBeInTheDocument();
    expect(screen.getByText("Voice")).toBeInTheDocument();
  });

  it("renders Sequencer menus, Speech/Snap pills, blue playhead pill, and numbered track headers", () => {
    loadProject([
      makeClip({
        id: "clip-1",
        trackId: "track-bcut",
        kind: "b_cut",
        duration: 4,
      }),
    ]);
    render(<TimelinePanel />);

    expect(screen.getByText("Sequencer")).toBeInTheDocument();
    for (const label of ["View", "Select", "Add", "Strip"]) {
      expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
    }
    expect(screen.getByTestId("toolbar-speech")).toHaveTextContent("Speech");
    expect(screen.getByRole("button", { name: "Magnet" })).toHaveTextContent(
      "Snap"
    );

    const handle = screen.getByTestId("playhead-handle");
    expect(handle).toHaveTextContent("00:00+00");
    act(() => {
      useEditorStore.getState().setCurrentTime(1.5);
    });
    expect(handle).toHaveTextContent("00:01+15");

    expect(screen.getByTestId("track-channel-motion_gfx")).toHaveTextContent("4");
    expect(screen.getByTestId("track-channel-b_cut")).toHaveTextContent("3");
    expect(screen.getByTestId("track-channel-a_cut")).toHaveTextContent("2");
    expect(screen.getByTestId("track-channel-voice")).toHaveTextContent("1");

    const bCutRow = screen.getByTestId("track-row-b_cut");
    expect(
      within(bCutRow).getByRole("button", { name: "Hide B-Cut" })
    ).toBeInTheDocument();
    expect(
      within(bCutRow).getByRole("button", { name: "Lock B-Cut" })
    ).toBeInTheDocument();
    expect(
      within(bCutRow).getByRole("button", { name: "Mute B-Cut" })
    ).toBeInTheDocument();
  });

  it("activates Move/Split tools, toggles magnet and keyframes, and controls zoom + speech", () => {
    const onOpenSpeech = vi.fn();
    const onOpenTemplates = vi.fn();
    loadProject([
      makeClip({
        id: "clip-1",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Interview A",
        duration: 6,
      }),
    ]);
    render(
      <TimelinePanel
        onOpenSpeech={onOpenSpeech}
        onOpenTemplates={onOpenTemplates}
      />
    );

    clickMenu("Strip", "Split Tool");
    expect(useEditorStore.getState().toolMode).toBe("split");

    clickMenu("Strip", "Move Tool");
    expect(useEditorStore.getState().toolMode).toBe("select");

    const magnetBtn = screen.getByRole("button", { name: "Magnet" });
    expect(magnetBtn).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(magnetBtn);
    expect(useEditorStore.getState().magnetEnabled).toBe(false);
    expect(magnetBtn).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(magnetBtn);
    expect(useEditorStore.getState().magnetEnabled).toBe(true);

    expect(useEditorStore.getState().showKeyframes).toBe(true);
    clickMenu("View", "Show Keyframes");
    expect(useEditorStore.getState().showKeyframes).toBe(false);
    clickMenu("View", "Show Keyframes");
    expect(useEditorStore.getState().showKeyframes).toBe(true);

    const initialZoom = useEditorStore.getState().zoom;
    fireEvent.click(screen.getByRole("button", { name: "Zoom In" }));
    expect(useEditorStore.getState().zoom).toBeCloseTo(initialZoom * 1.25);
    fireEvent.click(screen.getByRole("button", { name: "Zoom Out" }));
    expect(useEditorStore.getState().zoom).toBeCloseTo(initialZoom);

    act(() => {
      useEditorStore.getState().setZoom(120);
    });
    expect(useEditorStore.getState().zoom).toBe(120);
    clickMenu("View", "Fit Timeline");
    expect(useEditorStore.getState().zoom).not.toBeCloseTo(120);

    fireEvent.click(screen.getByRole("button", { name: "Speech" }));
    expect(onOpenSpeech).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Templates" }));
    expect(onOpenTemplates).toHaveBeenCalledTimes(1);
  });

  it("computes adaptive tick intervals based on zoom", () => {
    expect(computeTickInterval(400)).toBeLessThan(computeTickInterval(10));
    expect(computeTickInterval(60)).toBe(1);
    expect(computeTickInterval(10)).toBe(5);
  });

  it("seeks the playhead by clicking and dragging on the time ruler", () => {
    loadProject([
      makeClip({
        id: "clip-1",
        trackId: "track-bcut",
        kind: "b_cut",
        duration: 8,
      }),
    ]);
    render(<TimelinePanel />);
    const ruler = screen.getByTestId("time-ruler");

    fireEvent.mouseDown(ruler, { button: 0, clientX: 180 });
    expect(useEditorStore.getState().currentTime).toBeCloseTo(3);
    fireEvent.mouseMove(window, { clientX: 240 });
    expect(useEditorStore.getState().currentTime).toBeCloseTo(4);
    fireEvent.mouseUp(window);

    fireEvent.mouseDown(ruler, { button: 0, clientX: 60 });
    fireEvent.mouseUp(window);
    expect(useEditorStore.getState().currentTime).toBeCloseTo(1);
  });

  it("razor-splits a clip at the clicked position when the Split tool is active", () => {
    loadProject([
      makeClip({
        id: "clip-1",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Interview A",
        timelineStart: 0,
        duration: 6,
      }),
    ]);
    render(<TimelinePanel />);

    clickMenu("Strip", "Split Tool");
    expect(useEditorStore.getState().toolMode).toBe("split");

    const clipEl = screen.getByTestId("clip-clip-1");
    fireEvent.click(clipEl, { button: 0, clientX: 180 });

    const clips = currentClips();
    expect(clips).toHaveLength(2);
    expect(clips.map((clip) => clip.timelineStart).sort((a, b) => a - b)).toEqual([
      0, 3,
    ]);
    expect(clips.map((clip) => clip.duration).sort((a, b) => a - b)).toEqual([
      3, 3,
    ]);
    expect(clips.find((clip) => clip.id === "clip-1")?.duration).toBeCloseTo(3);
  });

  it("deletes the selected clip via the Delete toolbar button and prunes selection", () => {
    loadProject([
      makeClip({
        id: "clip-1",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Interview A",
        duration: 4,
      }),
    ]);
    render(<TimelinePanel />);

    const clipEl = screen.getByTestId("clip-clip-1");
    clickClipInSelectMode(clipEl);
    expect(useEditorStore.getState().selectedClipIds).toEqual(["clip-1"]);

    clickMenu("Strip", "Delete");
    expect(currentClips()).toHaveLength(0);
    expect(useEditorStore.getState().selectedClipIds).toEqual([]);
    expect(screen.queryByTestId("clip-clip-1")).not.toBeInTheDocument();
  });

  it("cuts the selected clip to the clipboard and pastes it at the playhead", () => {
    loadProject([
      makeClip({
        id: "clip-1",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Interview A",
        timelineStart: 0,
        duration: 4,
      }),
      makeClip({
        id: "clip-anchor",
        trackId: "track-acut",
        kind: "a_cut",
        name: "Music Bed",
        timelineStart: 0,
        duration: 10,
      }),
    ]);
    useEditorStore.getState().selectClip("clip-1");
    render(<TimelinePanel />);

    clickMenu("Strip", "Cut");
    expect(currentClips().map((clip) => clip.id)).toEqual(["clip-anchor"]);
    expect(useEditorStore.getState().clipboard).toHaveLength(1);

    act(() => {
      useEditorStore.getState().setCurrentTime(2);
    });
    clickMenu("Strip", "Paste");
    const pasted = currentClips().find((clip) => clip.id !== "clip-anchor");
    expect(pasted).toBeDefined();
    expect(pasted?.name).toBe("Interview A");
    expect(pasted?.timelineStart).toBeCloseTo(2);
  });

  it("toggles track mute, hide, and lock flags in the manifest", () => {
    loadProject([]);
    render(<TimelinePanel />);

    const muteBtn = screen.getByRole("button", { name: "Mute B-Cut" });
    fireEvent.click(muteBtn);
    expect(
      useEditorStore.getState().manifest?.tracks.find((t) => t.kind === "b_cut")
        ?.muted
    ).toBe(true);
    expect(muteBtn).toHaveAttribute("aria-pressed", "true");

    const hideBtn = screen.getByRole("button", { name: "Hide Voice" });
    fireEvent.click(hideBtn);
    expect(
      useEditorStore.getState().manifest?.tracks.find((t) => t.kind === "voice")
        ?.hidden
    ).toBe(true);
    expect(hideBtn).toHaveAttribute("aria-pressed", "true");

    const lockBtn = screen.getByRole("button", { name: "Lock Motion GFX" });
    fireEvent.click(lockBtn);
    expect(
      useEditorStore
        .getState()
        .manifest?.tracks.find((t) => t.kind === "motion_gfx")?.locked
    ).toBe(true);
    expect(lockBtn).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(muteBtn);
    expect(
      useEditorStore.getState().manifest?.tracks.find((t) => t.kind === "b_cut")
        ?.muted
    ).toBe(false);
  });

  it("renders SVG waveform bars from waveform peaks on Voice clips, with fallback and mute cue", () => {
    const peaks = Array.from({ length: 200 }, (_, index) =>
      Number((0.2 + 0.6 * Math.abs(Math.sin(index * 0.2))).toFixed(3))
    );
    loadProject([
      makeClip({
        id: "voice-1",
        trackId: "track-voice",
        kind: "voice",
        name: "Narration",
        duration: 5,
        sourcePath: "assets/voice/narration.wav",
        waveformPeaks: peaks,
        muted: true,
      }),
      makeClip({
        id: "voice-2",
        trackId: "track-voice",
        kind: "voice",
        name: "Narration Fallback",
        timelineStart: 6,
        duration: 2,
      }),
    ]);
    render(<TimelinePanel />);

    const waveform = screen.getByTestId("waveform-voice-1");
    expect(waveform.querySelectorAll("rect")).toHaveLength(200);
    expect(screen.getByTestId("mute-cue-voice-1")).toBeInTheDocument();
    expect(screen.getByText("narration.wav")).toBeInTheDocument();

    const fallbackWaveform = screen.getByTestId("waveform-voice-2");
    expect(fallbackWaveform.querySelectorAll("rect").length).toBeGreaterThan(0);
  });

  it("drags a clip with magnetic snap guides and commits the snapped position", () => {
    loadProject([
      makeClip({
        id: "clip-a",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Clip A",
        timelineStart: 0,
        duration: 2,
      }),
      makeClip({
        id: "clip-b",
        trackId: "track-acut",
        kind: "a_cut",
        name: "Clip B",
        timelineStart: 5,
        duration: 2,
      }),
    ]);
    render(<TimelinePanel />);

    const clipEl = screen.getByTestId("clip-clip-a");
    fireEvent.mouseDown(clipEl, { button: 0, clientX: 0 });
    fireEvent.mouseMove(window, { clientX: 180 });
    const guide = screen.getByTestId("timeline-snap-guide");
    expect(guide).toHaveAttribute("data-snap-guide", "5");

    fireEvent.mouseUp(window);
    expect(screen.queryByTestId("timeline-snap-guide")).not.toBeInTheDocument();
    expect(
      currentClips().find((clip) => clip.id === "clip-a")?.timelineStart
    ).toBeCloseTo(3);
  });

  it("trims a clip from its edge handle", () => {
    loadProject([
      makeClip({
        id: "clip-1",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Interview A",
        timelineStart: 1,
        duration: 4,
      }),
    ]);
    render(<TimelinePanel />);

    const endHandle = screen.getByTestId("trim-end-clip-1");
    fireEvent.mouseDown(endHandle, { button: 0, clientX: 0 });
    fireEvent.mouseMove(window, { clientX: 60 });
    fireEvent.mouseUp(window);

    const trimmed = currentClips().find((clip) => clip.id === "clip-1");
    expect(trimmed?.timelineStart).toBeCloseTo(1);
    expect(trimmed?.duration).toBeCloseTo(5);
  });

  it("selects keyframe diamonds, retimes by dragging, adds by double-click, and removes with Del/button", () => {
    loadProject([
      makeClip({
        id: "clip-kf",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Keyframed Clip",
        timelineStart: 0,
        duration: 4,
        keyframes: {
          opacity: [
            { id: "kf-1", time: 0, value: 0, easing: "linear" },
            { id: "kf-2", time: 1, value: 1, easing: "easeOut" },
          ],
        },
      }),
    ]);
    useEditorStore.getState().selectClip("clip-kf");
    render(<TimelinePanel />);

    const lane = screen.getByTestId("keyframe-lane-clip-kf-opacity");
    expect(within(lane).getAllByRole("button")).toHaveLength(2);

    // Click selects a keyframe.
    const kf1 = screen.getByTestId("keyframe-clip-kf-kf-1");
    fireEvent.mouseDown(kf1, { button: 0, clientX: 0 });
    fireEvent.mouseUp(window);
    expect(useEditorStore.getState().selectedKeyframe).toEqual({
      clipId: "clip-kf",
      property: "opacity",
      keyframeId: "kf-1",
    });
    expect(kf1).toHaveAttribute("aria-pressed", "true");

    // Drag diamond kf-2 from 1.0s to 2.5s (90px at 60px/s).
    const kf2 = screen.getByTestId("keyframe-clip-kf-kf-2");
    fireEvent.mouseDown(kf2, { button: 0, clientX: 60 });
    fireEvent.mouseMove(window, { clientX: 150 });
    fireEvent.mouseUp(window);
    let frames =
      currentClips().find((clip) => clip.id === "clip-kf")?.keyframes
        ?.opacity ?? [];
    expect(frames.find((frame) => frame.id === "kf-2")?.time).toBeCloseTo(2.5);

    // Double-click empty lane adds a keyframe at 3.0s with evaluated value.
    fireEvent.doubleClick(lane, { clientX: 180 });
    frames =
      useEditorStore.getState().manifest?.clips.find(
        (clip) => clip.id === "clip-kf"
      )?.keyframes?.opacity ?? [];
    expect(frames).toHaveLength(3);
    const added = frames.find((frame) => Math.abs(frame.time - 3) < 1e-6);
    expect(added).toBeDefined();
    expect(added?.easing).toBe("linear");
    expect(added?.value).toBeCloseTo(1);
    expect(useEditorStore.getState().selectedKeyframe?.keyframeId).toBe(
      added?.id
    );

    // Del removes the selected keyframe.
    fireEvent.keyDown(lane, { key: "Delete" });
    frames =
      useEditorStore.getState().manifest?.clips.find(
        (clip) => clip.id === "clip-kf"
      )?.keyframes?.opacity ?? [];
    expect(frames).toHaveLength(2);
    expect(useEditorStore.getState().selectedKeyframe).toBeNull();

    // Selecting another diamond exposes the delete button.
    const kf1Again = screen.getByTestId("keyframe-clip-kf-kf-1");
    fireEvent.click(kf1Again);
    expect(useEditorStore.getState().selectedKeyframe?.keyframeId).toBe("kf-1");
    const deleteBtn = screen.getByRole("button", {
      name: "Delete selected keyframe opacity",
    });
    fireEvent.click(deleteBtn);
    frames =
      useEditorStore.getState().manifest?.clips.find(
        (clip) => clip.id === "clip-kf"
      )?.keyframes?.opacity ?? [];
    expect(frames.map((frame) => frame.id)).toEqual(["kf-2"]);
  });

  it("collapses the keyframe lane when global Keyframes visibility is off", () => {
    loadProject([
      makeClip({
        id: "clip-kf",
        trackId: "track-bcut",
        kind: "b_cut",
        name: "Keyframed Clip",
        duration: 4,
        keyframes: {
          scale: [{ id: "kf-1", time: 0.5, value: 1.2, easing: "linear" }],
        },
      }),
    ]);
    useEditorStore.getState().selectClip("clip-kf");
    render(<TimelinePanel />);
    expect(
      screen.getByTestId("keyframe-lane-clip-kf-scale")
    ).toBeInTheDocument();

    clickMenu("View", "Show Keyframes");
    expect(
      screen.queryByTestId("keyframe-lane-clip-kf-scale")
    ).not.toBeInTheDocument();
  });
});
