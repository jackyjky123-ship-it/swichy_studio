import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { normalizeManifest } from "../engine/normalizeManifest";
import {
  onMotionFileChanged,
  onProjectExternalUpdate,
  readMotionFiles,
  saveProject,
} from "../lib/tauriBridge";
import { useEditorStore } from "../store/useEditorStore";
import {
  createDemoMotionFiles,
  getBuiltinMotionSources,
  isDemoManifest,
} from "../templates/demoProject";
import type { MotionFileEntry, ProjectManifest } from "../types/project";

export interface UseProjectSyncOptions {
  /** Persist local manifest edits back to `<root>/project.json`. */
  autosave?: boolean;
  /** Debounce window for local saves. */
  debounceMs?: number;
}

export interface ProjectSyncState {
  motionFiles: MotionFileEntry[];
  motionSources: Record<string, string>;
  refreshMotionFiles: () => Promise<void>;
  lastSavedAt: string | null;
  syncError: string | null;
}

/** Content snapshot that ignores `updatedAt` so watcher echoes never look like edits. */
export function manifestContentSnapshot(manifest: ProjectManifest): string {
  return JSON.stringify({
    version: manifest.version,
    id: manifest.id,
    name: manifest.name,
    rootDir: manifest.rootDir,
    width: manifest.width,
    height: manifest.height,
    fps: manifest.fps,
    tracks: manifest.tracks,
    clips: manifest.clips,
    templates: manifest.templates,
    markers: manifest.markers,
    createdAt: manifest.createdAt,
  });
}

function upsertMotionFile(
  files: MotionFileEntry[],
  entry: MotionFileEntry,
): MotionFileEntry[] {
  const index = files.findIndex(
    (item) => item.relativePath === entry.relativePath,
  );
  if (index === -1) {
    return [...files, entry].sort((a, b) =>
      a.relativePath.localeCompare(b.relativePath),
    );
  }
  const next = [...files];
  next[index] = {
    ...next[index],
    ...entry,
    content: entry.content,
    updatedAt: entry.updatedAt ?? next[index].updatedAt,
  };
  return next;
}

/**
 * Live bidirectional project sync:
 * - watcher `project:external-update` -> store reconciliation (no undo pollution
 *   for `updatedAt`-only echoes, history snapshot for real external edits)
 * - watcher `motion:file-changed` -> motion file map + preview hot reload
 * - local store edits -> debounced atomic `save_project`
 */
export function useProjectSync(
  options: UseProjectSyncOptions = {},
): ProjectSyncState {
  const { autosave = true, debounceMs = 350 } = options;

  const manifest = useEditorStore((state) => state.manifest);
  const projectRoot = useEditorStore((state) => state.projectRoot);
  const applyExternalManifest = useEditorStore(
    (state) => state.applyExternalManifest,
  );

  const [motionFiles, setMotionFiles] = useState<MotionFileEntry[]>(() =>
    isDemoManifest(useEditorStore.getState().manifest)
      ? createDemoMotionFiles()
      : [],
  );
  const [lastSavedAt, setLastSavedAt] = useState<string | null>(null);
  const [syncError, setSyncError] = useState<string | null>(null);

  const savedSnapshotRef = useRef<string | null>(null);
  const externalSnapshotRef = useRef<string | null>(null);
  const projectKeyRef = useRef<string | null>(null);
  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const demo = isDemoManifest(manifest);
  const manifestId = manifest?.id ?? null;

  const refreshMotionFiles = useCallback(async () => {
    if (demo) {
      setMotionFiles(createDemoMotionFiles());
      return;
    }
    if (!projectRoot) {
      setMotionFiles([]);
      return;
    }
    try {
      const files = await readMotionFiles(projectRoot);
      setMotionFiles(
        Array.isArray(files)
          ? [...files].sort((a, b) =>
              a.relativePath.localeCompare(b.relativePath),
            )
          : [],
      );
      setSyncError(null);
    } catch (error) {
      setSyncError(error instanceof Error ? error.message : String(error));
    }
  }, [demo, projectRoot]);

  // Load motion files whenever the project changes.
  useEffect(() => {
    void refreshMotionFiles();
  }, [refreshMotionFiles, manifestId]);

  // Subscribe to watcher events for the active project.
  useEffect(() => {
    let cancelled = false;
    let unlistenProject: (() => void) | null = null;
    let unlistenMotion: (() => void) | null = null;

    const attach = async () => {
      try {
        const stopProject = await onProjectExternalUpdate((incoming) => {
          if (cancelled) return;
          const normalized = normalizeManifest(incoming);
          externalSnapshotRef.current = manifestContentSnapshot(normalized);
          applyExternalManifest(normalized);
        });
        if (cancelled) stopProject();
        else unlistenProject = stopProject;
      } catch {
        // Non-Tauri / browser preview: no watcher available.
      }

      try {
        const stopMotion = await onMotionFileChanged((entry) => {
          if (cancelled) return;
          setMotionFiles((prev) => upsertMotionFile(prev, entry));
        });
        if (cancelled) stopMotion();
        else unlistenMotion = stopMotion;
      } catch {
        // Non-Tauri / browser preview: no watcher available.
      }
    };

    void attach();

    return () => {
      cancelled = true;
      unlistenProject?.();
      unlistenMotion?.();
    };
  }, [applyExternalManifest, manifestId, projectRoot]);

  // Debounced autosave for local edits (external updates never echo back).
  useEffect(() => {
    const projectKey = manifest
      ? `${manifest.id}::${manifest.rootDir}`
      : null;

    if (projectKeyRef.current !== projectKey) {
      projectKeyRef.current = projectKey;
      savedSnapshotRef.current = manifest
        ? manifestContentSnapshot(manifest)
        : null;
      externalSnapshotRef.current = null;
      setLastSavedAt(null);
      return;
    }

    if (!manifest) return;
    const snapshot = manifestContentSnapshot(manifest);

    if (snapshot === savedSnapshotRef.current) return;

    if (snapshot === externalSnapshotRef.current) {
      savedSnapshotRef.current = snapshot;
      return;
    }

    if (!autosave || demo || !manifest.rootDir.trim()) {
      savedSnapshotRef.current = snapshot;
      return;
    }

    if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    saveTimerRef.current = setTimeout(() => {
      saveTimerRef.current = null;
      saveProject(normalizeManifest(manifest))
        .then(() => {
          savedSnapshotRef.current = snapshot;
          setLastSavedAt(new Date().toISOString());
          setSyncError(null);
        })
        .catch((error: unknown) => {
          setSyncError(error instanceof Error ? error.message : String(error));
        });
    }, debounceMs);

    return () => {
      if (saveTimerRef.current) {
        clearTimeout(saveTimerRef.current);
        saveTimerRef.current = null;
      }
    };
  }, [autosave, debounceMs, demo, manifest]);

  useEffect(
    () => () => {
      if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    },
    [],
  );

  const motionSources = useMemo(() => {
    const sources: Record<string, string> = { ...getBuiltinMotionSources() };
    for (const file of motionFiles) {
      sources[file.relativePath] = file.content;
    }
    return sources;
  }, [motionFiles]);

  return {
    motionFiles,
    motionSources,
    refreshMotionFiles,
    lastSavedAt,
    syncError,
  };
}
