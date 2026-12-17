import "@testing-library/jest-dom/vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import { useEditorStore } from "../store/useEditorStore";
import { DEMO_PROJECT_ID } from "../templates/demoProject";
import type { MotionFileEntry, ProjectManifest } from "../types/project";

const bridgeMock = vi.hoisted(() => ({
  externalUpdateHandlers: new Set<(manifest: ProjectManifest) => void>(),
  motionFileHandlers: new Set<(entry: MotionFileEntry) => void>(),
  saveProject: vi.fn(async () => "/tmp/cutcode-demo/project.json"),
  readMotionFiles: vi.fn(async () => [] as MotionFileEntry[]),
}));

// Terminal needs a DOM/canvas backend that jsdom does not provide.
vi.mock("@xterm/xterm", () => {
  class MockTerminal {
    cols = 80;
    rows = 24;
    open = vi.fn();
    write = vi.fn();
    writeln = vi.fn();
    clear = vi.fn();
    focus = vi.fn();
    dispose = vi.fn();
    loadAddon = vi.fn();
    onData = vi.fn(() => ({ dispose: vi.fn() }));
  }
  return { Terminal: MockTerminal };
});

vi.mock("@xterm/addon-fit", () => {
  class MockFitAddon {
    fit = vi.fn();
  }
  return { FitAddon: MockFitAddon };
});

vi.mock("../lib/tauriBridge", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/tauriBridge")>();
  return {
    ...actual,
    saveProject: bridgeMock.saveProject,
    readMotionFiles: bridgeMock.readMotionFiles,
    onProjectExternalUpdate: vi.fn(
      (handler: (manifest: ProjectManifest) => void) => {
        bridgeMock.externalUpdateHandlers.add(handler);
        return Promise.resolve(() => {
          bridgeMock.externalUpdateHandlers.delete(handler);
        });
      },
    ),
    onMotionFileChanged: vi.fn((handler: (entry: MotionFileEntry) => void) => {
      bridgeMock.motionFileHandlers.add(handler);
      return Promise.resolve(() => {
        bridgeMock.motionFileHandlers.delete(handler);
      });
    }),
  };
});

function clipCount(): number {
  return useEditorStore.getState().manifest?.clips.length ?? 0;
}

function renderStudio() {
  return render(<App />);
}

describe("CutCode Studio AppIntegration", () => {
  beforeEach(() => {
    useEditorStore.getState().reset();
    bridgeMock.externalUpdateHandlers.clear();
    bridgeMock.motionFileHandlers.clear();
    bridgeMock.saveProject.mockClear();
    bridgeMock.readMotionFiles.mockClear();

    // jsdom lacks canvas/media implementations; guard so components take
    // their real browser fallback paths without noisy console errors.
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(
      () => Promise.resolve(),
    );
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  });

  afterEach(() => {
    cleanup();
    useEditorStore.getState().reset();
    vi.restoreAllMocks();
  });

  it("renders the 4-zone studio shell with the instant demo project", () => {
    renderStudio();

    expect(screen.getByTestId("studio-shell")).toBeInTheDocument();
    expect(screen.getByTestId("top-bar")).toBeInTheDocument();

    const workbench = screen.getByLabelText("AI Workbench");
    expect(workbench).toBeInTheDocument();
    expect(
      within(workbench).getByRole("tab", { name: "Live Terminal" }),
    ).toBeInTheDocument();

    expect(screen.getByTestId("preview-panel")).toBeInTheDocument();
    expect(screen.getByTestId("right-studio-panel")).toBeInTheDocument();
    expect(screen.getByTestId("timeline-panel")).toBeInTheDocument();
    expect(screen.getByTestId("status-bar")).toBeInTheDocument();

    for (const trackName of ["Motion GFX", "B-Cut", "A-Cut", "Voice"]) {
      expect(screen.getAllByText(trackName).length).toBeGreaterThan(0);
    }

    const manifest = useEditorStore.getState().manifest;
    expect(manifest).not.toBeNull();
    expect(manifest?.id).toBe(DEMO_PROJECT_ID);
    expect(manifest?.clips.length).toBeGreaterThan(0);
    expect(screen.getAllByText(/CutCode Studio Demo/).length).toBeGreaterThan(
      0,
    );
    expect(screen.getByTestId("topbar-project-name")).toHaveTextContent(
      "CutCode Studio Demo",
    );
  });

  it("plays/pauses, splits a clip via the razor tool, and undoes the split", async () => {
    renderStudio();

    const playButton = screen.getByRole("button", { name: "Play" });
    fireEvent.click(playButton);
    expect(useEditorStore.getState().isPlaying).toBe(true);
    expect(screen.getByRole("button", { name: "Pause" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(useEditorStore.getState().isPlaying).toBe(false);

    // Choose the Split (razor) tool from the Sequencer Strip menu.
    fireEvent.click(screen.getByRole("button", { name: "Strip" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Split Tool" }));
    expect(useEditorStore.getState().toolMode).toBe("split");

    const before = clipCount();
    const clipElement = screen.getByLabelText("Clip Demo Voiceover");
    clipElement.getBoundingClientRect = () =>
      ({
        x: 0,
        y: 0,
        top: 0,
        left: 0,
        right: 660,
        bottom: 56,
        width: 660,
        height: 56,
        toJSON: () => ({}),
      }) as DOMRect;

    fireEvent.click(clipElement, { clientX: 120 });

    expect(clipCount()).toBe(before + 1);
    const clips = useEditorStore.getState().manifest?.clips ?? [];
    const voiceClips = clips.filter((clip) => clip.kind === "voice");
    expect(voiceClips.length).toBe(2);

    // Undo via the TopBar button.
    const undoButton = screen.getByRole("button", { name: "Undo" });
    expect(undoButton).toBeEnabled();
    fireEvent.click(undoButton);
    expect(clipCount()).toBe(before);
    expect(useEditorStore.getState().manifest?.clips.filter((c) => c.kind === "voice")).toHaveLength(1);

    // Undo/redo via keyboard shortcuts.
    fireEvent.keyDown(window, { key: "z", ctrlKey: true, shiftKey: true });
    expect(clipCount()).toBe(before + 1);
    fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(clipCount()).toBe(before);
  });

  it("opens the Gemini TTS Speech modal from the timeline toolbar", async () => {
    renderStudio();

    fireEvent.click(screen.getByRole("button", { name: "Speech" }));
    const dialog = await screen.findByRole("dialog");
    expect(
      within(dialog).getByText(/Gemini 3\.8 Flash Lite TTS/i),
    ).toBeInTheDocument();
    expect(within(dialog).getByLabelText("Voice")).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", {
        name: /Generate & Add to Voice Track/i,
      }),
    ).toBeInTheDocument();

    fireEvent.click(
      within(dialog).getByRole("button", { name: "Close speech modal" }),
    );
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
  });

  it("inserts a template from the Template Library drawer onto Motion GFX", async () => {
    renderStudio();

    fireEvent.click(screen.getByRole("button", { name: "Window" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Template Library" }));
    const drawer = await screen.findByRole("dialog", {
      name: "Template Library",
    });

    const before = clipCount();
    fireEvent.click(
      within(drawer).getByRole("button", { name: "Insert Kinetic Lower Third" }),
    );

    expect(clipCount()).toBe(before + 1);
    const clips = useEditorStore.getState().manifest?.clips ?? [];
    const inserted = clips[clips.length - 1];
    expect(inserted.kind).toBe("motion_gfx");
    expect(inserted.trackId).toBe("track-motion");
    expect(inserted.motionModule).toBe("motion/kinetic-lower-third.ts");
    expect(inserted.props).toBeDefined();
    expect(useEditorStore.getState().selectedClipIds).toContain(inserted.id);

    fireEvent.click(
      within(drawer).getByRole("button", { name: "Close template library" }),
    );
    expect(
      screen.queryByRole("dialog", { name: "Template Library" }),
    ).not.toBeInTheDocument();
  });

  it("toggles a keyframe diamond and edits dynamic template props in the inspector", () => {
    renderStudio();

    act(() => {
      const store = useEditorStore.getState();
      store.selectClip("clip-demo-metric");
      store.setCurrentTime(6);
    });

    const scaleToggle = screen.getByTestId("keyframe-toggle-scale");
    expect(scaleToggle).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(scaleToggle);
    expect(scaleToggle).toHaveAttribute("aria-pressed", "true");

    let metricClip = useEditorStore
      .getState()
      .manifest?.clips.find((clip) => clip.id === "clip-demo-metric");
    expect(metricClip?.keyframes?.scale?.length).toBe(3);

    // Select the lower-third clip and edit its dynamic Title prop.
    act(() => {
      useEditorStore.getState().selectClip("clip-demo-lower-third");
    });
    const titleInput = screen.getByLabelText("Title");
    fireEvent.change(titleInput, { target: { value: "Edited in Inspector" } });

    const lowerThird = useEditorStore
      .getState()
      .manifest?.clips.find((clip) => clip.id === "clip-demo-lower-third");
    expect(lowerThird?.props?.title).toBe("Edited in Inspector");
    expect(metricClip).toBeDefined();
  });

  it("syncs an external AI project.json update without echoing a save", async () => {
    renderStudio();

    await waitFor(() => {
      expect(bridgeMock.externalUpdateHandlers.size).toBeGreaterThan(0);
    });

    bridgeMock.saveProject.mockClear();
    const current = useEditorStore.getState().manifest;
    expect(current).not.toBeNull();

    const external: ProjectManifest = {
      ...(current as ProjectManifest),
      clips: (current as ProjectManifest).clips.map((clip) =>
        clip.id === "clip-demo-metric"
          ? { ...clip, name: "External KPI Rename" }
          : clip,
      ),
      updatedAt: "2026-12-17T12:00:00.000Z",
    };

    act(() => {
      for (const handler of bridgeMock.externalUpdateHandlers) {
        handler(external);
      }
    });

    await waitFor(() => {
      const updated = useEditorStore
        .getState()
        .manifest?.clips.find((clip) => clip.id === "clip-demo-metric");
      expect(updated?.name).toBe("External KPI Rename");
    });
    expect(screen.getByLabelText("Clip External KPI Rename")).toBeInTheDocument();

    // The external update must not trigger a save_project feedback loop.
    await new Promise((resolve) => setTimeout(resolve, 450));
    expect(bridgeMock.saveProject).not.toHaveBeenCalled();
  });

  it("opens the Export modal from the TopBar Export button", async () => {
    renderStudio();

    fireEvent.click(screen.getByRole("button", { name: "Export" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Export MP4 Video",
    });
    expect(dialog).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Close modal" }));
    await waitFor(() => {
      expect(
        screen.queryByRole("dialog", { name: "Export MP4 Video" }),
      ).not.toBeInTheDocument();
    });
  });

  it("shows Sequencer Frame/Start/End readouts and clamps frame input seeks", () => {
    renderStudio();

    const frameInput = screen.getByLabelText("Current frame");
    expect(frameInput).toBeInTheDocument();
    expect(screen.getByLabelText("Start frame")).toHaveValue("0");
    expect(screen.getByLabelText("End frame")).toBeInTheDocument();

    fireEvent.focus(frameInput);
    fireEvent.change(frameInput, { target: { value: "-5" } });
    fireEvent.keyDown(frameInput, { key: "Enter" });
    expect(useEditorStore.getState().currentTime).toBe(0);

    fireEvent.focus(frameInput);
    fireEvent.change(frameInput, { target: { value: "not-a-number" } });
    fireEvent.blur(frameInput);
    expect(useEditorStore.getState().currentTime).toBe(0);

    fireEvent.focus(frameInput);
    fireEvent.change(frameInput, { target: { value: "90" } });
    fireEvent.keyDown(frameInput, { key: "Enter" });
    expect(useEditorStore.getState().currentTime).toBeCloseTo(3);
  });

  it("toggles showKeyframes from the Sequencer Keying pill", () => {
    renderStudio();

    expect(useEditorStore.getState().showKeyframes).toBe(true);
    const keying = screen.getByRole("button", { name: "Keyframes" });
    expect(keying).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(keying);
    expect(useEditorStore.getState().showKeyframes).toBe(false);
    expect(keying).toHaveAttribute("aria-pressed", "false");
  });

  it("streams motion file changes from the watcher into the Motion Code viewer", async () => {
    renderStudio();

    await waitFor(() => {
      expect(bridgeMock.motionFileHandlers.size).toBeGreaterThan(0);
    });

    const entry: MotionFileEntry = {
      relativePath: "motion/agent-glow.ts",
      content:
        "export function render(ctx, state) { ctx.fillRect(0, 0, state.width, state.height); }",
      updatedAt: "2026-12-17T12:00:00.000Z",
    };

    act(() => {
      for (const handler of bridgeMock.motionFileHandlers) handler(entry);
    });

    fireEvent.click(screen.getByRole("tab", { name: /Motion Code/i }));
    expect(
      await screen.findByRole("option", { name: "motion/agent-glow.ts" }),
    ).toBeInTheDocument();
  });
});
