import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent as ReactDragEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import {
  AlertCircle,
  Clock,
  FileCode,
  Film,
  LayoutTemplate,
  Loader2,
  MousePointer2,
  Paperclip,
  RefreshCw,
  Send,
  Settings,
  Sparkles,
  Square,
  Upload,
  Wrench,
  X,
} from "lucide-react";
import {
  agentSendPrompt,
  agentStop,
  detectAiProviders,
  extractReferenceVideo,
  onAgentChatEvent,
  openFileDialog,
  type UnlistenFn,
} from "../../lib/tauriBridge";
import { useEditorStore } from "../../store/useEditorStore";
import {
  AI_PROVIDER_IDS,
  type AgentChatEvent,
  type AgentPromptRequest,
  type AiProviderId,
  type AiProviderInfo,
} from "../../types/agent";
import type { ReferenceVideoInfo } from "../../types/project";
import { ReferenceVideoChip } from "./ReferenceVideoChip";

export interface AiChatPaneProps {
  projectRoot?: string;
  className?: string;
  onOpenSettings?: () => void;
}

const STORAGE_KEY = "cutcode.aiProviderCustomPaths";

const PROVIDER_FALLBACKS: Record<
  AiProviderId,
  { displayName: string; binaryName: string; installHint: string }
> = {
  claude: {
    displayName: "Claude Code",
    binaryName: "claude",
    installHint: "Install Claude Code CLI and ensure `claude` is on PATH.",
  },
  codex: {
    displayName: "Codex",
    binaryName: "codex",
    installHint: "Install OpenAI Codex CLI (`npm i -g @openai/codex`).",
  },
  agy: {
    displayName: "Antigravity",
    binaryName: "agy",
    installHint: "Install Antigravity CLI and ensure `agy` is on PATH.",
  },
  opencode: {
    displayName: "OpenCode",
    binaryName: "opencode",
    installHint: "Install OpenCode CLI and ensure `opencode` is on PATH.",
  },
};

const STARTER_PROMPTS: readonly string[] = [
  "Add an animated lower third for the intro",
  "Tighten the B-roll to match the voiceover",
  "Create a kinetic title at the playhead",
];

const VIDEO_EXTENSIONS: string[] = [
  "mp4",
  "mov",
  "mkv",
  "webm",
  "m4v",
  "avi",
];

type RunStatus = "streaming" | "completed" | "error" | "stopped";

interface TranscriptEntry {
  id: string;
  kind: "user" | "assistant" | "system";
  runId?: string;
  providerId?: AiProviderId;
  content: string;
  timestamp: string;
  referenceVideo?: ReferenceVideoInfo;
  status?: RunStatus;
  errorText?: string;
  toolNames?: Array<{ id: string; name: string }>;
  filePaths?: Array<{ id: string; path: string }>;
}

let idSeed = 0;

function nextId(prefix: string): string {
  idSeed += 1;
  const randomPart =
    typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? crypto.randomUUID()
      : `${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
  return `${prefix}_${randomPart}_${idSeed}`;
}

function toErrorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return "Unknown error";
}

function normalizeCustomPaths(
  paths: Partial<Record<AiProviderId, string>>
): Partial<Record<AiProviderId, string>> {
  const normalized: Partial<Record<AiProviderId, string>> = {};
  for (const id of AI_PROVIDER_IDS) {
    const value = paths[id];
    if (typeof value === "string" && value.trim().length > 0) {
      normalized[id] = value.trim();
    }
  }
  return normalized;
}

function readStoredPaths(): Partial<Record<AiProviderId, string>> {
  try {
    if (typeof window === "undefined" || !window.localStorage) return {};
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return {};
    const record = parsed as Record<string, unknown>;
    const paths: Partial<Record<AiProviderId, string>> = {};
    for (const id of AI_PROVIDER_IDS) {
      const value = record[id];
      if (typeof value === "string" && value.trim().length > 0) {
        paths[id] = value;
      }
    }
    return paths;
  } catch {
    return {};
  }
}

function writeStoredPaths(paths: Partial<Record<AiProviderId, string>>): void {
  try {
    if (typeof window === "undefined" || !window.localStorage) return;
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(paths));
  } catch {
    // Storage is best-effort; component state still holds the paths.
  }
}

function extractDroppedPath(dataTransfer: DataTransfer | null): string | null {
  if (!dataTransfer) return null;
  const files = dataTransfer.files;
  if (files && files.length > 0) {
    const file = files[0] as File & { path?: string };
    if (typeof file.path === "string" && file.path.trim().length > 0) {
      return file.path;
    }
    if (
      typeof file.name === "string" &&
      (file.name.startsWith("/") || /^[A-Za-z]:[\\/]/.test(file.name))
    ) {
      return file.name;
    }
  }
  try {
    const text =
      dataTransfer.getData("text/plain") || dataTransfer.getData("text/uri-list");
    if (typeof text === "string" && text.trim().length > 0) {
      const line = text
        .split(/\r?\n/)
        .map((candidate) => candidate.trim())
        .find((candidate) => candidate.length > 0);
      if (line) return line;
    }
  } catch {
    // Some synthetic drag events do not implement getData.
  }
  return null;
}

function providerLabelFor(
  providerId: AiProviderId | undefined,
  providers: AiProviderInfo[]
): string {
  if (!providerId) return "Agent";
  const found = providers.find((provider) => provider.id === providerId);
  return found?.displayName ?? PROVIDER_FALLBACKS[providerId].displayName;
}

function TranscriptRow({
  entry,
  providers,
}: {
  entry: TranscriptEntry;
  providers: AiProviderInfo[];
}) {
  if (entry.kind === "system") {
    return (
      <div
        role="alert"
        className="rounded-lg border px-2.5 py-2 text-[11px]"
        style={{
          borderColor: "var(--accent-danger)",
          backgroundColor: "var(--bg-surface)",
          color: "var(--text-primary)",
        }}
      >
        <div className="flex items-start gap-1.5">
          <AlertCircle
            className="mt-0.5 h-3.5 w-3.5 shrink-0"
            aria-hidden="true"
            style={{ color: "var(--accent-danger)" }}
          />
          <span className="break-words">{entry.content}</span>
        </div>
      </div>
    );
  }

  if (entry.kind === "user") {
    return (
      <div className="flex justify-end">
        <div
          className="max-w-[88%] rounded-lg border px-2.5 py-2"
          style={{
            backgroundColor: "var(--bg-elevated)",
            borderColor: "var(--border-strong)",
          }}
        >
          <div
            className="mb-0.5 flex items-center justify-between gap-2 text-[10px] font-semibold uppercase tracking-wider"
            style={{ color: "var(--text-muted)" }}
          >
            <span>You</span>
            {entry.referenceVideo ? (
              <span
                className="flex max-w-[160px] items-center gap-1 truncate normal-case tracking-normal"
                title={entry.referenceVideo.sourcePath}
              >
                <Film className="h-3 w-3 shrink-0" aria-hidden="true" />
                <span className="truncate">{entry.referenceVideo.fileName}</span>
              </span>
            ) : null}
          </div>
          <p
            className="whitespace-pre-wrap break-words text-xs leading-relaxed"
            style={{ color: "var(--text-primary)" }}
          >
            {entry.content}
          </p>
        </div>
      </div>
    );
  }

  const status: RunStatus = entry.status ?? "streaming";
  const statusLabel =
    status === "streaming"
      ? "Streaming"
      : status === "completed"
        ? "Completed"
        : status === "error"
          ? "Error"
          : "Stopped";
  const statusColor =
    status === "streaming"
      ? "var(--accent-amber)"
      : status === "completed"
        ? "var(--accent-success)"
        : status === "error"
          ? "var(--accent-danger)"
          : "var(--text-muted)";

  const fallbackContent =
    status === "streaming"
      ? "Thinking…"
      : status === "stopped"
        ? "Run stopped."
        : "";

  return (
    <div
      className="rounded-lg border px-2.5 py-2"
      style={{
        backgroundColor: "var(--bg-surface)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <div className="mb-1 flex items-center justify-between gap-2">
        <span
          className="truncate text-[10px] font-semibold uppercase tracking-wider"
          style={{ color: "var(--track-motion)" }}
        >
          {providerLabelFor(entry.providerId, providers)}
        </span>
        <span
          className="shrink-0 rounded-full px-1.5 py-0.5 text-[9px] font-medium uppercase tracking-wide"
          style={{ backgroundColor: "var(--bg-elevated)", color: statusColor }}
        >
          {statusLabel}
        </span>
      </div>

      <p
        className="whitespace-pre-wrap break-words text-xs leading-relaxed"
        style={{ color: "var(--text-primary)" }}
      >
        {entry.content || fallbackContent}
      </p>

      {entry.toolNames && entry.toolNames.length > 0 ? (
        <div
          className="mt-1.5 flex flex-wrap gap-1"
          aria-label="Tool activity"
        >
          {entry.toolNames.map((tool) => (
            <span
              key={tool.id}
              className="inline-flex max-w-full items-center gap-1 rounded border px-1.5 py-0.5 text-[10px]"
              style={{
                backgroundColor: "var(--bg-elevated)",
                borderColor: "var(--border-subtle)",
                color: "var(--text-secondary)",
              }}
            >
              <Wrench className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
              {tool.name}
            </span>
          ))}
        </div>
      ) : null}

      {entry.filePaths && entry.filePaths.length > 0 ? (
        <div
          className="mt-1.5 flex flex-wrap gap-1"
          aria-label="File changes"
        >
          {entry.filePaths.map((file) => (
            <span
              key={file.id}
              className="inline-flex max-w-full items-center gap-1 rounded border px-1.5 py-0.5 font-mono text-[10px]"
              style={{
                backgroundColor: "var(--bg-elevated)",
                borderColor: "var(--track-acut)",
                color: "var(--track-acut)",
              }}
              title={file.path}
            >
              <FileCode className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
              <span className="truncate">{file.path}</span>
            </span>
          ))}
        </div>
      ) : null}

      {status === "error" && entry.errorText ? (
        <div
          role="alert"
          className="mt-1.5 rounded border px-2 py-1 text-[10px]"
          style={{
            borderColor: "var(--accent-danger)",
            color: "var(--accent-danger)",
            backgroundColor: "var(--bg-canvas)",
          }}
        >
          {entry.errorText}
        </div>
      ) : null}
    </div>
  );
}

export function AiChatPane({
  projectRoot,
  className,
  onOpenSettings,
}: AiChatPaneProps) {
  const manifest = useEditorStore((state) => state.manifest);
  const storeProjectRoot = useEditorStore((state) => state.projectRoot);
  const currentTime = useEditorStore((state) => state.currentTime);
  const selectedClipIds = useEditorStore((state) => state.selectedClipIds);

  const effectiveProjectRoot =
    projectRoot ?? (storeProjectRoot || manifest?.rootDir || "");

  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // --- Provider detection & custom binary paths ---
  const [providers, setProviders] = useState<AiProviderInfo[]>([]);
  const [detecting, setDetecting] = useState(true);
  const [providerError, setProviderError] = useState<string | null>(null);
  const [selectedProviderId, setSelectedProviderId] =
    useState<AiProviderId>("claude");
  const providerTouchedRef = useRef(false);

  const [customPaths, setCustomPaths] = useState<
    Partial<Record<AiProviderId, string>>
  >(() => readStoredPaths());
  const customPathsRef = useRef(customPaths);
  useEffect(() => {
    customPathsRef.current = customPaths;
  }, [customPaths]);

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [draftPaths, setDraftPaths] = useState<
    Partial<Record<AiProviderId, string>>
  >(customPaths);

  const runDetection = useCallback(
    async (paths: Partial<Record<AiProviderId, string>>) => {
      setDetecting(true);
      try {
        const list = await detectAiProviders(normalizeCustomPaths(paths));
        if (!mountedRef.current) return;
        setProviders(list);
        setProviderError(null);
        if (!providerTouchedRef.current) {
          const firstAvailable = list.find((provider) => provider.available);
          if (firstAvailable) setSelectedProviderId(firstAvailable.id);
        }
      } catch (error) {
        if (!mountedRef.current) return;
        setProviderError(
          `Provider detection failed: ${toErrorMessage(error)}`
        );
      } finally {
        if (mountedRef.current) setDetecting(false);
      }
    },
    []
  );

  useEffect(() => {
    void runDetection(customPathsRef.current);
  }, [runDetection]);

  const providerItems = useMemo<AiProviderInfo[]>(() => {
    return AI_PROVIDER_IDS.map((id) => {
      const detected = providers.find((provider) => provider.id === id);
      if (detected) return detected;
      const meta = PROVIDER_FALLBACKS[id];
      return {
        id,
        displayName: meta.displayName,
        binaryName: meta.binaryName,
        available: false,
        installHint: meta.installHint,
      };
    });
  }, [providers]);

  const selectedProvider =
    providerItems.find((provider) => provider.id === selectedProviderId) ??
    providerItems[0];

  const handleToggleSettings = () => {
    setSettingsOpen((open) => {
      if (!open) setDraftPaths(customPathsRef.current);
      return !open;
    });
  };

  const handleSaveCustomPaths = () => {
    const normalized = normalizeCustomPaths(draftPaths);
    setCustomPaths(normalized);
    customPathsRef.current = normalized;
    writeStoredPaths(normalized);
    setSettingsOpen(false);
    void runDetection(normalized);
  };

  // --- Reference video attachment ---
  const [referenceVideo, setReferenceVideo] =
    useState<ReferenceVideoInfo | null>(null);
  const [extracting, setExtracting] = useState(false);
  const [attachmentError, setAttachmentError] = useState<string | null>(null);
  const [isDraggingVideo, setIsDraggingVideo] = useState(false);

  const handleReferencePath = async (path: string) => {
    setAttachmentError(null);
    setExtracting(true);
    try {
      const info = await extractReferenceVideo(effectiveProjectRoot, path);
      if (!mountedRef.current) return;
      setReferenceVideo(info);
    } catch (error) {
      if (!mountedRef.current) return;
      setAttachmentError(
        `Could not extract reference video: ${toErrorMessage(error)}`
      );
    } finally {
      if (mountedRef.current) setExtracting(false);
    }
  };

  const handleAttachClick = async () => {
    setAttachmentError(null);
    try {
      const picked = await openFileDialog({
        title: "Attach reference video",
        multiple: false,
        filters: [{ name: "Video", extensions: VIDEO_EXTENSIONS }],
      });
      if (!mountedRef.current) return;
      const path = Array.isArray(picked) ? picked[0] : picked;
      if (!path) return;
      await handleReferencePath(path);
    } catch (error) {
      if (!mountedRef.current) return;
      setAttachmentError(
        `Could not open file dialog: ${toErrorMessage(error)}`
      );
    }
  };

  const handleDragOver = (event: ReactDragEvent<HTMLDivElement>) => {
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    if (!isDraggingVideo) setIsDraggingVideo(true);
  };

  const handleDragLeave = (event: ReactDragEvent<HTMLDivElement>) => {
    event.preventDefault();
    const related = event.relatedTarget as Node | null;
    if (!related || !event.currentTarget.contains(related)) {
      setIsDraggingVideo(false);
    }
  };

  const handleDrop = (event: ReactDragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setIsDraggingVideo(false);
    const droppedPath = extractDroppedPath(event.dataTransfer);
    if (!droppedPath) {
      setAttachmentError(
        "Could not read a file path from the drop. Use Attach Reference Video instead."
      );
      return;
    }
    void handleReferencePath(droppedPath);
  };

  // --- Context toggles & prompt composer ---
  const [includePlayheadContext, setIncludePlayheadContext] = useState(true);
  const [includeSelectedClipContext, setIncludeSelectedClipContext] =
    useState(true);
  const [includeTemplatesContext, setIncludeTemplatesContext] = useState(true);

  const [prompt, setPrompt] = useState("");
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  // --- Transcript & run lifecycle ---
  const [entries, setEntries] = useState<TranscriptEntry[]>([]);
  const [sending, setSending] = useState(false);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [stopping, setStopping] = useState(false);
  const [composerError, setComposerError] = useState<string | null>(null);

  const activeRunIdRef = useRef<string | null>(null);
  const activeRunProviderRef = useRef<AiProviderId>("claude");
  const allowedRunIdsRef = useRef<Set<string>>(new Set());
  const finishedRunIdsRef = useRef<Set<string>>(new Set());
  const stoppedRunIdsRef = useRef<Set<string>>(new Set());
  const transcriptEndRef = useRef<HTMLDivElement | null>(null);

  const handleChatEvent = useCallback((event: AgentChatEvent) => {
    if (!allowedRunIdsRef.current.has(event.runId)) return;

    const updateAssistant = (
      updater: (entry: TranscriptEntry) => TranscriptEntry
    ) => {
      setEntries((previous) => {
        const index = previous.findIndex(
          (entry) =>
            entry.kind === "assistant" && entry.runId === event.runId
        );
        if (index >= 0) {
          const next = [...previous];
          next[index] = updater(next[index]);
          return next;
        }
        const base: TranscriptEntry = {
          id: nextId("assistant"),
          kind: "assistant",
          runId: event.runId,
          providerId: event.providerId,
          content: "",
          timestamp: event.timestamp || new Date().toISOString(),
          status: "streaming",
          toolNames: [],
          filePaths: [],
        };
        return [...previous, updater(base)];
      });
    };

    const finish = () => {
      finishedRunIdsRef.current.add(event.runId);
      if (activeRunIdRef.current === event.runId) {
        activeRunIdRef.current = null;
        setActiveRunId(null);
        setSending(false);
        setStopping(false);
      }
    };

    switch (event.kind) {
      case "started":
        updateAssistant((entry) => ({ ...entry, status: "streaming" }));
        break;
      case "delta":
        updateAssistant((entry) => ({
          ...entry,
          content: entry.content + (event.text ?? ""),
          status: "streaming",
        }));
        break;
      case "tool_use":
        updateAssistant((entry) => ({
          ...entry,
          toolNames: [
            ...(entry.toolNames ?? []),
            { id: nextId("tool"), name: event.toolName ?? "Tool" },
          ],
        }));
        break;
      case "file_changed":
        updateAssistant((entry) => ({
          ...entry,
          filePaths: [
            ...(entry.filePaths ?? []),
            { id: nextId("file"), path: event.filePath ?? "Unknown file" },
          ],
        }));
        break;
      case "completed":
        updateAssistant((entry) => ({
          ...entry,
          content:
            event.text && entry.content.length === 0
              ? event.text
              : entry.content,
          status: "completed",
        }));
        finish();
        break;
      case "error":
        updateAssistant((entry) => ({
          ...entry,
          status: "error",
          errorText:
            event.text && event.text.trim().length > 0
              ? event.text
              : "Agent run failed.",
        }));
        finish();
        break;
      case "stopped":
        updateAssistant((entry) => ({ ...entry, status: "stopped" }));
        finish();
        break;
    }
  }, []);

  const handleChatEventRef = useRef(handleChatEvent);
  handleChatEventRef.current = handleChatEvent;

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    const subscription = onAgentChatEvent((event) => {
      if (disposed) return;
      handleChatEventRef.current(event);
    });
    Promise.resolve(subscription)
      .then((fn) => {
        if (typeof fn !== "function") return;
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {
        // Event subscription is unavailable outside the desktop runtime.
      });
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    const target = transcriptEndRef.current;
    if (target && typeof target.scrollIntoView === "function") {
      target.scrollIntoView({ block: "end" });
    }
  }, [entries]);

  const isRunning = sending || activeRunId !== null;
  const canSend =
    prompt.trim().length > 0 && manifest !== null && !isRunning;

  const handleSend = async () => {
    const text = prompt.trim();
    if (!text || !manifest || isRunning) return;

    const runId = nextId("run");
    const providerId = selectedProviderId;
    const referenceSnapshot = referenceVideo ?? undefined;
    const customPath = customPaths[providerId]?.trim() || undefined;
    const request: AgentPromptRequest = {
      runId,
      providerId,
      projectRoot: effectiveProjectRoot,
      prompt: text,
      manifest,
      playheadTime: currentTime,
      selectedClipIds: [...selectedClipIds],
      includePlayheadContext,
      includeSelectedClipContext,
      includeTemplatesContext,
      ...(referenceSnapshot ? { referenceVideo: referenceSnapshot } : {}),
      ...(customPath ? { customBinaryPath: customPath } : {}),
    };

    setComposerError(null);
    setPrompt("");
    allowedRunIdsRef.current.add(runId);
    activeRunProviderRef.current = providerId;
    activeRunIdRef.current = runId;
    setActiveRunId(runId);
    setSending(true);
    setEntries((previous) => [
      ...previous,
      {
        id: nextId("user"),
        kind: "user",
        runId,
        providerId,
        content: text,
        timestamp: new Date().toISOString(),
        referenceVideo: referenceSnapshot,
      },
    ]);

    try {
      const resolvedRunId = await agentSendPrompt(request);
      if (!mountedRef.current) return;
      const responseRunId =
        typeof resolvedRunId === "string" && resolvedRunId.trim().length > 0
          ? resolvedRunId
          : runId;
      allowedRunIdsRef.current.add(responseRunId);

      if (stoppedRunIdsRef.current.has(runId)) {
        stoppedRunIdsRef.current.add(responseRunId);
        finishedRunIdsRef.current.add(responseRunId);
      } else if (!finishedRunIdsRef.current.has(responseRunId)) {
        activeRunIdRef.current = responseRunId;
        setActiveRunId(responseRunId);
      } else if (
        activeRunIdRef.current === runId ||
        activeRunIdRef.current === responseRunId
      ) {
        activeRunIdRef.current = null;
        setActiveRunId(null);
      }
      setSending(false);
    } catch (error) {
      if (!mountedRef.current) return;
      const message = toErrorMessage(error);
      setComposerError(`Could not start agent: ${message}`);
      setEntries((previous) => [
        ...previous,
        {
          id: nextId("system"),
          kind: "system",
          runId,
          providerId,
          content: `Could not start agent: ${message}`,
          timestamp: new Date().toISOString(),
          status: "error",
        },
      ]);
      finishedRunIdsRef.current.add(runId);
      if (activeRunIdRef.current === runId) {
        activeRunIdRef.current = null;
        setActiveRunId(null);
      }
      setSending(false);
      setPrompt((current) => (current.trim().length > 0 ? current : text));
    }
  };

  const handleStop = async () => {
    const runId = activeRunIdRef.current ?? activeRunId;
    if (!runId || stopping) return;
    setStopping(true);
    stoppedRunIdsRef.current.add(runId);
    try {
      await agentStop(runId);
    } catch (error) {
      if (mountedRef.current) {
        setComposerError(
          `Failed to stop agent: ${toErrorMessage(error)}`
        );
      }
    } finally {
      finishedRunIdsRef.current.add(runId);
      if (mountedRef.current) {
        setEntries((previous) => {
          const index = previous.findIndex(
            (entry) => entry.kind === "assistant" && entry.runId === runId
          );
          if (index >= 0) {
            const next = [...previous];
            next[index] = { ...next[index], status: "stopped" };
            return next;
          }
          return [
            ...previous,
            {
              id: nextId("assistant"),
              kind: "assistant",
              runId,
              providerId: activeRunProviderRef.current,
              content: "",
              timestamp: new Date().toISOString(),
              status: "stopped",
              toolNames: [],
              filePaths: [],
            },
          ];
        });
      }
      if (activeRunIdRef.current === runId) {
        activeRunIdRef.current = null;
        setActiveRunId(null);
      }
      setSending(false);
      if (mountedRef.current) setStopping(false);
    }
  };

  const handleComposerKeyDown = (
    event: ReactKeyboardEvent<HTMLTextAreaElement>
  ) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      if (canSend) void handleSend();
    }
  };

  const handleStarterPrompt = (starter: string) => {
    setPrompt(starter);
    textareaRef.current?.focus();
  };

  const selectedInstallHint = selectedProvider?.available
    ? null
    : selectedProvider?.installHint ??
      `Install ${selectedProvider?.binaryName ?? "the CLI"} and ensure it is on PATH.`;

  return (
    <div
      className={`flex h-full min-h-0 flex-col ${className ?? ""}`}
      style={{
        backgroundColor: "var(--bg-panel)",
        color: "var(--text-primary)",
      }}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
    >
      <header
        className="flex shrink-0 items-center justify-between gap-2 border-b px-3 py-2.5"
        style={{ borderColor: "var(--border-subtle)" }}
      >
        <div className="flex min-w-0 items-center gap-2">
          <div
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--accent-amber)",
            }}
          >
            <Sparkles className="h-4 w-4" aria-hidden="true" />
          </div>
          <div className="min-w-0">
            <h2 className="truncate text-sm font-semibold tracking-tight">
              AI Chat
            </h2>
            <p
              className="truncate text-[10px]"
              style={{ color: "var(--text-muted)" }}
            >
              {manifest ? manifest.name : "No project open"}
            </p>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <button
            type="button"
            onClick={() => void runDetection(customPathsRef.current)}
            aria-label="Refresh AI provider detection"
            title="Refresh provider detection"
            className="flex h-7 w-7 items-center justify-center rounded-md border transition-colors hover:opacity-80"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${detecting ? "animate-spin" : ""}`}
              aria-hidden="true"
            />
          </button>

          <div className="relative">
            <button
              type="button"
              onClick={handleToggleSettings}
              aria-label="Provider settings"
              title="Custom binary paths"
              aria-expanded={settingsOpen}
              aria-haspopup="dialog"
              className="flex h-7 w-7 items-center justify-center rounded-md border transition-colors hover:opacity-80"
              style={{
                backgroundColor: "var(--bg-surface)",
                borderColor: "var(--border-subtle)",
                color: "var(--text-secondary)",
              }}
            >
              <Settings className="h-3.5 w-3.5" aria-hidden="true" />
            </button>

            {settingsOpen ? (
              <div
                role="dialog"
                aria-label="Provider custom binary paths"
                className="absolute right-0 top-full z-30 mt-1.5 w-72 rounded-lg border p-3 shadow-xl"
                style={{
                  backgroundColor: "var(--bg-elevated)",
                  borderColor: "var(--border-strong)",
                }}
              >
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-xs font-semibold">
                    Custom binary paths
                  </h3>
                  <button
                    type="button"
                    onClick={() => setSettingsOpen(false)}
                    aria-label="Close provider settings"
                    className="flex h-5 w-5 items-center justify-center rounded hover:opacity-80"
                    style={{ color: "var(--text-muted)" }}
                  >
                    <X className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                </div>
                <p
                  className="mt-1 text-[10px] leading-relaxed"
                  style={{ color: "var(--text-secondary)" }}
                >
                  Override the executable used to detect each desktop agent.
                </p>

                <div className="mt-2.5 space-y-2">
                  {providerItems.map((provider) => (
                    <label key={provider.id} className="block">
                      <span
                        className="mb-0.5 block text-[10px] font-medium"
                        style={{ color: "var(--text-secondary)" }}
                      >
                        {provider.displayName}
                      </span>
                      <input
                        type="text"
                        value={draftPaths[provider.id] ?? ""}
                        onChange={(event) =>
                          setDraftPaths((previous) => ({
                            ...previous,
                            [provider.id]: event.target.value,
                          }))
                        }
                        aria-label={`Custom binary path for ${provider.displayName}`}
                        placeholder={provider.binaryName}
                        className="w-full rounded border px-2 py-1 text-[11px] outline-none"
                        style={{
                          backgroundColor: "var(--bg-canvas)",
                          borderColor: "var(--border-subtle)",
                          color: "var(--text-primary)",
                        }}
                      />
                    </label>
                  ))}
                </div>

                {onOpenSettings ? (
                  <button
                    type="button"
                    onClick={() => {
                      setSettingsOpen(false);
                      onOpenSettings();
                    }}
                    className="mt-2.5 w-full rounded-md border px-2 py-1 text-[11px] font-medium transition-colors hover:opacity-80"
                    style={{
                      backgroundColor: "var(--bg-surface)",
                      borderColor: "var(--border-subtle)",
                      color: "var(--text-secondary)",
                    }}
                  >
                    Open app settings
                  </button>
                ) : null}

                <div className="mt-2.5 flex items-center justify-between gap-2">
                  <button
                    type="button"
                    onClick={() => setDraftPaths({})}
                    className="rounded-md border px-2 py-1 text-[11px] font-medium transition-colors hover:opacity-80"
                    style={{
                      backgroundColor: "var(--bg-surface)",
                      borderColor: "var(--border-subtle)",
                      color: "var(--text-secondary)",
                    }}
                  >
                    Clear
                  </button>
                  <button
                    type="button"
                    onClick={handleSaveCustomPaths}
                    className="rounded-md px-2.5 py-1 text-[11px] font-semibold"
                    style={{
                      backgroundColor: "var(--accent-amber)",
                      color: "var(--bg-canvas)",
                    }}
                  >
                    Save &amp; redetect
                  </button>
                </div>
              </div>
            ) : null}
          </div>
        </div>
      </header>

      <div
        className="shrink-0 border-b px-3 py-2"
        style={{ borderColor: "var(--border-subtle)" }}
      >
        <div
          role="tablist"
          aria-label="AI providers"
          className="grid grid-cols-2 gap-1"
        >
          {providerItems.map((provider) => {
            const selected = provider.id === selectedProviderId;
            const tooltip = provider.available
              ? `Detected${
                  provider.resolvedPath
                    ? `: ${provider.resolvedPath}`
                    : provider.version
                      ? ` (v${provider.version})`
                      : ""
                }`
              : provider.installHint ??
                `Install ${provider.binaryName} and ensure it is on PATH.`;
            return (
              <button
                key={provider.id}
                type="button"
                role="tab"
                aria-selected={selected}
                aria-label={`${provider.displayName} (${
                  provider.available ? "available" : "unavailable"
                })`}
                title={tooltip}
                onClick={() => {
                  providerTouchedRef.current = true;
                  setSelectedProviderId(provider.id);
                }}
                className="flex min-w-0 items-center gap-1.5 rounded-md border px-2 py-1.5 text-left text-[11px] font-medium transition-colors"
                style={{
                  backgroundColor: selected
                    ? "var(--bg-elevated)"
                    : "var(--bg-surface)",
                  borderColor: selected
                    ? "var(--accent-amber)"
                    : "var(--border-subtle)",
                  color: selected
                    ? "var(--text-primary)"
                    : "var(--text-secondary)",
                }}
              >
                <span
                  className="h-1.5 w-1.5 shrink-0 rounded-full"
                  style={{
                    backgroundColor: provider.available
                      ? "var(--accent-success)"
                      : "var(--text-muted)",
                  }}
                  title={tooltip}
                  aria-hidden="true"
                />
                <span className="truncate">{provider.displayName}</span>
              </button>
            );
          })}
        </div>

        {providerError ? (
          <p
            role="alert"
            className="mt-1.5 text-[10px]"
            style={{ color: "var(--accent-danger)" }}
          >
            {providerError}
          </p>
        ) : null}

        {selectedInstallHint ? (
          <p
            role="note"
            className="mt-1.5 flex items-start gap-1 text-[10px] leading-snug"
            style={{ color: "var(--text-muted)" }}
          >
            <AlertCircle
              className="mt-0.5 h-3 w-3 shrink-0"
              aria-hidden="true"
            />
            <span>{selectedInstallHint}</span>
          </p>
        ) : null}
      </div>

      <div
        className="shrink-0 border-b px-3 py-2.5"
        style={{ borderColor: "var(--border-subtle)" }}
      >
        <div
          className="flex items-center gap-2 rounded-lg border border-dashed p-2 transition-colors"
          style={{
            borderColor: isDraggingVideo
              ? "var(--accent-amber)"
              : "var(--border-subtle)",
            backgroundColor: isDraggingVideo
              ? "var(--bg-elevated)"
              : "var(--bg-surface)",
          }}
        >
          <button
            type="button"
            onClick={() => void handleAttachClick()}
            disabled={extracting}
            aria-label="Attach Reference Video"
            title="Attach a reference video to copy style, motion, and pacing"
            className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1 py-0.5 text-left disabled:opacity-60"
          >
            <span
              className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border"
              style={{
                backgroundColor: "var(--bg-elevated)",
                borderColor: "var(--border-subtle)",
                color: "var(--track-motion)",
              }}
            >
              {extracting ? (
                <Loader2
                  className="h-3.5 w-3.5 animate-spin"
                  aria-hidden="true"
                />
              ) : (
                <Paperclip className="h-3.5 w-3.5" aria-hidden="true" />
              )}
            </span>
            <span className="min-w-0">
              <span
                className="block truncate text-[11px] font-medium"
                style={{ color: "var(--text-primary)" }}
              >
                {extracting ? "Extracting storyboard…" : "Attach Reference Video"}
              </span>
              <span
                className="block truncate text-[10px]"
                style={{ color: "var(--text-muted)" }}
              >
                or drop a video file here
              </span>
            </span>
          </button>
          <Upload
            className="mr-1 h-3.5 w-3.5 shrink-0"
            aria-hidden="true"
            style={{ color: "var(--text-muted)" }}
          />
        </div>

        {attachmentError ? (
          <p
            role="alert"
            className="mt-1.5 text-[10px]"
            style={{ color: "var(--accent-danger)" }}
          >
            {attachmentError}
          </p>
        ) : null}

        {referenceVideo ? (
          <div className="mt-2">
            <ReferenceVideoChip
              video={referenceVideo}
              projectRoot={effectiveProjectRoot || undefined}
              onRemove={() => setReferenceVideo(null)}
            />
          </div>
        ) : null}
      </div>

      <div
        className="shrink-0 border-b px-3 py-2"
        style={{ borderColor: "var(--border-subtle)" }}
      >
        <div className="flex flex-wrap items-center gap-1">
          <span
            className="mr-0.5 text-[10px] font-semibold uppercase tracking-wider"
            style={{ color: "var(--text-muted)" }}
          >
            Context
          </span>
          <button
            type="button"
            aria-pressed={includePlayheadContext}
            onClick={() => setIncludePlayheadContext((value) => !value)}
            title="Include current playhead time in the agent prompt"
            className="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium transition-colors"
            style={{
              backgroundColor: includePlayheadContext
                ? "var(--bg-elevated)"
                : "var(--bg-surface)",
              borderColor: includePlayheadContext
                ? "var(--accent-amber)"
                : "var(--border-subtle)",
              color: includePlayheadContext
                ? "var(--accent-amber)"
                : "var(--text-muted)",
            }}
          >
            <Clock className="h-2.5 w-2.5" aria-hidden="true" />
            Playhead
          </button>
          <button
            type="button"
            aria-pressed={includeSelectedClipContext}
            onClick={() => setIncludeSelectedClipContext((value) => !value)}
            title="Include selected clips in the agent prompt"
            className="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium transition-colors"
            style={{
              backgroundColor: includeSelectedClipContext
                ? "var(--bg-elevated)"
                : "var(--bg-surface)",
              borderColor: includeSelectedClipContext
                ? "var(--accent-amber)"
                : "var(--border-subtle)",
              color: includeSelectedClipContext
                ? "var(--accent-amber)"
                : "var(--text-muted)",
            }}
          >
            <MousePointer2 className="h-2.5 w-2.5" aria-hidden="true" />
            Selected Clip
          </button>
          <button
            type="button"
            aria-pressed={includeTemplatesContext}
            onClick={() => setIncludeTemplatesContext((value) => !value)}
            title="Include built-in template metadata in the agent prompt"
            className="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium transition-colors"
            style={{
              backgroundColor: includeTemplatesContext
                ? "var(--bg-elevated)"
                : "var(--bg-surface)",
              borderColor: includeTemplatesContext
                ? "var(--accent-amber)"
                : "var(--border-subtle)",
              color: includeTemplatesContext
                ? "var(--accent-amber)"
                : "var(--text-muted)",
            }}
          >
            <LayoutTemplate className="h-2.5 w-2.5" aria-hidden="true" />
            Templates
          </button>
        </div>

        <div className="mt-2 flex flex-wrap gap-1">
          {STARTER_PROMPTS.map((starter) => (
            <button
              key={starter}
              type="button"
              onClick={() => handleStarterPrompt(starter)}
              title="Use starter prompt"
              className="rounded-full border px-2 py-1 text-left text-[10px] transition-colors hover:opacity-85"
              style={{
                backgroundColor: "var(--bg-surface)",
                borderColor: "var(--border-subtle)",
                color: "var(--text-secondary)",
              }}
            >
              {starter}
            </button>
          ))}
        </div>
      </div>

      <div
        role="log"
        aria-label="Chat transcript"
        aria-live="polite"
        className="min-h-0 flex-1 overflow-y-auto px-3 py-3"
      >
        {entries.length === 0 ? (
          <div
            className="flex h-full min-h-[140px] flex-col items-center justify-center gap-2 rounded-lg border border-dashed px-4 py-6 text-center"
            style={{
              borderColor: "var(--border-subtle)",
              backgroundColor: "var(--bg-surface)",
            }}
          >
            <Sparkles
              className="h-5 w-5"
              aria-hidden="true"
              style={{ color: "var(--accent-amber)" }}
            />
            <p className="text-xs font-medium">
              Describe an edit to get started
            </p>
            <p
              className="text-[10px] leading-relaxed"
              style={{ color: "var(--text-muted)" }}
            >
              The selected agent edits motion modules and the timeline inside
              your project folder.
            </p>
          </div>
        ) : (
          <div className="space-y-2.5">
            {entries.map((entry) => (
              <TranscriptRow
                key={entry.id}
                entry={entry}
                providers={providerItems}
              />
            ))}
            <div ref={transcriptEndRef} />
          </div>
        )}
      </div>

      <footer
        className="shrink-0 border-t px-3 py-2.5"
        style={{ borderColor: "var(--border-subtle)" }}
      >
        {composerError ? (
          <div
            role="alert"
            className="mb-2 flex items-start gap-1.5 rounded border px-2 py-1.5 text-[10px]"
            style={{
              borderColor: "var(--accent-danger)",
              backgroundColor: "var(--bg-surface)",
              color: "var(--accent-danger)",
            }}
          >
            <AlertCircle
              className="mt-0.5 h-3 w-3 shrink-0"
              aria-hidden="true"
            />
            <span>{composerError}</span>
          </div>
        ) : null}

        {!manifest ? (
          <p
            className="mb-2 text-[10px]"
            style={{ color: "var(--text-muted)" }}
          >
            Open or create a project before sending prompts to an agent.
          </p>
        ) : null}

        <div
          className="rounded-lg border"
          style={{
            backgroundColor: "var(--bg-surface)",
            borderColor: "var(--border-subtle)",
          }}
        >
          <textarea
            ref={textareaRef}
            value={prompt}
            onChange={(event) => setPrompt(event.target.value)}
            onKeyDown={handleComposerKeyDown}
            rows={3}
            aria-label="Prompt"
            placeholder={`Ask ${
              selectedProvider?.displayName ?? "the agent"
            } to edit your timeline…`}
            className="block max-h-40 w-full resize-none bg-transparent px-2.5 py-2 text-xs leading-relaxed outline-none placeholder:opacity-60"
            style={{ color: "var(--text-primary)" }}
          />
          <div
            className="flex items-center justify-between gap-2 border-t px-2 py-1.5"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            <span
              className="truncate text-[10px]"
              style={{ color: "var(--text-muted)" }}
            >
              {selectedProvider
                ? `${selectedProvider.displayName}${
                    selectedProvider.available ? "" : " · not detected"
                  }`
                : "Agent"}
              {" · "}
              {includePlayheadContext
                ? `playhead ${currentTime.toFixed(2)}s`
                : "no playhead context"}
            </span>

            <div className="flex shrink-0 items-center gap-1.5">
              {isRunning ? (
                <button
                  type="button"
                  onClick={() => void handleStop()}
                  disabled={stopping}
                  aria-label="Stop agent run"
                  className="inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium disabled:opacity-60"
                  style={{
                    backgroundColor: "var(--bg-elevated)",
                    borderColor: "var(--accent-danger)",
                    color: "var(--accent-danger)",
                  }}
                >
                  <Square className="h-3 w-3" aria-hidden="true" />
                  {stopping ? "Stopping…" : "Stop"}
                </button>
              ) : null}

              <button
                type="button"
                onClick={() => void handleSend()}
                disabled={!canSend}
                aria-label="Send prompt"
                title="Send prompt (Enter)"
                className="inline-flex items-center gap-1 rounded-md border px-2.5 py-1 text-[11px] font-semibold disabled:cursor-not-allowed disabled:opacity-50"
                style={{
                  backgroundColor: "var(--accent-amber)",
                  borderColor: "var(--accent-amber)",
                  color: "var(--bg-canvas)",
                }}
              >
                <Send className="h-3 w-3" aria-hidden="true" />
                Send
              </button>
            </div>
          </div>
        </div>
      </footer>
    </div>
  );
}

export default AiChatPane;
