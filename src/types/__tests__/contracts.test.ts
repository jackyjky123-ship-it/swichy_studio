import { describe, expect, it } from "vitest";
import {
  AI_PROVIDER_IDS,
  type AgentChatEvent,
  type AgentPromptRequest,
  type PtyOutputEvent,
} from "../agent";
import { IPC_COMMANDS, IPC_EVENTS } from "../ipc";
import {
  BLEND_MODES,
  DEFAULT_CLIP_TRANSFORM,
  DEFAULT_TRACK_KINDS,
  EASING_TYPES,
  EFFECT_STRIP_TYPES,
  STRIP_COLOR_TAGS,
  STRIP_FILTERS,
  STRIP_MODIFIER_TYPES,
  STRIP_TYPES,
  TEXT_ALIGNS,
  TEXT_VALIGNS,
  TRACK_KIND_ORDER,
  WIPE_TRANSITIONS,
  type BlendMode,
  type Clip,
  type EffectStripType,
  type Marker,
  type ProjectManifest,
  type PropSchemaField,
  type StripColorTag,
  type StripCrop,
  type StripEffect,
  type StripFilter,
  type StripModifier,
  type StripModifierType,
  type StripType,
  type TextStripData,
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

  it("pins Blender-VSE strip, effect, blend, modifier, filter, and tag constants", () => {
    expect(DEFAULT_TRACK_KINDS).toEqual([
      "motion_gfx",
      "b_cut",
      "a_cut",
      "voice",
    ]);
    expect(STRIP_TYPES).toEqual([
      "movie",
      "image",
      "sound",
      "text",
      "color",
      "adjustment",
      "effect",
      "motion",
    ]);
    expect(EFFECT_STRIP_TYPES).toEqual([
      "crossfade",
      "gamma_cross",
      "wipe",
      "add",
      "subtract",
      "multiply",
      "alpha_over",
      "alpha_under",
      "color_mix",
      "glow",
      "gaussian_blur",
      "speed",
    ]);
    expect(BLEND_MODES).toEqual([
      "normal",
      "alpha_over",
      "add",
      "multiply",
      "screen",
      "overlay",
      "darken",
      "lighten",
      "soft_light",
      "hard_light",
      "difference",
      "exclusion",
      "color_dodge",
      "color_burn",
    ]);
    expect(STRIP_MODIFIER_TYPES).toEqual(["brightness_contrast", "blur"]);
    expect(STRIP_FILTERS).toEqual(["nearest", "bilinear", "bicubic"]);
    expect(STRIP_COLOR_TAGS).toEqual([
      "none",
      "red",
      "orange",
      "yellow",
      "green",
      "blue",
      "purple",
    ]);
    expect(WIPE_TRANSITIONS).toEqual(["single", "double", "iris", "clock"]);
    expect(TEXT_ALIGNS).toEqual(["left", "center", "right"]);
    expect(TEXT_VALIGNS).toEqual(["top", "middle", "bottom"]);
  });

  it("round-trips extended sequencer clip fields and markers with camelCase keys", () => {
    const stripType: StripType = "text";
    const blendMode: BlendMode = "soft_light";
    const colorTag: StripColorTag = "purple";
    const filter: StripFilter = "bicubic";
    const effectType: EffectStripType = "gaussian_blur";
    const modifierType: StripModifierType = "brightness_contrast";
    const effect: StripEffect = { type: effectType, blur: 10, input1: "c-base" };
    const text: TextStripData = {
      text: "CutCode",
      size: 64,
      color: "#FFFFFF",
      align: "center",
      valign: "middle",
      wrapWidth: 960,
      outline: { width: 2, color: "#000000" },
      shadow: { dx: 1, dy: 2, blur: 4, color: "rgba(0,0,0,0.4)" },
    };
    const modifiers: StripModifier[] = [
      { id: "mod-1", type: modifierType, enabled: true, brightness: 0.1, contrast: 20 },
    ];
    const crop: StripCrop = { left: 4, right: 4, top: 2, bottom: 2 };
    const markers: Marker[] = [
      { id: "m-1", name: "Intro", time: 0, color: "#F59E0B" },
    ];

    const manifest: ProjectManifest = {
      version: "1.0.0",
      id: "proj-vse",
      name: "VSE Roundtrip",
      rootDir: "/tmp/vse",
      width: 1920,
      height: 1080,
      fps: 30,
      tracks: [
        {
          id: "track-ch-1",
          kind: "channel",
          name: "Channel 1",
          muted: false,
          hidden: false,
          locked: false,
          order: 0,
          channel: 5,
        },
      ],
      clips: [
        {
          id: "clip-vse",
          trackId: "track-ch-1",
          kind: "channel",
          name: "Text Strip",
          timelineStart: 2.25,
          duration: 3.5,
          sourceIn: 0,
          transform: { ...DEFAULT_CLIP_TRANSFORM },
          volume: 1,
          stripType,
          blendMode,
          locked: false,
          colorTag,
          effect,
          text,
          modifiers,
          filter,
          flipX: true,
          flipY: false,
          crop,
          saturation: 1.1,
          multiply: 0.95,
        },
      ],
      templates: [],
      markers,
      createdAt: "2026-12-19T00:00:00Z",
      updatedAt: "2026-12-19T00:00:00Z",
    };

    const raw = JSON.stringify(manifest);
    expect(raw).toContain('"blendMode":"soft_light"');
    expect(raw).toContain('"stripType":"text"');
    expect(raw).toContain('"timelineStart":2.25');
    expect(raw).toContain('"colorTag":"purple"');
    expect(raw).toContain('"flipX":true');
    expect(raw).toContain('"wrapWidth":960');
    expect(JSON.parse(raw)).toEqual(manifest);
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
