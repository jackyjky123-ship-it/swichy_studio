import type { ReactNode } from "react";
import {
  AudioLines,
  ClipboardPaste,
  Diamond,
  Magnet,
  Maximize2,
  MousePointer2,
  Scissors,
  Slice,
  Trash2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import {
  MAX_ZOOM,
  MIN_ZOOM,
  useEditorStore,
} from "../../store/useEditorStore";

export interface TimelineToolbarProps {
  onOpenSpeech?: () => void;
  viewportWidth?: number;
  className?: string;
}

interface ToolbarButtonProps {
  label: string;
  shortcut?: string;
  icon: ReactNode;
  active?: boolean;
  pressed?: boolean;
  onClick: () => void;
  className?: string;
  children?: ReactNode;
}

function ToolbarButton({
  label,
  shortcut,
  icon,
  active = false,
  pressed,
  onClick,
  className,
  children,
}: ToolbarButtonProps) {
  const title = shortcut ? `${label} (${shortcut})` : label;
  return (
    <button
      type="button"
      aria-label={label}
      title={title}
      aria-pressed={pressed}
      onClick={onClick}
      className={`inline-flex h-7 shrink-0 items-center justify-center rounded-[var(--radius-sm)] border text-xs font-medium transition-colors hover:bg-[var(--bg-elevated)] focus:outline-none ${
        children ? "gap-1.5 px-2" : "w-7"
      } ${className ?? ""}`}
      style={{
        color: active ? "var(--accent-amber)" : "var(--text-secondary)",
        backgroundColor: active
          ? "color-mix(in srgb, var(--accent-amber) 16%, transparent)"
          : "transparent",
        borderColor: active ? "var(--accent-amber)" : "var(--border-subtle)",
      }}
    >
      {icon}
      {children}
    </button>
  );
}

function Divider() {
  return (
    <div
      aria-hidden="true"
      className="mx-1 h-5 w-px shrink-0"
      style={{ backgroundColor: "var(--border-subtle)" }}
    />
  );
}

export function TimelineToolbar({
  onOpenSpeech,
  viewportWidth = 1000,
  className,
}: TimelineToolbarProps) {
  const toolMode = useEditorStore((s) => s.toolMode);
  const setToolMode = useEditorStore((s) => s.setToolMode);
  const magnetEnabled = useEditorStore((s) => s.magnetEnabled);
  const toggleMagnet = useEditorStore((s) => s.toggleMagnet);
  const showKeyframes = useEditorStore((s) => s.showKeyframes);
  const toggleKeyframes = useEditorStore((s) => s.toggleKeyframes);
  const zoom = useEditorStore((s) => s.zoom);
  const setZoom = useEditorStore((s) => s.setZoom);
  const zoomIn = useEditorStore((s) => s.zoomIn);
  const zoomOut = useEditorStore((s) => s.zoomOut);
  const zoomFit = useEditorStore((s) => s.zoomFit);
  const cutSelected = useEditorStore((s) => s.cutSelected);
  const pasteClipboard = useEditorStore((s) => s.pasteClipboard);
  const deleteSelected = useEditorStore((s) => s.deleteSelected);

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
        backgroundColor: "var(--bg-panel)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <ToolbarButton
        label="Move"
        shortcut="V"
        icon={<MousePointer2 size={14} />}
        active={toolMode === "select"}
        pressed={toolMode === "select"}
        onClick={() => setToolMode("select")}
      />
      <ToolbarButton
        label="Split"
        shortcut="C"
        icon={<Scissors size={14} />}
        active={toolMode === "split"}
        pressed={toolMode === "split"}
        onClick={() => setToolMode("split")}
      />

      <Divider />

      <ToolbarButton
        label="Cut"
        shortcut="Ctrl+X"
        icon={<Slice size={14} />}
        onClick={cutSelected}
      />
      <ToolbarButton
        label="Paste"
        shortcut="Ctrl+V"
        icon={<ClipboardPaste size={14} />}
        onClick={pasteClipboard}
      />
      <ToolbarButton
        label="Delete"
        shortcut="Del"
        icon={<Trash2 size={14} />}
        onClick={deleteSelected}
      />

      <Divider />

      <ToolbarButton
        label="Magnet"
        shortcut="N"
        icon={<Magnet size={14} />}
        active={magnetEnabled}
        pressed={magnetEnabled}
        onClick={() => toggleMagnet()}
      />
      <ToolbarButton
        label="Keyframes"
        shortcut="K"
        icon={<Diamond size={14} />}
        active={showKeyframes}
        pressed={showKeyframes}
        onClick={() => toggleKeyframes()}
      />

      <Divider />

      <ToolbarButton
        label="Zoom Out"
        shortcut="-"
        icon={<ZoomOut size={14} />}
        onClick={zoomOut}
      />
      <input
        type="range"
        aria-label="Zoom"
        title={`Timeline zoom: ${Math.round(zoom)} px/s`}
        min={MIN_ZOOM}
        max={MAX_ZOOM}
        step={1}
        value={Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom))}
        onChange={(e) => setZoom(Number(e.target.value))}
        className="h-1.5 w-20 cursor-pointer accent-[var(--accent-amber)] sm:w-28"
        style={{ accentColor: "var(--accent-amber)" }}
      />
      <span
        className="w-8 shrink-0 text-right font-mono text-[11px] tabular-nums"
        style={{ color: "var(--text-muted)" }}
        aria-hidden="true"
      >
        {Math.round(zoom)}
      </span>
      <ToolbarButton
        label="Zoom In"
        shortcut="+"
        icon={<ZoomIn size={14} />}
        onClick={zoomIn}
      />
      <ToolbarButton
        label="Fit"
        shortcut="Shift+Z"
        icon={<Maximize2 size={14} />}
        onClick={() => zoomFit(viewportWidth)}
      />

      <div className="ml-auto flex shrink-0 items-center pl-2">
        <button
          type="button"
          aria-label="Speech"
          title="Speech (TTS)"
          data-testid="toolbar-speech"
          onClick={() => onOpenSpeech?.()}
          className="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-[var(--radius-sm)] border px-2.5 text-xs font-semibold transition-colors hover:bg-[var(--bg-elevated)] focus:outline-none"
          style={{
            color: "var(--track-voice)",
            borderColor:
              "color-mix(in srgb, var(--track-voice) 55%, var(--border-subtle))",
            backgroundColor:
              "color-mix(in srgb, var(--track-voice) 12%, transparent)",
          }}
        >
          <AudioLines size={14} />
          Speech
        </button>
      </div>
    </div>
  );
}

export default TimelineToolbar;
