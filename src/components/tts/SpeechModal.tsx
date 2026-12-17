import { useCallback, useEffect, useId, useRef, useState } from "react";
import {
  AudioLines,
  CheckCircle2,
  KeyRound,
  Loader2,
  Sparkles,
  X,
} from "lucide-react";
import {
  TTS_MODELS,
  TTS_VOICES,
  TTS_VOCAL_TAGS,
  type TtsApiKeyStatus,
  type TtsModelId,
  type TtsQuotaStatus,
  type TtsSynthesizeResponse,
  type TtsVoiceName,
} from "../../types/tts";
import {
  DEFAULT_CLIP_TRANSFORM,
  type Clip,
  type Track,
} from "../../types/project";
import {
  convertFileSrc,
  ttsGetApiKeyStatus,
  ttsGetQuota,
  ttsSaveApiKey,
  ttsSynthesize,
} from "../../lib/tauriBridge";
import { useEditorStore } from "../../store/useEditorStore";

export interface SpeechModalProps {
  open: boolean;
  onClose: () => void;
  /** Called after a synthesized clip has been appended to the Voice track. */
  onGenerated?: (response: TtsSynthesizeResponse, clipId: string) => void;
  defaultModel?: TtsModelId;
  defaultVoice?: TtsVoiceName;
}

const CHUNK_CHAR_LIMIT = 1200;

const MODEL_OPTIONS: {
  id: TtsModelId;
  label: string;
  badge?: string;
  description: string;
}[] = [
  {
    id: "gemini-3.8-flash-lite-tts",
    label: "Gemini 3.8 Flash Lite TTS",
    badge: "Free-Tier Friendly",
    description: "High daily quota and fast drafts for iteration.",
  },
  {
    id: "gemini-3.8-flash-tts",
    label: "Gemini 3.8 Flash TTS",
    description: "Richer prosody and emotional delivery.",
  },
];

const VOICE_DESCRIPTIONS: Record<TtsVoiceName, string> = {
  Kore: "Firm, confident narrator",
  Puck: "Upbeat and playful",
  Charon: "Deep, informative baritone",
  Fenrir: "Bold and energetic",
  Aoede: "Bright and breezy",
  Leda: "Warm and youthful",
  Orus: "Clear and steady",
  Zephyr: "Light and expressive",
};

function getErrorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && "message" in error) {
    const message = (error as { message?: unknown }).message;
    if (typeof message === "string") return message;
  }
  try {
    return JSON.stringify(error);
  } catch {
    return String(error);
  }
}

function parseRateLimit(
  message: string
): { seconds: number; detail: string } | null {
  if (!message.startsWith("RATE_LIMITED:")) return null;
  const rest = message.slice("RATE_LIMITED:".length);
  const separator = rest.indexOf(":");
  const secondsRaw = separator >= 0 ? rest.slice(0, separator) : rest;
  const detail = separator >= 0 ? rest.slice(separator + 1).trim() : "";
  const parsed = Number(secondsRaw.trim());
  const seconds =
    Number.isFinite(parsed) && parsed > 0 ? Math.ceil(parsed) : 30;
  return { seconds, detail };
}

function createId(prefix: string): string {
  const cryptoObj =
    typeof globalThis !== "undefined" ? globalThis.crypto : undefined;
  if (cryptoObj && typeof cryptoObj.randomUUID === "function") {
    try {
      return `${prefix}_${cryptoObj.randomUUID()}`;
    } catch {
      // fall through to fallback
    }
  }
  const random = Math.random().toString(36).slice(2, 10);
  return `${prefix}_${Date.now().toString(36)}_${random}`;
}

function deriveClipName(script: string): string {
  const words = script
    .trim()
    .replace(/\s+/g, " ")
    .split(" ")
    .filter(Boolean)
    .slice(0, 5);
  if (words.length === 0) return "Speech";
  const name = words.join(" ");
  return name.length > 40 ? `${name.slice(0, 37)}...` : name;
}

export function SpeechModal({
  open,
  onClose,
  onGenerated,
  defaultModel,
  defaultVoice,
}: SpeechModalProps) {
  const idBase = useId();
  const [model, setModel] = useState<TtsModelId>(
    defaultModel ?? TTS_MODELS[0]
  );
  const [voice, setVoice] = useState<TtsVoiceName>(defaultVoice ?? "Kore");
  const [script, setScript] = useState("");
  const [stylePrompt, setStylePrompt] = useState("");

  const [quota, setQuota] = useState<TtsQuotaStatus | null>(null);
  const [quotaError, setQuotaError] = useState<string | null>(null);
  const [apiKeyStatus, setApiKeyStatus] = useState<TtsApiKeyStatus | null>(
    null
  );
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [savingKey, setSavingKey] = useState(false);
  const [keyMessage, setKeyMessage] = useState<string | null>(null);
  const [keyError, setKeyError] = useState<string | null>(null);

  const [generating, setGenerating] = useState(false);
  const [result, setResult] = useState<TtsSynthesizeResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [cooldown, setCooldown] = useState(0);
  const [cooldownDetail, setCooldownDetail] = useState("");

  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const textareaTouchedRef = useRef(false);
  const mountedRef = useRef(true);

  const manifest = useEditorStore((state) => state.manifest);
  const storeProjectRoot = useEditorStore((state) => state.projectRoot);
  const projectRoot = (storeProjectRoot || manifest?.rootDir || "").trim();

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const refreshQuota = useCallback(
    async (rootOverride?: string) => {
      const root = (rootOverride ?? projectRoot).trim();
      try {
        const next = await ttsGetQuota(root || undefined);
        if (!mountedRef.current) return;
        setQuota(next);
        setQuotaError(null);
      } catch (err) {
        if (!mountedRef.current) return;
        setQuotaError(getErrorMessage(err));
      }
    },
    [projectRoot]
  );

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    void ttsGetApiKeyStatus()
      .then((status) => {
        if (!cancelled && mountedRef.current) {
          setApiKeyStatus(status);
        }
      })
      .catch(() => {
        if (!cancelled && mountedRef.current) {
          setApiKeyStatus(null);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    void refreshQuota();
  }, [open, refreshQuota]);

  const cooldownActive = cooldown > 0;
  useEffect(() => {
    if (!open || !cooldownActive) return;
    const timer = window.setInterval(() => {
      setCooldown((previous) => (previous <= 1 ? 0 : previous - 1));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [open, cooldownActive]);

  useEffect(() => {
    if (!open) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  const selectedModel =
    MODEL_OPTIONS.find((option) => option.id === model) ??
    MODEL_OPTIONS[0];
  const characters = script.length;
  const chunksEstimate =
    characters > CHUNK_CHAR_LIMIT
      ? Math.ceil(characters / CHUNK_CHAR_LIMIT)
      : 1;

  const previewPath = result
    ? result.audioPath || result.relativePath || ""
    : "";
  let previewSrc = "";
  if (previewPath) {
    try {
      previewSrc = convertFileSrc(previewPath);
    } catch {
      previewSrc = previewPath;
    }
  }

  const insertVocalTag = (tag: string) => {
    const textarea = textareaRef.current;
    const hasCursor =
      textareaTouchedRef.current &&
      textarea !== null &&
      typeof textarea.selectionStart === "number";
    const start = hasCursor
      ? Math.max(0, Math.min(script.length, textarea.selectionStart))
      : script.length;
    const end = hasCursor
      ? Math.max(start, Math.min(script.length, textarea.selectionEnd))
      : script.length;
    const next = script.slice(0, start) + tag + script.slice(end);
    setScript(next);
    textareaTouchedRef.current = true;
    const cursor = start + tag.length;
    queueMicrotask(() => {
      const element = textareaRef.current;
      if (!element) return;
      element.focus();
      try {
        element.setSelectionRange(cursor, cursor);
      } catch {
        // ignore selection errors in non-standard environments
      }
    });
  };

  const handleSaveApiKey = async () => {
    const trimmed = apiKeyInput.trim();
    if (!trimmed) {
      setKeyError("Enter a Gemini API key first.");
      return;
    }
    setSavingKey(true);
    setKeyError(null);
    setKeyMessage(null);
    try {
      const status = await ttsSaveApiKey(trimmed);
      if (!mountedRef.current) return;
      setApiKeyStatus(status);
      setApiKeyInput("");
      setKeyMessage("API key saved.");
    } catch (err) {
      if (!mountedRef.current) return;
      setKeyError(getErrorMessage(err));
    } finally {
      if (mountedRef.current) setSavingKey(false);
    }
  };

  const handleGenerate = async () => {
    if (generating || cooldown > 0) return;
    if (script.trim().length === 0) {
      setError("Write a script before generating speech.");
      return;
    }

    const state = useEditorStore.getState();
    const currentManifest = state.manifest;
    const root = (state.projectRoot || currentManifest?.rootDir || "").trim();
    if (!currentManifest || !root) {
      setError(
        "No project is open. Create or open a project before generating speech."
      );
      return;
    }

    setGenerating(true);
    setError(null);
    setCooldownDetail("");

    try {
      const response = await ttsSynthesize({
        projectRoot: root,
        text: script,
        model,
        voice,
        stylePrompt: stylePrompt.trim() ? stylePrompt.trim() : undefined,
      });
      if (!mountedRef.current) return;

      const latest = useEditorStore.getState();
      if (!latest.manifest) {
        setResult(response);
        setError(
          "The project was closed before the speech clip could be added."
        );
        return;
      }

      const clipId = createId("clip");
      const requestedStart = Math.max(0, latest.currentTime);
      const duration =
        Number.isFinite(response.durationSec) && response.durationSec > 0
          ? response.durationSec
          : 0.05;
      const speechName = deriveClipName(script);
      const now = new Date().toISOString();

      latest.commit((draft) => {
        let tracks = draft.tracks;
        let voiceTrack = draft.tracks.find((track) => track.kind === "voice");
        if (!voiceTrack) {
          const trackId = draft.tracks.some(
            (track) => track.id === "track-voice"
          )
            ? createId("track")
            : "track-voice";
          const maxOrder = draft.tracks.reduce(
            (max, track) =>
              Number.isFinite(track.order) ? Math.max(max, track.order) : max,
            -1
          );
          const createdTrack: Track = {
            id: trackId,
            kind: "voice",
            name: "Voice",
            muted: false,
            hidden: false,
            locked: false,
            order: maxOrder + 1,
          };
          voiceTrack = createdTrack;
          tracks = [...draft.tracks, createdTrack];
        }

        const clip: Clip = {
          id: clipId,
          trackId: voiceTrack.id,
          kind: "voice",
          name: speechName,
          timelineStart: requestedStart,
          duration,
          sourcePath:
            response.audioPath || response.relativePath || undefined,
          sourceIn: 0,
          sourceDuration: duration,
          transform: { ...DEFAULT_CLIP_TRANSFORM },
          volume: 1,
          waveformPeaks: Array.isArray(response.waveformPeaks)
            ? [...response.waveformPeaks]
            : [],
          color: "var(--track-voice)",
        };

        return {
          ...draft,
          tracks,
          clips: [...draft.clips, clip],
          updatedAt: now,
        };
      });

      useEditorStore.getState().selectClip(clipId);
      setResult(response);
      onGenerated?.(response, clipId);
      void refreshQuota(root);
    } catch (err) {
      if (!mountedRef.current) return;
      const message = getErrorMessage(err);
      const rateLimit = parseRateLimit(message);
      if (rateLimit) {
        setCooldown(rateLimit.seconds);
        setCooldownDetail(rateLimit.detail);
        setError(null);
      } else {
        setError(message || "Speech synthesis failed.");
      }
    } finally {
      if (mountedRef.current) setGenerating(false);
    }
  };

  const generateDisabled = generating || cooldown > 0;
  const statusText = apiKeyStatus?.configured
    ? apiKeyStatus.source === "env"
      ? "API key configured (from environment)"
      : apiKeyStatus.source === "secrets_file"
        ? "API key configured (saved locally)"
        : "API key configured"
    : "No API key configured — add a Gemini API key below";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${idBase}-title`}
        className="flex max-h-[90vh] w-full max-w-2xl flex-col overflow-hidden rounded-[var(--radius-lg)] border border-[var(--border-strong)] bg-[var(--bg-panel)] text-[var(--text-primary)] shadow-2xl"
      >
        <header className="flex items-start justify-between gap-4 border-b border-[var(--border-subtle)] px-5 py-4">
          <div className="flex items-start gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[var(--accent-amber)]/15 text-[var(--accent-amber)]">
              <Sparkles size={18} />
            </div>
            <div>
              <h2
                id={`${idBase}-title`}
                className="text-[15px] font-semibold tracking-tight text-[var(--text-primary)]"
              >
                Gemini TTS Speech
              </h2>
              <p className="mt-0.5 text-[11px] leading-relaxed text-[var(--text-muted)]">
                Write a script, pick a voice, and drop the result onto the
                Voice track.
              </p>
            </div>
          </div>
          <button
            type="button"
            aria-label="Close speech modal"
            onClick={onClose}
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg text-[var(--text-secondary)] transition-colors hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]"
          >
            <X size={15} />
          </button>
        </header>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor={`${idBase}-model`}
                className="text-xs font-semibold text-[var(--text-secondary)]"
              >
                Model
              </label>
              <select
                id={`${idBase}-model`}
                value={model}
                onChange={(event) =>
                  setModel(event.target.value as TtsModelId)
                }
                className="w-full rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2.5 py-2 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent-amber)]"
              >
                {MODEL_OPTIONS.map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.label}
                    {option.badge ? ` — ${option.badge}` : ""}
                  </option>
                ))}
              </select>
              <p className="min-h-[14px] text-[11px] text-[var(--text-muted)]">
                {selectedModel.description}
                {selectedModel.badge ? (
                  <span className="ml-1.5 rounded bg-[var(--accent-amber)]/15 px-1.5 py-0.5 font-semibold text-[var(--accent-amber)]">
                    {selectedModel.badge}
                  </span>
                ) : null}
              </p>
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor={`${idBase}-style`}
                className="text-xs font-semibold text-[var(--text-secondary)]"
              >
                Style Prompt
              </label>
              <input
                id={`${idBase}-style`}
                type="text"
                value={stylePrompt}
                onChange={(event) => setStylePrompt(event.target.value)}
                placeholder="e.g. Warm, confident narrator with a smile"
                className="w-full rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2.5 py-2 text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none focus:border-[var(--accent-amber)]"
              />
              <p className="min-h-[14px] text-[11px] text-[var(--text-muted)]">
                Optional delivery direction passed with the script.
              </p>
            </div>
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-semibold text-[var(--text-secondary)]">
                Voice
              </span>
              <span className="text-[11px] text-[var(--text-muted)]">
                {VOICE_DESCRIPTIONS[voice]}
              </span>
            </div>
            <div
              role="group"
              aria-label="Voice"
              className="grid grid-cols-4 gap-1.5 sm:grid-cols-8"
            >
              {TTS_VOICES.map((voiceName) => {
                const active = voice === voiceName;
                return (
                  <button
                    key={voiceName}
                    type="button"
                    aria-pressed={active}
                    title={VOICE_DESCRIPTIONS[voiceName]}
                    onClick={() => setVoice(voiceName)}
                    className={[
                      "rounded-[var(--radius-sm)] border px-2 py-1.5 text-[11px] font-medium transition-colors",
                      active
                        ? "border-[var(--accent-amber)] bg-[var(--accent-amber)]/15 text-[var(--accent-amber)]"
                        : "border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]",
                    ].join(" ")}
                  >
                    {voiceName}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor={`${idBase}-script`}
              className="text-xs font-semibold text-[var(--text-secondary)]"
            >
              Script
            </label>
            <textarea
              id={`${idBase}-script`}
              ref={textareaRef}
              value={script}
              onFocus={() => {
                textareaTouchedRef.current = true;
              }}
              onChange={(event) => setScript(event.target.value)}
              rows={5}
              placeholder="Type or paste the narration script here…"
              className="w-full resize-y rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-2.5 text-[13px] leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none focus:border-[var(--accent-amber)]"
            />
            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[var(--text-muted)]">
              <div className="flex flex-wrap items-center gap-1">
                <span className="mr-1">Vocal tags:</span>
                {TTS_VOCAL_TAGS.map((tag) => (
                  <button
                    key={tag}
                    type="button"
                    title={`Insert ${tag}`}
                    onClick={() => insertVocalTag(tag)}
                    className="rounded-[var(--radius-sm)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--text-secondary)] transition-colors hover:border-[var(--accent-amber)] hover:text-[var(--accent-amber)]"
                  >
                    {tag}
                  </button>
                ))}
              </div>
              <div className="flex items-center gap-2 font-mono tabular-nums">
                <span>{characters} chars</span>
                {characters > CHUNK_CHAR_LIMIT ? (
                  <span className="text-[var(--accent-amber)]">
                    ≈ {chunksEstimate} chunks (auto-split over{" "}
                    {CHUNK_CHAR_LIMIT})
                  </span>
                ) : (
                  <span>{chunksEstimate} chunk</span>
                )}
              </div>
            </div>
          </div>

          <div className="grid gap-3 sm:grid-cols-2">
            <div className="rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-3">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold text-[var(--text-secondary)]">
                  Daily Quota
                </span>
                <span
                  className="h-1.5 w-1.5 rounded-full"
                  style={{
                    backgroundColor: quotaError
                      ? "var(--accent-danger)"
                      : "var(--accent-success)",
                  }}
                />
              </div>
              {quota ? (
                <div className="mt-2 space-y-1 text-[11px]">
                  <div className="flex items-baseline justify-between gap-2">
                    <span className="text-[var(--text-secondary)]">
                      Requests today
                    </span>
                    <span className="font-mono tabular-nums text-[var(--text-primary)]">
                      {quota.requestsToday} / {quota.estimatedLimit}
                    </span>
                  </div>
                  <div className="flex items-baseline justify-between gap-2">
                    <span className="text-[var(--text-secondary)]">
                      Cache hits today
                    </span>
                    <span className="font-mono tabular-nums text-[var(--text-primary)]">
                      {quota.cacheHitsToday}
                    </span>
                  </div>
                </div>
              ) : quotaError ? (
                <p className="mt-2 text-[11px] text-[var(--accent-danger)]">
                  Quota unavailable: {quotaError}
                </p>
              ) : (
                <p className="mt-2 text-[11px] text-[var(--text-muted)]">
                  Loading quota…
                </p>
              )}
            </div>

            <div className="rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-3">
              <div className="flex items-center gap-1.5">
                <KeyRound
                  size={12}
                  className="text-[var(--accent-amber)]"
                />
                <span className="text-xs font-semibold text-[var(--text-secondary)]">
                  Gemini API Key
                </span>
              </div>
              <p
                data-testid="tts-api-key-status"
                className={[
                  "mt-1.5 flex flex-wrap items-center gap-1.5 text-[11px]",
                  apiKeyStatus?.configured
                    ? "text-[var(--accent-success)]"
                    : "text-[var(--text-secondary)]",
                ].join(" ")}
              >
                {apiKeyStatus?.configured ? (
                  <CheckCircle2 size={12} className="shrink-0" />
                ) : null}
                <span>{statusText}</span>
                {apiKeyStatus?.maskedKey ? (
                  <span className="font-mono text-[11px] text-[var(--text-muted)]">
                    {apiKeyStatus.maskedKey}
                  </span>
                ) : null}
              </p>
              <div className="mt-2 flex items-center gap-1.5">
                <label
                  htmlFor={`${idBase}-api-key`}
                  className="sr-only"
                >
                  Gemini API key
                </label>
                <input
                  id={`${idBase}-api-key`}
                  type="password"
                  value={apiKeyInput}
                  onChange={(event) => setApiKeyInput(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      void handleSaveApiKey();
                    }
                  }}
                  placeholder="AIza…"
                  autoComplete="off"
                  className="min-w-0 flex-1 rounded-[var(--radius-sm)] border border-[var(--border-subtle)] bg-[var(--bg-panel)] px-2 py-1 text-[11px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none focus:border-[var(--accent-amber)]"
                />
                <button
                  type="button"
                  onClick={() => void handleSaveApiKey()}
                  disabled={savingKey}
                  className="shrink-0 rounded-[var(--radius-sm)] border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--text-primary)] transition-colors hover:border-[var(--accent-amber)] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  {savingKey ? "Saving…" : "Save API Key"}
                </button>
              </div>
              {keyError ? (
                <p role="alert" className="mt-1.5 text-[11px] text-[var(--accent-danger)]">
                  {keyError}
                </p>
              ) : null}
              {keyMessage ? (
                <p role="status" className="mt-1.5 text-[11px] text-[var(--accent-success)]">
                  {keyMessage}
                </p>
              ) : null}
            </div>
          </div>

          {cooldown > 0 ? (
            <div
              role="alert"
              data-testid="tts-cooldown"
              className="rounded-[var(--radius-md)] border border-[var(--accent-danger)]/50 bg-[var(--accent-danger)]/10 px-3 py-2 text-[11px] text-[var(--accent-danger)]"
            >
              <div className="font-medium">
                Rate limited — retry in {cooldown}s
              </div>
              {cooldownDetail ? (
                <div className="mt-0.5 text-[11px] opacity-80">
                  {cooldownDetail}
                </div>
              ) : null}
            </div>
          ) : null}

          {error ? (
            <div
              role="alert"
              className="rounded-[var(--radius-md)] border border-[var(--accent-danger)]/50 bg-[var(--accent-danger)]/10 px-3 py-2 text-[11px] text-[var(--accent-danger)]"
            >
              {error}
            </div>
          ) : null}

          {result ? (
            <div className="space-y-2 rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-xs font-medium text-[var(--text-primary)]">
                  <AudioLines
                    size={14}
                    className="text-[var(--accent-amber)]"
                  />
                  Generated Speech
                </div>
                <div className="flex flex-wrap items-center gap-1.5 text-[11px] font-semibold">
                  <span className="rounded-[var(--radius-sm)] border border-[var(--border-subtle)] bg-[var(--bg-panel)] px-1.5 py-0.5 font-mono text-[11px] tabular-nums text-[var(--text-secondary)]">
                    {result.durationSec.toFixed(2)}s
                  </span>
                  <span className="rounded-[var(--radius-sm)] border border-[var(--border-subtle)] bg-[var(--bg-panel)] px-1.5 py-0.5 text-[var(--text-secondary)]">
                    {result.chunksCount}{" "}
                    {result.chunksCount === 1 ? "chunk" : "chunks"}
                  </span>
                  {result.cached ? (
                    <span className="rounded-[var(--radius-sm)] border border-[var(--accent-amber)]/40 bg-[var(--accent-amber)]/15 px-1.5 py-0.5 text-[var(--accent-amber)]">
                      Cached
                    </span>
                  ) : null}
                </div>
              </div>
              {previewSrc ? (
                <audio
                  data-testid="tts-audio-preview"
                  controls
                  src={previewSrc}
                  className="h-9 w-full"
                />
              ) : (
                <p className="text-[11px] text-[var(--text-muted)]">
                  Synthesized audio: {result.relativePath || "(path unavailable)"}
                </p>
              )}
            </div>
          ) : null}
        </div>

        <footer className="flex items-center justify-between gap-3 border-t border-[var(--border-subtle)] bg-[var(--bg-panel)] px-5 py-3">
          <div className="min-w-0 text-[11px] text-[var(--text-muted)]">
            {generating
              ? "Synthesizing speech and adding clip…"
              : cooldown > 0
                ? `Cooldown active — ${cooldown}s remaining`
                : "Adds a new clip at the playhead on the Voice track."}
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] transition-colors hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
            >
              Close
            </button>
            <button
              type="button"
              onClick={() => void handleGenerate()}
              disabled={generateDisabled}
              className="flex items-center gap-1.5 rounded-lg bg-[var(--accent-amber)] px-3.5 py-1.5 text-xs font-semibold text-[var(--bg-canvas)] transition-colors hover:bg-[var(--accent-amber-hover)] disabled:cursor-not-allowed disabled:opacity-50"
            >
              {generating ? (
                <Loader2 size={13} className="animate-spin" />
              ) : (
                <Sparkles size={13} />
              )}
              Generate &amp; Add to Voice Track
            </button>
          </div>
        </footer>
      </div>
    </div>
  );
}

export default SpeechModal;
