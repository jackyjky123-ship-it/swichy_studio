import { useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent } from "react";
import {
  Diamond,
  Film,
  Layers,
  Mic,
  Music,
  Sparkles,
  VolumeX,
} from "lucide-react";
import {
  computeMagneticSnap,
  pixelThresholdToSeconds,
} from "../../engine/magnet";
import { trimClipEdge } from "../../engine/timelineOps";
import { useEditorStore } from "../../store/useEditorStore";
import type { Clip, ToolMode, TrackKind } from "../../types/project";
import {
  KeyframeLane,
  getKeyframedProperties,
} from "./KeyframeLane";

export const CLIP_HEIGHT = 44;
export const TRACK_LANE_PADDING = 8;
const SNAP_PIXEL_THRESHOLD = 8;

export const TRACK_COLOR_VAR: Record<TrackKind, string> = {
  motion_gfx: "var(--track-motion)",
  b_cut: "var(--track-bcut)",
  a_cut: "var(--track-acut)",
  voice: "var(--track-voice)",
  channel: "var(--text-secondary)",
};

export const TRACK_FILL_VAR: Record<TrackKind, string> = {
  motion_gfx: "var(--track-motion-fill)",
  b_cut: "var(--track-bcut-fill)",
  a_cut: "var(--track-acut-fill)",
  voice: "var(--track-voice-fill)",
  channel: "var(--bg-elevated)",
};

const KIND_ICONS = {
  motion_gfx: Sparkles,
  b_cut: Film,
  a_cut: Music,
  voice: Mic,
  channel: Layers,
} as const;

const KIND_LABELS: Record<TrackKind, string> = {
  motion_gfx: "Motion",
  b_cut: "B-Cut",
  a_cut: "A-Cut",
  voice: "Voice",
  channel: "Channel",
};

const FALLBACK_WAVEFORM = Array.from(
  { length: 48 },
  (_, index) => 0.2 + 0.6 * Math.abs(Math.sin(index * 0.45))
);

function formatClipDuration(duration: number): string {
  if (!Number.isFinite(duration) || duration <= 0) return "0s";
  return `${Number(duration.toFixed(2))}s`;
}

function fileLabel(path: string | undefined): string | undefined {
  if (!path) return undefined;
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || undefined;
}

function WaveformBars({
  clipId,
  peaks,
}: {
  clipId: string;
  peaks: number[] | undefined;
}) {
  const data =
    peaks && peaks.length > 0 ? peaks : FALLBACK_WAVEFORM;
  const count = data.length;
  const viewHeight = 18;

  return (
    <svg
      data-testid={`waveform-${clipId}`}
      aria-hidden="true"
      viewBox={`0 0 ${count} ${viewHeight}`}
      preserveAspectRatio="none"
      className="pointer-events-none absolute bottom-0 left-0 right-0 h-5 w-full"
      style={{ color: "var(--track-voice)", opacity: 0.38 }}
    >
      {data.map((raw, index) => {
        const value = Number.isFinite(raw) ? Math.abs(raw) : 0.05;
        const normalized = Math.min(1, Math.max(0.05, value));
        const barHeight = Math.max(1, normalized * viewHeight);
        const y = (viewHeight - barHeight) / 2;
        return (
          <rect
            key={index}
            x={index + 0.15}
            y={y}
            width={0.7}
            height={barHeight}
            fill="currentColor"
          />
        );
      })}
    </svg>
  );
}

export interface ClipBlockProps {
  clip: Clip;
  zoom: number;
  allClips: Clip[];
  selected: boolean;
  toolMode: ToolMode;
  magnetEnabled: boolean;
  currentTime: number;
  locked?: boolean;
  hidden?: boolean;
  trackMuted?: boolean;
  keyframeLaneExpanded: boolean;
  onToggleKeyframeLane: (clipId: string) => void;
  onSnapGuideChange?: (guideTime: number | null) => void;
}

export function ClipBlock({
  clip,
  zoom,
  allClips,
  selected,
  toolMode,
  magnetEnabled,
  currentTime,
  locked = false,
  hidden = false,
  trackMuted = false,
  keyframeLaneExpanded,
  onToggleKeyframeLane,
  onSnapGuideChange,
}: ClipBlockProps) {
  const selectClip = useEditorStore((s) => s.selectClip);
  const moveClip = useEditorStore((s) => s.moveClip);
  const trimClip = useEditorStore((s) => s.trimClip);
  const splitClip = useEditorStore((s) => s.splitClip);

  const [previewStart, setPreviewStart] = useState<number | null>(null);
  const [previewTrim, setPreviewTrim] = useState<{
    start: number;
    duration: number;
  } | null>(null);
  const didDragRef = useRef(false);

  const safeZoom = Number.isFinite(zoom) && zoom > 0 ? zoom : 60;
  const color = TRACK_COLOR_VAR[clip.kind] ?? "var(--track-bcut)";
  const fillColor = TRACK_FILL_VAR[clip.kind] ?? "var(--track-bcut-fill)";
  const KindIcon = KIND_ICONS[clip.kind] ?? Film;
  const keyframedProperties = getKeyframedProperties(clip);
  const hasKeyframes = keyframedProperties.length > 0;
  const effectivelyMuted = Boolean(clip.muted) || trackMuted;
  const propsCount = clip.props ? Object.keys(clip.props).length : 0;
  const sourceLabel = fileLabel(clip.sourcePath);

  const effectiveStart = previewTrim
    ? previewTrim.start
    : previewStart ?? clip.timelineStart;
  const effectiveDuration = previewTrim
    ? previewTrim.duration
    : clip.duration;
  const leftPx = effectiveStart * safeZoom;
  const widthPx = Math.max(2, effectiveDuration * safeZoom);

  const handleMouseDown = (e: ReactMouseEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    if (toolMode === "split") return;
    didDragRef.current = false;
    selectClip(clip.id, e.shiftKey);
    if (locked || toolMode !== "select") return;

    const startX = e.clientX;
    const baseClip = clip;
    let moved = false;
    let finalStart = baseClip.timelineStart;
    let lastGuide: number | null = null;

    const handleMove = (ev: MouseEvent) => {
      const dx = ev.clientX - startX;
      if (!moved && Math.abs(dx) < 2) return;
      moved = true;
      didDragRef.current = true;

      const deltaSeconds = dx / safeZoom;
      let nextStart = baseClip.timelineStart + deltaSeconds;
      let guide: number | null = null;

      if (magnetEnabled) {
        const snap = computeMagneticSnap({
          clipId: baseClip.id,
          originalStart: baseClip.timelineStart,
          delta: deltaSeconds,
          duration: baseClip.duration,
          clips: allClips,
          playheadTime: currentTime,
          threshold: pixelThresholdToSeconds(
            SNAP_PIXEL_THRESHOLD,
            safeZoom
          ),
          snapToZero: true,
        });
        nextStart = snap.start;
        guide = snap.snapped ? snap.guideTime : null;
      }

      nextStart =
        Number.isFinite(nextStart)
          ? Math.max(0, nextStart)
          : baseClip.timelineStart;

      finalStart = nextStart;
      setPreviewStart(nextStart);
      if (guide !== lastGuide) {
        lastGuide = guide;
        onSnapGuideChange?.(guide);
      }
    };

    const handleUp = () => {
      window.removeEventListener("mousemove", handleMove);
      window.removeEventListener("mouseup", handleUp);
      setPreviewStart(null);
      if (lastGuide !== null) onSnapGuideChange?.(null);
      if (
        moved &&
        Math.abs(finalStart - baseClip.timelineStart) > 1e-6
      ) {
        moveClip(baseClip.id, finalStart);
      }
    };

    window.addEventListener("mousemove", handleMove);
    window.addEventListener("mouseup", handleUp);
  };

  const handleClick = (e: ReactMouseEvent<HTMLDivElement>) => {
    if (toolMode === "split") {
      e.stopPropagation();
      if (locked) return;
      const rect = e.currentTarget.getBoundingClientRect();
      const offsetPx = e.clientX - rect.left;
      const clickedTime =
        clip.timelineStart +
        Math.max(
          0,
          Math.min(clip.duration, offsetPx / safeZoom)
        );
      splitClip(clip.id, clickedTime);
      return;
    }
    if (didDragRef.current) {
      didDragRef.current = false;
      return;
    }
    selectClip(clip.id, e.shiftKey);
  };

  const handleTrimMouseDown =
    (edge: "start" | "end") =>
    (e: ReactMouseEvent<HTMLDivElement>) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      e.preventDefault();
      if (locked || toolMode !== "select") return;
      selectClip(clip.id);

      const startX = e.clientX;
      const baseClip = clip;
      let moved = false;
      let lastRequested =
        edge === "start"
          ? baseClip.timelineStart
          : baseClip.timelineStart + baseClip.duration;
      let lastTrimmed = baseClip;

      const handleMove = (ev: MouseEvent) => {
        const dx = ev.clientX - startX;
        if (!moved && Math.abs(dx) < 1) return;
        moved = true;
        const delta = dx / safeZoom;
        lastRequested =
          edge === "start"
            ? baseClip.timelineStart + delta
            : baseClip.timelineStart + baseClip.duration + delta;
        lastTrimmed = trimClipEdge(
          baseClip,
          edge,
          lastRequested
        );
        setPreviewTrim({
          start: lastTrimmed.timelineStart,
          duration: lastTrimmed.duration,
        });
      };

      const handleUp = () => {
        window.removeEventListener("mousemove", handleMove);
        window.removeEventListener("mouseup", handleUp);
        setPreviewTrim(null);
        if (
          moved &&
          (lastTrimmed.timelineStart !== baseClip.timelineStart ||
            lastTrimmed.duration !== baseClip.duration)
        ) {
          trimClip(baseClip.id, edge, lastRequested);
        }
      };

      window.addEventListener("mousemove", handleMove);
      window.addEventListener("mouseup", handleUp);
    };

  return (
    <div
      data-testid={`clip-${clip.id}`}
      data-clip-id={clip.id}
      data-kind={clip.kind}
      data-selected={selected ? "true" : "false"}
      role="button"
      tabIndex={0}
      aria-label={`Clip ${clip.name}`}
      className={`group absolute flex flex-col focus:outline-none ${
        toolMode === "split"
          ? locked
            ? "cursor-not-allowed"
            : "cursor-crosshair"
          : locked
            ? "cursor-not-allowed"
            : "cursor-grab active:cursor-grabbing"
      }`}
      style={{
        left: leftPx,
        top: TRACK_LANE_PADDING,
        width: widthPx,
        opacity: hidden ? 0.35 : locked ? 0.82 : 1,
      }}
      onMouseDown={handleMouseDown}
      onClick={handleClick}
    >
      <div
        className="relative flex flex-col justify-center overflow-hidden rounded-[4px] border pl-3 pr-1.5"
        style={{
          height: CLIP_HEIGHT,
          backgroundColor: fillColor,
          borderColor: selected
            ? "var(--accent-amber)"
            : `color-mix(in srgb, ${fillColor} 55%, transparent)`,
          borderWidth: selected ? 1.5 : 1,
          borderStyle: "solid",
          boxShadow: selected
            ? "0 0 0 1px color-mix(in srgb, var(--accent-amber) 45%, transparent), 0 0 14px color-mix(in srgb, var(--accent-amber) 32%, transparent)"
            : "inset 0 1px 0 color-mix(in srgb, white 8%, transparent)",
        }}
      >
        <span
          aria-hidden="true"
          className="absolute bottom-0 left-0 top-0 w-1"
          style={{
            backgroundColor: `color-mix(in srgb, white 28%, transparent)`,
          }}
        />

        {clip.kind === "voice" && (
          <WaveformBars clipId={clip.id} peaks={clip.waveformPeaks} />
        )}

        <div className="relative z-10 flex min-w-0 items-center gap-1">
          <KindIcon
            size={11}
            className="shrink-0"
            style={{ color }}
          />
          <span
            className="truncate text-xs font-semibold leading-tight text-white"
            style={{
              textDecoration: effectivelyMuted ? "line-through" : undefined,
            }}
          >
            {clip.name}
          </span>
          {effectivelyMuted && (
            <span
              data-testid={`mute-cue-${clip.id}`}
              role="img"
              aria-label="Muted"
              title="Muted"
              className="flex shrink-0 items-center"
              style={{ color: "var(--accent-danger)" }}
            >
              <VolumeX size={11} />
            </span>
          )}
          {hasKeyframes && !locked && (
            <button
              type="button"
              aria-label={`Toggle keyframes for ${clip.name}`}
              aria-pressed={keyframeLaneExpanded}
              title={
                keyframeLaneExpanded
                  ? "Hide keyframes"
                  : "Show keyframes"
              }
              data-testid={`toggle-keyframes-${clip.id}`}
              className="ml-auto flex h-4 w-4 shrink-0 items-center justify-center rounded transition-colors hover:bg-[var(--bg-canvas)] focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--accent-amber)]"
              style={{
                color: keyframeLaneExpanded
                  ? "var(--accent-amber)"
                  : "var(--text-muted)",
              }}
              onMouseDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                onToggleKeyframeLane(clip.id);
              }}
            >
              <Diamond
                size={11}
                fill={
                  keyframeLaneExpanded
                    ? "var(--accent-amber)"
                    : "none"
                }
              />
            </button>
          )}
        </div>

        <div
          className="relative z-10 mt-0.5 flex min-w-0 items-center gap-1 overflow-hidden whitespace-nowrap text-[11px] leading-tight"
          style={{ color: "color-mix(in srgb, white 72%, transparent)" }}
        >
          <span className="shrink-0 font-semibold">
            {KIND_LABELS[clip.kind]}
          </span>
          <span className="shrink-0">
            {formatClipDuration(effectiveDuration)}
          </span>
          {sourceLabel && (
            <>
              <span className="shrink-0">·</span>
              <span className="truncate">{sourceLabel}</span>
            </>
          )}
          {clip.kind === "motion_gfx" && propsCount > 0 && (
            <span
              className="shrink-0"
              title={`${propsCount} motion prop${
                propsCount === 1 ? "" : "s"
              }`}
            >
              · {propsCount} props
            </span>
          )}
        </div>
      </div>

      {!locked && toolMode === "select" && (
        <>
          <div
            data-testid={`trim-start-${clip.id}`}
            role="presentation"
            title="Trim start"
            className={`absolute left-0 top-0 z-20 flex w-2 cursor-ew-resize items-center justify-center transition-opacity ${
              selected ? "opacity-100" : "opacity-0 group-hover:opacity-100"
            }`}
            style={{ height: CLIP_HEIGHT }}
            onMouseDown={handleTrimMouseDown("start")}
            onClick={(e) => e.stopPropagation()}
          >
            <span
              className="h-6 w-1 rounded-full"
              style={{ backgroundColor: "var(--accent-amber)" }}
            />
          </div>
          <div
            data-testid={`trim-end-${clip.id}`}
            role="presentation"
            title="Trim end"
            className={`absolute right-0 top-0 z-20 flex w-2 cursor-ew-resize items-center justify-center transition-opacity ${
              selected ? "opacity-100" : "opacity-0 group-hover:opacity-100"
            }`}
            style={{ height: CLIP_HEIGHT }}
            onMouseDown={handleTrimMouseDown("end")}
            onClick={(e) => e.stopPropagation()}
          >
            <span
              className="h-6 w-1 rounded-full"
              style={{ backgroundColor: "var(--accent-amber)" }}
            />
          </div>
        </>
      )}

      {keyframeLaneExpanded && hasKeyframes && (
        <div
          data-testid={`keyframe-lanes-${clip.id}`}
          className="w-full"
          style={{ marginTop: 2 }}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
        >
          {keyframedProperties.map((property) => (
            <KeyframeLane
              key={property}
              clip={clip}
              property={property}
              zoom={safeZoom}
              keyframes={clip.keyframes?.[property] ?? []}
              disabled={locked}
            />
          ))}
        </div>
      )}
    </div>
  );
}

export default ClipBlock;
