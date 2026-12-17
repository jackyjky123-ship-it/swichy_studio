import { Film, X } from "lucide-react";
import { convertFileSrc } from "../../lib/tauriBridge";
import type { ReferenceVideoInfo } from "../../types/project";

export interface ReferenceVideoChipProps {
  video: ReferenceVideoInfo;
  projectRoot?: string;
  onRemove?: () => void;
}

function isAbsoluteOrUrlPath(value: string): boolean {
  return (
    value.startsWith("/") ||
    value.startsWith("\\\\") ||
    /^[A-Za-z]:[\\/]/.test(value) ||
    /^[a-z][a-z0-9+.-]*:\/\//i.test(value) ||
    value.startsWith("asset:") ||
    value.startsWith("blob:") ||
    value.startsWith("data:")
  );
}

function resolveFramePath(framePath: string, projectRoot?: string): string {
  if (!framePath) return "";
  if (!projectRoot || isAbsoluteOrUrlPath(framePath)) return framePath;
  const root = projectRoot.replace(/[\\/]+$/, "");
  const relative = framePath.replace(/^(\.\/|\.\\)+/, "").replace(/^[\\/]+/, "");
  const separator = projectRoot.includes("\\") && !projectRoot.includes("/") ? "\\" : "/";
  return `${root}${separator}${relative}`;
}

function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "0.0s";
  const rounded = Math.round(seconds * 10) / 10;
  if (rounded >= 60) {
    const minutes = Math.floor(rounded / 60);
    const remaining = rounded - minutes * 60;
    return `${minutes}:${remaining < 10 ? "0" : ""}${remaining.toFixed(1)}`;
  }
  return `${rounded.toFixed(1)}s`;
}

function formatFps(fps: number): string {
  if (!Number.isFinite(fps) || fps <= 0) return "0 fps";
  const rounded = Math.round(fps * 100) / 100;
  return `${Number.isInteger(rounded) ? rounded : rounded.toFixed(2)} fps`;
}

export function ReferenceVideoChip({
  video,
  projectRoot,
  onRemove,
}: ReferenceVideoChipProps) {
  const frames = video.framePaths
    .filter((framePath) => framePath.trim().length > 0)
    .slice(0, 8);

  const dimensions =
    video.width > 0 && video.height > 0
      ? `${video.width}×${video.height}`
      : "Unknown size";

  return (
    <div
      role="group"
      aria-label={`Reference video ${video.fileName}`}
      className="rounded-lg border p-2.5"
      style={{
        backgroundColor: "var(--bg-surface)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <div className="flex items-start gap-2">
        <div
          className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-md border"
          style={{
            backgroundColor: "var(--bg-elevated)",
            borderColor: "var(--border-subtle)",
            color: "var(--accent-amber)",
          }}
        >
          <Film className="h-3.5 w-3.5" aria-hidden="true" />
        </div>

        <div className="min-w-0 flex-1">
          <p
            className="truncate text-xs font-medium"
            title={video.sourcePath || video.fileName}
            style={{ color: "var(--text-primary)" }}
          >
            {video.fileName}
          </p>
          <p
            className="mt-0.5 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[11px] tabular-nums"
            style={{ color: "var(--text-secondary)" }}
          >
            <span>{formatDuration(video.duration)}</span>
            <span aria-hidden="true">·</span>
            <span>{dimensions}</span>
            <span aria-hidden="true">·</span>
            <span>{formatFps(video.fps)}</span>
          </p>
        </div>

        {onRemove ? (
          <button
            type="button"
            onClick={onRemove}
            aria-label={`Remove reference video ${video.fileName}`}
            title="Remove reference video"
            className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md border transition-colors hover:opacity-80"
            style={{
              backgroundColor: "var(--bg-elevated)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        ) : null}
      </div>

      {frames.length > 0 ? (
        <div
          className="mt-2 grid grid-cols-4 gap-1"
          aria-label="Storyboard frames"
        >
          {frames.map((framePath, index) => (
            <div
              key={`${framePath}-${index}`}
              className="aspect-video overflow-hidden rounded border"
              style={{
                backgroundColor: "var(--bg-canvas)",
                borderColor: "var(--border-subtle)",
              }}
            >
              <img
                src={convertFileSrc(resolveFramePath(framePath, projectRoot))}
                alt={`Storyboard frame ${index + 1}`}
                className="h-full w-full object-cover"
                loading="lazy"
              />
            </div>
          ))}
        </div>
      ) : (
        <p
          className="mt-2 rounded-[var(--radius-sm)] border border-dashed px-2 py-1.5 text-center text-[11px]"
          style={{
            borderColor: "var(--border-subtle)",
            color: "var(--text-muted)",
          }}
        >
          No storyboard frames extracted yet.
        </p>
      )}
    </div>
  );
}

export default ReferenceVideoChip;
