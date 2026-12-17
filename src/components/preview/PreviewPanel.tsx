import { useEffect, useMemo, useState } from "react";
import {
  Crop,
  Download,
  Maximize2,
  Monitor,
  MousePointer2,
  Move,
  RotateCw,
  Scissors,
} from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";
import type { ProjectManifest, ToolMode } from "../../types/project";
import {
  VideoStage,
  findActiveClipsAtTime,
  isClipOnHiddenTrack,
  type AspectRatioOption,
} from "./VideoStage";
import { TransportBar, type ZoomMode } from "./TransportBar";
import { ExportModal } from "./ExportModal";

export interface PreviewPanelProps {
  /** Overrides the store manifest (optional for integration flexibility). */
  manifest?: ProjectManifest | null;
  /** Map of motion module path -> TypeScript source. */
  motionSources?: Record<string, string>;
  /** Initial/forced aspect override; defaults to project dimensions. */
  aspectRatio?: AspectRatioOption;
  projectRoot?: string;
  overlayDir?: string;
  writeOverlayFrame?: (filePath: string, pngBase64: string) => void | Promise<void>;
  overlayFrameLimit?: number;
  onExported?: (outputPath: string) => void;
  /** Hides the embedded transport bar when transport lives in the Sequencer. */
  hideTransport?: boolean;
  /** When provided, the TopBar owns the Export trigger (hides inline Export). */
  onOpenExport?: () => void;
  /** Focus a transform field in the Properties inspector. */
  onFocusTransformField?: (field: "x" | "rotation" | "scale") => void;
  className?: string;
}

const aspectOptions: ReadonlyArray<{
  value: AspectRatioOption;
  label: string;
  title: string;
}> = [
  { value: "project", label: "Auto", title: "Match project aspect ratio" },
  { value: "16:9", label: "16:9", title: "Lock monitor to 16:9" },
  { value: "9:16", label: "9:16", title: "Lock monitor to 9:16" },
  { value: "1:1", label: "1:1", title: "Lock monitor to 1:1" },
];

const zoomOptions: ReadonlyArray<{ value: ZoomMode; label: string }> = [
  { value: "fit", label: "Fit" },
  { value: "50", label: "50%" },
  { value: "100", label: "100%" },
];

interface ToolButton {
  id: "select" | "move" | "rotate" | "scale" | "split";
  label: string;
  icon: typeof MousePointer2;
  active: boolean;
  onSelect: () => void;
}

export function PreviewPanel({
  manifest: manifestProp,
  motionSources,
  aspectRatio,
  projectRoot,
  overlayDir,
  writeOverlayFrame,
  overlayFrameLimit,
  onExported,
  hideTransport = false,
  onOpenExport,
  onFocusTransformField,
  className,
}: PreviewPanelProps) {
  const storeManifest = useEditorStore((state) => state.manifest);
  const manifest = manifestProp === undefined ? storeManifest : manifestProp;
  const currentTime = useEditorStore((state) => state.currentTime);
  const toolMode = useEditorStore((state) => state.toolMode);
  const setToolMode = useEditorStore((state) => state.setToolMode);

  const [zoom, setZoom] = useState<ZoomMode>("fit");
  const [showSafeZones, setShowSafeZones] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [aspect, setAspect] = useState<AspectRatioOption>(
    aspectRatio ?? "project"
  );
  const [canvasAvailable, setCanvasAvailable] = useState(true);

  useEffect(() => {
    if (aspectRatio) setAspect(aspectRatio);
  }, [aspectRatio]);

  const hudWidth =
    manifest && Number.isFinite(manifest.width) && manifest.width > 0
      ? Math.round(manifest.width)
      : 1920;
  const hudHeight =
    manifest && Number.isFinite(manifest.height) && manifest.height > 0
      ? Math.round(manifest.height)
      : 1080;
  const hudFps =
    manifest && Number.isFinite(manifest.fps) && manifest.fps > 0
      ? manifest.fps
      : 30;

  const activeCount = useMemo(() => {
    if (!manifest) return 0;
    return findActiveClipsAtTime(manifest.clips, currentTime).filter(
      (clip) => !isClipOnHiddenTrack(clip, manifest)
    ).length;
  }, [manifest, currentTime]);

  const selectTool = (mode: ToolMode) => setToolMode(mode);

  const tools: ToolButton[] = [
    {
      id: "select",
      label: "Select",
      icon: MousePointer2,
      active: toolMode === "select",
      onSelect: () => selectTool("select"),
    },
    {
      id: "move",
      label: "Move",
      icon: Move,
      active: false,
      onSelect: () => {
        selectTool("select");
        onFocusTransformField?.("x");
      },
    },
    {
      id: "rotate",
      label: "Rotate",
      icon: RotateCw,
      active: false,
      onSelect: () => {
        selectTool("select");
        onFocusTransformField?.("rotation");
      },
    },
    {
      id: "scale",
      label: "Scale",
      icon: Maximize2,
      active: false,
      onSelect: () => {
        selectTool("select");
        onFocusTransformField?.("scale");
      },
    },
    {
      id: "split",
      label: "Split",
      icon: Scissors,
      active: toolMode === "split",
      onSelect: () => selectTool("split"),
    },
  ];

  const showInlineExport = !onOpenExport && !hideTransport;

  return (
    <section
      className={`@container flex h-full min-h-0 w-full flex-col overflow-hidden ${className ?? ""}`}
      style={{
        backgroundColor: "var(--bg-panel)",
      }}
      aria-label="Video Preview"
      data-testid="preview-panel"
    >
      <span className="sr-only" data-testid="preview-project-name">
        {manifest?.name ?? "Untitled Project"}
      </span>

      {/* Header / toolbar */}
      <header
        className="flex shrink-0 items-center justify-between gap-2 border-b px-2"
        style={{
          height: "var(--panel-header-h)",
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="flex min-w-0 items-center gap-2">
          <span
            className="inline-flex h-6 shrink-0 items-center gap-1.5 rounded-[4px] px-1.5 text-xs font-semibold"
            style={{ color: "var(--text-primary)" }}
          >
            <Monitor
              className="h-3.5 w-3.5"
              aria-hidden="true"
              style={{ color: "var(--accent-blue)" }}
            />
            Preview
          </span>

          {/* Aspect ratio locks */}
          <div
            className="flex items-center gap-0.5 rounded-[4px] p-0.5"
            style={{ backgroundColor: "var(--bg-panel)" }}
            role="group"
            aria-label="Aspect ratio"
          >
            {aspectOptions.map((option) => {
              const active = aspect === option.value;
              return (
                <button
                  key={option.value}
                  type="button"
                  className={[
                    "h-5 rounded-[3px] px-1.5 text-[10px] font-medium transition-colors focus:outline-none",
                    active
                      ? "bg-[var(--accent-blue)] text-white"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]",
                  ].join(" ")}
                  onClick={() => setAspect(option.value)}
                  aria-pressed={active}
                  title={option.title}
                >
                  {option.label}
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            className={[
              "inline-flex h-6 items-center gap-1 rounded-[4px] px-2 text-[11px] font-medium transition-colors focus:outline-none",
              showSafeZones
                ? "bg-[var(--accent-blue)] text-white"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]",
            ].join(" ")}
            onClick={() => setShowSafeZones((prev) => !prev)}
            aria-pressed={showSafeZones}
            title="Toggle title/action safe zones"
          >
            <Crop className="h-3 w-3" aria-hidden="true" />
            Safe zones
          </button>

          <div
            className="flex items-center gap-0.5 rounded-[4px] p-0.5"
            style={{ backgroundColor: "var(--bg-panel)" }}
            role="group"
            aria-label="Preview zoom"
          >
            {zoomOptions.map((option) => {
              const active = zoom === option.value;
              return (
                <button
                  key={option.value}
                  type="button"
                  className={[
                    "h-5 rounded-[3px] px-1.5 text-[10px] font-medium transition-colors focus:outline-none",
                    active
                      ? "bg-[var(--accent-blue)] text-white"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]",
                  ].join(" ")}
                  onClick={() => setZoom(option.value)}
                  aria-pressed={active}
                  title={`Preview zoom ${option.label}`}
                >
                  {option.label}
                </button>
              );
            })}
          </div>

          {showInlineExport ? (
            <button
              type="button"
              className="inline-flex h-6 items-center gap-1.5 rounded-[4px] bg-[var(--accent-amber)] px-2.5 text-xs font-semibold transition-colors hover:bg-[var(--accent-amber-hover)] focus:outline-none"
              style={{ color: "var(--bg-canvas)" }}
              onClick={() => setExportOpen(true)}
              title="Export MP4 video"
            >
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
              Export
            </button>
          ) : null}
        </div>
      </header>

      {/* Body: left tool rail + monitor stage */}
      <div
        className="flex min-h-0 flex-1"
        style={{ backgroundColor: "var(--bg-sunken)" }}
      >
        <div
          role="toolbar"
          aria-label="Viewport tools"
          aria-orientation="vertical"
          className="flex w-[34px] shrink-0 flex-col items-center gap-1 border-r py-1.5"
          style={{
            backgroundColor: "var(--bg-panel)",
            borderColor: "var(--border-subtle)",
          }}
        >
          {tools.map((tool) => {
            const Icon = tool.icon;
            return (
              <button
                key={tool.id}
                type="button"
                aria-label={tool.label}
                aria-pressed={tool.active}
                title={tool.label}
                onClick={tool.onSelect}
                className={[
                  "flex h-7 w-7 items-center justify-center rounded-[4px] transition-colors focus:outline-none",
                  tool.active
                    ? "bg-[var(--accent-blue)] text-white"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]",
                ].join(" ")}
              >
                <Icon className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            );
          })}
        </div>

        <div className="relative flex min-h-0 min-w-0 flex-1">
          <div
            className="pointer-events-none absolute left-2 top-2 z-10 flex items-center gap-1.5 rounded-[3px] border px-2 py-0.5 font-mono text-[10px] tabular-nums"
            style={{
              backgroundColor:
                "color-mix(in srgb, var(--bg-panel) 88%, transparent)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
            data-testid="preview-diagnostics"
          >
            <span
              style={{
                color: canvasAvailable
                  ? "var(--track-motion)"
                  : "var(--text-muted)",
              }}
            >
              {canvasAvailable ? "Canvas 2D" : "Canvas N/A"}
            </span>
            <span aria-hidden="true" style={{ color: "var(--text-muted)" }}>
              ·
            </span>
            <span>
              {hudWidth}×{hudHeight}
            </span>
            <span aria-hidden="true" style={{ color: "var(--text-muted)" }}>
              ·
            </span>
            <span>{hudFps} fps</span>
            <span aria-hidden="true" style={{ color: "var(--text-muted)" }}>
              ·
            </span>
            <span>{activeCount} active</span>
          </div>

          <VideoStage
            manifest={manifestProp}
            motionSources={motionSources}
            aspectRatio={aspect}
            zoom={zoom}
            showSafeZones={showSafeZones}
            onCanvasAvailabilityChange={setCanvasAvailable}
          />
        </div>
      </div>

      {/* Transport */}
      {!hideTransport ? (
        <TransportBar zoom={zoom} onZoomChange={setZoom} />
      ) : null}

      {/* Export modal */}
      <ExportModal
        open={exportOpen}
        onClose={() => setExportOpen(false)}
        manifest={manifestProp === undefined ? undefined : manifestProp}
        projectRoot={projectRoot}
        motionSources={motionSources}
        overlayDir={overlayDir}
        writeOverlayFrame={writeOverlayFrame}
        overlayFrameLimit={overlayFrameLimit}
        onExported={onExported}
      />
    </section>
  );
}

export {
  drawMotionFrame,
  findActiveClipsAtTime,
  resolveActiveClips,
  resolveMotionSource,
} from "./VideoStage";
export { formatTimecode } from "./TransportBar";
export { buildDefaultOutputPath, generateMotionOverlayFrames } from "./ExportModal";
export type { AspectRatioOption, AspectRatioPreset } from "./VideoStage";
export type { ZoomMode } from "./TransportBar";

export default PreviewPanel;
