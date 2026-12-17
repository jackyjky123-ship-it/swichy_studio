import {
  FilePlus2,
  Film,
  FolderOpen,
  LayoutTemplate,
  PanelLeft,
  PanelRight,
  Redo2,
  Save,
  Undo2,
} from "lucide-react";
import { isTauriRuntime } from "../../lib/tauriBridge";
import { useEditorStore } from "../../store/useEditorStore";

export interface TopBarProps {
  onOpenTemplates: () => void;
  onNewProject?: () => void;
  onOpenProject?: () => void;
  onSaveProject?: () => void;
  saving?: boolean;
  statusMessage?: string | null;
  errorMessage?: string | null;
  leftOpen?: boolean;
  rightOpen?: boolean;
  onToggleLeft?: () => void;
  onToggleRight?: () => void;
}

const iconButton =
  "inline-flex h-7 items-center gap-1.5 rounded-[var(--radius-sm)] border px-2 text-xs font-medium transition-colors hover:bg-[var(--bg-elevated)] disabled:cursor-not-allowed disabled:opacity-40 focus:outline-none";

export function TopBar({
  onOpenTemplates,
  onNewProject,
  onOpenProject,
  onSaveProject,
  saving = false,
  statusMessage,
  errorMessage,
  leftOpen = true,
  rightOpen = true,
  onToggleLeft,
  onToggleRight,
}: TopBarProps) {
  const manifest = useEditorStore((state) => state.manifest);
  const undo = useEditorStore((state) => state.undo);
  const redo = useEditorStore((state) => state.redo);
  const canUndo = useEditorStore((state) => state.history.past.length > 0);
  const canRedo = useEditorStore((state) => state.history.future.length > 0);

  const projectName = manifest?.name ?? "Untitled Project";
  const desktop = isTauriRuntime();

  return (
    <header
      data-testid="top-bar"
      className="relative flex h-11 shrink-0 items-center justify-between gap-3 border-b px-3"
      style={{
        backgroundColor: "var(--bg-panel)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <div className="flex min-w-0 items-center gap-2">
        <div
          className="flex h-7 w-7 shrink-0 items-center justify-center rounded-[var(--radius-sm)] border"
          style={{
            backgroundColor: "var(--bg-surface)",
            borderColor: "var(--border-subtle)",
            color: "var(--accent-amber)",
          }}
        >
          <Film className="h-4 w-4" />
        </div>
        <span className="shrink-0 text-[13px] font-semibold tracking-tight">
          CutCode Studio
        </span>
        <span
          aria-hidden="true"
          className="h-4 w-px shrink-0"
          style={{ backgroundColor: "var(--border-subtle)" }}
        />
        <span
          data-testid="topbar-project-name"
          className="truncate text-xs font-medium"
          style={{ color: "var(--text-secondary)" }}
        >
          {projectName}
        </span>
        <span
          className="ml-1 inline-flex shrink-0 items-center gap-1.5 rounded-[var(--radius-sm)] px-1.5 py-0.5 text-[11px] font-medium"
          data-testid="runtime-badge"
          style={{
            backgroundColor: "var(--bg-surface)",
            color: "var(--text-secondary)",
          }}
        >
          <span
            aria-hidden="true"
            className="h-1.5 w-1.5 rounded-full"
            style={{
              backgroundColor: desktop
                ? "var(--track-acut)"
                : "var(--text-muted)",
            }}
          />
          {desktop ? "Desktop" : "Browser preview"}
        </span>
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          aria-label="New project"
          title="Create a new project on disk"
          onClick={onNewProject}
          disabled={!onNewProject}
          className={iconButton}
          style={{
            borderColor: "var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
        >
          <FilePlus2 className="h-3.5 w-3.5" />
          <span className="hidden md:inline">New</span>
        </button>
        <button
          type="button"
          aria-label="Open project"
          title="Open a project folder"
          onClick={onOpenProject}
          disabled={!onOpenProject}
          className={iconButton}
          style={{
            borderColor: "var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
        >
          <FolderOpen className="h-3.5 w-3.5" />
          <span className="hidden md:inline">Open</span>
        </button>
        <button
          type="button"
          aria-label="Save project"
          title="Save project.json"
          onClick={onSaveProject}
          disabled={!onSaveProject || saving}
          className={iconButton}
          style={{
            borderColor: "var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
        >
          <Save className="h-3.5 w-3.5" />
          <span className="hidden md:inline">{saving ? "Saving…" : "Save"}</span>
        </button>

        <div
          aria-hidden="true"
          className="mx-0.5 h-4 w-px"
          style={{ backgroundColor: "var(--border-subtle)" }}
        />

        <button
          type="button"
          aria-label="Undo"
          title="Undo (Ctrl+Z)"
          onClick={() => undo()}
          disabled={!canUndo}
          className={`${iconButton} w-7 justify-center px-0`}
          style={{
            borderColor: "var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
        >
          <Undo2 className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          aria-label="Redo"
          title="Redo (Ctrl+Shift+Z)"
          onClick={() => redo()}
          disabled={!canRedo}
          className={`${iconButton} w-7 justify-center px-0`}
          style={{
            borderColor: "var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
        >
          <Redo2 className="h-3.5 w-3.5" />
        </button>

        {(onToggleLeft || onToggleRight) ? (
          <>
            <div
              aria-hidden="true"
              className="mx-0.5 h-4 w-px"
              style={{ backgroundColor: "var(--border-subtle)" }}
            />
            {onToggleLeft ? (
              <button
                type="button"
                aria-label="Toggle assistant panel"
                aria-pressed={leftOpen}
                title={leftOpen ? "Hide assistant panel" : "Show assistant panel"}
                onClick={onToggleLeft}
                className={`${iconButton} w-7 justify-center px-0`}
                style={{
                  borderColor: leftOpen
                    ? "var(--border-strong)"
                    : "var(--border-subtle)",
                  backgroundColor: leftOpen
                    ? "var(--bg-surface)"
                    : "transparent",
                  color: leftOpen
                    ? "var(--accent-amber)"
                    : "var(--text-muted)",
                }}
              >
                <PanelLeft className="h-3.5 w-3.5" />
              </button>
            ) : null}
            {onToggleRight ? (
              <button
                type="button"
                aria-label="Toggle inspector panel"
                aria-pressed={rightOpen}
                title={
                  rightOpen ? "Hide inspector panel" : "Show inspector panel"
                }
                onClick={onToggleRight}
                className={`${iconButton} w-7 justify-center px-0`}
                style={{
                  borderColor: rightOpen
                    ? "var(--border-strong)"
                    : "var(--border-subtle)",
                  backgroundColor: rightOpen
                    ? "var(--bg-surface)"
                    : "transparent",
                  color: rightOpen
                    ? "var(--accent-amber)"
                    : "var(--text-muted)",
                }}
              >
                <PanelRight className="h-3.5 w-3.5" />
              </button>
            ) : null}
          </>
        ) : null}

        <div
          aria-hidden="true"
          className="mx-0.5 h-4 w-px"
          style={{ backgroundColor: "var(--border-subtle)" }}
        />

        <button
          type="button"
          aria-label="Template Library"
          title="Open the reusable motion-graphics template library"
          onClick={onOpenTemplates}
          className={iconButton}
          style={{
            borderColor: "var(--border-strong)",
            backgroundColor: "var(--bg-surface)",
            color: "var(--accent-amber)",
          }}
        >
          <LayoutTemplate className="h-3.5 w-3.5" />
          <span>Templates</span>
        </button>
      </div>

      {(statusMessage || errorMessage) && (
        <div
          role="status"
          data-testid="topbar-status"
          className="pointer-events-none absolute left-1/2 top-11 z-30 -translate-x-1/2 rounded-[var(--radius-md)] border px-2.5 py-1 text-[11px] shadow-lg"
          style={{
            backgroundColor: "var(--bg-surface)",
            borderColor: errorMessage
              ? "var(--accent-danger)"
              : "var(--border-subtle)",
            color: errorMessage
              ? "var(--accent-danger)"
              : "var(--text-secondary)",
          }}
        >
          {errorMessage || statusMessage}
        </div>
      )}
    </header>
  );
}
