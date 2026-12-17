import { useEditorStore } from "../../store/useEditorStore";

export interface StatusBarProps {
  className?: string;
}

const SHORTCUT_HINTS: ReadonlyArray<{ action: string; key: string }> = [
  { action: "Select", key: "Click" },
  { action: "Move", key: "V" },
  { action: "Split", key: "C" },
  { action: "Snap", key: "N" },
  { action: "Play", key: "Space" },
];

export function StatusBar({ className = "" }: StatusBarProps) {
  const manifest = useEditorStore((state) => state.manifest);
  const width =
    manifest && Number.isFinite(manifest.width) && manifest.width > 0
      ? Math.round(manifest.width)
      : 1920;
  const height =
    manifest && Number.isFinite(manifest.height) && manifest.height > 0
      ? Math.round(manifest.height)
      : 1080;
  const fps =
    manifest && Number.isFinite(manifest.fps) && manifest.fps > 0
      ? manifest.fps
      : 30;

  return (
    <footer
      data-testid="status-bar"
      className={`flex h-[22px] shrink-0 items-center justify-between gap-3 border-t px-2.5 ${className}`}
      style={{
        backgroundColor: "var(--bg-canvas)",
        borderColor: "var(--border-subtle)",
        color: "var(--text-muted)",
      }}
    >
      <div className="flex min-w-0 items-center gap-3 overflow-hidden">
        {SHORTCUT_HINTS.map(({ action, key }) => (
          <span
            key={action}
            className="flex shrink-0 items-center gap-1 text-[10px] leading-none"
          >
            <span style={{ color: "var(--text-muted)" }}>{action}</span>
            <kbd
              className="rounded-[3px] px-1 py-0.5 font-mono text-[10px] leading-none"
              style={{
                backgroundColor: "var(--bg-surface)",
                color: "var(--text-secondary)",
                border: "1px solid var(--border-subtle)",
              }}
            >
              {key}
            </kbd>
          </span>
        ))}
      </div>
      <span
        className="shrink-0 font-mono text-[10px] leading-none tabular-nums"
        style={{ color: "var(--text-muted)" }}
      >
        {width}×{height} · {fps} fps
      </span>
    </footer>
  );
}

export default StatusBar;
