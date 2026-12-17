import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { PreviewPanel } from "../PreviewPanel";
import {
  VideoStage,
  findActiveClipsAtTime,
  resolveActiveClips,
  resolveMotionSource,
} from "../VideoStage";
import { TransportBar, formatTimecode } from "../TransportBar";
import { ExportModal, buildDefaultOutputPath } from "../ExportModal";
import { useEditorStore } from "../../../store/useEditorStore";
import {
  DEFAULT_CLIP_TRANSFORM,
  TRACK_KIND_ORDER,
  type Clip,
  type ExportProgress,
  type ExportRequest,
  type ProjectManifest,
  type Track,
} from "../../../types/project";
import {
  exportVideo,
  onExportProgress,
  saveFileDialog,
} from "../../../lib/tauriBridge";
import { BUILTIN_TEMPLATES } from "../../../templates/builtinTemplates";

vi.mock("../../../lib/tauriBridge", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("../../../lib/tauriBridge")>();
  return {
    ...actual,
    saveFileDialog: vi.fn(),
    exportVideo: vi.fn(),
    onExportProgress: vi.fn(),
  };
});

const mockSaveDialog = vi.mocked(saveFileDialog);
const mockExportVideo = vi.mocked(exportVideo);
const mockOnExportProgress = vi.mocked(onExportProgress);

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

function makeManifest(
  clips: Clip[] = [makeClip({ duration: 4 })],
  overrides: Partial<ProjectManifest> = {}
): ProjectManifest {
  const tracks: Track[] = TRACK_KIND_ORDER.map((kind, index) => ({
    id:
      kind === "motion_gfx"
        ? "track-motion"
        : kind === "b_cut"
          ? "track-bcut"
          : kind === "a_cut"
            ? "track-acut"
            : "track-voice",
    kind,
    name: kind,
    muted: false,
    hidden: false,
    locked: false,
    order: index,
  }));
  return {
    version: "1.0.0",
    id: "proj-export-test",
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
    ...overrides,
  };
}

function loadProject(
  clips: Clip[] = [makeClip({ duration: 5 })],
  overrides: Partial<ProjectManifest> = {}
): ProjectManifest {
  const manifest = makeManifest(clips, overrides);
  useEditorStore.getState().loadProject(manifest);
  return manifest;
}

let getContextSpy: { mockRestore: () => void };

beforeEach(() => {
  vi.clearAllMocks();
  useEditorStore.getState().reset();
  getContextSpy = vi
    .spyOn(HTMLCanvasElement.prototype, "getContext")
    .mockImplementation(() => null as unknown as RenderingContext);
  mockSaveDialog.mockResolvedValue(null);
  mockExportVideo.mockResolvedValue("/tmp/project/exports/Test_Project.mp4");
  mockOnExportProgress.mockImplementation(async () => () => {});
});

afterEach(() => {
  cleanup();
  getContextSpy.mockRestore();
});

describe("formatTimecode", () => {
  it("handles zero and negative times", () => {
    expect(formatTimecode(0, 30)).toBe("00:00:00:00");
    expect(formatTimecode(-5, 30)).toBe("00:00:00:00");
    expect(formatTimecode(Number.NaN, 30)).toBe("00:00:00:00");
  });

  it("formats sub-second frames and floors fractional frames", () => {
    expect(formatTimecode(0.5, 30)).toBe("00:00:00:15");
    expect(formatTimecode(1 / 30, 30)).toBe("00:00:00:01");
    expect(formatTimecode(1.5, 30)).toBe("00:00:01:15");
    expect(formatTimecode(1.999999999, 30)).toBe("00:00:01:29");
  });

  it("formats minutes and hours", () => {
    expect(formatTimecode(61.25, 30)).toBe("00:01:01:07");
    expect(formatTimecode(3600, 30)).toBe("01:00:00:00");
    expect(formatTimecode(3661.5, 30)).toBe("01:01:01:15");
  });

  it("handles fractional and invalid fps", () => {
    expect(formatTimecode(1, 29.97)).toBe("00:00:00:29");
    expect(formatTimecode(1, 23.976)).toBe("00:00:00:23");
    expect(formatTimecode(2, 0)).toBe("00:00:02:00");
    expect(formatTimecode(1, Number.NaN)).toBe("00:00:01:00");
  });
});

describe("active clip resolution", () => {
  const clips = [
    makeClip({ id: "a", timelineStart: 0, duration: 2 }),
    makeClip({ id: "b", timelineStart: 1, duration: 3 }),
    makeClip({ id: "c", timelineStart: 5, duration: 1 }),
  ];

  it("returns an empty array for no clips or invalid time", () => {
    expect(resolveActiveClips([], 1)).toEqual([]);
    expect(resolveActiveClips(clips, Number.NaN)).toEqual([]);
    expect(resolveActiveClips(clips, Number.POSITIVE_INFINITY)).toEqual([]);
  });

  it("returns clips spanning the time in manifest order", () => {
    expect(resolveActiveClips(clips, 0.5).map((clip) => clip.id)).toEqual([
      "a",
    ]);
    expect(resolveActiveClips(clips, 1.5).map((clip) => clip.id)).toEqual([
      "a",
      "b",
    ]);
    expect(resolveActiveClips(clips, 3.5).map((clip) => clip.id)).toEqual([
      "b",
    ]);
    expect(findActiveClipsAtTime(clips, 5).map((clip) => clip.id)).toEqual([
      "c",
    ]);
  });

  it("treats clip intervals as half-open [start, end)", () => {
    // Start boundary is inclusive.
    expect(resolveActiveClips(clips, 1).map((clip) => clip.id)).toEqual([
      "a",
      "b",
    ]);
    // End boundary is exclusive.
    expect(resolveActiveClips(clips, 2).map((clip) => clip.id)).toEqual([
      "b",
    ]);
    expect(resolveActiveClips(clips, 4)).toEqual([]);
    expect(resolveActiveClips(clips, 6)).toEqual([]);
  });

  it("ignores zero/negative duration clips", () => {
    const invalid = [
      makeClip({ id: "zero", duration: 0 }),
      makeClip({ id: "negative", duration: -1 }),
    ];
    expect(resolveActiveClips(invalid, 0)).toEqual([]);
  });
});

describe("resolveMotionSource", () => {
  it("prefers motionSources, then manifest templates, then built-ins", () => {
    const builtin = BUILTIN_TEMPLATES[0];
    const clip = makeClip({
      id: "m1",
      kind: "motion_gfx",
      trackId: "track-motion",
      motionModule: builtin.modulePath,
    });
    expect(resolveMotionSource(clip, { [builtin.modulePath]: "OVERRIDE" })).toBe(
      "OVERRIDE"
    );
    expect(resolveMotionSource(clip, undefined, makeManifest())).toBe(
      builtin.source
    );
    expect(
      resolveMotionSource(clip, undefined, {
        ...makeManifest(),
        templates: [
          {
            id: builtin.id,
            name: "Custom",
            description: "",
            defaultDuration: 4,
            modulePath: builtin.modulePath,
            source: "MANIFEST_SOURCE",
            propSchema: [],
          },
        ],
      })
    ).toBe("MANIFEST_SOURCE");
    expect(
      resolveMotionSource(
        makeClip({ kind: "motion_gfx", motionModule: "motion/missing.ts" }),
        undefined,
        makeManifest()
      )
    ).toBeNull();
  });
});

describe("TransportBar", () => {
  it("play/pause toggles store isPlaying", () => {
    loadProject();
    render(<TransportBar />);

    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(useEditorStore.getState().isPlaying).toBe(true);
    expect(screen.getByRole("button", { name: "Pause" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(useEditorStore.getState().isPlaying).toBe(false);
  });

  it("steps one frame backward/forward and clamps to bounds", () => {
    loadProject([makeClip({ duration: 5 })], { fps: 30 });
    render(<TransportBar />);

    fireEvent.click(screen.getByRole("button", { name: "Step forward 1 frame" }));
    expect(useEditorStore.getState().currentTime).toBeCloseTo(1 / 30, 6);

    fireEvent.click(screen.getByRole("button", { name: "Step back 1 frame" }));
    expect(useEditorStore.getState().currentTime).toBeCloseTo(0, 6);

    fireEvent.click(screen.getByRole("button", { name: "Step back 1 frame" }));
    expect(useEditorStore.getState().currentTime).toBe(0);

    act(() => useEditorStore.getState().setCurrentTime(1));
    fireEvent.click(screen.getByRole("button", { name: "Step back 1 frame" }));
    expect(useEditorStore.getState().currentTime).toBeCloseTo(1 - 1 / 30, 6);
  });

  it("Start and End seek to zero and duration", () => {
    loadProject([makeClip({ duration: 5 })]);
    render(<TransportBar />);

    act(() => useEditorStore.getState().setCurrentTime(2.5));
    fireEvent.click(screen.getByRole("button", { name: "Start" }));
    expect(useEditorStore.getState().currentTime).toBe(0);

    fireEvent.click(screen.getByRole("button", { name: "End" }));
    expect(useEditorStore.getState().currentTime).toBe(5);
  });

  it("toggles loop, zoom modes, volume and mute", () => {
    loadProject([makeClip({ duration: 5 })]);
    render(<TransportBar />);

    const loopButton = screen.getByRole("button", { name: "Loop playback" });
    expect(loopButton).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(loopButton);
    expect(useEditorStore.getState().loop).toBe(true);
    expect(loopButton).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(loopButton);
    expect(useEditorStore.getState().loop).toBe(false);

    const fitButton = screen.getByRole("button", { name: "Fit" });
    const halfButton = screen.getByRole("button", { name: "50%" });
    const fullButton = screen.getByRole("button", { name: "100%" });
    expect(fitButton).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(halfButton);
    expect(halfButton).toHaveAttribute("aria-pressed", "true");
    expect(fitButton).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(fullButton);
    expect(fullButton).toHaveAttribute("aria-pressed", "true");

    fireEvent.change(screen.getByLabelText("Volume"), {
      target: { value: "0.4" },
    });
    expect(useEditorStore.getState().volume).toBeCloseTo(0.4, 5);

    fireEvent.click(screen.getByRole("button", { name: "Mute" }));
    expect(useEditorStore.getState().muted).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Unmute" }));
    expect(useEditorStore.getState().muted).toBe(false);
  });

  it("shows current and total timecode", () => {
    loadProject([makeClip({ duration: 5 })], { fps: 30 });
    act(() => useEditorStore.getState().setCurrentTime(1.5));
    render(<TransportBar />);

    expect(screen.getByTestId("transport-current-time")).toHaveTextContent(
      "00:00:01:15"
    );
    expect(screen.getByTestId("transport-total-time")).toHaveTextContent(
      "00:00:05:00"
    );
  });
});

describe("VideoStage & PreviewPanel", () => {
  it("renders safely when canvas.getContext returns null", async () => {
    loadProject([
      makeClip({
        id: "motion-1",
        kind: "motion_gfx",
        trackId: "track-motion",
        motionModule: "motion/kinetic-lower-third.ts",
        duration: 5,
      }),
    ]);
    render(<PreviewPanel />);

    expect(screen.getByTestId("preview-panel")).toBeInTheDocument();
    expect(screen.getByText("Test Project")).toBeInTheDocument();
    expect(screen.getByLabelText("Preview compositor canvas")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /export/i })
    ).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByTestId("preview-diagnostics")).toHaveTextContent(
        "Canvas N/A"
      );
    });
  });

  it("renders header zoom controls, canvas HUD and viewport tool rail", () => {
    loadProject([makeClip({ duration: 5 })], { width: 1920, height: 1080, fps: 30 });
    const onFocusTransformField = vi.fn();
    render(<PreviewPanel onFocusTransformField={onFocusTransformField} />);

    const zoomGroup = screen.getByRole("group", { name: "Preview zoom" });
    expect(within(zoomGroup).getByRole("button", { name: "Fit" })).toBeInTheDocument();
    expect(within(zoomGroup).getByRole("button", { name: "50%" })).toBeInTheDocument();
    expect(within(zoomGroup).getByRole("button", { name: "100%" })).toBeInTheDocument();

    const hud = screen.getByTestId("preview-diagnostics");
    expect(hud).toHaveTextContent("1920×1080");
    expect(hud).toHaveTextContent("30 fps");
    expect(hud).toHaveTextContent(/active/);

    const rail = screen.getByRole("toolbar", { name: "Viewport tools" });
    fireEvent.click(within(rail).getByRole("button", { name: "Split" }));
    expect(useEditorStore.getState().toolMode).toBe("split");
    fireEvent.click(within(rail).getByRole("button", { name: "Select" }));
    expect(useEditorStore.getState().toolMode).toBe("select");

    fireEvent.click(within(rail).getByRole("button", { name: "Move" }));
    expect(onFocusTransformField).toHaveBeenCalledWith("x");
    fireEvent.click(within(rail).getByRole("button", { name: "Rotate" }));
    expect(onFocusTransformField).toHaveBeenCalledWith("rotation");
    fireEvent.click(within(rail).getByRole("button", { name: "Scale" }));
    expect(onFocusTransformField).toHaveBeenCalledWith("scale");
  });

  it("omits the transport bar when hideTransport is set while keeping header zoom", () => {
    loadProject();
    render(<PreviewPanel hideTransport />);
    expect(screen.queryByTestId("transport-bar")).not.toBeInTheDocument();
    expect(screen.getByRole("group", { name: "Preview zoom" })).toBeInTheDocument();
  });

  it("toggles safe zones and locks aspect ratios", () => {
    loadProject([makeClip({ duration: 5 })], { width: 1920, height: 1080 });
    render(<PreviewPanel />);

    const frame = screen.getByTestId("video-stage-frame");
    expect(frame).toHaveAttribute("data-aspect-ratio", "16:9");

    const safeButton = screen.getByRole("button", { name: /safe zones/i });
    expect(safeButton).toHaveAttribute("aria-pressed", "false");
    expect(frame).toHaveAttribute("data-safe-zones", "false");
    fireEvent.click(safeButton);
    expect(safeButton).toHaveAttribute("aria-pressed", "true");
    expect(frame).toHaveAttribute("data-safe-zones", "true");

    fireEvent.click(screen.getByRole("button", { name: "9:16" }));
    expect(frame).toHaveAttribute("data-aspect-ratio", "9:16");
    fireEvent.click(screen.getByRole("button", { name: "1:1" }));
    expect(frame).toHaveAttribute("data-aspect-ratio", "1:1");
    fireEvent.click(screen.getByRole("button", { name: "Auto" }));
    expect(frame).toHaveAttribute("data-aspect-ratio", "16:9");
  });

  it("opens and closes the export modal from the header", () => {
    loadProject();
    render(<PreviewPanel />);

    fireEvent.click(screen.getByRole("button", { name: "Export" }));
    expect(
      screen.getByRole("dialog", { name: "Export MP4 Video" })
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Close modal" }));
    expect(
      screen.queryByRole("dialog", { name: "Export MP4 Video" })
    ).not.toBeInTheDocument();
  });

  it("renders video/audio layers for active media clips and placeholders for missing sources", () => {
    loadProject([
      makeClip({
        id: "b1",
        kind: "b_cut",
        trackId: "track-bcut",
        sourcePath: "/media/clip.mp4",
        duration: 4,
      }),
      makeClip({
        id: "v1",
        kind: "voice",
        trackId: "track-voice",
        sourcePath: "/media/voice.wav",
        duration: 4,
      }),
      makeClip({
        id: "b2",
        kind: "b_cut",
        trackId: "track-bcut",
        name: "Missing media",
        duration: 4,
      }),
    ]);
    render(<VideoStage />);

    const videoLayer = screen.getByTestId("video-layer-b1");
    expect(videoLayer).toBeInTheDocument();
    expect(videoLayer).toHaveAttribute("src", "/media/clip.mp4");
    expect(screen.getByTestId("audio-layer-v1")).toHaveAttribute(
      "src",
      "/media/voice.wav"
    );
    expect(screen.getByTestId("video-placeholder-b2")).toBeInTheDocument();
  });

  it("advances the store clock with requestAnimationFrame and pauses at duration", async () => {
    loadProject([makeClip({ duration: 2 })], { fps: 30 });
    const callbacks: FrameRequestCallback[] = [];
    const rafSpy = vi
      .spyOn(window, "requestAnimationFrame")
      .mockImplementation((callback) => {
        callbacks.push(callback);
        return callbacks.length;
      });
    const cancelSpy = vi
      .spyOn(window, "cancelAnimationFrame")
      .mockImplementation(() => {});

    const { unmount } = render(<VideoStage />);
    act(() => {
      useEditorStore.getState().play();
    });
    await waitFor(() => expect(callbacks.length).toBeGreaterThan(0));

    let clock = 1000;
    const advance = (ms: number) => {
      clock += ms;
      act(() => {
        const cb = callbacks.shift();
        cb?.(clock);
      });
    };

    // First frame establishes the clock baseline (delta 0).
    advance(0);
    expect(useEditorStore.getState().currentTime).toBe(0);

    advance(250);
    expect(useEditorStore.getState().currentTime).toBeCloseTo(0.25, 5);

    advance(250);
    expect(useEditorStore.getState().currentTime).toBeCloseTo(0.5, 5);

    for (let step = 0; step < 6; step += 1) {
      advance(250);
    }
    expect(useEditorStore.getState().currentTime).toBe(2);
    expect(useEditorStore.getState().isPlaying).toBe(false);

    unmount();
    rafSpy.mockRestore();
    cancelSpy.mockRestore();
  });

  it("wraps playback when loop is enabled", async () => {
    loadProject([makeClip({ duration: 1 })], { fps: 30 });
    useEditorStore.getState().setLoop(true);
    const callbacks: FrameRequestCallback[] = [];
    const rafSpy = vi
      .spyOn(window, "requestAnimationFrame")
      .mockImplementation((callback) => {
        callbacks.push(callback);
        return callbacks.length;
      });
    const cancelSpy = vi
      .spyOn(window, "cancelAnimationFrame")
      .mockImplementation(() => {});

    const { unmount } = render(<VideoStage />);
    act(() => {
      useEditorStore.getState().setCurrentTime(0.6);
      useEditorStore.getState().play();
    });
    await waitFor(() => expect(callbacks.length).toBeGreaterThan(0));

    let clock = 1000;
    const advance = (ms: number) => {
      clock += ms;
      act(() => {
        const cb = callbacks.shift();
        cb?.(clock);
      });
    };

    advance(0); // baseline, still 0.6
    advance(250);
    expect(useEditorStore.getState().currentTime).toBeCloseTo(0.85, 5);
    advance(250); // 1.1 -> wraps to 0.1
    expect(useEditorStore.getState().isPlaying).toBe(true);
    expect(useEditorStore.getState().currentTime).toBeCloseTo(0.1, 5);

    unmount();
    rafSpy.mockRestore();
    cancelSpy.mockRestore();
  });

  it("guards missing requestAnimationFrame", () => {
    loadProject([makeClip({ duration: 2 })]);
    const originalRaf = window.requestAnimationFrame;
    const originalCancel = window.cancelAnimationFrame;
    // @ts-expect-error deliberately simulate an environment without rAF
    window.requestAnimationFrame = undefined;
    // @ts-expect-error deliberately simulate an environment without rAF
    window.cancelAnimationFrame = undefined;
    useEditorStore.getState().play();

    const { unmount } = render(<PreviewPanel />);
    expect(screen.getByTestId("preview-panel")).toBeInTheDocument();
    unmount();

    window.requestAnimationFrame = originalRaf;
    window.cancelAnimationFrame = originalCancel;
  });

  it("drags the selected active clip on the canvas to update x/y", () => {
    loadProject([
      makeClip({
        id: "motion-drag",
        kind: "motion_gfx",
        trackId: "track-motion",
        motionModule: "motion/kinetic-lower-third.ts",
        duration: 5,
      }),
    ]);
    useEditorStore.getState().selectClip("motion-drag");
    render(<VideoStage />);

    const canvas = screen.getByLabelText("Preview compositor canvas");
    // jsdom doesn't implement PointerEvent, so dispatch pointer-named
    // MouseEvents which carry clientX/clientY.
    fireEvent(
      canvas,
      new MouseEvent("pointerdown", {
        bubbles: true,
        clientX: 100,
        clientY: 100,
      })
    );
    fireEvent(
      canvas,
      new MouseEvent("pointermove", {
        bubbles: true,
        clientX: 140,
        clientY: 80,
      })
    );
    fireEvent(canvas, new MouseEvent("pointerup", { bubbles: true }));

    const clip = useEditorStore
      .getState()
      .manifest?.clips.find((entry) => entry.id === "motion-drag");
    expect(clip?.transform.x).toBeCloseTo(40, 5);
    expect(clip?.transform.y).toBeCloseTo(-20, 5);
  });
});

describe("ExportModal", () => {
  const manifest = () => makeManifest();

  it("renders nothing when closed and builds a default output path", () => {
    const { container } = render(
      <ExportModal open={false} onClose={vi.fn()} manifest={manifest()} />
    );
    expect(container).toBeEmptyDOMElement();
    expect(buildDefaultOutputPath(manifest())).toBe(
      "/tmp/project/exports/Test_Project.mp4"
    );
  });

  it("selects an output path via saveFileDialog and guards null results", async () => {
    render(<ExportModal open onClose={vi.fn()} manifest={manifest()} />);
    const input = screen.getByLabelText("Output path") as HTMLInputElement;
    expect(input.value).toBe("/tmp/project/exports/Test_Project.mp4");

    // Null dialog result leaves the path unchanged.
    mockSaveDialog.mockResolvedValueOnce(null);
    fireEvent.click(screen.getByRole("button", { name: "Browse" }));
    await waitFor(() => expect(mockSaveDialog).toHaveBeenCalledTimes(1));
    expect(input.value).toBe("/tmp/project/exports/Test_Project.mp4");

    mockSaveDialog.mockResolvedValueOnce("/tmp/custom-export.mp4");
    fireEvent.click(screen.getByRole("button", { name: "Browse" }));
    await waitFor(() => expect(input.value).toBe("/tmp/custom-export.mp4"));
    expect(mockSaveDialog).toHaveBeenLastCalledWith(
      expect.objectContaining({
        filters: [{ name: "MP4 Video", extensions: ["mp4"] }],
      })
    );
  });

  it("subscribes to progress, updates the bar, filters stale events and shows success", async () => {
    let progressHandler: ((payload: ExportProgress) => void) | null = null;
    const unlisten = vi.fn<() => void>();
    mockOnExportProgress.mockImplementation(async (handler) => {
      progressHandler = handler;
      return unlisten;
    });
    // Keep the export pending so we can drive progress events manually.
    mockExportVideo.mockImplementation(() => new Promise<string>(() => {}));

    render(<ExportModal open onClose={vi.fn()} manifest={manifest()} />);
    await waitFor(() => expect(progressHandler).not.toBeNull());

    // Events before an export starts are ignored.
    act(() => {
      progressHandler?.({
        percent: 10,
        currentTimeSec: 0.4,
        totalDurationSec: 4,
        status: "encoding",
        message: "Stale event",
      });
    });
    expect(screen.getByTestId("export-percent")).toHaveTextContent("0%");
    expect(screen.queryByText("Stale event")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Start Export" }));
    await waitFor(() => expect(mockExportVideo).toHaveBeenCalledTimes(1));

    const request = mockExportVideo.mock.calls[0][0] as ExportRequest;
    expect(request.projectRoot).toBe("/tmp/project");
    expect(request.outputPath).toBe("/tmp/project/exports/Test_Project.mp4");
    expect(request.manifest.id).toBe("proj-export-test");
    expect(request.includeMotionOverlays).toBe(true);
    expect(request.crf).toBe(20);
    expect(request.overlayDir).toBeUndefined();

    act(() => {
      progressHandler?.({
        percent: 42,
        currentTimeSec: 1.68,
        totalDurationSec: 4,
        status: "encoding",
        message: "Encoding frame 42",
      });
    });
    expect(screen.getByTestId("export-percent")).toHaveTextContent("42%");
    expect(
      screen.getByRole("progressbar", { name: "Export progress" })
    ).toHaveAttribute("aria-valuenow", "42");
    expect(screen.getByTestId("export-status")).toHaveTextContent("Encoding");
    expect(screen.getByText("Encoding frame 42")).toBeInTheDocument();

    act(() => {
      progressHandler?.({
        percent: 100,
        currentTimeSec: 4,
        totalDurationSec: 4,
        status: "completed",
        message: "Finished",
        outputPath: "/tmp/project/exports/Test_Project.mp4",
      });
    });
    expect(screen.getByTestId("export-status")).toHaveTextContent("Completed");
    expect(screen.getByTestId("export-percent")).toHaveTextContent("100%");
    expect(screen.getByTestId("export-success-path")).toHaveTextContent(
      "/tmp/project/exports/Test_Project.mp4"
    );

    // Late events after completion are filtered out.
    act(() => {
      progressHandler?.({
        percent: 15,
        currentTimeSec: 0.6,
        totalDurationSec: 4,
        status: "encoding",
        message: "Late event",
      });
    });
    expect(screen.getByTestId("export-percent")).toHaveTextContent("100%");
    expect(screen.getByTestId("export-status")).toHaveTextContent("Completed");
  });

  it("shows an error alert when exportVideo rejects", async () => {
    mockExportVideo.mockRejectedValueOnce(new Error("FFmpeg not found on PATH"));

    render(<ExportModal open onClose={vi.fn()} manifest={manifest()} />);
    fireEvent.click(screen.getByRole("button", { name: "Start Export" }));

    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        "FFmpeg not found on PATH"
      );
    });
    expect(screen.getByTestId("export-status")).toHaveTextContent("Failed");
    expect(mockExportVideo).toHaveBeenCalledTimes(1);
  });

  it("shows failed progress events as errors", async () => {
    let progressHandler: ((payload: ExportProgress) => void) | null = null;
    mockOnExportProgress.mockImplementation(async (handler) => {
      progressHandler = handler;
      return vi.fn<() => void>();
    });
    mockExportVideo.mockImplementation(() => new Promise<string>(() => {}));

    render(<ExportModal open onClose={vi.fn()} manifest={manifest()} />);
    await waitFor(() => expect(progressHandler).not.toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "Start Export" }));
    await waitFor(() => expect(mockExportVideo).toHaveBeenCalledTimes(1));

    act(() => {
      progressHandler?.({
        percent: 12,
        currentTimeSec: 0.5,
        totalDurationSec: 4,
        status: "failed",
        message: "Disk full",
      });
    });
    expect(screen.getByRole("alert")).toHaveTextContent("Disk full");
    expect(screen.getByTestId("export-status")).toHaveTextContent("Failed");
    expect(screen.getByTestId("export-percent")).toHaveTextContent("12%");
  });

  it("skips the overlay PNG pass gracefully when canvas is unavailable and still exports", async () => {
    const motionManifest = makeManifest([
      makeClip({
        id: "m1",
        kind: "motion_gfx",
        trackId: "track-motion",
        motionModule: "motion/kinetic-lower-third.ts",
        duration: 4,
      }),
    ]);
    mockExportVideo.mockResolvedValueOnce(
      "/tmp/project/exports/Test_Project.mp4"
    );

    render(<ExportModal open onClose={vi.fn()} manifest={motionManifest} />);
    fireEvent.click(screen.getByRole("button", { name: "Start Export" }));

    await waitFor(() => expect(mockExportVideo).toHaveBeenCalledTimes(1));
    const request = mockExportVideo.mock.calls[0][0] as ExportRequest;
    expect(request.includeMotionOverlays).toBe(true);
    expect(request.overlayDir).toBeUndefined();
    expect(screen.getByTestId("export-overlay-note")).toHaveTextContent(
      /skipped/i
    );
    await waitFor(() => {
      expect(screen.getByTestId("export-success-path")).toHaveTextContent(
        "/tmp/project/exports/Test_Project.mp4"
      );
    });
  });

  it("cleans up the progress listener on unmount and close", async () => {
    const unlistenOne = vi.fn<() => void>();
    mockOnExportProgress.mockImplementation(async () => unlistenOne);

    const first = render(
      <ExportModal open onClose={vi.fn()} manifest={manifest()} />
    );
    await waitFor(() => expect(mockOnExportProgress).toHaveBeenCalledTimes(1));
    first.unmount();
    expect(unlistenOne).toHaveBeenCalledTimes(1);

    const unlistenTwo = vi.fn<() => void>();
    mockOnExportProgress.mockImplementation(async () => unlistenTwo);
    const onClose = vi.fn();
    const second = render(
      <ExportModal open onClose={onClose} manifest={manifest()} />
    );
    await waitFor(() => expect(mockOnExportProgress).toHaveBeenCalledTimes(2));

    fireEvent.click(screen.getByRole("button", { name: "Close modal" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(unlistenTwo).toHaveBeenCalledTimes(1);

    second.rerender(
      <ExportModal open={false} onClose={onClose} manifest={manifest()} />
    );
    expect(unlistenTwo).toHaveBeenCalledTimes(1);
  });

  it("validates empty output path and CRF range", async () => {
    render(<ExportModal open onClose={vi.fn()} manifest={manifest()} />);

    const pathInput = screen.getByLabelText("Output path");
    fireEvent.change(pathInput, { target: { value: "   " } });
    fireEvent.click(screen.getByRole("button", { name: "Start Export" }));
    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        /output file path/i
      );
    });
    expect(mockExportVideo).not.toHaveBeenCalled();

    fireEvent.change(pathInput, {
      target: { value: "/tmp/project/out.mp4" },
    });
    const crfInput = screen.getByLabelText("CRF");
    fireEvent.change(crfInput, { target: { value: "99" } });
    fireEvent.click(screen.getByRole("button", { name: "Start Export" }));
    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(/CRF/i);
    });
    expect(mockExportVideo).not.toHaveBeenCalled();
  });
});
