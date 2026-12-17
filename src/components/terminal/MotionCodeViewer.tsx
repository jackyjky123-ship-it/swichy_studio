import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FileCode2, RefreshCw, Save } from "lucide-react";
import { compileMotionSource } from "../../engine/motionRunner";
import {
  onMotionFileChanged,
  readMotionFiles,
  writeMotionFile,
  type UnlistenFn,
} from "../../lib/tauriBridge";
import type { MotionFileEntry } from "../../types/project";

export interface MotionCompileStatus {
  ok: boolean;
  error: string | null;
}

export interface MotionCodeViewerProps {
  projectRoot: string;
  /** Controlled list of motion files. When omitted, files are loaded via `readMotionFiles`. */
  motionFiles?: MotionFileEntry[];
  onMotionFilesChange?: (files: MotionFileEntry[]) => void;
  onSaveMotionFile?: (entry: MotionFileEntry) => void;
  onCompileStatusChange?: (status: MotionCompileStatus | null) => void;
  className?: string;
}

function formatError(error: unknown): string {
  if (error instanceof Error) return error.message || "Unknown error";
  if (typeof error === "string") return error || "Unknown error";
  try {
    return String(error) || "Unknown error";
  } catch {
    return "Unknown error";
  }
}

function trackUnlisten(
  subscription: Promise<UnlistenFn> | UnlistenFn | void,
  cancelled: () => boolean,
  unlisteners: UnlistenFn[],
): void {
  if (!subscription) return;
  if (typeof subscription === "function") {
    if (cancelled()) {
      try {
        subscription();
      } catch {
        // Ignore cleanup errors.
      }
    } else {
      unlisteners.push(subscription);
    }
    return;
  }
  Promise.resolve(subscription)
    .then((unlisten) => {
      if (typeof unlisten !== "function") return;
      if (cancelled()) {
        try {
          unlisten();
        } catch {
          // Ignore cleanup errors.
        }
      } else {
        unlisteners.push(unlisten);
      }
    })
    .catch(() => {});
}

export function MotionCodeViewer({
  projectRoot,
  motionFiles,
  onMotionFilesChange,
  onSaveMotionFile,
  onCompileStatusChange,
  className = "",
}: MotionCodeViewerProps) {
  const isControlled = motionFiles !== undefined;
  const [localFiles, setLocalFiles] = useState<MotionFileEntry[]>(
    () => motionFiles ?? [],
  );
  const [selectedPath, setSelectedPath] = useState<string | null>(
    () => motionFiles?.[0]?.relativePath ?? null,
  );
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [feedback, setFeedback] = useState<{
    kind: "success" | "error";
    message: string;
  } | null>(null);

  const filesRef = useRef<MotionFileEntry[]>(localFiles);
  const onFilesChangeRef = useRef(onMotionFilesChange);
  const onSaveFileRef = useRef(onSaveMotionFile);
  const onCompileStatusRef = useRef(onCompileStatusChange);
  const lastCompileKeyRef = useRef<string | null>(null);

  useEffect(() => {
    onFilesChangeRef.current = onMotionFilesChange;
  }, [onMotionFilesChange]);
  useEffect(() => {
    onSaveFileRef.current = onSaveMotionFile;
  }, [onSaveMotionFile]);
  useEffect(() => {
    onCompileStatusRef.current = onCompileStatusChange;
  }, [onCompileStatusChange]);

  const updateFiles = useCallback(
    (next: MotionFileEntry[], notify = true) => {
      filesRef.current = next;
      setLocalFiles(next);
      if (notify) onFilesChangeRef.current?.(next);
    },
    [],
  );

  useEffect(() => {
    if (motionFiles === undefined) return;
    filesRef.current = motionFiles;
    setLocalFiles(motionFiles);
  }, [motionFiles]);

  useEffect(() => {
    if (isControlled) return;
    if (!projectRoot) {
      filesRef.current = [];
      setLocalFiles([]);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setLoadError(null);
    readMotionFiles(projectRoot)
      .then((files) => {
        if (cancelled) return;
        updateFiles(Array.isArray(files) ? files : []);
      })
      .catch((error) => {
        if (cancelled) return;
        setLoadError(`Failed to read motion files: ${formatError(error)}`);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [isControlled, projectRoot, updateFiles]);

  useEffect(() => {
    let disposed = false;
    const unlisteners: UnlistenFn[] = [];
    const isCancelled = () => disposed;
    try {
      const subscription = onMotionFileChanged((entry) => {
        if (disposed || !entry || !entry.relativePath) return;
        const prev = filesRef.current;
        const index = prev.findIndex(
          (file) => file.relativePath === entry.relativePath,
        );
        const next =
          index >= 0
            ? prev.map((file, fileIndex) =>
                fileIndex === index ? entry : file,
              )
            : [...prev, entry];
        updateFiles(next);
      });
      trackUnlisten(subscription, isCancelled, unlisteners);
    } catch {
      // Ignore subscription failures outside Tauri.
    }
    return () => {
      disposed = true;
      for (const unlisten of unlisteners) {
        try {
          unlisten();
        } catch {
          // Ignore cleanup errors.
        }
      }
    };
  }, [updateFiles]);

  useEffect(() => {
    if (localFiles.length === 0) {
      if (selectedPath !== null) setSelectedPath(null);
      return;
    }
    if (
      !selectedPath ||
      !localFiles.some((file) => file.relativePath === selectedPath)
    ) {
      setSelectedPath(localFiles[0].relativePath);
    }
  }, [localFiles, selectedPath]);

  const selectedFile = useMemo(
    () =>
      selectedPath
        ? (localFiles.find((file) => file.relativePath === selectedPath) ?? null)
        : null,
    [localFiles, selectedPath],
  );

  const hasDraft =
    selectedPath !== null &&
    Object.prototype.hasOwnProperty.call(drafts, selectedPath);
  const content = selectedFile
    ? selectedPath !== null && hasDraft
      ? (drafts[selectedPath] ?? selectedFile.content)
      : selectedFile.content
    : "";
  const isDirty = Boolean(selectedFile) && content !== selectedFile?.content;

  const compileResult = useMemo(() => {
    if (!selectedFile) return null;
    return compileMotionSource(content, selectedFile.relativePath);
  }, [selectedFile, content]);

  const compileStatus: MotionCompileStatus | null = useMemo(() => {
    if (!selectedFile) return null;
    if (compileResult?.ok) return { ok: true, error: null };
    return {
      ok: false,
      error: compileResult?.error ?? "Compile error",
    };
  }, [selectedFile, compileResult]);

  useEffect(() => {
    const key = compileStatus
      ? `${compileStatus.ok ? "1" : "0"}:${compileStatus.error ?? ""}`
      : "none";
    if (lastCompileKeyRef.current === key) return;
    lastCompileKeyRef.current = key;
    onCompileStatusRef.current?.(compileStatus);
  }, [compileStatus]);

  const handleRefresh = useCallback(async () => {
    if (!projectRoot) return;
    setLoading(true);
    setLoadError(null);
    try {
      const files = await readMotionFiles(projectRoot);
      updateFiles(Array.isArray(files) ? files : []);
    } catch (error) {
      setLoadError(`Failed to read motion files: ${formatError(error)}`);
    } finally {
      setLoading(false);
    }
  }, [projectRoot, updateFiles]);

  const handleSelectFile = (path: string) => {
    setSelectedPath(path || null);
    setFeedback(null);
  };

  const handleContentChange = (value: string) => {
    if (!selectedFile || selectedPath === null) return;
    setDrafts((prev) => {
      const next = { ...prev };
      if (value === selectedFile.content) {
        delete next[selectedFile.relativePath];
      } else {
        next[selectedFile.relativePath] = value;
      }
      return next;
    });
    setFeedback(null);
  };

  const handleSave = async () => {
    if (!selectedFile || selectedPath === null || !isDirty || saving) return;
    const path = selectedFile.relativePath;
    const sourceToSave = content;
    setSaving(true);
    setFeedback(null);
    try {
      await writeMotionFile(projectRoot, path, sourceToSave);
      const updatedAt = new Date().toISOString();
      const nextFiles = filesRef.current.map((entry) =>
        entry.relativePath === path
          ? { ...entry, content: sourceToSave, updatedAt }
          : entry,
      );
      const savedEntry =
        nextFiles.find((entry) => entry.relativePath === path) ?? {
          relativePath: path,
          content: sourceToSave,
          updatedAt,
        };
      updateFiles(nextFiles);
      setDrafts((prev) => {
        if (!Object.prototype.hasOwnProperty.call(prev, path)) return prev;
        const next = { ...prev };
        delete next[path];
        return next;
      });
      onSaveFileRef.current?.(savedEntry);
      setFeedback({ kind: "success", message: "Saved & hot-reloaded" });
    } catch (error) {
      setFeedback({
        kind: "error",
        message: `Save failed: ${formatError(error)}`,
      });
    } finally {
      setSaving(false);
    }
  };

  const lineCount = content ? content.split("\n").length : 0;
  const compileOk = compileStatus?.ok === true;

  return (
    <div
      className={`flex h-full min-h-0 min-w-0 flex-1 flex-col ${className}`}
      data-testid="motion-code-viewer"
      style={{ backgroundColor: "var(--bg-panel)" }}
    >
      <div
        className="flex shrink-0 items-center justify-between gap-2 border-b px-2.5 py-1.5"
        style={{
          borderColor: "var(--border-subtle)",
          backgroundColor: "var(--bg-panel)",
        }}
      >
        <div className="flex min-w-0 items-center gap-1.5">
          <FileCode2
            className="h-3.5 w-3.5 shrink-0"
            style={{ color: "var(--track-motion)" }}
            aria-hidden="true"
          />
          <span
            className="text-xs font-semibold"
            style={{ color: "var(--text-primary)" }}
          >
            Motion Code
          </span>
          <span
            data-testid="motion-files-summary"
            className="rounded-[var(--radius-sm)] px-1.5 py-0.5 font-mono text-[11px]"
            style={{
              backgroundColor: "var(--bg-surface)",
              color: "var(--text-secondary)",
            }}
          >
            {localFiles.length} {localFiles.length === 1 ? "file" : "files"}
          </span>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          {compileStatus ? (
            <span
              data-testid="motion-compile-status"
              className="rounded-[var(--radius-sm)] px-1.5 py-0.5 text-[11px] font-semibold"
              style={{
                color: compileOk
                  ? "var(--accent-success)"
                  : "var(--accent-danger)",
                backgroundColor: "var(--bg-surface)",
                border: `1px solid ${compileOk ? "var(--accent-success)" : "var(--accent-danger)"}`,
              }}
            >
              {compileOk ? "OK" : "Error"}
            </span>
          ) : null}
          <button
            type="button"
            aria-label="Refresh motion files"
            title="Refresh motion files"
            onClick={() => void handleRefresh()}
            disabled={loading || !projectRoot}
            className="rounded border p-1 disabled:cursor-not-allowed disabled:opacity-40"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
          >
            <RefreshCw
              className={`h-3 w-3 ${loading ? "animate-spin" : ""}`}
              aria-hidden="true"
            />
          </button>
        </div>
      </div>

      {loadError ? (
        <div
          role="alert"
          className="shrink-0 border-b px-2.5 py-1.5 text-[11px]"
          style={{
            borderColor: "var(--border-subtle)",
            backgroundColor: "var(--bg-sunken)",
            color: "var(--accent-danger)",
          }}
        >
          {loadError}
        </div>
      ) : null}

      {localFiles.length > 0 ? (
        <div
          className="flex shrink-0 items-center gap-2 border-b px-2.5 py-1.5"
          style={{
            borderColor: "var(--border-subtle)",
            backgroundColor: "var(--bg-surface)",
          }}
        >
          <label
            htmlFor="motion-file-select"
            className="shrink-0 text-[11px] font-medium"
            style={{ color: "var(--text-muted)" }}
          >
            File
          </label>
          <select
            id="motion-file-select"
            aria-label="Motion file"
            className="min-w-0 flex-1 truncate rounded-[var(--radius-sm)] border px-1.5 py-0.5 font-mono text-[11px] outline-none"
            style={{
              backgroundColor: "var(--bg-sunken)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-primary)",
            }}
            value={selectedPath ?? ""}
            onChange={(event) => handleSelectFile(event.target.value)}
          >
            {localFiles.map((file) => (
              <option key={file.relativePath} value={file.relativePath}>
                {file.relativePath}
              </option>
            ))}
          </select>
          {isDirty ? (
            <span
              className="shrink-0 rounded-[var(--radius-sm)] px-1.5 py-0.5 text-[11px] font-semibold"
              style={{
                color: "var(--accent-amber)",
                backgroundColor: "var(--bg-canvas)",
              }}
            >
              Modified
            </span>
          ) : null}
        </div>
      ) : null}

      {compileStatus && !compileStatus.ok && compileStatus.error ? (
        <div
          data-testid="motion-compile-error"
          role="alert"
          className="max-h-24 shrink-0 overflow-auto border-b px-2.5 py-1.5 font-mono text-[11px] leading-relaxed"
          style={{
            borderColor: "var(--border-subtle)",
            borderLeft: "2px solid var(--accent-danger)",
            backgroundColor: "var(--bg-sunken)",
            color: "var(--accent-danger)",
            fontFamily: "var(--font-mono)",
          }}
        >
          {compileStatus.error}
        </div>
      ) : null}

      <div className="relative flex min-h-0 flex-1">
        {selectedFile ? (
          <textarea
            aria-label="Motion code editor"
            data-testid="motion-code-editor"
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            value={content}
            onChange={(event) => handleContentChange(event.target.value)}
            className="h-full w-full flex-1 resize-none border-0 p-2.5 text-xs leading-5 outline-none"
            style={{
              backgroundColor: "var(--bg-sunken)",
              color: "var(--text-primary)",
              fontFamily: "var(--font-mono)",
              tabSize: 2,
            }}
          />
        ) : (
          <div
            className="flex h-full w-full flex-col items-center justify-center gap-1.5 p-4 text-center"
            style={{ backgroundColor: "var(--bg-sunken)" }}
          >
            <FileCode2
              className="h-5 w-5"
              style={{ color: "var(--text-muted)" }}
              aria-hidden="true"
            />
            <span
              className="text-xs font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              {loading ? "Loading motion files..." : "No motion modules yet"}
            </span>
            {!loading ? (
              <span
                className="max-w-[15rem] text-[11px] leading-relaxed"
                style={{ color: "var(--text-muted)" }}
              >
                Motion modules written to motion/*.ts will appear here for live
                inspection and hot-reload.
              </span>
            ) : null}
          </div>
        )}
      </div>

      <div
        className="flex shrink-0 items-center justify-between gap-2 border-t px-2.5 py-1.5"
        style={{
          borderColor: "var(--border-subtle)",
          backgroundColor: "var(--bg-surface)",
        }}
      >
        <div className="flex min-w-0 items-center gap-2 text-[11px]">
          <span
            className="tabular-nums shrink-0"
            style={{ color: "var(--text-muted)" }}
          >
            {lineCount} {lineCount === 1 ? "line" : "lines"}
          </span>
          {feedback ? (
            <span
              role={feedback.kind === "error" ? "alert" : "status"}
              data-testid="motion-save-status"
              className="truncate"
              style={{
                color:
                  feedback.kind === "error"
                    ? "var(--accent-danger)"
                    : "var(--accent-success)",
              }}
            >
              {feedback.message}
            </span>
          ) : selectedFile ? (
            <span
              className="truncate font-mono"
              style={{
                color: "var(--text-muted)",
                fontFamily: "var(--font-mono)",
              }}
            >
              {selectedFile.relativePath}
            </span>
          ) : null}
        </div>
        <button
          type="button"
          onClick={() => void handleSave()}
          disabled={!selectedFile || !isDirty || saving}
          title="Write the module to disk and hot-reload the preview"
          className="flex shrink-0 items-center gap-1 rounded-[var(--radius-sm)] border px-2 py-1 text-[11px] font-semibold transition-opacity disabled:cursor-not-allowed disabled:opacity-40"
          style={{
            backgroundColor: "var(--accent-amber)",
            borderColor: "var(--accent-amber)",
            color: "var(--bg-canvas)",
          }}
        >
          <Save
            className={`h-3 w-3 ${saving ? "animate-pulse" : ""}`}
            aria-hidden="true"
          />
          Save &amp; Hot-Reload
        </button>
      </div>
    </div>
  );
}

export default MotionCodeViewer;
