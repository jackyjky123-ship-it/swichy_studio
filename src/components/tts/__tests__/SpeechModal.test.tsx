import "@testing-library/jest-dom/vitest";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import {
  DEFAULT_CLIP_TRANSFORM,
  type ProjectManifest,
} from "../../../types/project";
import {
  convertFileSrc,
  ttsGetApiKeyStatus,
  ttsGetQuota,
  ttsSaveApiKey,
  ttsSynthesize,
} from "../../../lib/tauriBridge";
import { useEditorStore } from "../../../store/useEditorStore";
import { SpeechModal } from "../SpeechModal";

vi.mock("../../../lib/tauriBridge", () => ({
  convertFileSrc: vi.fn((path: string) =>
    `asset://localhost/${path.replace(/^\/+/, "")}`
  ),
  ttsSynthesize: vi.fn(),
  ttsGetQuota: vi.fn(),
  ttsSaveApiKey: vi.fn(),
  ttsGetApiKeyStatus: vi.fn(),
}));

const mockConvertFileSrc = vi.mocked(convertFileSrc);
const mockSynthesize = vi.mocked(ttsSynthesize);
const mockGetQuota = vi.mocked(ttsGetQuota);
const mockSaveApiKey = vi.mocked(ttsSaveApiKey);
const mockGetApiKeyStatus = vi.mocked(ttsGetApiKeyStatus);

const NOW = "2026-12-17T00:00:00.000Z";
const PROJECT_ROOT = "/tmp/cutcode-tts";

function createManifest(): ProjectManifest {
  return {
    version: "1.0.0",
    id: "proj-tts",
    name: "TTS Project",
    rootDir: PROJECT_ROOT,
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
        id: "track-voice",
        kind: "voice",
        name: "Voice",
        muted: false,
        hidden: false,
        locked: false,
        order: 1,
      },
    ],
    clips: [],
    templates: [],
    createdAt: NOW,
    updatedAt: NOW,
  };
}

function loadProject() {
  useEditorStore.getState().loadProject(createManifest());
}

beforeEach(() => {
  vi.clearAllMocks();
  useEditorStore.getState().reset();
  mockConvertFileSrc.mockImplementation(
    (path: string) => `asset://localhost/${path.replace(/^\/+/, "")}`
  );
  mockGetQuota.mockResolvedValue({
    date: "2026-12-17",
    requestsToday: 2,
    cacheHitsToday: 1,
    estimatedLimit: 100,
  });
  mockGetApiKeyStatus.mockResolvedValue({
    configured: false,
    source: "none",
  });
  mockSaveApiKey.mockResolvedValue({
    configured: true,
    source: "secrets_file",
    maskedKey: "AIza...9999",
  });
});

describe("SpeechModal setup and status", () => {
  it("renders models, 8 voices, vocal tags, and loads quota + API key status", async () => {
    loadProject();
    render(<SpeechModal open onClose={vi.fn()} />);

    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(screen.getByLabelText("Model")).toHaveValue(
      "gemini-3.8-flash-lite-tts"
    );
    expect(
      screen.getAllByText(/Free-Tier Friendly/i).length
    ).toBeGreaterThan(0);

    const voiceGroup = screen.getByRole("group", { name: "Voice" });
    expect(within(voiceGroup).getAllByRole("button")).toHaveLength(8);
    for (const tag of [
      "<short pause>",
      "<laugh>",
      "<sigh>",
      "<gasp>",
    ]) {
      expect(
        screen.getByRole("button", { name: tag })
      ).toBeInTheDocument();
    }

    await waitFor(() =>
      expect(mockGetQuota).toHaveBeenCalledWith(PROJECT_ROOT)
    );
    expect(mockGetApiKeyStatus).toHaveBeenCalledTimes(1);
    expect(await screen.findByText("2 / 100")).toBeInTheDocument();
    expect(screen.getByText("Cache hits today")).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByTestId("tts-api-key-status")).toHaveTextContent(
        /No API key configured/i
      )
    );
  });

  it("saves an API key and shows the masked configured status", async () => {
    loadProject();
    const user = userEvent.setup();
    render(<SpeechModal open onClose={vi.fn()} />);

    const input = screen.getByLabelText("Gemini API key");
    await user.type(input, "AIza-secret-9999");
    await user.click(screen.getByRole("button", { name: /Save API Key/i }));

    await waitFor(() =>
      expect(mockSaveApiKey).toHaveBeenCalledWith("AIza-secret-9999")
    );
    await waitFor(() =>
      expect(screen.getByTestId("tts-api-key-status")).toHaveTextContent(
        /API key configured/i
      )
    );
    expect(screen.getByText("AIza...9999")).toBeInTheDocument();
    expect(input).toHaveValue("");
  });

  it("inserts vocal tags and shows chunk estimate past 1200 characters", async () => {
    loadProject();
    render(<SpeechModal open onClose={vi.fn()} />);
    await waitFor(() =>
      expect(screen.getByTestId("tts-api-key-status")).toHaveTextContent(
        /No API key configured/i
      )
    );

    const scriptInput = screen.getByLabelText("Script");
    fireEvent.change(scriptInput, {
      target: { value: "Hello " },
    });
    fireEvent.click(screen.getByRole("button", { name: "<sigh>" }));
    expect(scriptInput).toHaveValue("Hello <sigh>");

    fireEvent.change(scriptInput, {
      target: { value: "a".repeat(1300) },
    });
    expect(screen.getByText("1300 chars")).toBeInTheDocument();
    expect(screen.getByText(/2 chunks/i)).toBeInTheDocument();
  });
});

describe("SpeechModal synthesis", () => {
  it("adds a Voice-track clip with duration, peaks, sourcePath, and selects it", async () => {
    const manifestWithExisting = createManifest();
    manifestWithExisting.clips.push({
      id: "existing-motion",
      trackId: "track-motion",
      kind: "motion_gfx",
      name: "Background Title",
      timelineStart: 0,
      duration: 10,
      sourceIn: 0,
      transform: { ...DEFAULT_CLIP_TRANSFORM },
      volume: 1,
    });
    useEditorStore.getState().loadProject(manifestWithExisting);
    useEditorStore.getState().setCurrentTime(4.5);
    const onGenerated = vi.fn();
    mockSynthesize.mockResolvedValue({
      audioPath: `${PROJECT_ROOT}/assets/voice/speech.wav`,
      relativePath: "assets/voice/speech.wav",
      durationSec: 3.2,
      waveformPeaks: [0.1, 0.4, 0.9],
      cached: true,
      chunksCount: 2,
      model: "gemini-3.8-flash-tts",
      voice: "Puck",
    });

    const user = userEvent.setup();
    render(
      <SpeechModal open onClose={vi.fn()} onGenerated={onGenerated} />
    );

    await user.type(
      screen.getByLabelText("Script"),
      "Hello from the speech modal test"
    );
    await user.selectOptions(
      screen.getByLabelText("Model"),
      "gemini-3.8-flash-tts"
    );
    await user.click(screen.getByRole("button", { name: "Puck" }));
    await user.type(
      screen.getByLabelText("Style Prompt"),
      "Warm narrator"
    );
    await user.click(
      screen.getByRole("button", {
        name: /Generate & Add to Voice Track/i,
      })
    );

    await waitFor(() =>
      expect(useEditorStore.getState().manifest?.clips).toHaveLength(2)
    );

    expect(mockSynthesize).toHaveBeenCalledWith({
      projectRoot: PROJECT_ROOT,
      text: "Hello from the speech modal test",
      model: "gemini-3.8-flash-tts",
      voice: "Puck",
      stylePrompt: "Warm narrator",
    });

    const manifest = useEditorStore.getState().manifest!;
    const clip = manifest.clips.find((candidate) => candidate.kind === "voice");
    if (!clip) throw new Error("Expected a Voice clip to be inserted");
    expect(manifest.clips[0].id).toBe("existing-motion");
    expect(clip.kind).toBe("voice");
    expect(clip.trackId).toBe("track-voice");
    expect(clip.timelineStart).toBe(4.5);
    expect(clip.duration).toBe(3.2);
    expect(clip.sourcePath).toBe(
      `${PROJECT_ROOT}/assets/voice/speech.wav`
    );
    expect(clip.sourceIn).toBe(0);
    expect(clip.sourceDuration).toBe(3.2);
    expect(clip.waveformPeaks).toEqual([0.1, 0.4, 0.9]);
    expect(clip.volume).toBe(1);
    expect(clip.transform).toEqual(DEFAULT_CLIP_TRANSFORM);
    expect(clip.name).toContain("Hello");
    expect(clip.color).toBe("var(--track-voice)");
    expect(useEditorStore.getState().selectedClipIds).toEqual([clip.id]);
    expect(onGenerated).toHaveBeenCalledWith(
      expect.objectContaining({ durationSec: 3.2 }),
      clip.id
    );

    const audio = await screen.findByTestId("tts-audio-preview");
    expect(audio).toHaveAttribute(
      "src",
      "asset://localhost/tmp/cutcode-tts/assets/voice/speech.wav"
    );
    expect(mockConvertFileSrc).toHaveBeenCalledWith(
      `${PROJECT_ROOT}/assets/voice/speech.wav`
    );
    expect(screen.getByText(/Cached/i)).toBeInTheDocument();
    expect(screen.getByText("3.20s")).toBeInTheDocument();
    expect(screen.getByText(/2 chunks/i)).toBeInTheDocument();

    await waitFor(() =>
      expect(mockGetQuota.mock.calls.length).toBeGreaterThanOrEqual(2)
    );
  });

  it("shows parsed 429 cooldown, preserves inputs, and disables generate", async () => {
    loadProject();
    mockSynthesize.mockRejectedValue(
      "RATE_LIMITED:30:Too many requests, slow down"
    );

    const user = userEvent.setup();
    render(<SpeechModal open onClose={vi.fn()} />);

    const script = screen.getByLabelText("Script");
    const style = screen.getByLabelText("Style Prompt");
    await user.type(script, "Keep this script intact");
    await user.type(style, "Calm delivery");
    await user.click(screen.getByRole("button", { name: "Fenrir" }));
    await user.click(
      screen.getByRole("button", {
        name: /Generate & Add to Voice Track/i,
      })
    );

    expect(
      await screen.findByText(/Rate limited — retry in 30s/i)
    ).toBeInTheDocument();
    expect(script).toHaveValue("Keep this script intact");
    expect(style).toHaveValue("Calm delivery");
    expect(screen.getByRole("button", { name: "Fenrir" })).toHaveAttribute(
      "aria-pressed",
      "true"
    );
    expect(
      screen.getByRole("button", {
        name: /Generate & Add to Voice Track/i,
      })
    ).toBeDisabled();
    expect(
      screen.getByText(/Too many requests, slow down/i)
    ).toBeInTheDocument();
    expect(useEditorStore.getState().manifest?.clips).toHaveLength(0);
    expect(screen.queryByTestId("tts-audio-preview")).toBeNull();
  });

  it("shows non-429 API errors and preserves the script", async () => {
    loadProject();
    mockSynthesize.mockRejectedValue("Gemini API key is missing.");
    const user = userEvent.setup();
    render(<SpeechModal open onClose={vi.fn()} />);

    const script = screen.getByLabelText("Script");
    await user.type(script, "Do not clear me");
    await user.click(
      screen.getByRole("button", {
        name: /Generate & Add to Voice Track/i,
      })
    );

    expect(
      await screen.findByText(/Gemini API key is missing/i)
    ).toBeInTheDocument();
    expect(script).toHaveValue("Do not clear me");
    expect(screen.queryByTestId("tts-cooldown")).toBeNull();
  });

  it("handles a missing project gracefully without calling synthesis", async () => {
    render(<SpeechModal open onClose={vi.fn()} />);

    fireEvent.change(screen.getByLabelText("Script"), {
      target: { value: "No project speech" },
    });
    fireEvent.click(
      screen.getByRole("button", {
        name: /Generate & Add to Voice Track/i,
      })
    );

    expect(
      await screen.findByText(/No project is open/i)
    ).toBeInTheDocument();
    expect(mockSynthesize).not.toHaveBeenCalled();
  });

  it("renders nothing when closed", () => {
    render(<SpeechModal open={false} onClose={vi.fn()} />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
