import { useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Pause,
  Play,
  Repeat,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
} from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";

export type ZoomMode = "fit" | "50" | "100";

export interface TransportBarProps {
  /** Overrides the manifest fps (falls back to 30). */
  fps?: number;
  /** Controlled monitor zoom mode. Omit to manage locally. */
  zoom?: ZoomMode;
  onZoomChange?: (zoom: ZoomMode) => void;
  className?: string;
}

function pad2(value: number): string {
  const safe = Math.max(0, Math.floor(value));
  return String(safe).padStart(2, "0");
}

/**
 * Format a time in seconds as a tabular `HH:MM:SS:FF` timecode.
 *
 * - Negative / non-finite times clamp to zero.
 * - Frames are floored at the actual fps (with a tiny epsilon to absorb
 *   floating-point noise) and displayed modulo the nominal rounded fps, so
 *   fractional rates like 23.976 / 29.97 / 59.94 stay stable.
 */
export function formatTimecode(timeSec: number, fps: number): string {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  const nominalFps = Math.max(1, Math.round(safeFps));
  const safeTime = Number.isFinite(timeSec) && timeSec > 0 ? timeSec : 0;

  const totalFrames = Math.floor(safeTime * safeFps + 1e-9);
  const frames = totalFrames % nominalFps;
  const totalSeconds = Math.floor(totalFrames / nominalFps);
  const seconds = totalSeconds % 60;
  const totalMinutes = Math.floor(totalSeconds / 60);
  const minutes = totalMinutes % 60;
  const hours = Math.floor(totalMinutes / 60);

  return `${pad2(hours)}:${pad2(minutes)}:${pad2(seconds)}:${pad2(frames)}`;
}

const iconButtonClass =
  "inline-flex h-8 w-8 items-center justify-center rounded-md border transition-colors disabled:cursor-not-allowed disabled:opacity-40";

const iconButtonStyle = {
  backgroundColor: "var(--bg-surface)",
  borderColor: "var(--border-subtle)",
  color: "var(--text-primary)",
} as const;

const activeIconButtonStyle = {
  backgroundColor: "color-mix(in srgb, var(--accent-amber) 18%, var(--bg-surface))",
  borderColor: "var(--accent-amber)",
  color: "var(--accent-amber)",
} as const;

export function TransportBar({
  fps,
  zoom,
  onZoomChange,
  className,
}: TransportBarProps) {
  const currentTime = useEditorStore((state) => state.currentTime);
  const duration = useEditorStore((state) => state.duration);
  const isPlaying = useEditorStore((state) => state.isPlaying);
  const loop = useEditorStore((state) => state.loop);
  const volume = useEditorStore((state) => state.volume);
  const muted = useEditorStore((state) => state.muted);
  const manifestFps = useEditorStore((state) => state.manifest?.fps);
  const setCurrentTime = useEditorStore((state) => state.setCurrentTime);
  const togglePlayback = useEditorStore((state) => state.togglePlayback);
  const toggleLoop = useEditorStore((state) => state.toggleLoop);
  const setVolume = useEditorStore((state) => state.setVolume);
  const toggleMute = useEditorStore((state) => state.toggleMute);

  const [localZoom, setLocalZoom] = useState<ZoomMode>("fit");
  const activeZoom = zoom ?? localZoom;

  const propFps = Number.isFinite(fps) && (fps ?? 0) > 0 ? (fps as number) : null;
  const storeFps =
    Number.isFinite(manifestFps) && (manifestFps ?? 0) > 0
      ? (manifestFps as number)
      : null;
  const effectiveFps = propFps ?? storeFps ?? 30;
  const effectiveDuration =
    Number.isFinite(duration) && duration > 0 ? duration : 0;

  const stepFrame = (direction: 1 | -1) => {
    const state = useEditorStore.getState();
    const next = state.currentTime + direction / effectiveFps;
    state.setCurrentTime(next);
  };

  const handleStart = () => setCurrentTime(0);
  const handleEnd = () => setCurrentTime(effectiveDuration);

  const handleZoom = (next: ZoomMode) => {
    if (onZoomChange) onZoomChange(next);
    if (zoom === undefined) setLocalZoom(next);
  };

  return (
    <div
      className={`flex shrink-0 flex-wrap items-center justify-between gap-2 border-t px-3 py-2 ${className ?? ""}`}
      style={{
        backgroundColor: "var(--bg-panel)",
        borderColor: "var(--border-subtle)",
      }}
      data-testid="transport-bar"
    >
      {/* Transport buttons */}
      <div className="flex items-center gap-1.5">
        <button
          type="button"
          className={iconButtonClass}
          style={iconButtonStyle}
          onClick={handleStart}
          aria-label="Start"
          title="Go to start"
        >
          <SkipBack className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          className={iconButtonClass}
          style={iconButtonStyle}
          onClick={() => stepFrame(-1)}
          aria-label="Step back 1 frame"
          title="Step back 1 frame"
        >
          <ChevronLeft className="h-4 w-4" />
        </button>
        <button
          type="button"
          className="inline-flex h-8 w-9 items-center justify-center rounded-md border transition-colors"
          style={{
            backgroundColor: "var(--accent-amber)",
            borderColor: "var(--accent-amber)",
            color: "var(--bg-canvas)",
          }}
          onClick={togglePlayback}
          aria-label={isPlaying ? "Pause" : "Play"}
          title={isPlaying ? "Pause" : "Play"}
          aria-pressed={isPlaying}
        >
          {isPlaying ? (
            <Pause className="h-4 w-4" />
          ) : (
            <Play className="h-4 w-4" />
          )}
        </button>
        <button
          type="button"
          className={iconButtonClass}
          style={iconButtonStyle}
          onClick={() => stepFrame(1)}
          aria-label="Step forward 1 frame"
          title="Step forward 1 frame"
        >
          <ChevronRight className="h-4 w-4" />
        </button>
        <button
          type="button"
          className={iconButtonClass}
          style={iconButtonStyle}
          onClick={handleEnd}
          aria-label="End"
          title="Go to end"
        >
          <SkipForward className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          className={iconButtonClass}
          style={loop ? activeIconButtonStyle : iconButtonStyle}
          onClick={toggleLoop}
          aria-label="Loop playback"
          title="Toggle loop playback"
          aria-pressed={loop}
        >
          <Repeat className="h-3.5 w-3.5" />
        </button>
      </div>

      {/* Timecode */}
      <div
        className="flex items-center gap-1.5 rounded-md border px-2.5 py-1 font-mono text-xs tabular-nums"
        style={{
          backgroundColor: "var(--bg-canvas)",
          borderColor: "var(--border-subtle)",
          color: "var(--text-primary)",
        }}
      >
        <span data-testid="transport-current-time">
          {formatTimecode(currentTime, effectiveFps)}
        </span>
        <span style={{ color: "var(--text-muted)" }}>/</span>
        <span
          data-testid="transport-total-time"
          style={{ color: "var(--text-secondary)" }}
        >
          {formatTimecode(effectiveDuration, effectiveFps)}
        </span>
      </div>

      {/* Zoom + volume */}
      <div className="flex items-center gap-2">
        <div
          className="flex items-center overflow-hidden rounded-md border"
          style={{ borderColor: "var(--border-subtle)" }}
          role="group"
          aria-label="Preview zoom"
        >
          {(
            [
              ["fit", "Fit"],
              ["50", "50%"],
              ["100", "100%"],
            ] as const
          ).map(([mode, label]) => {
            const active = activeZoom === mode;
            return (
              <button
                key={mode}
                type="button"
                className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wide transition-colors"
                style={{
                  backgroundColor: active
                    ? "var(--bg-elevated)"
                    : "var(--bg-surface)",
                  color: active
                    ? "var(--accent-amber)"
                    : "var(--text-secondary)",
                }}
                onClick={() => handleZoom(mode)}
                aria-pressed={active}
                title={
                  mode === "fit"
                    ? "Fit monitor to window"
                    : `Zoom preview to ${label}`
                }
              >
                {label}
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            className={iconButtonClass}
            style={muted ? activeIconButtonStyle : iconButtonStyle}
            onClick={toggleMute}
            aria-label={muted ? "Unmute" : "Mute"}
            title={muted ? "Unmute" : "Mute"}
            aria-pressed={muted}
          >
            {muted ? (
              <VolumeX className="h-3.5 w-3.5" />
            ) : (
              <Volume2 className="h-3.5 w-3.5" />
            )}
          </button>
          <input
            type="range"
            min={0}
            max={1}
            step={0.01}
            value={volume}
            onChange={(event) => setVolume(Number(event.target.value))}
            aria-label="Volume"
            title="Volume"
            className="h-1 w-20 accent-amber-500"
            style={{ accentColor: "var(--accent-amber)" }}
          />
          <span
            className="w-8 text-right font-mono text-[10px] tabular-nums"
            style={{ color: "var(--text-secondary)" }}
          >
            {Math.round((muted ? 0 : volume) * 100)}%
          </span>
        </div>
      </div>
    </div>
  );
}

export default TransportBar;
