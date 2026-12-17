import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Film } from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";
import type { Clip, ProjectManifest } from "../../types/project";
import { resolveClipStateAtTime } from "../../engine/keyframes";
import { renderMotion } from "../../engine/motionRunner";
import { getTimelineDuration } from "../../engine/timelineOps";
import { BUILTIN_TEMPLATES } from "../../templates/builtinTemplates";
import { convertFileSrc } from "../../lib/tauriBridge";
import type { ZoomMode } from "./TransportBar";

export type AspectRatioPreset = "16:9" | "9:16" | "1:1";
export type AspectRatioOption = AspectRatioPreset | "project";

export interface VideoStageProps {
  /** Overrides the manifest from the store (undefined uses the store). */
  manifest?: ProjectManifest | null;
  /** Map of motion module path -> TypeScript source. */
  motionSources?: Record<string, string>;
  /** Aspect override; defaults to the manifest dimensions. */
  aspectRatio?: AspectRatioOption;
  zoom?: ZoomMode;
  showSafeZones?: boolean;
  className?: string;
}

export interface MotionDiagnostic {
  clipId: string;
  clipName: string;
  modulePath: string;
  ok: boolean;
  error: string | null;
}

export interface DrawMotionFrameOptions {
  ctx: CanvasRenderingContext2D;
  manifest: ProjectManifest;
  time: number;
  motionSources?: Record<string, string>;
  width?: number;
  height?: number;
  showSafeZones?: boolean;
  selectedClipIds?: readonly string[];
  drawPlaceholders?: boolean;
}

const BOUNDARY_EPSILON = 1e-9;
const MOTION_ACCENT = "#38BDF8";
const AMBER_ACCENT = "#F59E0B";

function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.min(max, Math.max(min, value));
}

function formatErrorMessage(error: unknown): string {
  if (error instanceof Error) {
    return error.message || error.name || "Unknown error";
  }
  if (typeof error === "string") return error || "Unknown error";
  try {
    return String(error);
  } catch {
    return "Unknown error";
  }
}

/**
 * Return clips active on the timeline at `time`.
 * Intervals are half-open: a clip is active for
 * `[timelineStart, timelineStart + duration)`.
 */
export function resolveActiveClips(
  clips: readonly Clip[],
  time: number
): Clip[] {
  if (!Array.isArray(clips) || clips.length === 0) return [];
  if (typeof time !== "number" || !Number.isFinite(time)) return [];
  const active: Clip[] = [];
  for (const clip of clips) {
    if (!clip) continue;
    const start = clip.timelineStart;
    const duration = clip.duration;
    if (!Number.isFinite(start) || !Number.isFinite(duration) || duration <= 0) {
      continue;
    }
    const end = start + duration;
    if (time >= start - BOUNDARY_EPSILON && time < end - BOUNDARY_EPSILON) {
      active.push(clip);
    }
  }
  return active;
}

/** Alias for {@link resolveActiveClips}. */
export const findActiveClipsAtTime = resolveActiveClips;

/** True when the clip's track is hidden from the preview compositor. */
export function isClipOnHiddenTrack(
  clip: Clip,
  manifest: ProjectManifest | null | undefined
): boolean {
  if (!manifest) return false;
  const track = manifest.tracks.find((entry) => entry.id === clip.trackId);
  return Boolean(track?.hidden);
}

function basename(path: string): string {
  const parts = path.replace(/\\/g, "/").split("/");
  return parts[parts.length - 1] || path;
}

function stripExtension(name: string): string {
  return name.replace(/\.(ts|tsx|js|jsx)$/i, "");
}

/**
 * Resolve the TypeScript source for a motion_gfx clip.
 * Looks in the explicit `motionSources` map first, then manifest template
 * metadata and finally the built-in templates.
 */
export function resolveMotionSource(
  clip: Clip,
  motionSources?: Record<string, string>,
  manifest?: ProjectManifest | null
): string | null {
  const modulePath = clip.motionModule?.trim();
  if (!modulePath) return null;
  const normalized = modulePath.replace(/\\/g, "/").replace(/^\.\//, "");
  const base = basename(normalized);
  const stem = stripExtension(base);

  if (motionSources) {
    const candidateKeys = [
      modulePath,
      normalized,
      base,
      stem,
      `motion/${base}`,
      `motion/${stem}.ts`,
    ];
    for (const key of candidateKeys) {
      const direct = motionSources[key];
      if (typeof direct === "string" && direct.trim().length > 0) {
        return direct;
      }
    }
    for (const [key, value] of Object.entries(motionSources)) {
      const normalizedKey = key.replace(/\\/g, "/").replace(/^\.\//, "");
      if (
        normalizedKey === normalized &&
        typeof value === "string" &&
        value.trim().length > 0
      ) {
        return value;
      }
    }
  }

  if (manifest) {
    const meta = manifest.templates.find((template) => {
      if (!template) return false;
      const metaPath = template.modulePath
        ? template.modulePath.replace(/\\/g, "/").replace(/^\.\//, "")
        : "";
      return (
        metaPath === normalized ||
        (metaPath !== "" && basename(metaPath) === base) ||
        template.id === modulePath ||
        template.id === stem
      );
    });
    if (meta && typeof meta.source === "string" && meta.source.trim().length > 0) {
      return meta.source;
    }
  }

  const builtin = BUILTIN_TEMPLATES.find((template) => {
    const templatePath = template.modulePath.replace(/^\.\//, "");
    return (
      templatePath === normalized ||
      templatePath === `motion/${normalized}` ||
      templatePath === `motion/${base}` ||
      templatePath === `motion/${stem}.ts` ||
      basename(templatePath) === base ||
      template.id === modulePath ||
      template.id === normalized ||
      template.id === stem
    );
  });
  return builtin?.source ?? null;
}

function drawDashedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  color: string,
  lineWidth: number,
  dash: number[]
): void {
  try {
    ctx.strokeStyle = color;
    ctx.lineWidth = lineWidth;
    if (typeof ctx.setLineDash === "function") ctx.setLineDash(dash);
    ctx.strokeRect(x, y, width, height);
  } catch {
    // Broken/partial canvas contexts are ignored.
  }
}

function drawSafeZones(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number
): void {
  try {
    ctx.save();
    const line = Math.max(1, Math.min(width, height) / 540);
    drawDashedRect(
      ctx,
      width * 0.05,
      height * 0.05,
      width * 0.9,
      height * 0.9,
      "rgba(241, 245, 249, 0.55)",
      line,
      [10, 8]
    );
    drawDashedRect(
      ctx,
      width * 0.1,
      height * 0.1,
      width * 0.8,
      height * 0.8,
      "rgba(245, 158, 11, 0.65)",
      line,
      [8, 6]
    );
    if (typeof ctx.setLineDash === "function") ctx.setLineDash([]);
    ctx.strokeStyle = "rgba(241, 245, 249, 0.28)";
    ctx.lineWidth = line;
    ctx.beginPath();
    ctx.moveTo(width / 2, 0);
    ctx.lineTo(width / 2, height);
    ctx.moveTo(0, height / 2);
    ctx.lineTo(width, height / 2);
    ctx.stroke();
    ctx.restore();
  } catch {
    try {
      ctx.restore();
    } catch {
      // ignore
    }
  }
}

function drawMotionPlaceholder(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  label: string
): void {
  try {
    if (typeof ctx.save !== "function") return;
    ctx.save();
    const boxW = width * 0.56;
    const boxH = Math.max(60, height * 0.16);
    const boxX = (width - boxW) / 2;
    const boxY = (height - boxH) / 2;
    drawDashedRect(
      ctx,
      boxX,
      boxY,
      boxW,
      boxH,
      MOTION_ACCENT,
      Math.max(2, Math.min(width, height) / 480),
      [12, 8]
    );
    if (typeof ctx.fillText === "function") {
      if (typeof ctx.setLineDash === "function") ctx.setLineDash([]);
      ctx.fillStyle = MOTION_ACCENT;
      ctx.font = `600 ${Math.max(16, Math.round(height * 0.034))}px "Inter", system-ui, sans-serif`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(
        label.length > 42 ? `${label.slice(0, 41)}…` : label,
        width / 2,
        height / 2
      );
    }
    ctx.restore();
  } catch {
    try {
      ctx.restore();
    } catch {
      // ignore
    }
  }
}

/**
 * Clear and render one compositor overlay frame (motion graphics, safe zones
 * and selection outline) at `time` on the supplied Canvas2D context.
 * Shared by the live preview and the export overlay PNG pass.
 */
export function drawMotionFrame(
  options: DrawMotionFrameOptions
): MotionDiagnostic[] {
  const {
    ctx,
    manifest,
    time,
    motionSources,
    showSafeZones = false,
    selectedClipIds,
    drawPlaceholders = true,
  } = options;
  const width =
    Number.isFinite(options.width) && (options.width ?? 0) > 0
      ? Math.round(options.width as number)
      : Number.isFinite(manifest.width) && manifest.width > 0
        ? Math.round(manifest.width)
        : 1920;
  const height =
    Number.isFinite(options.height) && (options.height ?? 0) > 0
      ? Math.round(options.height as number)
      : Number.isFinite(manifest.height) && manifest.height > 0
        ? Math.round(manifest.height)
        : 1080;

  try {
    ctx.clearRect(0, 0, width, height);
  } catch {
    // ignore clearing failures on partial contexts
  }

  const diagnostics: MotionDiagnostic[] = [];
  const activeClips = resolveActiveClips(manifest.clips, time).filter(
    (clip) => !isClipOnHiddenTrack(clip, manifest)
  );
  const motionClips = activeClips.filter((clip) => clip.kind === "motion_gfx");

  for (const clip of motionClips) {
    const localTime = Math.max(
      0,
      Math.min(clip.duration, time - clip.timelineStart)
    );
    const resolved = resolveClipStateAtTime(clip, localTime);
    const transform = {
      x: Number.isFinite(resolved.transform.x) ? resolved.transform.x : 0,
      y: Number.isFinite(resolved.transform.y) ? resolved.transform.y : 0,
      scale: Number.isFinite(resolved.transform.scale)
        ? resolved.transform.scale
        : 1,
      rotation: Number.isFinite(resolved.transform.rotation)
        ? resolved.transform.rotation
        : 0,
      opacity: clamp(resolved.transform.opacity, 0, 1),
    };
    const source = resolveMotionSource(clip, motionSources, manifest);
    const modulePath = clip.motionModule ?? "";

    if (!source) {
      if (drawPlaceholders) {
        const saved = { ok: false };
        try {
          if (typeof ctx.save === "function") {
            ctx.save();
            saved.ok = true;
            ctx.translate(width / 2 + transform.x, height / 2 + transform.y);
            ctx.rotate((transform.rotation * Math.PI) / 180);
            ctx.scale(transform.scale, transform.scale);
            ctx.translate(-width / 2, -height / 2);
            drawMotionPlaceholder(
              ctx,
              width,
              height,
              `${clip.name} — no motion source`
            );
          }
        } catch {
          // ignore
        } finally {
          if (saved.ok) {
            try {
              ctx.restore();
            } catch {
              // ignore
            }
          }
        }
      }
      diagnostics.push({
        clipId: clip.id,
        clipName: clip.name,
        modulePath,
        ok: false,
        error: `No motion source found for ${modulePath || clip.name}`,
      });
      continue;
    }

    let saved = false;
    let outcome: { ok: boolean; error: string | null } = {
      ok: false,
      error: "Motion render failed",
    };
    try {
      if (typeof ctx.save === "function") {
        ctx.save();
        saved = true;
      }
      ctx.globalAlpha = transform.opacity;
      ctx.translate(width / 2 + transform.x, height / 2 + transform.y);
      ctx.rotate((transform.rotation * Math.PI) / 180);
      ctx.scale(transform.scale, transform.scale);
      ctx.translate(-width / 2, -height / 2);
      outcome = renderMotion(ctx, source, {
        width,
        height,
        time: localTime,
        duration: clip.duration,
        progress:
          clip.duration > 0 ? clamp(localTime / clip.duration, 0, 1) : 0,
        props: resolved.props,
      });
    } catch (error) {
      outcome = { ok: false, error: formatErrorMessage(error) };
    } finally {
      if (saved) {
        try {
          ctx.restore();
        } catch {
          // ignore
        }
      }
    }

    diagnostics.push({
      clipId: clip.id,
      clipName: clip.name,
      modulePath,
      ok: outcome.ok,
      error: outcome.error,
    });
  }

  if (showSafeZones) {
    drawSafeZones(ctx, width, height);
  }

  if (selectedClipIds && selectedClipIds.length > 0) {
    const selectedSet = new Set(selectedClipIds);
    const selectedActive = activeClips.filter((clip) =>
      selectedSet.has(clip.id)
    );
    for (const clip of selectedActive) {
      const localTime = Math.max(
        0,
        Math.min(clip.duration, time - clip.timelineStart)
      );
      const resolved = resolveClipStateAtTime(clip, localTime);
      const transform = resolved.transform;
      try {
        if (typeof ctx.save !== "function") continue;
        ctx.save();
        ctx.globalAlpha = 1;
        ctx.translate(
          width / 2 + (Number.isFinite(transform.x) ? transform.x : 0),
          height / 2 + (Number.isFinite(transform.y) ? transform.y : 0)
        );
        ctx.rotate(
          ((Number.isFinite(transform.rotation) ? transform.rotation : 0) *
            Math.PI) /
            180
        );
        const scale = Number.isFinite(transform.scale) ? transform.scale : 1;
        ctx.scale(scale, scale);
        drawDashedRect(
          ctx,
          -width / 2,
          -height / 2,
          width,
          height,
          AMBER_ACCENT,
          Math.max(2, Math.min(width, height) / 360),
          [14, 9]
        );
        ctx.restore();
      } catch {
        try {
          ctx.restore();
        } catch {
          // ignore
        }
      }
    }
  }

  return diagnostics;
}

interface MediaSyncOptions {
  sourceTime: number;
  isPlaying: boolean;
  muted: boolean;
  volume: number;
}

function useMediaSync<T extends HTMLMediaElement>(options: MediaSyncOptions) {
  const ref = useRef<T | null>(null);
  const latestRef = useRef(options);
  latestRef.current = options;

  const sync = () => {
    const element = ref.current;
    if (!element) return;
    const latest = latestRef.current;
    try {
      if (element.muted !== latest.muted) {
        element.muted = latest.muted;
      }
      const targetVolume = clamp(latest.volume, 0, 1);
      if (element.volume !== targetVolume) {
        try {
          element.volume = targetVolume;
        } catch {
          // volume can be read-only in some environments
        }
      }
      // jsdom leaves readyState at 0; only touch seeking/playback once media
      // metadata is actually available.
      if (
        typeof element.readyState === "number" &&
        element.readyState >= 1 &&
        Number.isFinite(latest.sourceTime)
      ) {
        const targetTime = Math.max(0, latest.sourceTime);
        if (
          Number.isFinite(element.currentTime) &&
          Math.abs(element.currentTime - targetTime) > 0.05
        ) {
          try {
            element.currentTime = targetTime;
          } catch {
            // seeking can fail before metadata is ready
          }
        }
      }
      if (latest.isPlaying) {
        if (
          typeof element.readyState === "number" &&
          element.readyState >= 2 &&
          element.paused !== false
        ) {
          try {
            const playResult = element.play() as Promise<void> | undefined;
            if (playResult && typeof playResult.catch === "function") {
              playResult.catch(() => {});
            }
          } catch {
            // Autoplay / media errors are non-fatal for the preview.
          }
        }
      } else if (element.paused === false) {
        try {
          element.pause();
        } catch {
          // ignore
        }
      }
    } catch {
      // Media synchronization is always best-effort.
    }
  };

  useEffect(() => {
    sync();
  });

  return { ref, sync };
}

interface VideoMediaLayerProps {
  clip: Clip;
  sourceTime: number;
  isPlaying: boolean;
  muted: boolean;
  volume: number;
  style: CSSProperties;
  onError: () => void;
}

function VideoMediaLayer({
  clip,
  sourceTime,
  isPlaying,
  muted,
  volume,
  style,
  onError,
}: VideoMediaLayerProps) {
  const { ref, sync } = useMediaSync<HTMLVideoElement>({
    sourceTime,
    isPlaying,
    muted,
    volume,
  });
  const src = convertFileSrc(clip.sourcePath ?? "");
  return (
    <video
      ref={ref}
      src={src}
      muted={muted}
      playsInline
      preload="auto"
      className="absolute inset-0 h-full w-full object-cover"
      style={style}
      onLoadedMetadata={sync}
      onLoadedData={sync}
      onCanPlay={sync}
      onError={onError}
      data-clip-id={clip.id}
      data-testid={`video-layer-${clip.id}`}
    />
  );
}

interface AudioMediaLayerProps {
  clip: Clip;
  sourceTime: number;
  isPlaying: boolean;
  muted: boolean;
  volume: number;
}

function AudioMediaLayer({
  clip,
  sourceTime,
  isPlaying,
  muted,
  volume,
}: AudioMediaLayerProps) {
  const { ref, sync } = useMediaSync<HTMLAudioElement>({
    sourceTime,
    isPlaying,
    muted,
    volume,
  });
  const src = convertFileSrc(clip.sourcePath ?? "");
  return (
    <audio
      ref={ref}
      src={src}
      muted={muted}
      preload="auto"
      className="hidden"
      onLoadedMetadata={sync}
      onLoadedData={sync}
      onCanPlay={sync}
      data-clip-id={clip.id}
      data-testid={`audio-layer-${clip.id}`}
    />
  );
}

interface ResolvedDimensions {
  width: number;
  height: number;
  ratioLabel: string;
}

function resolveStageDimensions(
  manifest: ProjectManifest | null | undefined,
  aspectRatio: AspectRatioOption
): ResolvedDimensions {
  const baseWidth =
    manifest && Number.isFinite(manifest.width) && manifest.width > 0
      ? Math.round(manifest.width)
      : 1920;
  const baseHeight =
    manifest && Number.isFinite(manifest.height) && manifest.height > 0
      ? Math.round(manifest.height)
      : 1080;

  let width = baseWidth;
  let height = baseHeight;
  let preset: AspectRatioPreset | null = null;

  if (aspectRatio === "16:9") {
    preset = "16:9";
    width = Math.max(baseWidth, baseHeight);
    height = Math.max(1, Math.round((width * 9) / 16));
  } else if (aspectRatio === "9:16") {
    preset = "9:16";
    height = Math.max(baseWidth, baseHeight);
    width = Math.max(1, Math.round((height * 9) / 16));
  } else if (aspectRatio === "1:1") {
    preset = "1:1";
    const size = Math.max(1, Math.min(baseWidth, baseHeight));
    width = size;
    height = size;
  }

  if (preset) {
    return { width, height, ratioLabel: preset };
  }

  const ratio = width / height;
  let ratioLabel = `${width}:${height}`;
  if (Math.abs(ratio - 16 / 9) < 0.01) ratioLabel = "16:9";
  else if (Math.abs(ratio - 9 / 16) < 0.01) ratioLabel = "9:16";
  else if (Math.abs(ratio - 1) < 0.01) ratioLabel = "1:1";
  return { width, height, ratioLabel };
}

export function VideoStage({
  manifest: manifestProp,
  motionSources,
  aspectRatio = "project",
  zoom = "fit",
  showSafeZones = false,
  className,
}: VideoStageProps) {
  const storeManifest = useEditorStore((state) => state.manifest);
  const manifest = manifestProp === undefined ? storeManifest : manifestProp;
  const currentTime = useEditorStore((state) => state.currentTime);
  const isPlaying = useEditorStore((state) => state.isPlaying);
  const storeDuration = useEditorStore((state) => state.duration);
  const storeVolume = useEditorStore((state) => state.volume);
  const storeMuted = useEditorStore((state) => state.muted);
  const selectedClipIds = useEditorStore((state) => state.selectedClipIds);
  const updateClipTransform = useEditorStore(
    (state) => state.updateClipTransform
  );

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const dragRef = useRef<{
    clipId: string;
    startClientX: number;
    startClientY: number;
    startX: number;
    startY: number;
    scaleX: number;
    scaleY: number;
    lastX: number;
    lastY: number;
  } | null>(null);
  const dragListenersRef = useRef<{
    move: (event: MouseEvent) => void;
    up: () => void;
  } | null>(null);

  const [containerSize, setContainerSize] = useState({ width: 0, height: 0 });
  const [canvasAvailable, setCanvasAvailable] = useState(true);
  const [diagnostics, setDiagnostics] = useState<MotionDiagnostic[]>([]);
  const lastDiagnosticsKeyRef = useRef("");
  const [dragging, setDragging] = useState(false);
  const [mediaErrors, setMediaErrors] = useState<Record<string, boolean>>({});

  const dimensions = useMemo(
    () => resolveStageDimensions(manifest, aspectRatio),
    [manifest, aspectRatio]
  );
  const effectiveWidth = dimensions.width;
  const effectiveHeight = dimensions.height;
  const effectiveFps =
    manifest && Number.isFinite(manifest.fps) && manifest.fps > 0
      ? manifest.fps
      : 30;
  const timelineDuration = useMemo(() => {
    if (manifest) return getTimelineDuration(manifest.clips);
    return Number.isFinite(storeDuration) && storeDuration > 0
      ? storeDuration
      : 0;
  }, [manifest, storeDuration]);

  // Measure the available monitor area for fit / 50% / 100% sizing.
  useEffect(() => {
    const element = containerRef.current;
    if (!element) return;

    const measure = () => {
      try {
        const rect = element.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          setContainerSize((prev) => {
            const w = Math.round(rect.width);
            const h = Math.round(rect.height);
            return prev.width === w && prev.height === h
              ? prev
              : { width: w, height: h };
          });
        }
      } catch {
        // ignore measurement failures
      }
    };

    measure();
    if (typeof ResizeObserver !== "undefined") {
      const observer = new ResizeObserver(measure);
      observer.observe(element);
      return () => observer.disconnect();
    }
    if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
      window.addEventListener("resize", measure);
      return () => window.removeEventListener("resize", measure);
    }
    return undefined;
  }, []);

  // requestAnimationFrame transport clock (with setTimeout fallback).
  useEffect(() => {
    if (!isPlaying || timelineDuration <= 0) return;
    let cancelled = false;
    let rafId: number | null = null;
    let timeoutId: ReturnType<typeof setTimeout> | null = null;
    let lastTimestamp: number | null = null;

    const now = () =>
      typeof performance !== "undefined" && typeof performance.now === "function"
        ? performance.now()
        : Date.now();

    const hasRaf =
      typeof window !== "undefined" &&
      typeof window.requestAnimationFrame === "function";

    const schedule = () => {
      if (cancelled) return;
      if (hasRaf) {
        rafId = window.requestAnimationFrame(tick);
      } else if (typeof setTimeout === "function") {
        timeoutId = setTimeout(() => tick(now()), 1000 / 60);
      }
    };

    const tick = (timestamp: number) => {
      if (cancelled) return;
      const state = useEditorStore.getState();
      if (!state.isPlaying) return;

      const durationValue = timelineDuration;
      if (durationValue <= 0) return;

      if (lastTimestamp === null) lastTimestamp = timestamp;
      let delta = (timestamp - lastTimestamp) / 1000;
      lastTimestamp = timestamp;
      if (!Number.isFinite(delta) || delta < 0) delta = 0;
      // Avoid jumping far ahead after a tab switch / long stall.
      if (delta > 0.25) delta = 0.25;

      const rawNext = state.currentTime + delta;
      if (rawNext >= durationValue) {
        if (state.loop && durationValue > 0) {
          const wrapped = rawNext % durationValue;
          state.setCurrentTime(wrapped);
        } else {
          state.setCurrentTime(durationValue);
          state.pause();
          return;
        }
      } else {
        state.setCurrentTime(rawNext);
      }
      schedule();
    };

    schedule();

    return () => {
      cancelled = true;
      if (rafId !== null && typeof window !== "undefined" && typeof window.cancelAnimationFrame === "function") {
        try {
          window.cancelAnimationFrame(rafId);
        } catch {
          // ignore
        }
      }
      if (timeoutId !== null) {
        try {
          clearTimeout(timeoutId);
        } catch {
          // ignore
        }
      }
    };
  }, [isPlaying, timelineDuration]);

  // Track map + active clip resolution.
  const tracksById = useMemo(
    () =>
      new Map(
        (manifest?.tracks ?? []).map((track) => [track.id, track] as const)
      ),
    [manifest]
  );

  const activeClips = useMemo(
    () => (manifest ? resolveActiveClips(manifest.clips, currentTime) : []),
    [manifest, currentTime]
  );

  const activeVideoClips = useMemo(
    () =>
      activeClips
        .filter(
          (clip) =>
            (clip.kind === "a_cut" || clip.kind === "b_cut") &&
            !isClipOnHiddenTrack(clip, manifest)
        )
        .sort((a, b) => {
          if (a.kind === b.kind) return 0;
          return a.kind === "a_cut" ? -1 : 1;
        }),
    [activeClips, manifest]
  );

  const activeVoiceClips = useMemo(
    () =>
      activeClips.filter(
        (clip) =>
          clip.kind === "voice" && !isClipOnHiddenTrack(clip, manifest)
      ),
    [activeClips, manifest]
  );

  // Draw the Canvas2D motion-graphics overlay + safe zones + selection.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let ctx: CanvasRenderingContext2D | null = null;
    try {
      ctx = canvas.getContext("2d");
    } catch {
      ctx = null;
    }
    if (!ctx) {
      setCanvasAvailable((prev) => (prev ? false : prev));
      return;
    }
    setCanvasAvailable((prev) => (prev ? prev : true));

    if (!manifest) {
      try {
        ctx.clearRect(0, 0, effectiveWidth, effectiveHeight);
      } catch {
        // ignore
      }
      if (lastDiagnosticsKeyRef.current !== "") {
        lastDiagnosticsKeyRef.current = "";
        setDiagnostics([]);
      }
      return;
    }

    let nextDiagnostics: MotionDiagnostic[] = [];
    try {
      nextDiagnostics = drawMotionFrame({
        ctx,
        manifest,
        time: currentTime,
        motionSources,
        width: effectiveWidth,
        height: effectiveHeight,
        showSafeZones,
        selectedClipIds,
        drawPlaceholders: true,
      });
    } catch {
      nextDiagnostics = [];
    }

    const key = nextDiagnostics
      .map(
        (entry) =>
          `${entry.clipId}:${entry.ok ? "1" : "0"}:${entry.error ?? ""}`
      )
      .join("|");
    if (key !== lastDiagnosticsKeyRef.current) {
      lastDiagnosticsKeyRef.current = key;
      setDiagnostics(nextDiagnostics);
    }
  }, [
    manifest,
    currentTime,
    motionSources,
    effectiveWidth,
    effectiveHeight,
    showSafeZones,
    selectedClipIds,
  ]);

  const selectedActiveClip = useMemo(() => {
    if (!manifest || selectedClipIds.length === 0) return null;
    for (const id of selectedClipIds) {
      const clip = activeClips.find(
        (candidate) =>
          candidate.id === id && !isClipOnHiddenTrack(candidate, manifest)
      );
      if (clip) return clip;
    }
    return null;
  }, [manifest, selectedClipIds, activeClips]);

  // Interactive canvas drag: reposition the selected clip's transform x/y.
  const applyDragMove = (rawClientX: number, rawClientY: number) => {
    const drag = dragRef.current;
    if (!drag) return;
    const clientX = Number.isFinite(rawClientX) ? rawClientX : 0;
    const clientY = Number.isFinite(rawClientY) ? rawClientY : 0;
    const dx = (clientX - drag.startClientX) * drag.scaleX;
    const dy = (clientY - drag.startClientY) * drag.scaleY;
    const nextX = Math.round((drag.startX + dx) * 100) / 100;
    const nextY = Math.round((drag.startY + dy) * 100) / 100;
    if (!Number.isFinite(nextX) || !Number.isFinite(nextY)) return;
    if (nextX === drag.lastX && nextY === drag.lastY) return;
    drag.lastX = nextX;
    drag.lastY = nextY;
    updateClipTransform(drag.clipId, { x: nextX, y: nextY });
  };

  const detachDragListeners = () => {
    const listeners = dragListenersRef.current;
    if (!listeners || typeof window === "undefined") {
      dragListenersRef.current = null;
      return;
    }
    try {
      window.removeEventListener("pointermove", listeners.move);
      window.removeEventListener("pointerup", listeners.up);
      window.removeEventListener("pointercancel", listeners.up);
      window.removeEventListener("mousemove", listeners.move);
      window.removeEventListener("mouseup", listeners.up);
    } catch {
      // ignore
    }
    dragListenersRef.current = null;
  };

  const finishDrag = () => {
    dragRef.current = null;
    setDragging(false);
    detachDragListeners();
  };

  useEffect(() => {
    return () => {
      detachDragListeners();
    };
  }, []);

  const startDrag = (
    rawClientX: number,
    rawClientY: number,
    element: HTMLCanvasElement,
    pointerId?: number
  ) => {
    if (!selectedActiveClip) return;
    if (dragListenersRef.current) detachDragListeners();

    let rect = { width: 0, height: 0 };
    try {
      const measured = element.getBoundingClientRect();
      rect = { width: measured.width, height: measured.height };
    } catch {
      rect = { width: 0, height: 0 };
    }
    const scaleX = rect.width > 0 ? effectiveWidth / rect.width : 1;
    const scaleY = rect.height > 0 ? effectiveHeight / rect.height : 1;
    const baseX = selectedActiveClip.transform.x;
    const baseY = selectedActiveClip.transform.y;
    const clientX = Number.isFinite(rawClientX) ? rawClientX : 0;
    const clientY = Number.isFinite(rawClientY) ? rawClientY : 0;
    dragRef.current = {
      clipId: selectedActiveClip.id,
      startClientX: clientX,
      startClientY: clientY,
      startX: Number.isFinite(baseX) ? baseX : 0,
      startY: Number.isFinite(baseY) ? baseY : 0,
      scaleX,
      scaleY,
      lastX: Number.isFinite(baseX) ? baseX : 0,
      lastY: Number.isFinite(baseY) ? baseY : 0,
    };
    setDragging(true);

    try {
      if (
        typeof element.setPointerCapture === "function" &&
        typeof pointerId === "number"
      ) {
        element.setPointerCapture(pointerId);
      }
    } catch {
      // pointer capture is optional
    }

    // Window-level listeners keep the drag alive outside the canvas (and
    // work with synthetic pointer events that don't implement capture).
    if (
      typeof window !== "undefined" &&
      typeof window.addEventListener === "function"
    ) {
      const move = (nativeEvent: MouseEvent) => {
        applyDragMove(nativeEvent.clientX, nativeEvent.clientY);
      };
      const up = () => {
        finishDrag();
      };
      dragListenersRef.current = { move, up };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", up);
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", up);
    }
  };

  const handlePointerDown = (event: ReactPointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    startDrag(event.clientX, event.clientY, canvas, event.pointerId);
  };

  const handleMouseDown = (event: ReactMouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    startDrag(event.clientX, event.clientY, canvas);
  };

  const handlePointerMove = (event: ReactPointerEvent<HTMLCanvasElement>) => {
    if (!dragRef.current) return;
    applyDragMove(event.clientX, event.clientY);
  };

  const handleMouseMove = (event: ReactMouseEvent<HTMLCanvasElement>) => {
    if (!dragRef.current) return;
    applyDragMove(event.clientX, event.clientY);
  };

  const handlePointerUp = () => {
    if (dragRef.current) finishDrag();
  };

  const handleMouseUp = () => {
    if (dragRef.current) finishDrag();
  };

  const stageStyle = useMemo<CSSProperties>(() => {
    const ratio = `${effectiveWidth} / ${effectiveHeight}`;
    if (containerSize.width > 0 && containerSize.height > 0) {
      const availableWidth = Math.max(64, containerSize.width - 24);
      const availableHeight = Math.max(64, containerSize.height - 24);
      let scale: number;
      if (zoom === "fit") {
        scale = Math.min(
          availableWidth / effectiveWidth,
          availableHeight / effectiveHeight
        );
        scale = Math.max(0.01, scale);
      } else if (zoom === "50") {
        scale = 0.5;
      } else {
        scale = 1;
      }
      return {
        width: `${Math.max(1, Math.round(effectiveWidth * scale))}px`,
        height: `${Math.max(1, Math.round(effectiveHeight * scale))}px`,
        aspectRatio: ratio,
      };
    }
    return {
      width: zoom === "50" ? "50%" : "100%",
      aspectRatio: ratio,
      maxHeight: "100%",
    };
  }, [containerSize, zoom, effectiveWidth, effectiveHeight]);

  const motionErrors = diagnostics.filter((entry) => !entry.ok);
  const safeZoneAttr = showSafeZones ? "true" : "false";

  return (
    <div
      ref={containerRef}
      className={`relative flex min-h-0 flex-1 items-center justify-center overflow-auto p-3 ${className ?? ""}`}
      style={{ backgroundColor: "var(--bg-sunken)" }}
      data-testid="video-stage"
    >
      <div
        className="relative shrink-0 overflow-hidden rounded-md border shadow-lg"
        style={{
          ...stageStyle,
          backgroundColor: "var(--bg-canvas)",
          borderColor: "var(--border-subtle)",
          boxShadow: "0 18px 40px rgba(0, 0, 0, 0.45)",
        }}
        data-testid="video-stage-frame"
        data-aspect-ratio={dimensions.ratioLabel}
        data-safe-zones={safeZoneAttr}
        data-zoom={zoom}
      >
        {/* Base backdrop */}
        <div
          className="absolute inset-0"
          style={{
            backgroundImage:
              "radial-gradient(circle at 50% 40%, color-mix(in srgb, var(--bg-surface) 80%, var(--bg-canvas)), var(--bg-canvas) 72%)",
          }}
        />

        {manifest && activeVideoClips.length === 0 ? (
          <div
            className="absolute inset-0 flex flex-col items-center justify-center gap-1.5 text-center"
            style={{ color: "var(--text-muted)" }}
            data-testid="stage-empty-media"
          >
            <Film className="h-6 w-6" aria-hidden="true" />
            <span className="text-xs font-medium">
              {manifest.name
                ? "No A/B-cut footage at playhead"
                : "No footage at playhead"}
            </span>
          </div>
        ) : null}

        {/* A-cut / B-cut synchronized video layers */}
        {activeVideoClips.map((clip) => {
          const localTime = currentTime - clip.timelineStart;
          const resolved = resolveClipStateAtTime(clip, localTime);
          const transform = resolved.transform;
          const track = tracksById.get(clip.trackId);
          const clipMuted = Boolean(storeMuted || track?.muted || clip.muted);
          const clipVolume = clamp(storeVolume * resolved.volume, 0, 1);
          const xPct = Number.isFinite(transform.x)
            ? (transform.x / effectiveWidth) * 100
            : 0;
          const yPct = Number.isFinite(transform.y)
            ? (transform.y / effectiveHeight) * 100
            : 0;
          const scale = Number.isFinite(transform.scale) ? transform.scale : 1;
          const rotation = Number.isFinite(transform.rotation)
            ? transform.rotation
            : 0;
          const opacity = clamp(transform.opacity, 0, 1);
          const layerStyle: CSSProperties = {
            opacity,
            transform: `translate(${xPct}%, ${yPct}%) scale(${scale}) rotate(${rotation}deg)`,
            transformOrigin: "center center",
          };
          const sourceTime = Math.max(
            0,
            clip.sourceIn + (currentTime - clip.timelineStart)
          );
          const hasSource =
            Boolean(clip.sourcePath) && !mediaErrors[clip.id];
          const trackColor =
            clip.kind === "b_cut" ? "var(--track-bcut)" : "var(--track-acut)";

          if (hasSource) {
            return (
              <VideoMediaLayer
                key={clip.id}
                clip={clip}
                sourceTime={sourceTime}
                isPlaying={isPlaying}
                muted={clipMuted}
                volume={clipVolume}
                style={layerStyle}
                onError={() =>
                  setMediaErrors((prev) =>
                    prev[clip.id] ? prev : { ...prev, [clip.id]: true }
                  )
                }
              />
            );
          }

          return (
            <div
              key={clip.id}
              className="absolute inset-0 flex flex-col items-center justify-center gap-1"
              style={{
                ...layerStyle,
                backgroundImage: `linear-gradient(135deg, color-mix(in srgb, ${trackColor} 22%, var(--bg-canvas)), var(--bg-canvas) 70%)`,
              }}
              data-testid={`video-placeholder-${clip.id}`}
            >
              <span
                className="rounded-[var(--radius-sm)] px-1.5 py-0.5 font-mono text-[11px]"
                style={{
                  backgroundColor: "color-mix(in srgb, var(--bg-surface) 78%, transparent)",
                  color: trackColor,
                }}
              >
                {clip.kind === "b_cut" ? "B-Cut" : "A-Cut"}
              </span>
              <span
                className="max-w-[80%] truncate text-xs font-medium"
                style={{ color: "var(--text-secondary)" }}
              >
                {clip.name}
              </span>
              <span className="text-[11px]" style={{ color: "var(--text-muted)" }}>
                {clip.sourcePath ? "Media unavailable" : "No media source"}
              </span>
            </div>
          );
        })}

        {/* Voice audio layers (hidden, synchronized) */}
        {activeVoiceClips.map((clip) => {
          if (!clip.sourcePath) return null;
          const localTime = currentTime - clip.timelineStart;
          const resolved = resolveClipStateAtTime(clip, localTime);
          const track = tracksById.get(clip.trackId);
          const clipMuted = Boolean(storeMuted || track?.muted || clip.muted);
          const clipVolume = clamp(storeVolume * resolved.volume, 0, 1);
          const sourceTime = Math.max(
            0,
            clip.sourceIn + (currentTime - clip.timelineStart)
          );
          return (
            <AudioMediaLayer
              key={clip.id}
              clip={clip}
              sourceTime={sourceTime}
              isPlaying={isPlaying}
              muted={clipMuted}
              volume={clipVolume}
            />
          );
        })}

        {/* 60fps Canvas2D motion-graphics overlay */}
        <canvas
          ref={canvasRef}
          width={effectiveWidth}
          height={effectiveHeight}
          className="absolute inset-0 h-full w-full"
          style={{
            touchAction: "none",
            cursor: selectedActiveClip
              ? dragging
                ? "grabbing"
                : "grab"
              : "default",
          }}
          aria-label="Preview compositor canvas"
          data-testid="preview-canvas"
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerUp}
          onMouseDown={handleMouseDown}
          onMouseMove={handleMouseMove}
          onMouseUp={handleMouseUp}
        />

        {/* Canvas diagnostics */}
        <div
          className="pointer-events-none absolute left-2 top-2 flex flex-wrap items-center gap-1.5 rounded-[var(--radius-sm)] border px-2 py-1 font-mono text-[11px] tabular-nums"
          style={{
            backgroundColor: "color-mix(in srgb, var(--bg-panel) 82%, transparent)",
            borderColor: "var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
          data-testid="preview-diagnostics"
        >
          <span style={{ color: canvasAvailable ? "var(--track-motion)" : "var(--text-muted)" }}>
            {canvasAvailable ? "Canvas 2D" : "Canvas N/A"}
          </span>
          <span>
            {effectiveWidth}×{effectiveHeight}
          </span>
          <span>{effectiveFps} fps</span>
          <span>{activeClips.length} active</span>
          {diagnostics.length > 0 ? (
            <span
              title={diagnostics
                .map((entry) =>
                  entry.ok
                    ? `${entry.clipName}: OK`
                    : `${entry.clipName}: ${entry.error ?? "error"}`
                )
                .join("\n")}
              style={{
                color:
                  motionErrors.length > 0
                    ? "var(--accent-danger)"
                    : "var(--accent-success)",
              }}
            >
              motion {diagnostics.length - motionErrors.length}/
              {diagnostics.length}
            </span>
          ) : null}
        </div>
      </div>
    </div>
  );
}

export default VideoStage;
