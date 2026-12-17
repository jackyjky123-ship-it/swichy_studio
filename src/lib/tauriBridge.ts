import {
  convertFileSrc as tauriConvertFileSrc,
  invoke as tauriInvoke,
} from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as dialogOpen, save as dialogSave } from "@tauri-apps/plugin-dialog";
import type {
  AgentChatEvent,
  AgentPromptRequest,
  AiProviderId,
  AiProviderInfo,
  PtyExitEvent,
  PtyOutputEvent,
} from "../types/agent";
import {
  IPC_COMMANDS,
  IPC_EVENTS,
  type IpcEventName,
  type IpcEventPayloads,
} from "../types/ipc";
import type {
  ExportProgress,
  ExportRequest,
  MediaMetadata,
  MotionFileEntry,
  ProjectManifest,
  ReferenceVideoInfo,
  TrackKind,
} from "../types/project";
import type {
  TtsApiKeyStatus,
  TtsQuotaStatus,
  TtsSynthesizeRequest,
  TtsSynthesizeResponse,
} from "../types/tts";

export type { UnlistenFn };

export interface DialogFilter {
  name: string;
  extensions: string[];
}

export interface OpenDialogOptions {
  title?: string;
  defaultPath?: string;
  directory?: boolean;
  multiple?: boolean;
  filters?: DialogFilter[];
}

export interface SaveDialogOptions {
  title?: string;
  defaultPath?: string;
  filters?: DialogFilter[];
}

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  if (typeof window === "undefined") return false;
  const internals = window.__TAURI_INTERNALS__ as
    | { invoke?: unknown }
    | undefined;
  return typeof internals?.invoke === "function";
}

export function convertFileSrc(filePath: string): string {
  if (!filePath) return "";
  if (
    filePath.startsWith("http://") ||
    filePath.startsWith("https://") ||
    filePath.startsWith("blob:") ||
    filePath.startsWith("data:") ||
    filePath.startsWith("asset:")
  ) {
    return filePath;
  }
  const internals =
    typeof window !== "undefined"
      ? (window.__TAURI_INTERNALS__ as { convertFileSrc?: unknown } | undefined)
      : undefined;
  if (typeof internals?.convertFileSrc === "function") {
    return tauriConvertFileSrc(filePath);
  }
  return filePath;
}

function createDefaultManifest(rootDir: string, name: string): ProjectManifest {
  const now = new Date().toISOString();
  return {
    version: "1.0.0",
    id: `proj_${Date.now()}`,
    name,
    rootDir,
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
    clips: [],
    templates: [],
    createdAt: now,
    updatedAt: now,
  };
}

function defaultMockProviders(): AiProviderInfo[] {
  return [
    {
      id: "claude",
      displayName: "Claude Code",
      binaryName: "claude",
      available: false,
      installHint: "Install Claude Code CLI and ensure `claude` is on PATH.",
    },
    {
      id: "codex",
      displayName: "Codex",
      binaryName: "codex",
      available: false,
      installHint: "Install OpenAI Codex CLI (`npm i -g @openai/codex`).",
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

async function subscribeEvent<E extends IpcEventName>(
  eventName: E,
  handler: (payload: IpcEventPayloads[E]) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<IpcEventPayloads[E]>(eventName, (event) => {
    handler(event.payload);
  });
}

// --- Dialog & File Helpers ---

export async function openFileDialog(
  options?: OpenDialogOptions
): Promise<string | string[] | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  return dialogOpen(options);
}

export async function saveFileDialog(
  options?: SaveDialogOptions
): Promise<string | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  return dialogSave(options);
}

// --- Project & Watcher IPC Commands ---

export async function createProject(
  rootDir: string,
  name: string
): Promise<ProjectManifest> {
  if (!isTauriRuntime()) {
    return createDefaultManifest(rootDir, name);
  }
  return tauriInvoke<ProjectManifest>(IPC_COMMANDS.CREATE_PROJECT, {
    rootDir,
    name,
  });
}

export async function openProject(rootDir: string): Promise<ProjectManifest> {
  if (!isTauriRuntime()) {
    return createDefaultManifest(rootDir, "Browser Preview Project");
  }
  return tauriInvoke<ProjectManifest>(IPC_COMMANDS.OPEN_PROJECT, { rootDir });
}

export async function saveProject(manifest: ProjectManifest): Promise<string> {
  if (!isTauriRuntime()) {
    return "browser-preview-noop";
  }
  return tauriInvoke<string>(IPC_COMMANDS.SAVE_PROJECT, { manifest });
}

export async function readMotionFiles(
  rootDir: string
): Promise<MotionFileEntry[]> {
  if (!isTauriRuntime()) {
    return [];
  }
  return tauriInvoke<MotionFileEntry[]>(IPC_COMMANDS.READ_MOTION_FILES, {
    rootDir,
  });
}

export async function writeMotionFile(
  rootDir: string,
  relativePath: string,
  content: string
): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return tauriInvoke<void>(IPC_COMMANDS.WRITE_MOTION_FILE, {
    rootDir,
    relativePath,
    content,
  });
}

// --- Media & Export IPC Commands ---

export async function importMedia(
  projectRoot: string,
  sourcePath: string,
  targetKind: TrackKind
): Promise<MediaMetadata> {
  if (!isTauriRuntime()) {
    const fileName = sourcePath.split(/[\\/]/).pop() || "media.mp4";
    return {
      assetPath: sourcePath,
      relativePath: `assets/${targetKind}/${fileName}`,
      fileName,
      kind: targetKind,
      duration: 5.0,
      width: targetKind === "voice" ? undefined : 1920,
      height: targetKind === "voice" ? undefined : 1080,
      fps: targetKind === "voice" ? undefined : 30,
      hasAudio: true,
      hasVideo: targetKind !== "voice",
      waveformPeaks:
        targetKind === "voice"
          ? Array.from({ length: 200 }, (_, i) =>
              Number((0.25 + 0.55 * Math.abs(Math.sin(i * 0.25))).toFixed(3))
            )
          : undefined,
    };
  }
  return tauriInvoke<MediaMetadata>(IPC_COMMANDS.IMPORT_MEDIA, {
    projectRoot,
    sourcePath,
    targetKind,
  });
}

export async function extractReferenceVideo(
  projectRoot: string,
  videoPath: string
): Promise<ReferenceVideoInfo> {
  if (!isTauriRuntime()) {
    const fileName = videoPath.split(/[\\/]/).pop() || "reference.mp4";
    return {
      id: `ref_${Date.now()}`,
      sourcePath: videoPath,
      fileName,
      duration: 8.0,
      width: 1920,
      height: 1080,
      fps: 30,
      framePaths: [],
    };
  }
  return tauriInvoke<ReferenceVideoInfo>(IPC_COMMANDS.EXTRACT_REFERENCE_VIDEO, {
    projectRoot,
    videoPath,
  });
}

export async function exportVideo(request: ExportRequest): Promise<string> {
  if (!isTauriRuntime()) {
    return request.outputPath;
  }
  return tauriInvoke<string>(IPC_COMMANDS.EXPORT_VIDEO, { request });
}

// --- AI Desktop Agent & PTY IPC Commands ---

export async function detectAiProviders(
  customPaths?: Partial<Record<AiProviderId, string>> | Record<string, string>
): Promise<AiProviderInfo[]> {
  if (!isTauriRuntime()) {
    return defaultMockProviders();
  }
  const normalizedPaths = customPaths
    ? Object.fromEntries(
        Object.entries(customPaths).filter(
          (entry): entry is [string, string] =>
            typeof entry[1] === "string" && entry[1].trim().length > 0
        )
      )
    : null;
  return tauriInvoke<AiProviderInfo[]>(IPC_COMMANDS.DETECT_AI_PROVIDERS, {
    customPaths:
      normalizedPaths && Object.keys(normalizedPaths).length > 0
        ? normalizedPaths
        : null,
  });
}

export async function ptySpawn(
  sessionId: string,
  cwd: string,
  providerId: AiProviderId | null | undefined,
  cols: number,
  rows: number
): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return tauriInvoke<void>(IPC_COMMANDS.PTY_SPAWN, {
    sessionId,
    cwd,
    providerId: providerId ?? null,
    cols,
    rows,
  });
}

export async function ptyWrite(sessionId: string, data: string): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return tauriInvoke<void>(IPC_COMMANDS.PTY_WRITE, { sessionId, data });
}

export async function ptyResize(
  sessionId: string,
  cols: number,
  rows: number
): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return tauriInvoke<void>(IPC_COMMANDS.PTY_RESIZE, { sessionId, cols, rows });
}

export async function ptyKill(sessionId: string): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return tauriInvoke<void>(IPC_COMMANDS.PTY_KILL, { sessionId });
}

export async function agentSendPrompt(
  request: AgentPromptRequest
): Promise<string> {
  if (!isTauriRuntime()) {
    return request.runId ?? `mock_run_${Date.now()}`;
  }
  return tauriInvoke<string>(IPC_COMMANDS.AGENT_SEND_PROMPT, { request });
}

export async function agentStop(runId: string): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return tauriInvoke<void>(IPC_COMMANDS.AGENT_STOP, { runId });
}

// --- Gemini 3.8 TTS IPC Commands ---

export async function ttsSynthesize(
  request: TtsSynthesizeRequest
): Promise<TtsSynthesizeResponse> {
  if (!isTauriRuntime()) {
    return {
      audioPath: "",
      relativePath: "assets/voice/mock_tts.wav",
      durationSec: 2.0,
      waveformPeaks: Array.from({ length: 200 }, (_, i) =>
        Number((0.2 + 0.6 * Math.abs(Math.sin(i * 0.2))).toFixed(3))
      ),
      cached: false,
      chunksCount: 1,
      model: request.model,
      voice: request.voice,
    };
  }
  return tauriInvoke<TtsSynthesizeResponse>(IPC_COMMANDS.TTS_SYNTHESIZE, {
    request,
  });
}

export async function ttsGetQuota(
  projectRoot?: string
): Promise<TtsQuotaStatus> {
  if (!isTauriRuntime()) {
    return {
      date: new Date().toISOString().slice(0, 10),
      requestsToday: 0,
      cacheHitsToday: 0,
      estimatedLimit: 100,
    };
  }
  return tauriInvoke<TtsQuotaStatus>(IPC_COMMANDS.TTS_GET_QUOTA, {
    projectRoot: projectRoot ?? null,
  });
}

export async function ttsSaveApiKey(apiKey: string): Promise<TtsApiKeyStatus> {
  if (!isTauriRuntime()) {
    const trimmed = apiKey.trim();
    return {
      configured: trimmed.length > 0,
      source: trimmed.length > 0 ? "secrets_file" : "none",
      maskedKey:
        trimmed.length > 6
          ? `${trimmed.slice(0, 4)}...${trimmed.slice(-4)}`
          : undefined,
    };
  }
  return tauriInvoke<TtsApiKeyStatus>(IPC_COMMANDS.TTS_SAVE_API_KEY, {
    apiKey,
  });
}

export async function ttsGetApiKeyStatus(): Promise<TtsApiKeyStatus> {
  if (!isTauriRuntime()) {
    return {
      configured: false,
      source: "none",
    };
  }
  return tauriInvoke<TtsApiKeyStatus>(IPC_COMMANDS.TTS_GET_API_KEY_STATUS);
}

// --- Event Subscription Helpers ---

export function onProjectExternalUpdate(
  handler: (payload: ProjectManifest) => void
): Promise<UnlistenFn> {
  return subscribeEvent(IPC_EVENTS.PROJECT_EXTERNAL_UPDATE, handler);
}

export function onMotionFileChanged(
  handler: (payload: MotionFileEntry) => void
): Promise<UnlistenFn> {
  return subscribeEvent(IPC_EVENTS.MOTION_FILE_CHANGED, handler);
}

export function onExportProgress(
  handler: (payload: ExportProgress) => void
): Promise<UnlistenFn> {
  return subscribeEvent(IPC_EVENTS.EXPORT_PROGRESS, handler);
}

export function onPtyOutput(
  handler: (payload: PtyOutputEvent) => void
): Promise<UnlistenFn> {
  return subscribeEvent(IPC_EVENTS.AGENT_PTY_OUTPUT, handler);
}

export function onPtyExit(
  handler: (payload: PtyExitEvent) => void
): Promise<UnlistenFn> {
  return subscribeEvent(IPC_EVENTS.AGENT_PTY_EXIT, handler);
}

export function onAgentChatEvent(
  handler: (payload: AgentChatEvent) => void
): Promise<UnlistenFn> {
  return subscribeEvent(IPC_EVENTS.AGENT_CHAT_EVENT, handler);
}

export const tauriBridge = {
  isTauriRuntime,
  convertFileSrc,
  openFileDialog,
  saveFileDialog,
  createProject,
  openProject,
  saveProject,
  readMotionFiles,
  writeMotionFile,
  importMedia,
  extractReferenceVideo,
  exportVideo,
  detectAiProviders,
  ptySpawn,
  ptyWrite,
  ptyResize,
  ptyKill,
  agentSendPrompt,
  agentStop,
  ttsSynthesize,
  ttsGetQuota,
  ttsSaveApiKey,
  ttsGetApiKeyStatus,
  onProjectExternalUpdate,
  onMotionFileChanged,
  onExportProgress,
  onPtyOutput,
  onPtyExit,
  onAgentChatEvent,
} as const;
