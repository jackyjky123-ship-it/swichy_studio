import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { AiChatPane } from "../chat/AiChatPane";
import { LeftWorkbenchPanel } from "../terminal/LeftWorkbenchPanel";
import { PreviewPanel } from "../preview/PreviewPanel";
import { ExportModal } from "../preview/ExportModal";
import { TransportBar } from "../preview/TransportBar";
import { RightStudioPanel } from "../chat/RightStudioPanel";
import { TimelinePanel } from "../timeline/TimelinePanel";
import { SpeechModal } from "../tts/SpeechModal";
import { TemplateLibraryDrawer } from "../templates/TemplateLibraryDrawer";
import type { TerminalProviderOption } from "../terminal/LiveTerminal";
import type { TransformFocusRequest } from "../properties/PropertiesInspector";
import { PanelResizer } from "./PanelResizer";
import { StatusBar } from "./StatusBar";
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

const LAYOUT_STORAGE_KEY = "cutcode.layout.v1";

const DEFAULT_LEFT = 340;
const MIN_LEFT = 280;
const MAX_LEFT = 560;

const DEFAULT_RIGHT = 300;
const MIN_RIGHT = 260;
const MAX_RIGHT = 480;

const DEFAULT_BOTTOM = 320;
const MIN_BOTTOM = 200;
const MAX_BOTTOM = 600;

interface SavedLayout {
  leftWidth: number;
  rightWidth: number;
  bottomHeight: number;
  leftOpen: boolean;
  rightOpen: boolean;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function readInitialLayout(): SavedLayout {
  const defaultRightOpen =
    typeof window !== "undefined" && typeof window.innerWidth === "number"
      ? window.innerWidth >= 1024
      : true;
  const fallback: SavedLayout = {
    leftWidth: DEFAULT_LEFT,
    rightWidth: DEFAULT_RIGHT,
    bottomHeight: DEFAULT_BOTTOM,
    leftOpen: true,
    rightOpen: defaultRightOpen,
  };
  try {
    if (typeof window === "undefined" || !window.localStorage) return fallback;
    const raw = window.localStorage.getItem(LAYOUT_STORAGE_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<SavedLayout>;
    if (!parsed || typeof parsed !== "object") return fallback;
    return {
      leftWidth:
        typeof parsed.leftWidth === "number" && Number.isFinite(parsed.leftWidth)
          ? clamp(parsed.leftWidth, MIN_LEFT, MAX_LEFT)
          : fallback.leftWidth,
      rightWidth:
        typeof parsed.rightWidth === "number" && Number.isFinite(parsed.rightWidth)
          ? clamp(parsed.rightWidth, MIN_RIGHT, MAX_RIGHT)
          : fallback.rightWidth,
      bottomHeight:
        typeof parsed.bottomHeight === "number" && Number.isFinite(parsed.bottomHeight)
          ? clamp(parsed.bottomHeight, MIN_BOTTOM, MAX_BOTTOM)
          : fallback.bottomHeight,
      leftOpen:
        typeof parsed.leftOpen === "boolean" ? parsed.leftOpen : fallback.leftOpen,
      rightOpen:
        typeof parsed.rightOpen === "boolean" ? parsed.rightOpen : fallback.rightOpen,
    };
  } catch {
    return fallback;
  }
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
  const [exportOpen, setExportOpen] = useState(false);
  const [focusRequest, setFocusRequest] =
    useState<TransformFocusRequest | null>(null);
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

  // Resizable & collapsible panel dimensions persisted to localStorage.
  const [initialLayout] = useState<SavedLayout>(() => readInitialLayout());
  const [leftWidth, setLeftWidth] = useState(initialLayout.leftWidth);
  const [rightWidth, setRightWidth] = useState(initialLayout.rightWidth);
  const [bottomHeight, setBottomHeight] = useState(initialLayout.bottomHeight);
  const [leftOpen, setLeftOpen] = useState(initialLayout.leftOpen);
  const [rightOpen, setRightOpen] = useState(initialLayout.rightOpen);

  useEffect(() => {
    try {
      if (typeof window === "undefined" || !window.localStorage) return;
      const payload: SavedLayout = {
        leftWidth,
        rightWidth,
        bottomHeight,
        leftOpen,
        rightOpen,
      };
      window.localStorage.setItem(LAYOUT_STORAGE_KEY, JSON.stringify(payload));
    } catch {
      // Best-effort persistence.
    }
  }, [leftWidth, rightWidth, bottomHeight, leftOpen, rightOpen]);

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
        onOpenExport={() => setExportOpen(true)}
        onOpenSpeech={() => setSpeechOpen(true)}
        onNewProject={() => void handleNewProject()}
        onOpenProject={() => void handleOpenProject()}
        onSaveProject={() => void handleSaveProject()}
        saving={saving}
        statusMessage={statusMessage ?? (sync.syncError ? null : undefined)}
        errorMessage={errorMessage ?? sync.syncError}
        leftOpen={leftOpen}
        rightOpen={rightOpen}
        onToggleLeft={() => setLeftOpen((prev) => !prev)}
        onToggleRight={() => setRightOpen((prev) => !prev)}
      />

      {/* Floating editor areas in a guttered canvas */}
      <div className="flex min-h-0 flex-1 flex-col p-1">
      {/* Upper row: left assistant/workbench | center preview | right inspector */}
      <div className="flex min-h-0 flex-1">
        {leftOpen ? (
          <>
            <aside
              aria-label="AI Workbench"
              className="flex min-h-0 min-w-0 shrink-0 flex-col overflow-hidden rounded-[8px] border"
              style={{
                width: leftWidth,
                backgroundColor: "var(--bg-panel)",
                borderColor: "var(--border-subtle)",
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
                assistant={
                  <AiChatPane
                    projectRoot={projectRoot ?? undefined}
                    providerId={providerId ?? undefined}
                    onProviderChange={(nextProviderId) =>
                      setProviderId(nextProviderId)
                    }
                  />
                }
                defaultTab="assistant"
                className="h-full"
              />
            </aside>

            <PanelResizer
              orientation="vertical"
              label="Resize assistant panel"
              value={leftWidth}
              min={MIN_LEFT}
              max={MAX_LEFT}
              defaultValue={DEFAULT_LEFT}
              onChange={setLeftWidth}
            />
          </>
        ) : null}

        <main
          aria-label="Center preview"
          className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-[8px] border"
          style={{
            backgroundColor: "var(--bg-panel)",
            borderColor: "var(--border-subtle)",
          }}
        >
          <PreviewPanel
            projectRoot={projectRoot}
            motionSources={motionSources}
            hideTransport
            onOpenExport={() => setExportOpen(true)}
            onFocusTransformField={(field) =>
              setFocusRequest((previous) => ({
                field,
                nonce: (previous?.nonce ?? 0) + 1,
              }))
            }
            className="h-full"
          />
        </main>

        {rightOpen ? (
          <>
            <PanelResizer
              orientation="vertical"
              label="Resize inspector"
              value={rightWidth}
              min={MIN_RIGHT}
              max={MAX_RIGHT}
              defaultValue={DEFAULT_RIGHT}
              invert
              onChange={setRightWidth}
            />

            <aside
              aria-label="Inspector"
              className="flex min-h-0 min-w-0 shrink-0 flex-col overflow-hidden rounded-[8px] border"
              style={{
                width: rightWidth,
                backgroundColor: "var(--bg-panel)",
                borderColor: "var(--border-subtle)",
              }}
            >
              <RightStudioPanel focusRequest={focusRequest} />
            </aside>
          </>
        ) : null}
      </div>

      {/* Bottom zone: full-width multi-track timeline */}
      <PanelResizer
        orientation="horizontal"
        label="Resize timeline"
        value={bottomHeight}
        min={MIN_BOTTOM}
        max={MAX_BOTTOM}
        defaultValue={DEFAULT_BOTTOM}
        invert
        onChange={setBottomHeight}
      />

      <section
        aria-label="Timeline"
        className="flex min-h-0 shrink-0 flex-col overflow-hidden rounded-[8px] border"
        style={{
          height: bottomHeight,
          backgroundColor: "var(--bg-panel)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <TimelinePanel
          onOpenSpeech={() => setSpeechOpen(true)}
          onOpenTemplates={() => setTemplatesOpen(true)}
          footer={<TransportBar variant="sequencer" />}
        />
      </section>
      </div>

      <StatusBar />

      <TemplateLibraryDrawer
        open={templatesOpen}
        onClose={() => setTemplatesOpen(false)}
        onInserted={(template) => {
          notify(`Inserted “${template.name}” at playhead`);
        }}
      />

      <ExportModal
        open={exportOpen}
        onClose={() => setExportOpen(false)}
        projectRoot={projectRoot}
        motionSources={motionSources}
        onExported={(outputPath) => notify(`Exported ${outputPath}`)}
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
