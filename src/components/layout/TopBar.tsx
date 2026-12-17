import { useEffect, useMemo, useRef, useState } from "react";
import {
  Download,
  Redo2,
  Scissors,
  Undo2,
  X,
} from "lucide-react";
import { isTauriRuntime } from "../../lib/tauriBridge";
import { useEditorStore } from "../../store/useEditorStore";
import { MenuDropdown, type MenuDropdownItem } from "./MenuDropdown";

export interface TopBarProps {
  onOpenTemplates: () => void;
  onOpenExport?: () => void;
  onOpenSpeech?: () => void;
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

const SHORTCUTS: ReadonlyArray<{ keys: string; description: string }> = [
  { keys: "Space", description: "Play / pause" },
  { keys: "V", description: "Select / move tool" },
  { keys: "C", description: "Split tool" },
  { keys: "N", description: "Toggle snap" },
  { keys: "K", description: "Toggle keyframes" },
  { keys: "Delete", description: "Delete selection" },
  { keys: "Ctrl+Z", description: "Undo" },
  { keys: "Ctrl+Shift+Z", description: "Redo" },
  { keys: "Ctrl+X", description: "Cut selection" },
  { keys: "Ctrl+V", description: "Paste at playhead" },
  { keys: "- / +", description: "Timeline zoom out / in" },
  { keys: "Shift+Z", description: "Fit timeline" },
  { keys: "← / →", description: "Step one frame" },
  { keys: "Home / End", description: "Jump to start / end" },
];

const iconButtonClass =
  "inline-flex h-7 w-7 items-center justify-center rounded-[4px] border transition-colors disabled:cursor-not-allowed disabled:opacity-40 focus:outline-none";

export function TopBar({
  onOpenTemplates,
  onOpenExport,
  onOpenSpeech,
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
  const cutSelected = useEditorStore((state) => state.cutSelected);
  const pasteClipboard = useEditorStore((state) => state.pasteClipboard);
  const deleteSelected = useEditorStore((state) => state.deleteSelected);
  const canUndo = useEditorStore((state) => state.history.past.length > 0);
  const canRedo = useEditorStore((state) => state.history.future.length > 0);

  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const shortcutsRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!shortcutsOpen) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setShortcutsOpen(false);
      }
    };
    const handleMouseDown = (event: MouseEvent) => {
      if (
        shortcutsRef.current &&
        event.target instanceof Node &&
        !shortcutsRef.current.contains(event.target)
      ) {
        setShortcutsOpen(false);
      }
    };
    document.addEventListener("keydown", handleKeyDown);
    document.addEventListener("mousedown", handleMouseDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
      document.removeEventListener("mousedown", handleMouseDown);
    };
  }, [shortcutsOpen]);

  const projectName = manifest?.name ?? "Untitled Project";
  const desktop = isTauriRuntime();

  const menus = useMemo<ReadonlyArray<{ label: string; items: MenuDropdownItem[] }>>(
    () => [
      {
        label: "File",
        items: [
          {
            kind: "action",
            label: "New Project",
            ariaLabel: "New project",
            shortcut: "Ctrl+N",
            disabled: !onNewProject,
            onSelect: () => onNewProject?.(),
          },
          {
            kind: "action",
            label: "Open Project",
            ariaLabel: "Open project",
            shortcut: "Ctrl+O",
            disabled: !onOpenProject,
            onSelect: () => onOpenProject?.(),
          },
          {
            kind: "action",
            label: "Save Project",
            ariaLabel: "Save project",
            shortcut: "Ctrl+S",
            disabled: !onSaveProject || saving,
            onSelect: () => onSaveProject?.(),
          },
          { kind: "separator" },
          {
            kind: "action",
            label: "Export Video",
            ariaLabel: "Export Video",
            shortcut: "Ctrl+E",
            disabled: !onOpenExport,
            onSelect: () => onOpenExport?.(),
          },
        ],
      },
      {
        label: "Edit",
        items: [
          {
            kind: "action",
            label: "Undo",
            shortcut: "Ctrl+Z",
            disabled: !canUndo,
            onSelect: () => undo(),
          },
          {
            kind: "action",
            label: "Redo",
            shortcut: "Ctrl+Shift+Z",
            disabled: !canRedo,
            onSelect: () => redo(),
          },
          { kind: "separator" },
          {
            kind: "action",
            label: "Cut",
            shortcut: "Ctrl+X",
            onSelect: () => cutSelected(),
          },
          {
            kind: "action",
            label: "Paste",
            shortcut: "Ctrl+V",
            onSelect: () => pasteClipboard(),
          },
          {
            kind: "action",
            label: "Delete Selected",
            shortcut: "Del",
            onSelect: () => deleteSelected(),
          },
        ],
      },
      {
        label: "Render",
        items: [
          {
            kind: "action",
            label: "Export MP4",
            ariaLabel: "Export MP4",
            disabled: !onOpenExport,
            onSelect: () => onOpenExport?.(),
          },
          {
            kind: "action",
            label: "Generate Speech (TTS)",
            ariaLabel: "Generate Speech (TTS)",
            disabled: !onOpenSpeech,
            onSelect: () => onOpenSpeech?.(),
          },
        ],
      },
      {
        label: "Window",
        items: [
          {
            kind: "action",
            label: "Assistant Workbench",
            ariaLabel: "Toggle assistant panel",
            checked: leftOpen,
            disabled: !onToggleLeft,
            onSelect: () => onToggleLeft?.(),
          },
          {
            kind: "action",
            label: "Properties Inspector",
            ariaLabel: "Toggle inspector panel",
            checked: rightOpen,
            disabled: !onToggleRight,
            onSelect: () => onToggleRight?.(),
          },
          { kind: "separator" },
          {
            kind: "action",
            label: "Template Library",
            ariaLabel: "Template Library",
            disabled: !onOpenTemplates,
            onSelect: () => onOpenTemplates(),
          },
        ],
      },
      {
        label: "Help",
        items: [
          {
            kind: "action",
            label: "Keyboard Shortcuts",
            onSelect: () => setShortcutsOpen((value) => !value),
          },
        ],
      },
    ],
    [
      canRedo,
      canUndo,
      cutSelected,
      deleteSelected,
      leftOpen,
      onNewProject,
      onOpenExport,
      onOpenProject,
      onOpenSpeech,
      onOpenTemplates,
      onSaveProject,
      onToggleLeft,
      onToggleRight,
      pasteClipboard,
      redo,
      rightOpen,
      saving,
      undo,
    ]
  );

  return (
    <header
      data-testid="top-bar"
      className="relative flex h-9 shrink-0 items-center justify-between gap-3 border-b px-2"
      style={{
        backgroundColor: "var(--bg-panel)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <div className="flex min-w-0 items-center gap-1">
        <div
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-[4px]"
          style={{
            backgroundColor: "var(--accent-amber)",
            color: "var(--bg-canvas)",
          }}
        >
          <Scissors className="h-3.5 w-3.5" aria-hidden="true" />
        </div>
        <span className="mr-1 shrink-0 text-xs font-semibold tracking-tight">
          CutCode Studio
        </span>

        <nav aria-label="Window menus" className="flex items-center gap-0.5">
          {menus.map((menu) => (
            <MenuDropdown key={menu.label} label={menu.label} items={menu.items} />
          ))}
        </nav>

        <span
          className="hidden h-1.5 w-1.5 shrink-0 rounded-full sm:inline-block"
          title={desktop ? "Desktop runtime" : "Browser preview"}
          data-testid="runtime-badge"
          style={{
            backgroundColor: desktop ? "var(--track-acut)" : "var(--text-muted)",
          }}
        />
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        <span
          data-testid="topbar-project-name"
          className="hidden max-w-[180px] truncate text-[11px] font-medium md:inline"
          style={{ color: "var(--text-muted)" }}
        >
          {projectName}
        </span>

        <span
          aria-hidden="true"
          className="mx-0.5 hidden h-4 w-px md:inline-block"
          style={{ backgroundColor: "var(--border-subtle)" }}
        />

        <button
          type="button"
          aria-label="Undo"
          title="Undo (Ctrl+Z)"
          onClick={() => undo()}
          disabled={!canUndo}
          className={iconButtonClass}
          style={{
            backgroundColor: "transparent",
            borderColor: "transparent",
            color: "var(--text-secondary)",
          }}
        >
          <Undo2 className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          aria-label="Redo"
          title="Redo (Ctrl+Shift+Z)"
          onClick={() => redo()}
          disabled={!canRedo}
          className={iconButtonClass}
          style={{
            backgroundColor: "transparent",
            borderColor: "transparent",
            color: "var(--text-secondary)",
          }}
        >
          <Redo2 className="h-3.5 w-3.5" aria-hidden="true" />
        </button>

        <button
          type="button"
          onClick={() => onOpenExport?.()}
          disabled={!onOpenExport}
          className="ml-1 inline-flex h-7 items-center gap-1.5 rounded-[4px] px-2.5 text-xs font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-50 focus:outline-none"
          style={{
            backgroundColor: "var(--accent-amber)",
            color: "var(--bg-canvas)",
          }}
          onMouseEnter={(event) => {
            if (onOpenExport) {
              event.currentTarget.style.backgroundColor =
                "var(--accent-amber-hover)";
            }
          }}
          onMouseLeave={(event) => {
            event.currentTarget.style.backgroundColor = "var(--accent-amber)";
          }}
          title="Export MP4 video"
        >
          <Download className="h-3.5 w-3.5" aria-hidden="true" />
          Export
        </button>
      </div>

      {shortcutsOpen ? (
        <div
          ref={shortcutsRef}
          role="dialog"
          aria-label="Keyboard shortcuts"
          className="absolute left-1/2 top-full z-50 mt-1 w-[320px] -translate-x-1/2 rounded-[6px] border p-3 shadow-2xl"
          style={{
            backgroundColor: "var(--bg-panel)",
            borderColor: "var(--border-strong)",
          }}
        >
          <div className="mb-2 flex items-center justify-between gap-2">
            <h2 className="text-xs font-semibold">Keyboard Shortcuts</h2>
            <button
              type="button"
              onClick={() => setShortcutsOpen(false)}
              aria-label="Close shortcuts"
              className="flex h-5 w-5 items-center justify-center rounded-[3px] hover:bg-[var(--bg-elevated)]"
              style={{ color: "var(--text-muted)" }}
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>
          <div className="grid grid-cols-[110px_1fr] gap-x-2 gap-y-1.5">
            {SHORTCUTS.map((shortcut) => (
              <div key={shortcut.keys} className="contents">
                <kbd
                  className="w-fit rounded-[3px] border px-1.5 py-0.5 font-mono text-[10px] leading-none"
                  style={{
                    backgroundColor: "var(--bg-surface)",
                    borderColor: "var(--border-subtle)",
                    color: "var(--text-primary)",
                  }}
                >
                  {shortcut.keys}
                </kbd>
                <span
                  className="text-[11px] leading-4"
                  style={{ color: "var(--text-secondary)" }}
                >
                  {shortcut.description}
                </span>
              </div>
            ))}
          </div>
        </div>
      ) : null}

      {(statusMessage || errorMessage) && (
        <div
          role="status"
          data-testid="topbar-status"
          className="pointer-events-none absolute left-1/2 top-full z-40 mt-1 -translate-x-1/2 rounded-[var(--radius-md)] border px-2.5 py-1 text-[11px] shadow-lg"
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

export default TopBar;
