import type { ReactNode } from "react";
import {
  Check,
  Lock,
  LockOpen,
  Volume2,
  VolumeX,
} from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";
import type { Clip, ToolMode, Track } from "../../types/project";
import {
  CLIP_HEIGHT,
  ClipBlock,
  TRACK_LANE_PADDING,
} from "./ClipBlock";
import { getKeyframeLaneHeight } from "./KeyframeLane";
import { computeTickInterval } from "./TimeRuler";

export const TRACK_HEADER_WIDTH = 116;

type TrackFlag = "muted" | "hidden" | "locked";

function toggleFlag(track: Track, flag: TrackFlag): Track {
  switch (flag) {
    case "muted":
      return { ...track, muted: !track.muted };
    case "hidden":
      return { ...track, hidden: !track.hidden };
    case "locked":
      return { ...track, locked: !track.locked };
    default:
      return track;
  }
}

interface FlagButtonProps {
  label: string;
  pressed: boolean;
  activeColor: string;
  icon: ReactNode;
  onClick: () => void;
}

function FlagButton({
  label,
  pressed,
  activeColor,
  icon,
  onClick,
}: FlagButtonProps) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      aria-pressed={pressed}
      onClick={onClick}
      className="flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-[3px] transition-colors hover:bg-[var(--bg-elevated)] focus:outline-none"
      style={{
        color: pressed ? activeColor : "var(--text-muted)",
        backgroundColor: pressed
          ? `color-mix(in srgb, ${activeColor} 16%, transparent)`
          : "transparent",
      }}
    >
      {icon}
    </button>
  );
}

export interface TrackRowProps {
  track: Track;
  channelNumber?: number;
  clips: Clip[];
  allClips: Clip[];
  zoom: number;
  timelineWidth: number;
  selectedClipIds: string[];
  toolMode: ToolMode;
  magnetEnabled: boolean;
  currentTime: number;
  isKeyframeLaneExpanded: (clip: Clip) => boolean;
  onToggleKeyframeLane: (clipId: string) => void;
  onSnapGuideChange?: (guideTime: number | null) => void;
}

export function TrackRow({
  track,
  channelNumber,
  clips,
  allClips,
  zoom,
  timelineWidth,
  selectedClipIds,
  toolMode,
  magnetEnabled,
  currentTime,
  isKeyframeLaneExpanded,
  onToggleKeyframeLane,
  onSnapGuideChange,
}: TrackRowProps) {
  const withHistory = useEditorStore((s) => s.withHistory);
  const clearSelection = useEditorStore((s) => s.clearSelection);

  const safeZoom = Number.isFinite(zoom) && zoom > 0 ? zoom : 60;

  const handleToggleFlag = (flag: TrackFlag) => {
    withHistory((manifest) => ({
      ...manifest,
      tracks: manifest.tracks.map((candidate) =>
        candidate.id === track.id
          ? toggleFlag(candidate, flag)
          : candidate
      ),
    }));
  };

  const maxLaneExtra = clips.reduce((max, clip) => {
    if (!isKeyframeLaneExpanded(clip)) return max;
    return Math.max(max, getKeyframeLaneHeight(clip));
  }, 0);
  const laneHeight =
    TRACK_LANE_PADDING * 2 + CLIP_HEIGHT + maxLaneExtra;
  const gridSize = Math.max(8, computeTickInterval(safeZoom) * safeZoom);

  return (
    <div
      data-testid={`track-row-${track.kind}`}
      data-track-kind={track.kind}
      className="flex"
      style={{ width: TRACK_HEADER_WIDTH + timelineWidth }}
    >
      <div
        className="sticky left-0 z-30 flex shrink-0 items-center gap-1 border-r px-1.5"
        style={{
          width: TRACK_HEADER_WIDTH,
          backgroundColor: track.hidden ? "var(--bg-canvas)" : "var(--bg-panel)",
          borderColor: "var(--border-subtle)",
          borderBottom: "1px solid var(--border-subtle)",
        }}
      >
        <span
          data-testid={`track-channel-${track.kind}`}
          className="w-3.5 shrink-0 text-center font-mono text-[10px] tabular-nums text-[var(--text-muted)]"
          aria-hidden="true"
        >
          {channelNumber ?? ""}
        </span>
        <span
          className="min-w-0 flex-1 truncate text-[11px] font-medium"
          title={track.name}
          style={{
            color: track.hidden
              ? "var(--text-muted)"
              : "var(--text-primary)",
          }}
        >
          {track.name}
        </span>
        <div className="flex shrink-0 items-center gap-0.5">
          <button
            type="button"
            aria-label={`Hide ${track.name}`}
            title={track.hidden ? `Show ${track.name}` : `Hide ${track.name}`}
            aria-pressed={track.hidden}
            onClick={() => handleToggleFlag("hidden")}
            className="flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-[3px] border transition-colors focus:outline-none"
            style={{
              borderColor: track.hidden
                ? "var(--border-subtle)"
                : "var(--accent-blue)",
              backgroundColor: track.hidden
                ? "transparent"
                : "var(--accent-blue)",
              color: "white",
            }}
          >
            {track.hidden ? null : (
              <Check size={10} strokeWidth={3} aria-hidden="true" />
            )}
          </button>
          <FlagButton
            label={`Lock ${track.name}`}
            pressed={track.locked}
            activeColor="var(--accent-amber)"
            icon={
              track.locked ? (
                <Lock size={10} aria-hidden="true" />
              ) : (
                <LockOpen size={10} aria-hidden="true" />
              )
            }
            onClick={() => handleToggleFlag("locked")}
          />
          <FlagButton
            label={`Mute ${track.name}`}
            pressed={track.muted}
            activeColor="var(--accent-danger)"
            icon={
              track.muted ? (
                <VolumeX size={10} aria-hidden="true" />
              ) : (
                <Volume2 size={10} aria-hidden="true" />
              )
            }
            onClick={() => handleToggleFlag("muted")}
          />
        </div>
      </div>

      <div
        data-testid={`track-lane-${track.kind}`}
        className="relative shrink-0"
        style={{
          width: timelineWidth,
          height: laneHeight,
          backgroundColor: track.hidden
            ? "var(--bg-canvas)"
            : "var(--bg-panel)",
          borderBottom: "1px solid var(--border-subtle)",
          backgroundImage:
            "linear-gradient(to right, color-mix(in srgb, var(--border-subtle) 50%, transparent) 1px, transparent 1px)",
          backgroundSize: `${gridSize}px 100%`,
        }}
        onMouseDown={(e) => {
          if (e.target === e.currentTarget && toolMode === "select") {
            clearSelection();
          }
        }}
      >
        {clips.map((clip) => (
          <ClipBlock
            key={clip.id}
            clip={clip}
            zoom={safeZoom}
            allClips={allClips}
            selected={selectedClipIds.includes(clip.id)}
            toolMode={toolMode}
            magnetEnabled={magnetEnabled}
            currentTime={currentTime}
            locked={track.locked}
            hidden={track.hidden}
            trackMuted={track.muted}
            keyframeLaneExpanded={isKeyframeLaneExpanded(clip)}
            onToggleKeyframeLane={onToggleKeyframeLane}
            onSnapGuideChange={onSnapGuideChange}
          />
        ))}
      </div>
    </div>
  );
}

export default TrackRow;
