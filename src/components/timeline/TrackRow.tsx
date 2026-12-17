import type { ReactNode } from "react";
import {
  Eye,
  EyeOff,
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
  TRACK_COLOR_VAR,
  TRACK_LANE_PADDING,
} from "./ClipBlock";
import { getKeyframeLaneHeight } from "./KeyframeLane";
import { computeTickInterval } from "./TimeRuler";

export const TRACK_HEADER_WIDTH = 148;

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
      className="flex h-5 w-5 items-center justify-center rounded border text-[10px] transition-colors hover:bg-[var(--bg-elevated)] focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--accent-amber)]"
      style={{
        color: pressed ? activeColor : "var(--text-muted)",
        backgroundColor: pressed
          ? `color-mix(in srgb, ${activeColor} 16%, transparent)`
          : "transparent",
        borderColor: pressed ? activeColor : "var(--border-subtle)",
      }}
    >
      {icon}
    </button>
  );
}

export interface TrackRowProps {
  track: Track;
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

  const color = TRACK_COLOR_VAR[track.kind] ?? "var(--track-bcut)";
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
        className="sticky left-0 z-30 flex shrink-0 flex-col justify-center gap-1.5 border-r px-2.5"
        style={{
          width: TRACK_HEADER_WIDTH,
          backgroundColor: track.hidden ? "var(--bg-canvas)" : "var(--bg-panel)",
          borderColor: "var(--border-subtle)",
          borderBottom: "1px solid var(--border-subtle)",
        }}
      >
        <div className="flex min-w-0 items-center gap-1.5">
          <span
            aria-hidden="true"
            className="h-3.5 w-1 shrink-0 rounded-full"
            style={{
              backgroundColor: color,
              opacity: track.hidden ? 0.4 : 1,
            }}
          />
          <span
            className="truncate text-[11px] font-semibold tracking-wide"
            style={{
              color: track.hidden
                ? "var(--text-muted)"
                : "var(--text-primary)",
            }}
          >
            {track.name}
          </span>
        </div>
        <div className="flex items-center gap-1">
          <FlagButton
            label={`Mute ${track.name}`}
            pressed={track.muted}
            activeColor="var(--accent-danger)"
            icon={
              track.muted ? <VolumeX size={11} /> : <Volume2 size={11} />
            }
            onClick={() => handleToggleFlag("muted")}
          />
          <FlagButton
            label={`Hide ${track.name}`}
            pressed={track.hidden}
            activeColor="var(--accent-amber)"
            icon={
              track.hidden ? <EyeOff size={11} /> : <Eye size={11} />
            }
            onClick={() => handleToggleFlag("hidden")}
          />
          <FlagButton
            label={`Lock ${track.name}`}
            pressed={track.locked}
            activeColor="var(--accent-amber)"
            icon={
              track.locked ? (
                <Lock size={11} />
              ) : (
                <LockOpen size={11} />
              )
            }
            onClick={() => handleToggleFlag("locked")}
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
