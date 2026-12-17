import { useEffect, useState } from "react";
import { Crop, Download, Monitor } from "lucide-react";
import { useEditorStore } from "../../store/useEditorStore";
import type { ProjectManifest } from "../../types/project";
import {
  VideoStage,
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

const toolbarButtonStyle = {
  backgroundColor: "var(--bg-surface)",
  borderColor: "var(--border-subtle)",
  color: "var(--text-secondary)",
} as const;

const toolbarActiveStyle = {
  backgroundColor: "color-mix(in srgb, var(--accent-amber) 18%, var(--bg-surface))",
  borderColor: "var(--accent-amber)",
  color: "var(--accent-amber)",
} as const;

export function PreviewPanel({
  manifest: manifestProp,
  motionSources,
  aspectRatio,
  projectRoot,
  overlayDir,
  writeOverlayFrame,
  overlayFrameLimit,
  onExported,
  className,
}: PreviewPanelProps) {
  const storeManifest = useEditorStore((state) => state.manifest);
  const manifest = manifestProp === undefined ? storeManifest : manifestProp;

  const [zoom, setZoom] = useState<ZoomMode>("fit");
  const [showSafeZones, setShowSafeZones] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [aspect, setAspect] = useState<AspectRatioOption>(
    aspectRatio ?? "project"
  );

  useEffect(() => {
    if (aspectRatio) setAspect(aspectRatio);
  }, [aspectRatio]);

  return (
    <section
      className={`flex h-full min-h-0 w-full flex-col overflow-hidden border ${className ?? ""}`}
      style={{
        backgroundColor: "var(--bg-panel)",
        borderColor: "var(--border-subtle)",
      }}
      aria-label="Video Preview"
      data-testid="preview-panel"
    >
      {/* Header / toolbar */}
      <header
        className="flex h-10 shrink-0 items-center justify-between gap-2 border-b px-3"
        style={{
          backgroundColor: "var(--bg-panel)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="flex min-w-0 items-center gap-2">
          <Monitor
            className="h-3.5 w-3.5 shrink-0"
            style={{ color: "var(--accent-amber)" }}
            aria-hidden="true"
          />
          <span
            className="truncate text-xs font-semibold tracking-tight"
            style={{ color: "var(--text-primary)" }}
            data-testid="preview-project-name"
          >
            {manifest?.name ?? "Untitled Project"}
          </span>
          <span
            className="hidden shrink-0 rounded px-1.5 py-0.5 font-mono text-[9px] uppercase tracking-wider sm:inline"
            style={{
              backgroundColor: "var(--bg-surface)",
              color: "var(--text-secondary)",
            }}
          >
            Preview
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {/* Aspect ratio locks */}
          <div
            className="flex items-center overflow-hidden rounded-md border"
            style={{ borderColor: "var(--border-subtle)" }}
            role="group"
            aria-label="Aspect ratio"
          >
            {aspectOptions.map((option) => {
              const active = aspect === option.value;
              return (
                <button
                  key={option.value}
                  type="button"
                  className="px-1.5 py-1 text-[10px] font-semibold tracking-wide transition-colors"
                  style={{
                    backgroundColor: active
                      ? "var(--bg-elevated)"
                      : "var(--bg-surface)",
                    color: active
                      ? "var(--accent-amber)"
                      : "var(--text-secondary)",
                  }}
                  onClick={() => setAspect(option.value)}
                  aria-pressed={active}
                  title={option.title}
                >
                  {option.label}
                </button>
              );
            })}
          </div>

          <button
            type="button"
            className="inline-flex h-7 items-center gap-1.5 rounded-md border px-2 text-[10px] font-semibold transition-colors"
            style={showSafeZones ? toolbarActiveStyle : toolbarButtonStyle}
            onClick={() => setShowSafeZones((prev) => !prev)}
            aria-pressed={showSafeZones}
            title="Toggle title/action safe zones"
          >
            <Crop className="h-3.5 w-3.5" aria-hidden="true" />
            Safe Zones
          </button>

          <button
            type="button"
            className="inline-flex h-7 items-center gap-1.5 rounded-md border px-2.5 text-[11px] font-semibold transition-colors"
            style={{
              backgroundColor: "var(--accent-amber)",
              borderColor: "var(--accent-amber)",
              color: "var(--bg-canvas)",
            }}
            onClick={() => setExportOpen(true)}
            title="Export MP4 video"
          >
            <Download className="h-3.5 w-3.5" aria-hidden="true" />
            Export
          </button>
        </div>
      </header>

      {/* Monitor */}
      <VideoStage
        manifest={manifestProp}
        motionSources={motionSources}
        aspectRatio={aspect}
        zoom={zoom}
        showSafeZones={showSafeZones}
      />

      {/* Transport */}
      <TransportBar zoom={zoom} onZoomChange={setZoom} />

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
