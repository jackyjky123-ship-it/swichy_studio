import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  agentSendPrompt,
  agentStop,
  convertFileSrc,
  detectAiProviders,
  extractReferenceVideo,
  onAgentChatEvent,
  openFileDialog,
} from "../../../lib/tauriBridge";
import { useEditorStore } from "../../../store/useEditorStore";
import type {
  AgentChatEvent,
  AgentPromptRequest,
  AiProviderInfo,
} from "../../../types/agent";
import type {
  ProjectManifest,
  ReferenceVideoInfo,
} from "../../../types/project";
import { AiChatPane } from "../AiChatPane";

vi.mock("../../../lib/tauriBridge", () => ({
  detectAiProviders: vi.fn(),
  openFileDialog: vi.fn(),
  extractReferenceVideo: vi.fn(),
  agentSendPrompt: vi.fn(),
  agentStop: vi.fn(),
  onAgentChatEvent: vi.fn(),
  convertFileSrc: vi.fn((path: string) => `asset://${path}`),
}));

const mockedDetectAiProviders = vi.mocked(detectAiProviders);
const mockedOpenFileDialog = vi.mocked(openFileDialog);
const mockedExtractReferenceVideo = vi.mocked(extractReferenceVideo);
const mockedAgentSendPrompt = vi.mocked(agentSendPrompt);
const mockedAgentStop = vi.mocked(agentStop);
const mockedOnAgentChatEvent = vi.mocked(onAgentChatEvent);
const mockedConvertFileSrc = vi.mocked(convertFileSrc);

function createProviders(): AiProviderInfo[] {
  return [
    {
      id: "claude",
      displayName: "Claude Code",
      binaryName: "claude",
      available: true,
      resolvedPath: "/usr/local/bin/claude",
      version: "1.2.3",
    },
    {
      id: "codex",
      displayName: "Codex",
      binaryName: "codex",
      available: true,
      resolvedPath: "/usr/bin/codex",
    },
    {
      id: "agy",
      displayName: "Antigravity",
      binaryName: "agy",
      available: false,
      installHint: "Install Antigravity CLI and ensure `agy` is on PATH.",
    },
    {
      id: "opencode",
      displayName: "OpenCode",
      binaryName: "opencode",
      available: false,
      installHint: "Install OpenCode CLI and ensure `opencode` is on PATH.",
    },
  ];
}

function createManifest(): ProjectManifest {
  return {
    version: "1.0.0",
    id: "proj-1",
    name: "Test Project",
    rootDir: "/tmp/proj",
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
    ],
    clips: [
      {
        id: "clip-1",
        trackId: "track-motion",
        kind: "motion_gfx",
        name: "Kinetic Lower Third",
        timelineStart: 0,
        duration: 4,
        sourceIn: 0,
        transform: { x: 0, y: 0, scale: 1, rotation: 0, opacity: 1 },
        volume: 1,
      },
    ],
    templates: [],
    createdAt: "2026-12-17T00:00:00Z",
    updatedAt: "2026-12-17T00:00:00Z",
  };
}

function createReferenceVideo(frameCount = 8): ReferenceVideoInfo {
  return {
    id: "ref_123",
    sourcePath: "/videos/style.mp4",
    fileName: "style.mp4",
    duration: 12.5,
    width: 1920,
    height: 1080,
    fps: 30,
    framePaths: Array.from(
      { length: frameCount },
      (_, index) =>
        `.ai-editor/reference_frames/ref_${String(index + 1).padStart(2, "0")}.jpg`
    ),
  };
}

let chatEventHandler: ((event: AgentChatEvent) => void) | null = null;
let unlistenSpy: ReturnType<typeof vi.fn>;

beforeEach(() => {
  vi.clearAllMocks();
  try {
    const storage = window.localStorage;
    if (storage && typeof storage.clear === "function") storage.clear();
  } catch {
    // jsdom may run without a storage backend in this environment.
  }
  chatEventHandler = null;
  unlistenSpy = vi.fn();

  const manifest = createManifest();
  useEditorStore.getState().reset();
  useEditorStore.setState({
    manifest,
    projectRoot: "/tmp/proj",
    currentTime: 3.25,
    selectedClipIds: ["clip-1"],
  });

  mockedDetectAiProviders.mockResolvedValue(createProviders());
  mockedOpenFileDialog.mockResolvedValue(null);
  mockedExtractReferenceVideo.mockResolvedValue(createReferenceVideo());
  mockedAgentSendPrompt.mockResolvedValue("run-1");
  mockedAgentStop.mockResolvedValue(undefined);
  mockedConvertFileSrc.mockImplementation((path: string) => `asset://${path}`);
  mockedOnAgentChatEvent.mockImplementation((handler) => {
    chatEventHandler = handler;
    return Promise.resolve(unlistenSpy as unknown as () => void);
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("AiChatPane", () => {
  it("switches between detected providers and sends the selected provider id", async () => {
    const user = userEvent.setup();
    render(<AiChatPane />);

    await waitFor(() => {
      expect(mockedDetectAiProviders).toHaveBeenCalledWith({});
    });

    const modelSelector = await screen.findByRole("combobox", {
      name: /AI model/i,
    });
    await waitFor(() => {
      expect(modelSelector).toHaveTextContent("Claude Code");
      expect(modelSelector).toHaveTextContent("Available");
    });

    await user.click(modelSelector);
    const claudeOption = screen.getByRole("option", {
      name: /Claude Code \(available\)/i,
    });
    const codexOption = screen.getByRole("option", {
      name: /Codex \(available\)/i,
    });
    const antigravityOption = screen.getByRole("option", {
      name: /Antigravity \(unavailable\)/i,
    });

    expect(claudeOption).toHaveAttribute("aria-selected", "true");
    expect(codexOption).toHaveAttribute(
      "title",
      expect.stringContaining("/usr/bin/codex")
    );
    expect(antigravityOption).toHaveAttribute(
      "title",
      expect.stringContaining("Install Antigravity CLI")
    );

    await user.click(codexOption);
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(modelSelector).toHaveTextContent("Codex");
    expect(modelSelector).toHaveAttribute("aria-expanded", "false");

    await user.type(screen.getByLabelText("Prompt"), "Trim the intro");
    await user.click(screen.getByRole("button", { name: /send prompt/i }));

    await waitFor(() => {
      expect(mockedAgentSendPrompt).toHaveBeenCalledTimes(1);
    });

    const request = mockedAgentSendPrompt.mock.calls[0][0] as AgentPromptRequest;
    expect(request.providerId).toBe("codex");
    expect(request.prompt).toBe("Trim the intro");
    expect(request.projectRoot).toBe("/tmp/proj");
    expect(request.runId).toBeTruthy();
  });

  it("prefers authenticated providers by default and surfaces login-required hints", async () => {
    const user = userEvent.setup();
    const providers = createProviders();
    providers[0] = {
      ...providers[0],
      authenticated: false,
      authHint:
        "Claude Code is installed but not logged in. Run `claude` and complete `/login`.",
    };
    providers[1] = {
      ...providers[1],
      available: false,
      resolvedPath: undefined,
      installHint: "Install OpenAI Codex CLI (`npm i -g @openai/codex`).",
    };
    providers[2] = {
      id: "agy",
      displayName: "Antigravity",
      binaryName: "agy",
      available: true,
      authenticated: true,
      resolvedPath: "/usr/bin/agy",
    };
    mockedDetectAiProviders.mockResolvedValue(providers);

    render(<AiChatPane />);

    const modelSelector = await screen.findByRole("combobox", {
      name: /AI model/i,
    });
    await waitFor(() => {
      expect(modelSelector).toHaveTextContent("Antigravity");
      expect(modelSelector).toHaveTextContent("Available");
    });

    await user.click(modelSelector);
    const antigravityOption = screen.getByRole("option", {
      name: /Antigravity \(available\)/i,
    });
    const claudeOption = screen.getByRole("option", {
      name: /Claude Code \(login required\)/i,
    });
    expect(antigravityOption).toHaveAttribute("aria-selected", "true");
    expect(claudeOption).toHaveAttribute(
      "title",
      expect.stringContaining("not logged in")
    );

    await user.click(claudeOption);
    expect(modelSelector).toHaveTextContent("Claude Code");
    expect(modelSelector).toHaveTextContent("Login required");
    expect(screen.getByRole("note")).toHaveTextContent(
      "Claude Code is installed but not logged in"
    );
  });

  it("supports keyboard selection and Escape in the model selector", async () => {
    const user = userEvent.setup();
    render(<AiChatPane />);

    const modelSelector = await screen.findByRole("combobox", {
      name: /AI model/i,
    });
    await waitFor(() => expect(modelSelector).toHaveTextContent("Claude Code"));

    modelSelector.focus();
    await user.keyboard("{ArrowDown}");
    expect(modelSelector).toHaveAttribute("aria-expanded", "true");
    await user.keyboard("{ArrowDown}");
    await user.keyboard("{Enter}");

    expect(modelSelector).toHaveAttribute("aria-expanded", "false");
    expect(modelSelector).toHaveTextContent("Codex");

    await user.keyboard("{ArrowDown}");
    expect(modelSelector).toHaveAttribute("aria-expanded", "true");
    await user.keyboard("{Escape}");
    expect(modelSelector).toHaveAttribute("aria-expanded", "false");
  });

  it("attaches a reference video, renders 8 storyboard thumbnails, and removes it", async () => {
    const user = userEvent.setup();
    const reference = createReferenceVideo(8);
    mockedOpenFileDialog.mockResolvedValueOnce("/videos/style.mp4");
    mockedExtractReferenceVideo.mockResolvedValueOnce(reference);

    render(<AiChatPane />);

    await user.click(
      screen.getByRole("button", { name: /attach reference video/i })
    );

    await waitFor(() => {
      expect(mockedExtractReferenceVideo).toHaveBeenCalledWith(
        "/tmp/proj",
        "/videos/style.mp4"
      );
    });

    expect(await screen.findByText("style.mp4")).toBeInTheDocument();
    expect(screen.getByText("12.5s")).toBeInTheDocument();
    expect(screen.getByText("1920×1080")).toBeInTheDocument();
    expect(screen.getByText("30 fps")).toBeInTheDocument();

    const thumbnails = await screen.findAllByRole("img");
    expect(thumbnails).toHaveLength(8);
    const sources = thumbnails.map((thumbnail) =>
      thumbnail.getAttribute("src")
    );
    expect(sources[0]).toBe(
      "asset:///tmp/proj/.ai-editor/reference_frames/ref_01.jpg"
    );
    expect(sources[7]).toBe(
      "asset:///tmp/proj/.ai-editor/reference_frames/ref_08.jpg"
    );

    await user.click(
      screen.getByRole("button", { name: /remove reference video/i })
    );

    expect(screen.queryByText("style.mp4")).not.toBeInTheDocument();
    expect(screen.queryAllByRole("img")).toHaveLength(0);
  });

  it("accepts a dropped reference video and handles empty frame paths", async () => {
    mockedExtractReferenceVideo.mockResolvedValueOnce(createReferenceVideo(0));
    const { container } = render(<AiChatPane />);

    const file = new File(["video"], "dropped.mp4", { type: "video/mp4" });
    Object.defineProperty(file, "path", { value: "/videos/dropped.mp4" });
    const dataTransfer = {
      files: [file],
      getData: () => "",
      dropEffect: "copy",
    };

    fireEvent.drop(container.firstChild as Element, { dataTransfer });

    await waitFor(() => {
      expect(mockedExtractReferenceVideo).toHaveBeenCalledWith(
        "/tmp/proj",
        "/videos/dropped.mp4"
      );
    });

    expect(
      await screen.findByText("No storyboard frames extracted yet.")
    ).toBeInTheDocument();
    expect(screen.queryAllByRole("img")).toHaveLength(0);
  });

  it("sends manifest, playhead, selection, context flags, reference video, project root, provider and custom binary path", async () => {
    const user = userEvent.setup();
    const reference = createReferenceVideo(8);
    mockedOpenFileDialog.mockResolvedValueOnce("/videos/style.mp4");
    mockedExtractReferenceVideo.mockResolvedValueOnce(reference);

    render(<AiChatPane />);

    await waitFor(() => {
      expect(mockedDetectAiProviders).toHaveBeenCalledWith({});
    });

    // Configure a custom Codex binary path and redetect.
    await user.click(screen.getByRole("button", { name: /provider settings/i }));
    const codexPathInput = screen.getByLabelText(
      "Custom binary path for Codex"
    );
    await user.type(codexPathInput, "/opt/bin/codex");
    await user.click(screen.getByRole("button", { name: /save & redetect/i }));

    await waitFor(() => {
      expect(mockedDetectAiProviders).toHaveBeenLastCalledWith({
        codex: "/opt/bin/codex",
      });
    });

    await user.click(screen.getByRole("combobox", { name: /AI model/i }));
    await user.click(
      screen.getByRole("option", { name: /Codex \(available\)/i })
    );

    // Attach a reference video.
    await user.click(
      screen.getByRole("button", { name: /attach reference video/i })
    );
    await screen.findByText("style.mp4");

    // Toggle context pills: Playhead off, Selected Clip on, Templates off.
    const playheadPill = screen.getByRole("button", { name: "Playhead" });
    const selectedClipPill = screen.getByRole("button", {
      name: "Selected Clip",
    });
    const templatesPill = screen.getByRole("button", { name: "Templates" });
    expect(playheadPill).toHaveAttribute("aria-pressed", "true");
    expect(selectedClipPill).toHaveAttribute("aria-pressed", "true");
    expect(templatesPill).toHaveAttribute("aria-pressed", "true");

    await user.click(playheadPill);
    await user.click(templatesPill);
    expect(playheadPill).toHaveAttribute("aria-pressed", "false");
    expect(selectedClipPill).toHaveAttribute("aria-pressed", "true");
    expect(templatesPill).toHaveAttribute("aria-pressed", "false");

    // Starter prompt chip populates the composer.
    await user.click(
      screen.getByRole("button", {
        name: "Create a kinetic title at the playhead",
      })
    );
    const textarea = screen.getByLabelText("Prompt") as HTMLTextAreaElement;
    expect(textarea.value).toBe("Create a kinetic title at the playhead");

    await user.click(screen.getByRole("button", { name: /send prompt/i }));

    await waitFor(() => {
      expect(mockedAgentSendPrompt).toHaveBeenCalledTimes(1);
    });

    const request = mockedAgentSendPrompt.mock.calls[0][0] as AgentPromptRequest;
    expect(request.providerId).toBe("codex");
    expect(request.projectRoot).toBe("/tmp/proj");
    expect(request.prompt).toBe("Create a kinetic title at the playhead");
    expect(request.manifest).toEqual(useEditorStore.getState().manifest);
    expect(request.playheadTime).toBe(3.25);
    expect(request.selectedClipIds).toEqual(["clip-1"]);
    expect(request.includePlayheadContext).toBe(false);
    expect(request.includeSelectedClipContext).toBe(true);
    expect(request.includeTemplatesContext).toBe(false);
    expect(request.referenceVideo).toEqual(reference);
    expect(request.customBinaryPath).toBe("/opt/bin/codex");
    expect(typeof request.runId).toBe("string");
    expect(request.runId?.length).toBeGreaterThan(0);

    expect(textarea.value).toBe("");
  });

  it("streams transcript events for the active run, ignores other runs, and stops the run", async () => {
    const user = userEvent.setup();
    const { unmount } = render(<AiChatPane />);

    await waitFor(() => {
      expect(mockedOnAgentChatEvent).toHaveBeenCalledTimes(1);
    });
    expect(chatEventHandler).not.toBeNull();

    await user.type(screen.getByLabelText("Prompt"), "Make it pop");
    await user.click(screen.getByRole("button", { name: /send prompt/i }));

    await waitFor(() => {
      expect(mockedAgentSendPrompt).toHaveBeenCalledTimes(1);
    });
    await act(async () => {
      await Promise.resolve();
    });

    const stopButton = await screen.findByRole("button", {
      name: /stop agent run/i,
    });

    const timestamp = "2026-12-17T00:00:00Z";

    // Events from an unrelated run id must be ignored.
    act(() => {
      chatEventHandler?.({
        runId: "other-run",
        providerId: "claude",
        kind: "delta",
        text: "LEAKED FROM ANOTHER RUN",
        timestamp,
      });
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(
      screen.queryByText(/LEAKED FROM ANOTHER RUN/)
    ).not.toBeInTheDocument();

    // Streamed events for run-1 update the transcript.
    act(() => {
      chatEventHandler?.({
        runId: "run-1",
        providerId: "codex",
        kind: "started",
        timestamp,
      });
      chatEventHandler?.({
        runId: "run-1",
        providerId: "codex",
        kind: "delta",
        text: "Applying ",
        timestamp,
      });
      chatEventHandler?.({
        runId: "run-1",
        providerId: "codex",
        kind: "delta",
        text: "lower third.",
        timestamp,
      });
      chatEventHandler?.({
        runId: "run-1",
        providerId: "codex",
        kind: "tool_use",
        toolName: "Edit",
        timestamp,
      });
      chatEventHandler?.({
        runId: "run-1",
        providerId: "codex",
        kind: "file_changed",
        filePath: "motion/lower-third.ts",
        timestamp,
      });
    });

    expect(await screen.findByText("Applying lower third.")).toBeInTheDocument();
    expect(screen.getByText("Edit")).toBeInTheDocument();
    expect(screen.getByText("motion/lower-third.ts")).toBeInTheDocument();

    await user.click(stopButton);

    expect(mockedAgentStop).toHaveBeenCalledWith("run-1");
    expect(await screen.findByText("Stopped")).toBeInTheDocument();
    await waitFor(() => {
      expect(
        screen.queryByRole("button", { name: /stop agent run/i })
      ).not.toBeInTheDocument();
    });

    unmount();
    expect(unlistenSpy).toHaveBeenCalledTimes(1);
  });

  it("shows an error and restores the prompt when agentSendPrompt rejects", async () => {
    const user = userEvent.setup();
    mockedAgentSendPrompt.mockRejectedValueOnce(new Error("CLI not found"));

    render(<AiChatPane />);

    const textarea = screen.getByLabelText("Prompt") as HTMLTextAreaElement;
    await user.type(textarea, "Add captions");
    await user.click(screen.getByRole("button", { name: /send prompt/i }));

    await waitFor(() => {
      expect(
        screen.getAllByText(/Could not start agent: CLI not found/i).length
      ).toBeGreaterThan(0);
    });
    expect(textarea.value).toBe("Add captions");
  });
});
