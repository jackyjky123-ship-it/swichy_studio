import {
  AudioLines,
  Film,
  LayoutTemplate,
  Magnet,
} from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";
import {
  MenuDropdown,
  type MenuDropdownItem,
} from "../layout/MenuDropdown";

export interface TimelineToolbarProps {
  onOpenSpeech?: () => void;
  onOpenTemplates?: () => void;
  viewportWidth?: number;
  className?: string;
}

export function TimelineToolbar({
  onOpenSpeech,
  onOpenTemplates,
  viewportWidth = 1000,
  className,
}: TimelineToolbarProps) {
  const toolMode = useEditorStore((s) => s.toolMode);
  const setToolMode = useEditorStore((s) => s.setToolMode);
  const magnetEnabled = useEditorStore((s) => s.magnetEnabled);
  const toggleMagnet = useEditorStore((s) => s.toggleMagnet);
  const showKeyframes = useEditorStore((s) => s.showKeyframes);
  const toggleKeyframes = useEditorStore((s) => s.toggleKeyframes);
  const zoomIn = useEditorStore((s) => s.zoomIn);
  const zoomOut = useEditorStore((s) => s.zoomOut);
  const zoomFit = useEditorStore((s) => s.zoomFit);
  const clearSelection = useEditorStore((s) => s.clearSelection);
  const cutSelected = useEditorStore((s) => s.cutSelected);
  const pasteClipboard = useEditorStore((s) => s.pasteClipboard);
  const deleteSelected = useEditorStore((s) => s.deleteSelected);

  const viewItems: MenuDropdownItem[] = [
    {
      kind: "action",
      label: "Zoom In",
      shortcut: "+",
      onSelect: () => zoomIn(),
    },
    {
      kind: "action",
      label: "Zoom Out",
      shortcut: "-",
      onSelect: () => zoomOut(),
    },
    {
      kind: "action",
      label: "Fit Timeline",
      shortcut: "Shift+Z",
      onSelect: () => zoomFit(viewportWidth),
    },
    { kind: "separator" },
    {
      kind: "action",
      label: "Show Keyframes",
      shortcut: "K",
      checked: showKeyframes,
      onSelect: () => toggleKeyframes(),
    },
  ];

  const selectItems: MenuDropdownItem[] = [
    {
      kind: "action",
      label: "Clear Selection",
      onSelect: () => clearSelection(),
    },
    {
      kind: "action",
      label: "Delete Selected",
      shortcut: "Del",
      onSelect: () => deleteSelected(),
    },
  ];

  const addItems: MenuDropdownItem[] = [
    {
      kind: "action",
      label: "Generate Speech (TTS)…",
      ariaLabel: "Generate Speech (TTS)",
      disabled: !onOpenSpeech,
      onSelect: () => onOpenSpeech?.(),
    },
    {
      kind: "action",
      label: "Insert Template…",
      ariaLabel: "Insert Template",
      disabled: !onOpenTemplates,
      onSelect: () => onOpenTemplates?.(),
    },
  ];

  const stripItems: MenuDropdownItem[] = [
    {
      kind: "action",
      label: "Move Tool",
      shortcut: "V",
      checked: toolMode === "select",
      onSelect: () => setToolMode("select"),
    },
    {
      kind: "action",
      label: "Split Tool",
      shortcut: "C",
      checked: toolMode === "split",
      onSelect: () => setToolMode("split"),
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
      label: "Delete",
      shortcut: "Del",
      onSelect: () => deleteSelected(),
    },
  ];

  return (
    <div
      role="toolbar"
      aria-label="Timeline toolbar"
      data-testid="timeline-toolbar"
      className={`flex shrink-0 flex-nowrap items-center gap-1 overflow-x-auto border-b px-2 ${
        className ?? ""
      }`}
      style={{
        height: "var(--panel-header-h)",
        backgroundColor: "var(--bg-surface)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <span
        className="inline-flex h-6 shrink-0 items-center gap-1.5 rounded-[4px] px-1 text-xs font-semibold"
        style={{ color: "var(--text-primary)" }}
      >
        <Film
          className="h-3.5 w-3.5"
          aria-hidden="true"
          style={{ color: "var(--accent-blue)" }}
        />
        Sequencer
      </span>

      <nav aria-label="Sequencer menus" className="flex items-center gap-0.5">
        <MenuDropdown label="View" items={viewItems} />
        <MenuDropdown label="Select" items={selectItems} />
        <MenuDropdown label="Add" items={addItems} />
        <MenuDropdown label="Strip" items={stripItems} />
      </nav>

      <div className="ml-auto flex shrink-0 items-center gap-1.5 pl-2">
        <button
          type="button"
          aria-label="Templates"
          title="Templates"
          onClick={() => onOpenTemplates?.()}
          className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-[4px] text-[var(--text-secondary)] transition-colors hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)] focus:outline-none"
        >
          <LayoutTemplate size={13} aria-hidden="true" />
        </button>

        <button
          type="button"
          aria-label="Speech"
          title="Speech (TTS)"
          data-testid="toolbar-speech"
          onClick={() => onOpenSpeech?.()}
          className="inline-flex h-6 shrink-0 items-center gap-1 rounded-[4px] border px-2 text-[11px] font-medium transition-colors hover:bg-[var(--bg-elevated)] focus:outline-none"
          style={{
            color: "var(--track-voice)",
            borderColor:
              "color-mix(in srgb, var(--track-voice) 55%, var(--border-subtle))",
            backgroundColor:
              "color-mix(in srgb, var(--track-voice) 14%, transparent)",
          }}
        >
          <AudioLines size={13} aria-hidden="true" />
          Speech
        </button>

        <button
          type="button"
          aria-label="Magnet"
          title="Snap (N)"
          aria-pressed={magnetEnabled}
          onClick={() => toggleMagnet()}
          className={[
            "inline-flex h-6 shrink-0 items-center gap-1 rounded-[4px] px-2 text-[11px] font-medium transition-colors focus:outline-none",
            magnetEnabled
              ? "bg-[var(--accent-blue)] text-white"
              : "bg-[var(--bg-elevated)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]",
          ].join(" ")}
        >
          <Magnet size={13} aria-hidden="true" />
          Snap
        </button>

        <div
          className="flex h-6 shrink-0 items-center overflow-hidden rounded-[4px] border"
          style={{
            borderColor: "var(--border-subtle)",
            backgroundColor: "var(--bg-panel)",
          }}
        >
          <button
            type="button"
            aria-label="Zoom Out"
            title="Zoom Out (-)"
            onClick={() => zoomOut()}
            className="flex h-full w-6 items-center justify-center text-xs font-medium text-[var(--text-secondary)] transition-colors hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)] focus:outline-none"
          >
            −
          </button>
          <button
            type="button"
            aria-label="Zoom In"
            title="Zoom In (+)"
            onClick={() => zoomIn()}
            className="flex h-full w-6 items-center justify-center border-l text-xs font-medium text-[var(--text-secondary)] transition-colors hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)] focus:outline-none"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            +
          </button>
        </div>
      </div>
    </div>
  );
}

export default TimelineToolbar;
