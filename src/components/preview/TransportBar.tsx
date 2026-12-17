import { useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Diamond,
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
  /** "compact" keeps zoom/volume for standalone PreviewPanel; "sequencer" is the Playback bar. */
  variant?: "compact" | "sequencer";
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
  "inline-flex h-7 w-7 items-center justify-center rounded-[4px] border transition-colors disabled:cursor-not-allowed disabled:opacity-40 focus:outline-none";

const iconButtonStyle = {
  backgroundColor: "var(--bg-surface)",
  borderColor: "var(--border-subtle)",
  color: "var(--text-primary)",
} as const;

const activeIconButtonStyle = {
  backgroundColor: "color-mix(in srgb, var(--accent-blue) 20%, var(--bg-surface))",
  borderColor: "var(--accent-blue)",
  color: "var(--accent-blue-hover)",
} as const;

const pillButtonClass =
  "inline-flex h-6 items-center gap-1.5 rounded-[4px] border px-2 text-[11px] font-medium transition-colors focus:outline-none";

export function TransportBar({
  fps,
  zoom,
  onZoomChange,
  variant = "compact",
  className,
}: TransportBarProps) {
  const currentTime = useEditorStore((state) => state.currentTime);
  const duration = useEditorStore((state) => state.duration);
  const isPlaying = useEditorStore((state) => state.isPlaying);
  const loop = useEditorStore((state) => state.loop);
  const volume = useEditorStore((state) => state.volume);
  const muted = useEditorStore((state) => state.muted);
  const manifestFps = useEditorStore((state) => state.manifest?.fps);
  const showKeyframes = useEditorStore((state) => state.showKeyframes);
  const setCurrentTime = useEditorStore((state) => state.setCurrentTime);
  const togglePlayback = useEditorStore((state) => state.togglePlayback);
  const toggleLoop = useEditorStore((state) => state.toggleLoop);
  const setVolume = useEditorStore((state) => state.setVolume);
  const toggleMute = useEditorStore((state) => state.toggleMute);
  const toggleKeyframes = useEditorStore((state) => state.toggleKeyframes);

  const [localZoom, setLocalZoom] = useState<ZoomMode>("fit");
  const [playbackOpen, setPlaybackOpen] = useState(false);
  const [frameDraft, setFrameDraft] = useState<string | null>(null);
  const activeZoom = zoom ?? localZoom;

  const propFps = Number.isFinite(fps) && (fps ?? 0) > 0 ? (fps as number) : null;
  const storeFps =
    Number.isFinite(manifestFps) && (manifestFps ?? 0) > 0
      ? (manifestFps as number)
      : null;
  const effectiveFps = propFps ?? storeFps ?? 30;
  const effectiveDuration =
    Number.isFinite(duration) && duration > 0 ? duration : 0;
  const endFrame = Math.max(0, Math.round(effectiveDuration * effectiveFps));
  const currentFrame = Math.min(
    endFrame,
    Math.max(
      0,
      Math.round((Number.isFinite(currentTime) ? currentTime : 0) * effectiveFps)
    )
  );

  const stepFrame = (direction: 1 | -1) => {
    const state = useEditorStore.getState();
    const next = state.currentTime + direction / effectiveFps;
    state.setCurrentTime(next);
  };

  const handleStart = () => setCurrentTime(0);
  const handleEnd = () => setCurrentTime(effectiveDuration);

  const commitFrame = () => {
    if (frameDraft === null) return;
    const trimmed = frameDraft.trim();
    const parsed = Number(trimmed);
    const clamped =
      trimmed !== "" && Number.isFinite(parsed)
        ? Math.min(endFrame, Math.max(0, Math.round(parsed)))
        : 0;
    setFrameDraft(null);
    setCurrentTime(clamped / effectiveFps);
  };

  const handleFrameKeyDown = (
    event: ReactKeyboardEvent<HTMLInputElement>
  ) => {
    if (event.key === "Enter") {
      event.preventDefault();
      commitFrame();
    } else if (event.key === "Escape") {
      event.preventDefault();
      setFrameDraft(null);
    }
  };

  const handleZoom = (next: ZoomMode) => {
    if (onZoomChange) onZoomChange(next);
    if (zoom === undefined) setLocalZoom(next);
  };

  const transportControls = (
    <div className="flex shrink-0 items-center gap-1">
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
        className="inline-flex h-7 w-8 items-center justify-center rounded-[4px] bg-[var(--accent-blue)] text-white transition-colors hover:bg-[var(--accent-blue-hover)] focus:outline-none"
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
  );

  const timecode = (
    <div
      className={`flex shrink-0 items-center gap-1.5 rounded-[4px] border font-mono font-semibold leading-tight tabular-nums ${
        variant === "sequencer"
          ? "px-2 py-0.5 text-[12px]"
          : "px-2.5 py-0.5 text-[15px]"
      }`}
      style={{
        backgroundColor: "var(--bg-sunken)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <span
        data-testid="transport-current-time"
        style={{ color: "var(--accent-blue-hover)" }}
      >
        {formatTimecode(currentTime, effectiveFps)}
      </span>
      <span style={{ color: "var(--text-muted)" }}>/</span>
      <span
        data-testid="transport-total-time"
        style={{ color: "var(--text-muted)" }}
      >
        {formatTimecode(effectiveDuration, effectiveFps)}
      </span>
    </div>
  );

  if (variant === "sequencer") {
    return (
      <div
        className={`flex shrink-0 flex-nowrap items-center justify-between gap-2 overflow-visible border-t px-2 py-1 ${
          className ?? ""
        }`}
        style={{
          backgroundColor: "var(--bg-panel)",
          borderColor: "var(--border-subtle)",
        }}
        data-testid="transport-bar"
      >
        {/* Left: Playback pill + Keying toggle */}
        <div className="flex shrink-0 items-center gap-1.5">
          <div className="relative">
            <button
              type="button"
              aria-label="Playback"
              aria-expanded={playbackOpen}
              title="Playback volume"
              onClick={() => setPlaybackOpen((open) => !open)}
              className={pillButtonClass}
              style={{
                backgroundColor: playbackOpen
                  ? "var(--bg-elevated)"
                  : "var(--bg-surface)",
                borderColor: playbackOpen
                  ? "var(--border-strong)"
                  : "var(--border-subtle)",
                color: "var(--text-secondary)",
              }}
            >
              {muted ? (
                <VolumeX className="h-3 w-3" aria-hidden="true" />
              ) : (
                <Volume2 className="h-3 w-3" aria-hidden="true" />
              )}
              Playback
            </button>

            {playbackOpen ? (
              <div
                role="group"
                aria-label="Playback volume"
                className="absolute bottom-full left-0 z-40 mb-1 flex items-center gap-2 rounded-[6px] border p-2 shadow-xl"
                style={{
                  backgroundColor: "var(--bg-elevated)",
                  borderColor: "var(--border-strong)",
                }}
              >
                <button
                  type="button"
                  onClick={toggleMute}
                  aria-label={muted ? "Unmute" : "Mute"}
                  title={muted ? "Unmute" : "Mute"}
                  aria-pressed={muted}
                  className="flex h-6 w-6 items-center justify-center rounded-[4px] transition-colors hover:bg-[var(--bg-panel)]"
                  style={{
                    color: muted
                      ? "var(--accent-danger)"
                      : "var(--text-secondary)",
                  }}
                >
                  {muted ? (
                    <VolumeX className="h-3.5 w-3.5" aria-hidden="true" />
                  ) : (
                    <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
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
                  className="h-1 w-24 cursor-pointer"
                  style={{ accentColor: "var(--accent-blue)" }}
                />
                <span
                  className="w-8 text-right font-mono text-[10px] tabular-nums"
                  style={{ color: "var(--text-secondary)" }}
                >
                  {Math.round((muted ? 0 : volume) * 100)}%
                </span>
              </div>
            ) : null}
          </div>

          <button
            type="button"
            aria-label="Keyframes"
            aria-pressed={showKeyframes}
            title="Keying (K)"
            onClick={() => toggleKeyframes()}
            className={pillButtonClass}
            style={{
              color: showKeyframes
                ? "var(--accent-amber)"
                : "var(--text-secondary)",
              backgroundColor: showKeyframes
                ? "color-mix(in srgb, var(--accent-amber) 14%, var(--bg-surface))"
                : "var(--bg-surface)",
              borderColor: showKeyframes
                ? "color-mix(in srgb, var(--accent-amber) 55%, var(--border-subtle))"
                : "var(--border-subtle)",
            }}
          >
            <Diamond
              className="h-3 w-3"
              aria-hidden="true"
              fill={showKeyframes ? "var(--accent-amber)" : "none"}
              style={{ color: "var(--accent-amber)" }}
            />
            Keying
          </button>
        </div>

        {/* Center: transport + recessed timecode */}
        <div className="flex min-w-0 flex-1 items-center justify-center gap-2 overflow-hidden">
          {transportControls}
          {timecode}
        </div>

        {/* Right: compact frame readouts */}
        <div className="flex shrink-0 items-center gap-2">
          <label className="flex items-center gap-1 text-[10px] font-medium text-[var(--text-muted)]">
            Frame
            <input
              type="text"
              inputMode="numeric"
              aria-label="Current frame"
              value={frameDraft ?? String(currentFrame)}
              onFocus={(event) => {
                if (frameDraft === null) setFrameDraft(String(currentFrame));
                event.currentTarget.select();
              }}
              onChange={(event) => setFrameDraft(event.target.value)}
              onBlur={commitFrame}
              onKeyDown={handleFrameKeyDown}
              className="h-5 w-11 rounded-[3px] border border-[var(--border-subtle)] bg-[var(--bg-sunken)] px-1 text-right font-mono text-[10px] tabular-nums text-[var(--text-primary)] outline-none focus:border-[var(--accent-blue)]"
            />
          </label>

          <label className="flex items-center gap-1 text-[10px] font-medium text-[var(--text-muted)]">
            Start
            <input
              type="text"
              readOnly
              aria-label="Start frame"
              value={0}
              tabIndex={-1}
              className="h-5 w-8 rounded-[3px] border border-[var(--border-subtle)] bg-[var(--bg-sunken)] px-1 text-right font-mono text-[10px] tabular-nums text-[var(--text-secondary)] outline-none"
            />
          </label>

          <label className="flex items-center gap-1 text-[10px] font-medium text-[var(--text-muted)]">
            End
            <input
              type="text"
              readOnly
              aria-label="End frame"
              value={endFrame}
              tabIndex={-1}
              className="h-5 w-10 rounded-[3px] border border-[var(--border-subtle)] bg-[var(--bg-sunken)] px-1 text-right font-mono text-[10px] tabular-nums text-[var(--text-secondary)] outline-none"
            />
          </label>
        </div>
      </div>
    );
  }

  return (
    <div
      className={`flex shrink-0 flex-nowrap items-center justify-between gap-2 overflow-hidden border-t px-3 py-1.5 ${
        className ?? ""
      }`}
      style={{
        backgroundColor: "var(--bg-panel)",
        borderColor: "var(--border-subtle)",
      }}
      data-testid="transport-bar"
    >
      {transportControls}
      {timecode}

      {/* Zoom + volume */}
      <div className="flex shrink-0 items-center gap-1.5">
        <div
          className="flex items-center overflow-hidden rounded-[4px] border"
          style={{ borderColor: "var(--border-subtle)" }}
          role="group"
          aria-label="Transport zoom"
        >
          {(
            [
              ["fit", "Fit"],
              ["50", "50%"],
              ["100", "100%"],
            ] as const
          ).map(([mode, label]) => {
            const active = activeZoom === mode;
            const hideOnNarrow = mode !== "fit" ? "@max-2xl:hidden" : "";
            return (
              <button
                key={mode}
                type="button"
                className={`px-2 py-1 text-[11px] font-semibold transition-colors ${hideOnNarrow}`}
                style={{
                  backgroundColor: active
                    ? "var(--accent-blue)"
                    : "var(--bg-surface)",
                  color: active ? "white" : "var(--text-secondary)",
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
            className="h-1 w-16 @max-2xl:hidden"
            style={{ accentColor: "var(--accent-blue)" }}
          />
          <span
            className="w-8 text-right font-mono text-[11px] tabular-nums @max-2xl:hidden"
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
