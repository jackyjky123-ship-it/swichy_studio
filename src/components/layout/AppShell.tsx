import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
} from "react";
import { LeftWorkbenchPanel } from "../terminal/LeftWorkbenchPanel";
import { PreviewPanel } from "../preview/PreviewPanel";
import { RightStudioPanel } from "../chat/RightStudioPanel";
import { TimelinePanel } from "../timeline/TimelinePanel";
import { SpeechModal } from "../tts/SpeechModal";
import { TemplateLibraryDrawer } from "../templates/TemplateLibraryDrawer";
import type { TerminalProviderOption } from "../terminal/LiveTerminal";
import { TopBar } from "./TopBar";
import {
  createProject,
  openFileDialog,
  openProject,
  saveProject,
} from "../../lib/tauriBridge";
import { useKeyboardShortcuts } from "../../hooks/useKeyboardShortcuts";
import { useProjectSync } from "../../hooks/useProjectSync";
import { useEditorStore } from "../../store/useEditorStore";
import {
  createDemoManifest,
  getBuiltinMotionSources,
  isDemoManifest,
} from "../../templates/demoProject";
import type { AiProviderId } from "../../types/agent";
import type { MotionFileEntry } from "../../types/project";

const WORKBENCH_PROVIDERS: readonly TerminalProviderOption[] = [
  { id: "claude", displayName: "Claude Code" },
  { id: "codex", displayName: "Codex" },
  { id: "agy", displayName: "Antigravity" },
  { id: "opencode", displayName: "OpenCode" },
];

const MIN_LEFT = 220;
const MAX_LEFT = 520;
const MIN_RIGHT = 260;
const MAX_RIGHT = 560;
const MIN_BOTTOM = 160;
const MAX_BOTTOM = 560;

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function startWindowDrag(
  onMove: (event: MouseEvent) => void,
  onEnd?: () => void,
): void {
  const handleMove = (event: MouseEvent) => onMove(event);
  const handleUp = () => {
    window.removeEventListener("mousemove", handleMove);
    window.removeEventListener("mouseup", handleUp);
    onEnd?.();
  };
  window.addEventListener("mousemove", handleMove);
  window.addEventListener("mouseup", handleUp);
}

/**
 * Full CutCode Studio 4-zone shell:
 * TopBar / left AI workbench / center preview / right chat+inspector / bottom timeline.
 */
export function AppShell() {
  // Instant interactive demo project on first launch (guard prevents clobbering
  // an already-loaded project during hot reload / StrictMode double render).
  useState(() => {
    if (!useEditorStore.getState().manifest) {
      useEditorStore.getState().loadProject(createDemoManifest());
    }
    return true;
  });

  const manifest = useEditorStore((state) => state.manifest);
  const projectRoot = useEditorStore((state) => state.projectRoot);
  const loadProject = useEditorStore((state) => state.loadProject);

  useKeyboardShortcuts({ enabled: true });
  const sync = useProjectSync();
  const { motionFiles: syncedMotionFiles, refreshMotionFiles } = sync;

  const [localMotionFiles, setLocalMotionFiles] = useState<
    MotionFileEntry[] | null
  >(null);

  useEffect(() => {
    setLocalMotionFiles(null);
  }, [manifest?.id, projectRoot]);

  useEffect(() => {
    setLocalMotionFiles(syncedMotionFiles);
  }, [syncedMotionFiles]);

  const motionFiles = localMotionFiles ?? syncedMotionFiles;

  const motionSources = useMemo(() => {
    const sources: Record<string, string> = { ...getBuiltinMotionSources() };
    for (const file of motionFiles) {
      sources[file.relativePath] = file.content;
    }
    return sources;
  }, [motionFiles]);

  const [templatesOpen, setTemplatesOpen] = useState(false);
  const [speechOpen, setSpeechOpen] = useState(false);
  const [providerId, setProviderId] = useState<AiProviderId | null>(null);
  const [saving, setSaving] = useState(false);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const statusTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const notify = useCallback((message: string, isError = false) => {
    if (statusTimerRef.current) clearTimeout(statusTimerRef.current);
    if (isError) {
      setErrorMessage(message);
      setStatusMessage(null);
    } else {
      setStatusMessage(message);
      setErrorMessage(null);
    }
    statusTimerRef.current = setTimeout(() => {
      setStatusMessage(null);
      setErrorMessage(null);
    }, 3200);
  }, []);

  useEffect(
    () => () => {
      if (statusTimerRef.current) clearTimeout(statusTimerRef.current);
    },
    [],
  );

  // Resizable panel dimensions.
  const [leftWidth, setLeftWidth] = useState(300);
  const [rightWidth, setRightWidth] = useState(340);
  const [bottomHeight, setBottomHeight] = useState(270);

  const beginLeftResize = (event: ReactMouseEvent) => {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = leftWidth;
    startWindowDrag((moveEvent) => {
      setLeftWidth(
        clamp(startWidth + (moveEvent.clientX - startX), MIN_LEFT, MAX_LEFT),
      );
    });
  };

  const beginRightResize = (event: ReactMouseEvent) => {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = rightWidth;
    startWindowDrag((moveEvent) => {
      setRightWidth(
        clamp(startWidth - (moveEvent.clientX - startX), MIN_RIGHT, MAX_RIGHT),
      );
    });
  };

  const beginBottomResize = (event: ReactMouseEvent) => {
    event.preventDefault();
    const startY = event.clientY;
    const startHeight = bottomHeight;
    startWindowDrag((moveEvent) => {
      setBottomHeight(
        clamp(
          startHeight - (moveEvent.clientY - startY),
          MIN_BOTTOM,
          MAX_BOTTOM,
        ),
      );
    });
  };

  const handleNewProject = async () => {
    try {
      const selected = await openFileDialog({
        title: "Choose an empty folder for the new project",
        directory: true,
        multiple: false,
      });
      if (typeof selected !== "string" || !selected) {
        notify("Project creation needs a folder selected in the desktop app.");
        return;
      }
      const baseName = selected.split(/[\\/]/).filter(Boolean).pop() ?? "Untitled Project";
      let name = baseName;
      if (typeof window !== "undefined" && typeof window.prompt === "function") {
        const prompted = window.prompt("Project name", baseName);
        if (prompted === null) return;
        if (prompted.trim()) name = prompted.trim();
      }
      const created = await createProject(selected, name);
      loadProject(created);
      notify(`Created project “${created.name}”`);
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error), true);
    }
  };

  const handleOpenProject = async () => {
    try {
      const selected = await openFileDialog({
        title: "Open a CutCode Studio project folder",
        directory: true,
        multiple: false,
      });
      if (typeof selected !== "string" || !selected) {
        notify("Project opening needs a folder selected in the desktop app.");
        return;
      }
      const opened = await openProject(selected);
      loadProject(opened);
      notify(`Opened project “${opened.name}”`);
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error), true);
    }
  };

  const handleSaveProject = async () => {
    const active = useEditorStore.getState().manifest;
    if (!active) return;
    setSaving(true);
    try {
      const path = await saveProject(active);
      if (path === "browser-preview-noop") {
        notify("Saved in browser preview (no disk write)");
      } else {
        notify(`Saved ${active.name}`);
      }
      if (isDemoManifest(active)) {
        notify("Demo project is in-memory — use New/Open to persist to disk");
      }
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error), true);
    } finally {
      setSaving(false);
    }
  };

  const activeProviderName = useMemo(() => {
    if (!providerId) return "Shell";
    return (
      WORKBENCH_PROVIDERS.find((provider) => provider.id === providerId)
        ?.displayName ?? providerId
    );
  }, [providerId]);

  return (
    <div
      data-testid="studio-shell"
      className="flex h-screen w-screen flex-col overflow-hidden"
      style={{
        backgroundColor: "var(--bg-canvas)",
        color: "var(--text-primary)",
      }}
    >
      <TopBar
        onOpenTemplates={() => setTemplatesOpen(true)}
        onNewProject={() => void handleNewProject()}
        onOpenProject={() => void handleOpenProject()}
        onSaveProject={() => void handleSaveProject()}
        saving={saving}
        statusMessage={statusMessage ?? (sync.syncError ? null : undefined)}
        errorMessage={errorMessage ?? sync.syncError}
      />

      {/* Upper row: left workbench | center preview | right chat + inspector */}
      <div className="flex min-h-0 flex-1">
        <aside
          aria-label="AI Workbench"
          className="flex min-h-0 min-w-0 shrink-0 flex-col border-r"
          style={{
            width: leftWidth,
            borderColor: "var(--border-subtle)",
            backgroundColor: "var(--bg-panel)",
          }}
        >
          <LeftWorkbenchPanel
            projectRoot={projectRoot}
            motionFiles={motionFiles}
            onMotionFilesChange={(files) => setLocalMotionFiles(files)}
            onSaveMotionFile={(entry) => {
              void refreshMotionFiles();
              notify(`Saved ${entry.relativePath}`);
            }}
            providers={WORKBENCH_PROVIDERS}
            providerId={providerId}
            onProviderChange={setProviderId}
            activeProviderName={activeProviderName}
            className="h-full"
          />
        </aside>

        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize AI workbench"
          title="Drag to resize AI workbench"
          onMouseDown={beginLeftResize}
          className="w-1 shrink-0 cursor-col-resize transition-colors hover:bg-[var(--accent-amber)]"
          style={{ backgroundColor: "var(--border-subtle)" }}
        />

        <main
          aria-label="Center preview"
          className="flex min-h-0 min-w-0 flex-1 flex-col"
        >
          <PreviewPanel
            projectRoot={projectRoot}
            motionSources={motionSources}
            className="h-full"
          />
        </main>

        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize inspector"
          title="Drag to resize chat and inspector"
          onMouseDown={beginRightResize}
          className="w-1 shrink-0 cursor-col-resize transition-colors hover:bg-[var(--accent-amber)]"
          style={{ backgroundColor: "var(--border-subtle)" }}
        />

        <aside
          aria-label="AI Chat and Inspector"
          className="flex min-h-0 min-w-0 shrink-0 flex-col border-l"
          style={{
            width: rightWidth,
            borderColor: "var(--border-subtle)",
          }}
        >
          <RightStudioPanel projectRoot={projectRoot} />
        </aside>
      </div>

      {/* Bottom zone: full-width multi-track timeline */}
      <div
        role="separator"
        aria-orientation="horizontal"
        aria-label="Resize timeline"
        title="Drag to resize timeline"
        onMouseDown={beginBottomResize}
        className="h-1 shrink-0 cursor-row-resize transition-colors hover:bg-[var(--accent-amber)]"
        style={{ backgroundColor: "var(--border-subtle)" }}
      />

      <section
        aria-label="Timeline"
        className="flex min-h-0 shrink-0 flex-col border-t"
        style={{
          height: bottomHeight,
          borderColor: "var(--border-subtle)",
          backgroundColor: "var(--bg-panel)",
        }}
      >
        <TimelinePanel onOpenSpeech={() => setSpeechOpen(true)} />
      </section>

      <TemplateLibraryDrawer
        open={templatesOpen}
        onClose={() => setTemplatesOpen(false)}
        onInserted={(template) => {
          notify(`Inserted “${template.name}” at playhead`);
        }}
      />

      <SpeechModal
        open={speechOpen}
        onClose={() => setSpeechOpen(false)}
        onGenerated={(response) => {
          notify(
            `Added ${response.durationSec.toFixed(1)}s of speech to the Voice track`,
          );
          void refreshMotionFiles();
        }}
      />
    </div>
  );
}

export default AppShell;
