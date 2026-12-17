import { useRef } from "react";
import type {
  KeyboardEvent as ReactKeyboardEvent,
  MouseEvent as ReactMouseEvent,
} from "react";

export const TIME_RULER_HEIGHT = 26;

const TICK_STEPS = [
  0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1200, 3600,
] as const;

/**
 * Pick a major tick interval (in seconds) so labels stay readable at the
 * given timeline zoom (pixels per second). At least ~48px between labels.
 */
export function computeTickInterval(pixelsPerSecond: number): number {
  const pps =
    Number.isFinite(pixelsPerSecond) && pixelsPerSecond > 0
      ? pixelsPerSecond
      : 60;
  for (const step of TICK_STEPS) {
    if (step * pps >= 48) return step;
  }
  return TICK_STEPS[TICK_STEPS.length - 1];
}

/** Format a ruler label as MM:SS for whole seconds, or e.g. "0.25s" below 1s. */
export function formatTimeLabel(time: number): string {
  if (!Number.isFinite(time) || time < 0) return "00:00";
  if (Math.abs(time - Math.round(time)) > 1e-6) {
    return `${Number(time.toFixed(2))}s`;
  }
  const total = Math.round(time);
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

export interface TimeRulerProps {
  /** Timeline zoom in pixels per second. */
  zoom: number;
  /** Total visible ruler span in seconds (ruler width = duration * zoom). */
  duration: number;
  currentTime: number;
  /** Project frame rate used for the MM:SS+FF playhead pill. */
  fps?: number;
  snapGuides?: number[];
  onSeek: (time: number) => void;
  className?: string;
}

/** Format a time as MM:SS+FF for the playhead timecode pill. */
export function formatPlayheadPill(time: number, fps = 30): string {
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;
  const safeTime = Number.isFinite(time) && time > 0 ? time : 0;
  const totalFrames = Math.floor(safeTime * safeFps + 1e-6);
  const framesPerSecond = Math.max(1, Math.round(safeFps));
  const totalSeconds = Math.floor(totalFrames / framesPerSecond);
  const frames = totalFrames % framesPerSecond;
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(
    2,
    "0"
  )}+${String(frames).padStart(2, "0")}`;
}

export function TimeRuler({
  zoom,
  duration,
  currentTime,
  fps = 30,
  snapGuides = [],
  onSeek,
  className,
}: TimeRulerProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const safeZoom = Number.isFinite(zoom) && zoom > 0 ? zoom : 60;
  const safeDuration =
    Number.isFinite(duration) && duration > 0 ? duration : 0;
  const safeCurrentTime = Number.isFinite(currentTime) ? currentTime : 0;
  const safeFps = Number.isFinite(fps) && fps > 0 ? fps : 30;

  const major = computeTickInterval(safeZoom);
  const minor = major / 5;

  const majorTicks: number[] = [];
  const majorCount = Math.min(
    1000,
    Math.floor(safeDuration / major + 1e-9)
  );
  for (let i = 0; i <= majorCount; i += 1) {
    majorTicks.push(Number((i * major).toFixed(6)));
  }

  const minorTicks: number[] = [];
  const minorCount = Math.min(
    2000,
    Math.floor(safeDuration / minor + 1e-9)
  );
  for (let i = 0; i <= minorCount; i += 1) {
    const t = Number((i * minor).toFixed(6));
    // Skip minor ticks that collide with a major tick.
    if (Math.abs(t / major - Math.round(t / major)) > 1e-6) {
      minorTicks.push(t);
    }
  }

  const beginScrub = (e: ReactMouseEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const rootEl = rootRef.current;
    if (!rootEl) return;

    const seekFromClientX = (clientX: number) => {
      const rect = rootEl.getBoundingClientRect();
      const x = clientX - rect.left;
      if (!Number.isFinite(x)) return;
      onSeek(Math.max(0, x / safeZoom));
    };

    seekFromClientX(e.clientX);

    const handleMove = (ev: MouseEvent) => {
      seekFromClientX(ev.clientX);
    };
    const handleUp = () => {
      window.removeEventListener("mousemove", handleMove);
      window.removeEventListener("mouseup", handleUp);
    };
    window.addEventListener("mousemove", handleMove);
    window.addEventListener("mouseup", handleUp);
  };

  const handleHandleMouseDown = (e: ReactMouseEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    beginScrub(e);
  };

  const handleHandleKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? major : major / 5;
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      onSeek(Math.max(0, safeCurrentTime - step));
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      onSeek(safeCurrentTime + step);
    }
  };

  return (
    <div
      ref={rootRef}
      data-testid="time-ruler"
      className={`relative shrink-0 select-none overflow-hidden ${
        className ?? ""
      }`}
      style={{
        height: TIME_RULER_HEIGHT,
        backgroundColor: "var(--bg-panel)",
        borderBottom: "1px solid var(--border-subtle)",
        cursor: "ew-resize",
      }}
      onMouseDown={beginScrub}
    >
      {minorTicks.map((t) => (
        <div
          key={`minor-${t}`}
          className="pointer-events-none absolute bottom-0"
          style={{
            left: t * safeZoom,
            width: 1,
            height: 5,
            backgroundColor: "var(--border-strong)",
            opacity: 0.55,
          }}
        />
      ))}

      {majorTicks.map((t) => (
        <div key={`major-${t}`}>
          <div
            className="pointer-events-none absolute top-0 bottom-0"
            style={{
              left: t * safeZoom,
              width: 1,
              backgroundColor: "var(--border-strong)",
            }}
          />
          <span
            className="pointer-events-none absolute select-none tabular-nums"
            style={{
              left: t === 0 ? 8 : t * safeZoom + 4,
              top: 4,
              transform: "translateX(0)",
              fontFamily: "var(--font-mono)",
              fontSize: 11,
              lineHeight: "14px",
              color: "var(--text-muted)",
            }}
          >
            {formatTimeLabel(t)}
          </span>
        </div>
      ))}

      {snapGuides.map((guide, index) => (
        <div
          key={`ruler-snap-${guide}-${index}`}
          data-snap-guide={guide}
          className="pointer-events-none absolute top-0 bottom-0"
          style={{
            left: guide * safeZoom,
            borderLeft: "1px dashed var(--accent-amber)",
            opacity: 0.9,
          }}
        />
      ))}

      <div
        className="pointer-events-none absolute top-0 bottom-0 z-10"
        data-testid="ruler-playhead"
        style={{
          left: safeCurrentTime * safeZoom,
          width: 1,
          backgroundColor: "var(--accent-blue)",
          boxShadow:
            "0 0 6px color-mix(in srgb, var(--accent-blue) 60%, transparent)",
        }}
      />

      <div
        role="slider"
        tabIndex={0}
        aria-label="Playhead"
        aria-valuemin={0}
        aria-valuemax={safeDuration}
        aria-valuenow={Number(safeCurrentTime.toFixed(3))}
        title="Drag playhead"
        data-testid="playhead-handle"
        className="absolute top-0.5 z-20 flex cursor-ew-resize items-start justify-center focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--accent-blue)]"
        style={{
          left: safeCurrentTime * safeZoom,
          transform: "translateX(-50%)",
        }}
        onMouseDown={handleHandleMouseDown}
        onKeyDown={handleHandleKeyDown}
      >
        <span
          aria-hidden="true"
          className="whitespace-nowrap rounded-[3px] px-1.5 font-mono text-[10px] leading-4 tabular-nums text-white shadow"
          style={{
            backgroundColor: "var(--accent-blue)",
            boxShadow:
              "0 0 8px color-mix(in srgb, var(--accent-blue) 55%, transparent)",
          }}
        >
          {formatPlayheadPill(safeCurrentTime, safeFps)}
        </span>
      </div>
    </div>
  );
}

export default TimeRuler;
