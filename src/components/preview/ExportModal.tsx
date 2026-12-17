import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FolderOpen,
  Loader2,
  X,
} from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";
import type {
  ExportProgress,
  ExportRequest,
  ExportStatus,
  ProjectManifest,
} from "../../types/project";
import { getTimelineDuration } from "../../engine/timelineOps";
import {
  exportVideo,
  onExportProgress,
  saveFileDialog,
  type UnlistenFn,
} from "../../lib/tauriBridge";
import { drawMotionFrame, isClipOnHiddenTrack } from "./VideoStage";

type ModalStatus = "idle" | ExportStatus;

export interface ExportModalProps {
  open: boolean;
  onClose: () => void;
  /** Overrides the store manifest. */
  manifest?: ProjectManifest | null;
  /** Overrides the manifest / store project root. */
  projectRoot?: string;
  motionSources?: Record<string, string>;
  /** Explicit directory for the motion overlay PNG sequence. */
  overlayDir?: string;
  /**
   * Optional writer hook for the offscreen overlay PNG pass. Receives the
   * frame path (`<overlayDir>/frame_%06d.png`) and base64 PNG data.
   */
  writeOverlayFrame?: (
    filePath: string,
    pngBase64: string
  ) => void | Promise<void>;
  overlayFrameLimit?: number;
  onExported?: (outputPath: string) => void;
}

export interface OverlayFrameInfo {
  index: number;
  time: number;
  fileName: string;
  path: string;
}

export interface OverlayPassResult {
  frames: OverlayFrameInfo[];
  skipped: boolean;
  reason: string | null;
  hasMotionClips: boolean;
}

export interface GenerateOverlayFramesOptions {
  manifest: ProjectManifest;
  motionSources?: Record<string, string>;
  overlayDir?: string;
  maxFrames?: number;
  writeFrame?: (
    frame: OverlayFrameInfo,
    pngBase64: string
  ) => void | Promise<void>;
}

export function buildDefaultOutputPath(
  manifest: ProjectManifest | null | undefined,
  projectRoot?: string
): string {
  const root = (projectRoot ?? manifest?.rootDir ?? "")
    .trim()
    .replace(/[\\/]+$/, "");
  const rawName = (manifest?.name ?? "cutcode_export").trim() || "cutcode_export";
  const safeName =
    rawName
      .replace(/[^a-zA-Z0-9_-]+/g, "_")
      .replace(/^_+|_+$/g, "") || "cutcode_export";
  const fileName = safeName.toLowerCase().endsWith(".mp4")
    ? safeName
    : `${safeName}.mp4`;
  return root ? `${root}/exports/${fileName}` : fileName;
}

function joinPath(dir: string | undefined, fileName: string): string {
  const trimmed = (dir ?? "").trim().replace(/[\\/]+$/, "");
  return trimmed ? `${trimmed}/${fileName}` : fileName;
}

function clampPercent(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(100, Math.max(0, value));
}

function formatError(error: unknown): string {
  if (error instanceof Error) return error.message || error.name || "Export failed";
  if (typeof error === "string") return error || "Export failed";
  try {
    const text = String(error);
    return text || "Export failed";
  } catch {
    return "Export failed";
  }
}

/**
 * Offscreen Canvas2D pass that renders every motion_gfx frame as a PNG.
 * Gracefully reports `skipped: true` when Canvas2D / PNG encoding is not
 * available (for example in jsdom tests).
 */
export async function generateMotionOverlayFrames(
  options: GenerateOverlayFramesOptions
): Promise<OverlayPassResult> {
  const { manifest, motionSources, overlayDir, writeFrame } = options;
  const hasMotionClips = manifest.clips.some(
    (clip) =>
      clip.kind === "motion_gfx" && !isClipOnHiddenTrack(clip, manifest)
  );
  if (!hasMotionClips) {
    return {
      frames: [],
      skipped: false,
      reason: "No motion graphics clips",
      hasMotionClips: false,
    };
  }

  const duration = getTimelineDuration(manifest.clips);
  if (!Number.isFinite(duration) || duration <= 0) {
    return {
      frames: [],
      skipped: true,
      reason: "Timeline has no duration",
      hasMotionClips: true,
    };
  }

  if (
    typeof document === "undefined" ||
    typeof document.createElement !== "function"
  ) {
    return {
      frames: [],
      skipped: true,
      reason: "Canvas unavailable",
      hasMotionClips: true,
    };
  }

  const width =
    Number.isFinite(manifest.width) && manifest.width > 0
      ? Math.round(manifest.width)
      : 1920;
  const height =
    Number.isFinite(manifest.height) && manifest.height > 0
      ? Math.round(manifest.height)
      : 1080;

  let canvas: HTMLCanvasElement;
  try {
    canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
  } catch {
    return {
      frames: [],
      skipped: true,
      reason: "Canvas unavailable",
      hasMotionClips: true,
    };
  }

  let ctx: CanvasRenderingContext2D | null = null;
  try {
    ctx = canvas.getContext("2d");
  } catch {
    ctx = null;
  }
  if (!ctx) {
    return {
      frames: [],
      skipped: true,
      reason: "Canvas 2D unavailable",
      hasMotionClips: true,
    };
  }

  const fps =
    Number.isFinite(manifest.fps) && manifest.fps > 0 ? manifest.fps : 30;
  const totalFrames = Math.max(1, Math.ceil(duration * fps));
  const limit =
    Number.isFinite(options.maxFrames) && (options.maxFrames ?? 0) > 0
      ? Math.floor(options.maxFrames as number)
      : 3600;
  const frameCount = Math.min(totalFrames, limit);
  const frames: OverlayFrameInfo[] = [];

  for (let index = 0; index < frameCount; index += 1) {
    const time = index / fps;
    try {
      drawMotionFrame({
        ctx,
        manifest,
        time,
        motionSources,
        width,
        height,
        drawPlaceholders: false,
      });
    } catch {
      // Draw failures still fall through to a transparent frame.
    }

    let dataUrl = "";
    try {
      dataUrl = canvas.toDataURL("image/png");
    } catch {
      return {
        frames,
        skipped: true,
        reason: "PNG encoding unavailable",
        hasMotionClips: true,
      };
    }
    if (typeof dataUrl !== "string" || !dataUrl.startsWith("data:image/")) {
      return {
        frames,
        skipped: true,
        reason: "PNG encoding unavailable",
        hasMotionClips: true,
      };
    }

    const fileName = `frame_${String(index).padStart(6, "0")}.png`;
    const frame: OverlayFrameInfo = {
      index,
      time,
      fileName,
      path: joinPath(overlayDir, fileName),
    };
    if (writeFrame) {
      const commaIndex = dataUrl.indexOf(",");
      const base64 = commaIndex >= 0 ? dataUrl.slice(commaIndex + 1) : dataUrl;
      await writeFrame(frame, base64);
    }
    frames.push(frame);
  }

  return { frames, skipped: false, reason: null, hasMotionClips: true };
}

const statusLabels: Record<ModalStatus, string> = {
  idle: "Ready",
  preparing: "Preparing",
  encoding: "Encoding",
  completed: "Completed",
  failed: "Failed",
};

export function ExportModal({
  open,
  onClose,
  manifest: manifestProp,
  projectRoot: projectRootProp,
  motionSources,
  overlayDir,
  writeOverlayFrame,
  overlayFrameLimit,
  onExported,
}: ExportModalProps) {
  const storeManifest = useEditorStore((state) => state.manifest);
  const storeProjectRoot = useEditorStore((state) => state.projectRoot);
  const manifest = manifestProp === undefined ? storeManifest : manifestProp;
  const projectRoot =
    projectRootProp !== undefined
      ? projectRootProp
      : storeProjectRoot || manifest?.rootDir || "";

  const mountedRef = useRef(true);
  const wasOpenRef = useRef(false);
  const runIdRef = useRef(0);
  const activeProgressRef = useRef(false);
  const terminalRef = useRef<"completed" | "failed" | null>(null);
  const unlistenRef = useRef<(() => void) | null>(null);
  const handlerRef = useRef<(payload: ExportProgress) => void>(() => {});

  const [outputPath, setOutputPath] = useState("");
  const [includeMotionOverlays, setIncludeMotionOverlays] = useState(true);
  const [crfInput, setCrfInput] = useState("20");
  const [status, setStatus] = useState<ModalStatus>("idle");
  const [progress, setProgress] = useState<ExportProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [finishedPath, setFinishedPath] = useState<string | null>(null);
  const [overlayNote, setOverlayNote] = useState<string | null>(null);

  const outputPathRef = useRef(outputPath);
  outputPathRef.current = outputPath;

  const defaultOutputPath = useMemo(
    () => buildDefaultOutputPath(manifest, projectRoot),
    [manifest, projectRoot]
  );

  const isExporting = status === "preparing" || status === "encoding";

  // Lifecycle ref for async export work.
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      runIdRef.current += 1;
      activeProgressRef.current = false;
    };
  }, []);

  // Reset the form each time the modal transitions to open.
  useEffect(() => {
    if (open && !wasOpenRef.current) {
      runIdRef.current += 1;
      activeProgressRef.current = false;
      terminalRef.current = null;
      setOutputPath(defaultOutputPath);
      setIncludeMotionOverlays(true);
      setCrfInput("20");
      setStatus("idle");
      setProgress(null);
      setError(null);
      setFinishedPath(null);
      setOverlayNote(null);
    }
    if (!open) {
      runIdRef.current += 1;
      activeProgressRef.current = false;
      const cleanup = unlistenRef.current;
      unlistenRef.current = null;
      if (cleanup) {
        try {
          cleanup();
        } catch {
          // ignore unlisten errors
        }
      }
    }
    wasOpenRef.current = open;
  }, [open, defaultOutputPath]);

  const cleanupProgressListener = () => {
    const fn = unlistenRef.current;
    unlistenRef.current = null;
    if (fn) {
      try {
        fn();
      } catch {
        // ignore unlisten errors
      }
    }
  };

  // Subscribe to export progress while the modal is open; clean up on close
  // or unmount.
  useEffect(() => {
    if (!open) return;

    let disposed = false;
    let unlisten: (() => void) | null = null;
    let resolveUnlistenIntentional = false;

    const cleanup = () => {
      if (unlisten) {
        const fn = unlisten;
        unlisten = null;
        try {
          fn();
        } catch {
          // ignore unlisten errors
        }
      }
    };
    unlistenRef.current = cleanup;

    try {
      const result = onExportProgress((payload) => {
        if (!disposed) handlerRef.current(payload);
      }) as unknown;

      if (typeof result === "function") {
        unlisten = result as () => void;
      } else if (
        result &&
        typeof (result as Promise<unknown>).then === "function"
      ) {
        (result as Promise<UnlistenFn | void>)
          .then((fn) => {
            if (typeof fn !== "function") return;
            if (disposed || unlistenRef.current !== cleanup) {
              // Subscribe resolved after teardown; immediately unsubscribe.
              if (!resolveUnlistenIntentional) {
                try {
                  fn();
                } catch {
                  // ignore
                }
              }
              return;
            }
            unlisten = fn as () => void;
          })
          .catch(() => {
            resolveUnlistenIntentional = true;
          });
      }
    } catch {
      // Subscription failure should not prevent exporting.
    }

    return () => {
      disposed = true;
      activeProgressRef.current = false;
      cleanup();
      if (unlistenRef.current === cleanup) {
        unlistenRef.current = null;
      }
    };
  }, [open]);

  const handleProgressEvent = (payload: ExportProgress) => {
    if (!payload || typeof payload !== "object") return;
    const nextStatus = payload.status;
    if (
      nextStatus !== "preparing" &&
      nextStatus !== "encoding" &&
      nextStatus !== "completed" &&
      nextStatus !== "failed"
    ) {
      return;
    }
    if (!activeProgressRef.current) return;

    const percent = clampPercent(payload.percent);

    if (nextStatus === "preparing" || nextStatus === "encoding") {
      setStatus(nextStatus);
      setProgress({ ...payload, percent });
      return;
    }

    if (nextStatus === "completed") {
      activeProgressRef.current = false;
      terminalRef.current = "completed";
      const finalPath =
        typeof payload.outputPath === "string" && payload.outputPath.trim()
          ? payload.outputPath
          : outputPathRef.current;
      setStatus("completed");
      setFinishedPath(finalPath);
      setError(null);
      setProgress({
        ...payload,
        percent: 100,
        status: "completed",
        outputPath: finalPath,
      });
      return;
    }

    activeProgressRef.current = false;
    terminalRef.current = "failed";
    const message =
      typeof payload.message === "string" && payload.message.trim()
        ? payload.message
        : "Export failed";
    setStatus("failed");
    setError(message);
    setProgress({
      ...payload,
      percent,
      status: "failed",
      message,
    });
  };

  handlerRef.current = handleProgressEvent;

  const handleClose = () => {
    runIdRef.current += 1;
    activeProgressRef.current = false;
    cleanupProgressListener();
    onClose();
  };

  const handleBrowse = async () => {
    try {
      const selected = await saveFileDialog({
        title: "Export MP4 Video",
        defaultPath: outputPathRef.current || defaultOutputPath,
        filters: [{ name: "MP4 Video", extensions: ["mp4"] }],
      });
      if (typeof selected === "string" && selected.trim().length > 0) {
        setOutputPath(selected);
      }
    } catch (browseError) {
      setError(formatError(browseError));
    }
  };

  const handleExport = async () => {
    const targetPath = outputPath.trim();
    if (!targetPath) {
      setStatus("failed");
      setError("Choose an output file path before exporting.");
      return;
    }
    if (!manifest) {
      setStatus("failed");
      setError("No project is loaded.");
      return;
    }

    let crfValue: number | undefined;
    const crfTrimmed = crfInput.trim();
    if (crfTrimmed !== "") {
      const parsedCrf = Number(crfTrimmed);
      if (!Number.isFinite(parsedCrf) || parsedCrf < 0 || parsedCrf > 51) {
        setStatus("failed");
        setError("CRF must be a number between 0 and 51.");
        return;
      }
      crfValue = Math.round(parsedCrf);
    }

    const duration = getTimelineDuration(manifest.clips);
    const runId = ++runIdRef.current;
    activeProgressRef.current = true;
    terminalRef.current = null;
    setError(null);
    setFinishedPath(null);
    setOverlayNote(null);
    setStatus("preparing");
    setProgress({
      percent: 0,
      currentTimeSec: 0,
      totalDurationSec: duration,
      status: "preparing",
      message: "Preparing export…",
    });

    const root = projectRoot.trim() || manifest.rootDir || "";
    let requestOverlayDir: string | undefined = overlayDir?.trim() || undefined;

    try {
      if (includeMotionOverlays) {
        const hasMotion = manifest.clips.some(
          (clip) =>
            clip.kind === "motion_gfx" && !isClipOnHiddenTrack(clip, manifest)
        );
        if (hasMotion && duration > 0) {
          const effectiveDir =
            overlayDir?.trim() ||
            (root
              ? `${root.replace(/[\\/]+$/, "")}/.cutcode_overlays/export_${Date.now()}`
              : "overlays");
          const pass = await generateMotionOverlayFrames({
            manifest,
            motionSources,
            overlayDir: effectiveDir,
            maxFrames: overlayFrameLimit,
            writeFrame: writeOverlayFrame
              ? async (frame, pngBase64) => {
                  await writeOverlayFrame(frame.path, pngBase64);
                }
              : undefined,
          });
          if (runId !== runIdRef.current) return;

          if (pass.skipped) {
            setOverlayNote(
              `Overlay PNG pass skipped: ${pass.reason ?? "Canvas unavailable"}`
            );
          } else if (pass.frames.length > 0) {
            setOverlayNote(
              `${pass.frames.length} motion overlay frame${
                pass.frames.length === 1 ? "" : "s"
              } rendered`
            );
            if (overlayDir?.trim()) {
              requestOverlayDir = overlayDir.trim();
            } else if (writeOverlayFrame) {
              requestOverlayDir = effectiveDir;
            }
          }
        }
      } else {
        requestOverlayDir = undefined;
      }

      if (runId !== runIdRef.current) return;

      if (activeProgressRef.current) {
        setStatus((prev) => (prev === "preparing" ? "encoding" : prev));
        setProgress((prev) =>
          prev && prev.status === "preparing"
            ? {
                ...prev,
                status: "encoding",
                message: "Starting FFmpeg export…",
              }
            : prev
        );
      }

      const request: ExportRequest = {
        projectRoot: root,
        manifest,
        outputPath: targetPath,
        ...(requestOverlayDir ? { overlayDir: requestOverlayDir } : {}),
        includeMotionOverlays,
        ...(crfValue !== undefined ? { crf: crfValue } : {}),
      };

      const result = await exportVideo(request);
      if (runId !== runIdRef.current || !mountedRef.current) return;
      if (terminalRef.current === "failed") return;

      const finalPath =
        typeof result === "string" && result.trim().length > 0
          ? result
          : targetPath;
      activeProgressRef.current = false;
      terminalRef.current = "completed";
      setStatus("completed");
      setError(null);
      setFinishedPath(finalPath);
      setProgress({
        percent: 100,
        currentTimeSec: duration,
        totalDurationSec: duration,
        status: "completed",
        message: "Export complete",
        outputPath: finalPath,
      });
      if (onExported) onExported(finalPath);
    } catch (exportError) {
      if (runId !== runIdRef.current || !mountedRef.current) return;
      activeProgressRef.current = false;
      terminalRef.current = "failed";
      const message = formatError(exportError);
      setStatus("failed");
      setError(message);
      setProgress((prev) => ({
        percent: prev ? clampPercent(prev.percent) : 0,
        currentTimeSec: prev?.currentTimeSec ?? 0,
        totalDurationSec: prev?.totalDurationSec ?? duration,
        status: "failed",
        message,
      }));
    }
  };

  if (!open) return null;

  const percent =
    status === "completed"
      ? 100
      : progress
        ? clampPercent(progress.percent)
        : 0;
  const statusLabel = statusLabels[status] ?? "Ready";
  const progressColor =
    status === "failed"
      ? "var(--accent-danger)"
      : status === "completed"
        ? "var(--accent-success)"
        : "var(--accent-amber)";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{
        backgroundColor: "color-mix(in srgb, var(--bg-canvas) 82%, transparent)",
      }}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) handleClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Export MP4 Video"
        className="flex w-full max-w-lg flex-col overflow-hidden rounded-lg border shadow-2xl"
        style={{
          backgroundColor: "var(--bg-panel)",
          borderColor: "var(--border-strong)",
          color: "var(--text-primary)",
        }}
      >
        {/* Header */}
        <div
          className="flex items-center justify-between border-b px-4 py-3"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <div className="flex items-center gap-2">
            <Download
              className="h-4 w-4"
              style={{ color: "var(--accent-amber)" }}
              aria-hidden="true"
            />
            <h2 className="text-sm font-semibold tracking-tight">
              Export MP4 Video
            </h2>
          </div>
          <button
            type="button"
            className="inline-flex h-7 w-7 items-center justify-center rounded-md border transition-colors"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
            onClick={handleClose}
            aria-label="Close modal"
            title="Close"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>

        {/* Body */}
        <div className="flex flex-col gap-3 p-4 text-xs">
          <div
            className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md border px-3 py-2"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
          >
            <span
              className="font-medium"
              style={{ color: "var(--text-primary)" }}
            >
              {manifest?.name ?? "Untitled Project"}
            </span>
            {manifest ? (
              <>
                <span>
                  {manifest.width}×{manifest.height}
                </span>
                <span>{manifest.fps} fps</span>
                <span className="font-mono tabular-nums">
                  {getTimelineDuration(manifest.clips).toFixed(2)}s
                </span>
              </>
            ) : null}
          </div>

          {/* Output path */}
          <div className="flex flex-col gap-1.5">
            <label
              htmlFor="export-output-path"
              className="font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              Output path
            </label>
            <div className="flex items-center gap-2">
              <input
                id="export-output-path"
                type="text"
                value={outputPath}
                onChange={(event) => setOutputPath(event.target.value)}
                disabled={isExporting}
                placeholder="/path/to/export.mp4"
                className="min-w-0 flex-1 rounded-md border px-2.5 py-1.5 font-mono text-xs outline-none disabled:opacity-60"
                style={{
                  backgroundColor: "var(--bg-canvas)",
                  borderColor: "var(--border-subtle)",
                  color: "var(--text-primary)",
                }}
              />
              <button
                type="button"
                className="inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 font-medium transition-colors disabled:opacity-50"
                style={{
                  backgroundColor: "var(--bg-surface)",
                  borderColor: "var(--border-subtle)",
                  color: "var(--text-primary)",
                }}
                onClick={() => {
                  void handleBrowse();
                }}
                disabled={isExporting}
                title="Choose output file"
              >
                <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
                Browse
              </button>
            </div>
          </div>

          {/* Options */}
          <div className="flex flex-wrap items-center justify-between gap-3">
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={includeMotionOverlays}
                onChange={(event) =>
                  setIncludeMotionOverlays(event.target.checked)
                }
                disabled={isExporting}
                className="h-3.5 w-3.5"
                style={{ accentColor: "var(--accent-amber)" }}
                aria-label="Include motion overlays"
              />
              <span style={{ color: "var(--text-primary)" }}>
                Include motion graphics overlays
              </span>
            </label>

            <label className="flex items-center gap-2">
              <span style={{ color: "var(--text-secondary)" }}>CRF</span>
              <input
                type="number"
                min={0}
                max={51}
                step={1}
                value={crfInput}
                onChange={(event) => setCrfInput(event.target.value)}
                disabled={isExporting}
                className="w-16 rounded-md border px-2 py-1 font-mono text-xs outline-none disabled:opacity-60"
                style={{
                  backgroundColor: "var(--bg-canvas)",
                  borderColor: "var(--border-subtle)",
                  color: "var(--text-primary)",
                }}
                title="CRF quality (0–51, lower is higher quality)"
              />
            </label>
          </div>

          {overlayNote ? (
            <div
              className="rounded-md border px-2.5 py-1.5"
              style={{
                backgroundColor: "var(--bg-surface)",
                borderColor: "var(--border-subtle)",
                color: "var(--text-secondary)",
              }}
              data-testid="export-overlay-note"
            >
              {overlayNote}
            </div>
          ) : null}

          {/* Progress */}
          <div
            className="flex flex-col gap-1.5 rounded-md border p-3"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
            }}
          >
            <div className="flex items-center justify-between gap-2">
              <span
                className="text-[11px] font-semibold uppercase tracking-wider"
                style={{ color: progressColor }}
                data-testid="export-status"
              >
                {statusLabel}
              </span>
              <span
                className="font-mono text-[11px] tabular-nums"
                style={{ color: "var(--text-primary)" }}
                data-testid="export-percent"
              >
                {Math.round(percent)}%
              </span>
            </div>
            <div
              className="h-2 w-full overflow-hidden rounded-full"
              style={{ backgroundColor: "var(--bg-canvas)" }}
              role="progressbar"
              aria-label="Export progress"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(percent)}
            >
              <div
                className="h-full rounded-full transition-[width] duration-150"
                style={{
                  width: `${Math.max(0, Math.min(100, percent))}%`,
                  backgroundColor: progressColor,
                }}
              />
            </div>
            <div
              className="flex items-center justify-between gap-2 font-mono text-[10px] tabular-nums"
              style={{ color: "var(--text-muted)" }}
            >
              <span className="truncate">
                {progress?.message ??
                  (status === "idle" ? "Ready to export" : statusLabel)}
              </span>
              {progress && status !== "idle" ? (
                <span className="shrink-0">
                  {Math.max(0, progress.currentTimeSec).toFixed(1)}s /{" "}
                  {Math.max(0, progress.totalDurationSec).toFixed(1)}s
                </span>
              ) : null}
            </div>
          </div>

          {/* Error */}
          {error ? (
            <div
              role="alert"
              className="flex items-start gap-2 rounded-md border px-2.5 py-2"
              style={{
                backgroundColor:
                  "color-mix(in srgb, var(--accent-danger) 12%, var(--bg-surface))",
                borderColor: "var(--accent-danger)",
                color: "var(--text-primary)",
              }}
            >
              <AlertTriangle
                className="mt-0.5 h-3.5 w-3.5 shrink-0"
                style={{ color: "var(--accent-danger)" }}
                aria-hidden="true"
              />
              <span className="min-w-0 break-words">{error}</span>
            </div>
          ) : null}

          {/* Success */}
          {status === "completed" && finishedPath ? (
            <div
              className="flex items-start gap-2 rounded-md border px-2.5 py-2"
              style={{
                backgroundColor:
                  "color-mix(in srgb, var(--accent-success) 12%, var(--bg-surface))",
                borderColor: "var(--accent-success)",
                color: "var(--text-primary)",
              }}
              data-testid="export-success"
            >
              <CheckCircle2
                className="mt-0.5 h-3.5 w-3.5 shrink-0"
                style={{ color: "var(--accent-success)" }}
                aria-hidden="true"
              />
              <div className="min-w-0">
                <div className="font-medium">Export complete</div>
                <div
                  className="break-all font-mono text-[10px]"
                  style={{ color: "var(--text-secondary)" }}
                  data-testid="export-success-path"
                >
                  {finishedPath}
                </div>
              </div>
            </div>
          ) : null}
        </div>

        {/* Footer */}
        <div
          className="flex items-center justify-end gap-2 border-t px-4 py-3"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <button
            type="button"
            className="rounded-md border px-3 py-1.5 text-xs font-medium transition-colors"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-primary)",
            }}
            onClick={handleClose}
          >
            {isExporting ? "Cancel" : "Close"}
          </button>
          <button
            type="button"
            className="inline-flex items-center gap-1.5 rounded-md border px-3 py-1.5 text-xs font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-60"
            style={{
              backgroundColor: "var(--accent-amber)",
              borderColor: "var(--accent-amber)",
              color: "var(--bg-canvas)",
            }}
            onClick={() => {
              void handleExport();
            }}
            disabled={isExporting}
            aria-label="Start Export"
            title="Start exporting MP4 with FFmpeg"
          >
            {isExporting ? (
              <Loader2
                className="h-3.5 w-3.5 animate-spin"
                aria-hidden="true"
              />
            ) : (
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            {isExporting ? "Exporting…" : "Start Export"}
          </button>
        </div>
      </div>
    </div>
  );
}

export default ExportModal;
