import { describe, expect, it } from "vitest";
import {
  AI_PROVIDER_IDS,
  type AgentChatEvent,
  type AgentPromptRequest,
  type PtyOutputEvent,
} from "../agent";
import { IPC_COMMANDS, IPC_EVENTS } from "../ipc";
import {
  DEFAULT_CLIP_TRANSFORM,
  EASING_TYPES,
  TRACK_KIND_ORDER,
  type Clip,
  type ProjectManifest,
  type PropSchemaField,
  type TrackKind,
} from "../project";
import {
  TTS_MODELS,
  TTS_VOCAL_TAGS,
  TTS_VOICES,
  type TtsSynthesizeRequest,
  type TtsSynthesizeResponse,
} from "../tts";
import { tauriBridge, isTauriRuntime } from "../../lib/tauriBridge";

describe("Canonical Data Contracts", () => {
  it("pins exact track kinds, easings, AI providers, and Gemini 3.8 TTS constants", () => {
    expect(TRACK_KIND_ORDER).toEqual(["motion_gfx", "b_cut", "a_cut", "voice"]);
    expect(EASING_TYPES).toEqual([
      "linear",
      "easeIn",
      "easeOut",
      "easeInOut",
      "spring",
    ]);
    expect(AI_PROVIDER_IDS).toEqual(["claude", "codex", "agy", "opencode"]);
    expect(TTS_MODELS).toEqual([
      "gemini-3.8-flash-lite-tts",
      "gemini-3.8-flash-tts",
    ]);
    expect(TTS_VOICES).toEqual([
      "Kore",
      "Puck",
      "Charon",
      "Fenrir",
      "Aoede",
      "Leda",
      "Orus",
      "Zephyr",
    ]);
    expect(TTS_VOCAL_TAGS).toContain("<short pause>");
  });

  it("pins all 19 IPC command names and all 6 IPC event names", () => {
    const commands = Object.values(IPC_COMMANDS);
    const events = Object.values(IPC_EVENTS);

    expect(commands).toHaveLength(19);
    expect(new Set(commands).size).toBe(19);
    expect(commands).toEqual(
      expect.arrayContaining([
        "create_project",
        "open_project",
        "save_project",
        "read_motion_files",
        "write_motion_file",
        "import_media",
        "extract_reference_video",
        "export_video",
        "detect_ai_providers",
        "pty_spawn",
        "pty_write",
        "pty_resize",
        "pty_kill",
        "agent_send_prompt",
        "agent_stop",
        "tts_synthesize",
        "tts_get_quota",
        "tts_save_api_key",
        "tts_get_api_key_status",
      ])
    );

    expect(events).toHaveLength(6);
    expect(new Set(events).size).toBe(6);
    expect(events).toEqual(
      expect.arrayContaining([
        "project:external-update",
        "motion:file-changed",
        "export:progress",
        "agent:pty-output",
        "agent:pty-exit",
        "agent:chat-event",
      ])
    );
  });

  it("round-trips a full ProjectManifest JSON matching Rust camelCase schema", () => {
    const propField: PropSchemaField = {
      key: "headline",
      label: "Headline",
      type: "text",
      defaultValue: "CutCode Studio",
      keyframable: false,
    };

    const clip: Clip = {
      id: "clip-1",
      trackId: "track-motion",
      kind: "motion_gfx",
      name: "Kinetic Lower Third",
      timelineStart: 1.5,
      duration: 4.0,
      sourceIn: 0,
      motionModule: "motion/kinetic-lower-third.ts",
      props: {
        headline: "CutCode Studio",
        accentWidth: 8,
        showSubtitle: true,
      },
      transform: { ...DEFAULT_CLIP_TRANSFORM },
      volume: 1,
      keyframes: {
        opacity: [
          { id: "kf-1", time: 0, value: 0, easing: "easeOut" },
          { id: "kf-2", time: 0.5, value: 1, easing: "spring" },
        ],
        "prop.accentWidth": [
          { id: "kf-3", time: 0, value: 0, easing: "easeInOut" },
        ],
      },
    };

    const manifest: ProjectManifest = {
      version: "1.0.0",
      id: "proj-1",
      name: "Test Project",
      rootDir: "/tmp/cutcode-test",
      width: 1920,
      height: 1080,
      fps: 30,
      tracks: TRACK_KIND_ORDER.map((kind: TrackKind, idx) => ({
        id: `track-${kind}`,
        kind,
        name: kind,
        muted: false,
        hidden: false,
        locked: false,
        order: idx,
      })),
      clips: [clip],
      templates: [
        {
          id: "kinetic-lower-third",
          name: "Kinetic Lower Third",
          description: "Title + subtitle lower third",
          defaultDuration: 4,
          modulePath: "motion/kinetic-lower-third.ts",
          propSchema: [propField],
        },
      ],
      createdAt: "2026-12-14T00:00:00Z",
      updatedAt: "2026-12-14T00:00:00Z",
    };

    const parsed = JSON.parse(JSON.stringify(manifest)) as ProjectManifest;
    expect(parsed).toEqual(manifest);
    expect(parsed.clips[0].keyframes?.opacity?.[1].easing).toBe("spring");
  });

  it("validates agent and TTS contracts plus non-Tauri browser/jsdom safe bridge fallbacks", async () => {
    const promptReq: AgentPromptRequest = {
      providerId: "claude",
      projectRoot: "/tmp/proj",
      prompt: "Add kinetic lower third at playhead",
      manifest: await tauriBridge.createProject("/tmp/proj", "Mock"),
      playheadTime: 2.5,
      selectedClipIds: [],
      includePlayheadContext: true,
      includeSelectedClipContext: true,
      includeTemplatesContext: true,
    };
    const chatEvent: AgentChatEvent = {
      runId: "run-1",
      providerId: "claude",
      kind: "file_changed",
      filePath: "motion/lower_third.ts",
      timestamp: "2026-12-14T00:00:00Z",
    };
    const ptyEvent: PtyOutputEvent = {
      sessionId: "term-1",
      data: "hello",
    };
    const ttsReq: TtsSynthesizeRequest = {
      projectRoot: "/tmp/proj",
      text: "Welcome to CutCode Studio.",
      model: "gemini-3.8-flash-lite-tts",
      voice: "Kore",
      stylePrompt: "crisp",
    };

    expect(isTauriRuntime()).toBe(false);
    expect(promptReq.providerId).toBe("claude");
    expect(chatEvent.kind).toBe("file_changed");
    expect(ptyEvent.sessionId).toBe("term-1");

    const providers = await tauriBridge.detectAiProviders();
    expect(providers).toHaveLength(4);
    expect(providers.map((p) => p.id)).toEqual([
      "claude",
      "codex",
      "agy",
      "opencode",
    ]);

    const ttsRes: TtsSynthesizeResponse = await tauriBridge.ttsSynthesize(ttsReq);
    expect(ttsRes.model).toBe("gemini-3.8-flash-lite-tts");
    expect(ttsRes.voice).toBe("Kore");
    expect(ttsRes.waveformPeaks).toHaveLength(200);

    const unlisten = await tauriBridge.onProjectExternalUpdate(() => {});
    expect(typeof unlisten).toBe("function");
    unlisten();

    expect(tauriBridge.convertFileSrc("blob:http://localhost/123")).toBe(
      "blob:http://localhost/123"
    );

    const savedHash = await tauriBridge.saveProject(promptReq.manifest);
    expect(typeof savedHash).toBe("string");

    const quota = await tauriBridge.ttsGetQuota("/tmp/proj");
    expect(quota.estimatedLimit).toBeGreaterThan(0);

    const keyStatus = await tauriBridge.ttsGetApiKeyStatus();
    expect(keyStatus.configured).toBe(false);
    expect(keyStatus.source).toBe("none");

    const refInfo = await tauriBridge.extractReferenceVideo(
      "/tmp/proj",
      "/tmp/ref.mp4"
    );
    expect(refInfo.fileName).toBe("ref.mp4");

    const exportedPath = await tauriBridge.exportVideo({
      projectRoot: "/tmp/proj",
      manifest: promptReq.manifest,
      outputPath: "/tmp/out.mp4",
      includeMotionOverlays: true,
    });
    expect(exportedPath).toBe("/tmp/out.mp4");
  });
});
