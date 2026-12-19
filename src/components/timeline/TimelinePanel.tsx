import { useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { useEditorStore } from "../../store/useEditorStore";
import {
  TRACK_KIND_ORDER,
  type Clip,
  type Track,
  type TrackKind,
} from "../../types/project";
import { getKeyframedProperties } from "./KeyframeLane";
import { TimeRuler, TIME_RULER_HEIGHT } from "./TimeRuler";
import { TimelineToolbar } from "./TimelineToolbar";
import { TrackRow, TRACK_HEADER_WIDTH } from "./TrackRow";

const FALLBACK_TRACK_META: Record<
  TrackKind,
  { id: string; name: string }
> = {
  motion_gfx: { id: "track-motion", name: "Motion GFX" },
  b_cut: { id: "track-bcut", name: "B-Cut" },
  a_cut: { id: "track-acut", name: "A-Cut" },
  voice: { id: "track-voice", name: "Voice" },
  channel: { id: "track-channel", name: "Channel" },
};

function createFallbackTracks(): Track[] {
  return TRACK_KIND_ORDER.map((kind, order) => {
    const meta = FALLBACK_TRACK_META[kind];
    return {
      id: meta.id,
      kind,
      name: meta.name,
      muted: false,
      hidden: false,
      locked: false,
      order,
    };
  });
}

function formatPlayheadTime(time: number): string {
  if (!Number.isFinite(time) || time < 0) return "00:00.00";
  const minutes = Math.floor(time / 60);
  const seconds = time - minutes * 60;
  return `${String(minutes).padStart(2, "0")}:${seconds
    .toFixed(2)
    .padStart(5, "0")}`;
}

export interface TimelinePanelProps {
  onOpenSpeech?: () => void;
  onOpenTemplates?: () => void;
  footer?: ReactNode;
  className?: string;
}

export function TimelinePanel({
  onOpenSpeech,
  onOpenTemplates,
  footer,
  className,
}: TimelinePanelProps) {
  const manifest = useEditorStore((s) => s.manifest);
  const duration = useEditorStore((s) => s.duration);
  const currentTime = useEditorStore((s) => s.currentTime);
  const zoom = useEditorStore((s) => s.zoom);
  const toolMode = useEditorStore((s) => s.toolMode);
  const magnetEnabled = useEditorStore((s) => s.magnetEnabled);
  const showKeyframes = useEditorStore((s) => s.showKeyframes);
  const selectedClipIds = useEditorStore((s) => s.selectedClipIds);
  const setCurrentTime = useEditorStore((s) => s.setCurrentTime);

  const scrollRef = useRef<HTMLDivElement>(null);
  const [viewportWidth, setViewportWidth] = useState(1000);
  const [snapGuides, setSnapGuides] = useState<number[]>([]);
  const [collapsedKeyframeIds, setCollapsedKeyframeIds] = useState<
    Set<string>
  >(() => new Set());
  const [explicitExpandedKeyframeIds, setExplicitExpandedKeyframeIds] =
    useState<Set<string>>(() => new Set());

  useEffect(() => {
    const el = scrollRef.current;
    const update = () => {
      const width = el?.clientWidth ?? 0;
      if (width > 0) setViewportWidth(width);
    };
    update();
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined" && el) {
      observer = new ResizeObserver(update);
      observer.observe(el);
    } else if (typeof window !== "undefined") {
      window.addEventListener("resize", update);
    }
    return () => {
      if (observer) {
        observer.disconnect();
      } else if (typeof window !== "undefined") {
        window.removeEventListener("resize", update);
      }
    };
  }, []);

  const clips = useMemo<Clip[]>(
    () => manifest?.clips ?? [],
    [manifest]
  );

  const tracks = useMemo<Track[]>(() => {
    if (manifest && manifest.tracks.length > 0) {
      return [...manifest.tracks].sort((a, b) => a.order - b.order);
    }
    return createFallbackTracks();
  }, [manifest]);

  const safeZoom = Number.isFinite(zoom) && zoom > 0 ? zoom : 60;
  const laneViewportWidth = Math.max(240, viewportWidth - TRACK_HEADER_WIDTH);
  const contentSeconds = Math.max(duration, currentTime, 1) + 2;
  const timelineWidth = Math.max(
    Math.ceil(contentSeconds * safeZoom),
    laneViewportWidth
  );
  const rulerDuration = timelineWidth / safeZoom;

  const isKeyframeLaneExpanded = (clip: Clip): boolean => {
    if (!showKeyframes) return false;
    if (getKeyframedProperties(clip).length === 0) return false;
    if (collapsedKeyframeIds.has(clip.id)) return false;
    return (
      selectedClipIds.includes(clip.id) ||
      explicitExpandedKeyframeIds.has(clip.id)
    );
  };

  const handleToggleKeyframeLane = (clipId: string) => {
    const clip = clips.find((candidate) => candidate.id === clipId);
    const expanded = clip ? isKeyframeLaneExpanded(clip) : false;

    setCollapsedKeyframeIds((prev) => {
      const next = new Set(prev);
      if (expanded) next.add(clipId);
      else next.delete(clipId);
      return next;
    });
    setExplicitExpandedKeyframeIds((prev) => {
      const next = new Set(prev);
      if (expanded) next.delete(clipId);
      else next.add(clipId);
      return next;
    });
  };

  const handleSnapGuideChange = (guideTime: number | null) => {
    setSnapGuides(guideTime === null ? [] : [guideTime]);
  };

  return (
    <section
      aria-label="Timeline"
      data-testid="timeline-panel"
      className={`flex h-full min-h-[180px] w-full flex-col overflow-hidden ${
        className ?? ""
      }`}
      style={{
        backgroundColor: "var(--bg-panel)",
      }}
    >
      <TimelineToolbar
        onOpenSpeech={onOpenSpeech}
        onOpenTemplates={onOpenTemplates}
        viewportWidth={laneViewportWidth}
      />

      <div
        ref={scrollRef}
        data-testid="timeline-scroll"
        className="relative flex-1 overflow-auto"
        style={{ backgroundColor: "var(--bg-canvas)" }}
      >
        <div
          className="relative"
          style={{
            width: TRACK_HEADER_WIDTH + timelineWidth,
            minWidth: "100%",
          }}
        >
          <div className="flex">
            <div
              className="sticky left-0 z-30 flex shrink-0 items-center justify-between border-r border-b px-2.5"
              style={{
                width: TRACK_HEADER_WIDTH,
                height: TIME_RULER_HEIGHT,
                backgroundColor: "var(--bg-panel)",
                borderColor: "var(--border-subtle)",
              }}
            >
              <span
                className="text-xs font-semibold"
                style={{ color: "var(--text-muted)" }}
              >
                Timeline
              </span>
              <span
                className="tabular-nums text-[11px]"
                style={{
                  color: "var(--accent-amber)",
                  fontFamily: "var(--font-mono)",
                }}
              >
                {formatPlayheadTime(currentTime)}
              </span>
            </div>
            <div
              className="shrink-0"
              style={{ width: timelineWidth }}
            >
              <TimeRuler
                zoom={safeZoom}
                duration={rulerDuration}
                currentTime={currentTime}
                fps={manifest?.fps ?? 30}
                snapGuides={snapGuides}
                onSeek={setCurrentTime}
              />
            </div>
          </div>

          {tracks.map((track, index) => (
            <TrackRow
              key={track.id}
              track={track}
              channelNumber={tracks.length - index}
              clips={clips.filter((clip) => clip.trackId === track.id)}
              allClips={clips}
              zoom={safeZoom}
              timelineWidth={timelineWidth}
              selectedClipIds={selectedClipIds}
              toolMode={toolMode}
              magnetEnabled={magnetEnabled}
              currentTime={currentTime}
              isKeyframeLaneExpanded={isKeyframeLaneExpanded}
              onToggleKeyframeLane={handleToggleKeyframeLane}
              onSnapGuideChange={handleSnapGuideChange}
            />
          ))}

          <div
            data-testid="timeline-playhead"
            aria-hidden="true"
            className="pointer-events-none absolute top-0 bottom-0 z-[20]"
            style={{
              left: TRACK_HEADER_WIDTH + currentTime * safeZoom,
              width: 1,
              backgroundColor: "var(--accent-blue)",
              boxShadow:
                "0 0 6px color-mix(in srgb, var(--accent-blue) 60%, transparent)",
            }}
          />

          {snapGuides.map((guide, index) => (
            <div
              key={`snap-guide-${guide}-${index}`}
              data-testid="timeline-snap-guide"
              data-snap-guide={guide}
              aria-hidden="true"
              className="pointer-events-none absolute top-0 bottom-0 z-[19]"
              style={{
                left: TRACK_HEADER_WIDTH + guide * safeZoom,
                borderLeft: "1px dashed var(--accent-amber)",
                opacity: 0.9,
              }}
            />
          ))}
        </div>
      </div>

      {footer}
    </section>
  );
}

export default TimelinePanel;
