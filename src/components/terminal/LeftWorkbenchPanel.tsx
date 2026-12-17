import { useCallback, useState, type ReactNode } from "react";
import { FileCode2, Sparkles, Terminal as TerminalIcon } from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";
import type { AiProviderId } from "../../types/agent";
import type { MotionFileEntry } from "../../types/project";
import {
  LiveTerminal,
  type TerminalProviderOption,
} from "./LiveTerminal";
import {
  MotionCodeViewer,
  type MotionCompileStatus,
} from "./MotionCodeViewer";

export type WorkbenchTab = "assistant" | "terminal" | "motion";

export interface LeftWorkbenchPanelProps {
  /** Optional assistant panel rendered as the first tab. */
  assistant?: ReactNode;
  /** Project directory. Falls back to `useEditorStore` when omitted. */
  projectRoot?: string;
  /** Controlled motion file list; when omitted MotionCodeViewer loads from disk. */
  motionFiles?: MotionFileEntry[];
  onMotionFilesChange?: (files: MotionFileEntry[]) => void;
  onSaveMotionFile?: (entry: MotionFileEntry) => void;
  /** Optional active provider label shown in the panel header. */
  activeProviderName?: string;
  /** Selected provider id for the PTY terminal (`null` = plain shell). */
  providerId?: AiProviderId | null;
  providers?: readonly TerminalProviderOption[];
  onProviderChange?: (providerId: AiProviderId | null) => void;
  /** External AI activity flag; combined with the live PTY running state. */
  aiActive?: boolean;
  /** Initial tab, defaults to "terminal" (or "assistant" when provided). */
  defaultTab?: WorkbenchTab;
  className?: string;
}

export function LeftWorkbenchPanel({
  assistant,
  projectRoot,
  motionFiles,
  onMotionFilesChange,
  onSaveMotionFile,
  activeProviderName,
  providerId,
  providers,
  onProviderChange,
  aiActive = false,
  defaultTab = "terminal",
  className = "",
}: LeftWorkbenchPanelProps) {
  const storeProjectRoot = useEditorStore((state) => state.projectRoot);
  const resolvedProjectRoot =
    projectRoot !== undefined ? projectRoot : (storeProjectRoot ?? "");
  const hasAssistant = assistant !== undefined && assistant !== null;
  const resolvedDefaultTab: WorkbenchTab =
    defaultTab === "assistant" && !hasAssistant ? "terminal" : defaultTab;
  const [activeTab, setActiveTab] = useState<WorkbenchTab>(resolvedDefaultTab);
  const [uncontrolledFiles, setUncontrolledFiles] = useState<MotionFileEntry[]>(
    () => motionFiles ?? [],
  );
  const [terminalRunning, setTerminalRunning] = useState(false);
  const [compileStatus, setCompileStatus] =
    useState<MotionCompileStatus | null>(null);

  const files = motionFiles ?? uncontrolledFiles;
  const isControlled = motionFiles !== undefined;

  const handleFilesChange = useCallback(
    (next: MotionFileEntry[]) => {
      if (!isControlled) setUncontrolledFiles(next);
      onMotionFilesChange?.(next);
    },
    [isControlled, onMotionFilesChange],
  );

  const handleRunningChange = useCallback((running: boolean) => {
    setTerminalRunning(running);
  }, []);

  const isLive = aiActive || terminalRunning;
  const compileOk = compileStatus?.ok === true;

  return (
    <aside
      className={`flex h-full min-h-0 min-w-0 flex-col overflow-hidden ${className}`}
      data-testid="left-workbench-panel"
      style={{
        backgroundColor: "var(--bg-panel)",
      }}
    >
      <div
        role="tablist"
        aria-label="Left workbench"
        className="flex shrink-0 items-stretch border-b"
        style={{
          height: "var(--panel-header-h)",
          borderColor: "var(--border-subtle)",
          backgroundColor: "var(--bg-surface)",
        }}
      >
        {hasAssistant ? (
          <button
            type="button"
            role="tab"
            id="workbench-tab-assistant"
            aria-label="Assistant"
            aria-selected={activeTab === "assistant"}
            aria-controls="workbench-panel-assistant"
            onClick={() => setActiveTab("assistant")}
            className="flex min-w-0 flex-1 items-center justify-center gap-1.5 border-b-2 px-2 text-xs font-semibold transition-colors"
            style={{
              borderColor:
                activeTab === "assistant"
                  ? "var(--accent-amber)"
                  : "transparent",
              color:
                activeTab === "assistant"
                  ? "var(--text-primary)"
                  : "var(--text-secondary)",
              backgroundColor:
                activeTab === "assistant" ? "var(--bg-panel)" : "transparent",
            }}
          >
            <Sparkles
              className="h-3.5 w-3.5 shrink-0"
              style={{
                color:
                  activeTab === "assistant"
                    ? "var(--accent-amber)"
                    : "var(--text-muted)",
              }}
              aria-hidden="true"
            />
            <span className="truncate">Assistant</span>
          </button>
        ) : null}

        <button
          type="button"
          role="tab"
          id="workbench-tab-terminal"
          aria-label="Live Terminal"
          aria-selected={activeTab === "terminal"}
          aria-controls="workbench-panel-terminal"
          onClick={() => setActiveTab("terminal")}
          className="flex min-w-0 flex-1 items-center justify-center gap-1.5 border-b-2 px-2 text-xs font-semibold transition-colors"
          style={{
            borderColor:
              activeTab === "terminal" ? "var(--accent-amber)" : "transparent",
            color:
              activeTab === "terminal"
                ? "var(--text-primary)"
                : "var(--text-secondary)",
            backgroundColor:
              activeTab === "terminal" ? "var(--bg-panel)" : "transparent",
          }}
        >
          <TerminalIcon
            className="h-3.5 w-3.5 shrink-0"
            style={{
              color:
                activeTab === "terminal"
                  ? "var(--accent-amber)"
                  : "var(--text-muted)",
            }}
            aria-hidden="true"
          />
          <span className="truncate">Terminal</span>
          <span
            data-testid="terminal-live-indicator"
            aria-label={isLive ? "AI terminal active" : "AI terminal idle"}
            title={isLive ? "AI terminal active" : "AI terminal idle"}
            className={`h-1.5 w-1.5 shrink-0 rounded-full ${isLive ? "animate-pulse" : ""}`}
            style={{
              backgroundColor: isLive
                ? "var(--accent-success)"
                : "var(--text-muted)",
            }}
          />
        </button>

        <button
          type="button"
          role="tab"
          id="workbench-tab-motion"
          aria-label="Motion Code"
          aria-selected={activeTab === "motion"}
          aria-controls="workbench-panel-motion"
          onClick={() => setActiveTab("motion")}
          className="flex min-w-0 flex-1 items-center justify-center gap-1.5 border-b-2 px-2 text-xs font-semibold transition-colors"
          style={{
            borderColor:
              activeTab === "motion" ? "var(--accent-amber)" : "transparent",
            color:
              activeTab === "motion"
                ? "var(--text-primary)"
                : "var(--text-secondary)",
            backgroundColor:
              activeTab === "motion" ? "var(--bg-panel)" : "transparent",
          }}
        >
          <FileCode2
            className="h-3.5 w-3.5 shrink-0"
            style={{
              color:
                activeTab === "motion"
                  ? "var(--accent-amber)"
                  : "var(--text-muted)",
            }}
            aria-hidden="true"
          />
          <span className="truncate">Code</span>
          <span
            data-testid="motion-file-count"
            aria-label={`${files.length} motion files`}
            className="shrink-0 rounded-full px-1.5 py-0.5 font-mono text-[11px] leading-none"
            style={{
              backgroundColor: "var(--bg-canvas)",
              color: "var(--text-secondary)",
            }}
          >
            {files.length}
          </span>
          {compileStatus ? (
            <span
              data-testid="motion-tab-compile-badge"
              className="shrink-0 rounded px-1.5 py-0.5 text-[11px] font-semibold leading-none"
              style={{
                color: compileOk
                  ? "var(--accent-success)"
                  : "var(--accent-danger)",
                backgroundColor: "var(--bg-canvas)",
              }}
            >
              {compileOk ? "OK" : "Error"}
            </span>
          ) : null}
        </button>
      </div>

      <div className="relative min-h-0 flex-1">
        {hasAssistant ? (
          <div
            role="tabpanel"
            id="workbench-panel-assistant"
            aria-labelledby="workbench-tab-assistant"
            data-testid="assistant-tabpanel"
            hidden={activeTab !== "assistant"}
            className="absolute inset-0 min-h-0"
            style={{
              display: activeTab === "assistant" ? "flex" : "none",
              flexDirection: "column",
            }}
          >
            {assistant}
          </div>
        ) : null}

        <div
          role="tabpanel"
          id="workbench-panel-terminal"
          aria-labelledby="workbench-tab-terminal"
          data-testid="terminal-tabpanel"
          hidden={activeTab !== "terminal"}
          className="absolute inset-0 min-h-0"
          style={{
            display: activeTab === "terminal" ? "flex" : "none",
            flexDirection: "column",
          }}
        >
          <LiveTerminal
            projectRoot={resolvedProjectRoot}
            providerId={providerId}
            providers={providers}
            onProviderChange={onProviderChange}
            activeProviderName={activeProviderName}
            onRunningChange={handleRunningChange}
            visible={activeTab === "terminal"}
          />
        </div>

        <div
          role="tabpanel"
          id="workbench-panel-motion"
          aria-labelledby="workbench-tab-motion"
          data-testid="motion-tabpanel"
          hidden={activeTab !== "motion"}
          className="absolute inset-0 min-h-0"
          style={{
            display: activeTab === "motion" ? "flex" : "none",
            flexDirection: "column",
          }}
        >
          <MotionCodeViewer
            projectRoot={resolvedProjectRoot}
            motionFiles={motionFiles}
            onMotionFilesChange={handleFilesChange}
            onSaveMotionFile={onSaveMotionFile}
            onCompileStatusChange={setCompileStatus}
          />
        </div>
      </div>
    </aside>
  );
}

export default LeftWorkbenchPanel;
