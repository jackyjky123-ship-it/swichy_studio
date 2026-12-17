import { useEffect, useMemo, useState } from "react";
import {
  Clock,
  LayoutTemplate,
  Plus,
  Search,
  Sparkles,
  X,
} from "lucide-react";
import { generateId } from "../../engine/timelineOps";
import { useEditorStore } from "../../store/useEditorStore";
import {
  BUILTIN_TEMPLATES,
  getTemplateDefaultProps,
  type BuiltinTemplate,
} from "../../templates/builtinTemplates";
import { DEFAULT_CLIP_TRANSFORM } from "../../types/project";
import type { Clip, TemplateMeta, Track } from "../../types/project";

export interface TemplateLibraryDrawerProps {
  open: boolean;
  onClose: () => void;
  onInserted?: (template: BuiltinTemplate, clipId: string) => void;
}

function toTemplateMeta(template: BuiltinTemplate): TemplateMeta {
  return {
    id: template.id,
    name: template.name,
    description: template.description,
    category: template.category,
    defaultDuration: template.defaultDuration,
    modulePath: template.modulePath,
    source: template.source,
    propSchema: template.propSchema,
    tags: template.tags,
  };
}

/**
 * Right-side slide-over listing the 6 built-in motion-graphics templates and
 * inserting the chosen template as a Motion GFX clip at the playhead.
 */
export function TemplateLibraryDrawer({
  open,
  onClose,
  onInserted,
}: TemplateLibraryDrawerProps) {
  const currentTime = useEditorStore((state) => state.currentTime);
  const commit = useEditorStore((state) => state.commit);
  const selectClip = useEditorStore((state) => state.selectClip);

  const [query, setQuery] = useState("");
  const [insertedTemplate, setInsertedTemplate] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return BUILTIN_TEMPLATES;
    return BUILTIN_TEMPLATES.filter((template) => {
      const haystack = [
        template.name,
        template.description,
        template.category,
        ...(template.tags ?? []),
      ]
        .join(" ")
        .toLowerCase();
      return haystack.includes(q);
    });
  }, [query]);

  if (!open) return null;

  const handleInsert = (template: BuiltinTemplate) => {
    const state = useEditorStore.getState();
    const active = state.manifest;
    if (!active) return;

    const clipId = generateId("clip");
    const start = Math.max(
      0,
      Number.isFinite(state.currentTime) ? state.currentTime : 0,
    );

    let tracks: Track[] = active.tracks;
    let motionTrack = tracks.find((track) => track.kind === "motion_gfx");
    if (!motionTrack) {
      motionTrack = {
        id: "track-motion",
        kind: "motion_gfx",
        name: "Motion GFX",
        muted: false,
        hidden: false,
        locked: false,
        order: 0,
      };
      tracks = [motionTrack, ...tracks];
    }

    const clip: Clip = {
      id: clipId,
      trackId: motionTrack.id,
      kind: "motion_gfx",
      name: template.name,
      timelineStart: start,
      duration: template.defaultDuration,
      sourceIn: 0,
      motionModule: template.modulePath,
      props: getTemplateDefaultProps(template),
      transform: { ...DEFAULT_CLIP_TRANSFORM },
      volume: 1,
      color: "#38BDF8",
    };

    const hasTemplate = active.templates.some((item) => item.id === template.id);
    const nextTemplates = hasTemplate
      ? active.templates
      : [...active.templates, toTemplateMeta(template)];

    commit((current) => ({
      ...current,
      tracks:
        current.tracks.some((track) => track.kind === "motion_gfx")
          ? current.tracks
          : tracks,
      clips: [...current.clips, clip],
      templates: current.templates.some((item) => item.id === template.id)
        ? current.templates
        : nextTemplates,
      updatedAt: new Date().toISOString(),
    }));
    selectClip(clip.id);
    setInsertedTemplate(template.id);
    onInserted?.(template, clipId);
  };

  return (
    <div className="fixed inset-0 z-40" data-testid="template-drawer-root">
      <button
        type="button"
        aria-label="Close template library backdrop"
        onClick={onClose}
        className="absolute inset-0 cursor-default bg-black/50"
        tabIndex={-1}
      />
      <aside
        role="dialog"
        aria-modal="true"
        aria-label="Template Library"
        className="absolute bottom-0 right-0 top-11 flex w-full max-w-[390px] flex-col rounded-tl-[var(--radius-lg)] border-l shadow-2xl"
        style={{
          backgroundColor: "var(--bg-panel)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div
          className="flex h-11 shrink-0 items-center justify-between border-b px-3"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <div className="flex items-center gap-2 text-[15px] font-semibold">
            <LayoutTemplate
              className="h-4 w-4"
              style={{ color: "var(--accent-amber)" }}
            />
            Template Library
            <span
              className="rounded-[var(--radius-sm)] px-1.5 py-0.5 font-mono text-[11px]"
              style={{
                backgroundColor: "var(--bg-surface)",
                color: "var(--text-secondary)",
              }}
            >
              {filtered.length}/{BUILTIN_TEMPLATES.length}
            </span>
          </div>
          <button
            type="button"
            aria-label="Close template library"
            title="Close"
            onClick={onClose}
            className="inline-flex h-7 w-7 items-center justify-center rounded-md border hover:bg-[var(--bg-elevated)]"
            style={{
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div
          className="shrink-0 border-b p-2.5"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <div
            className="flex items-center gap-2 rounded-md border px-2"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
            }}
          >
            <Search
              className="h-3.5 w-3.5 shrink-0"
              style={{ color: "var(--text-muted)" }}
            />
            <input
              type="search"
              aria-label="Search templates"
              placeholder="Search templates, tags, categories…"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              className="h-8 w-full bg-transparent text-xs outline-none"
              style={{ color: "var(--text-primary)" }}
            />
          </div>
          <p
            className="mt-2 text-[11px]"
            style={{ color: "var(--text-muted)" }}
          >
            Inserts a Motion GFX clip at the playhead ({currentTime.toFixed(2)}s).
          </p>
        </div>

        <div className="min-h-0 flex-1 space-y-2 overflow-y-auto p-2.5">
          {filtered.length === 0 && (
            <p
              className="py-8 text-center text-xs"
              style={{ color: "var(--text-muted)" }}
            >
              No templates match “{query}”.
            </p>
          )}

          {filtered.map((template) => {
            const wasInserted = insertedTemplate === template.id;
            return (
              <article
                key={template.id}
                data-testid={`template-card-${template.id}`}
                className="rounded-lg border p-3"
                style={{
                  backgroundColor: "var(--bg-surface)",
                  borderColor: "var(--border-subtle)",
                }}
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <Sparkles
                        className="h-3.5 w-3.5 shrink-0"
                        style={{ color: "var(--track-motion)" }}
                      />
                      <h3 className="truncate text-xs font-semibold">
                        {template.name}
                      </h3>
                    </div>
                    <p
                      className="mt-1 text-[11px] leading-snug"
                      style={{ color: "var(--text-secondary)" }}
                    >
                      {template.description}
                    </p>
                  </div>
                  <button
                    type="button"
                    aria-label={`Insert ${template.name}`}
                    title={`Insert ${template.name} at playhead`}
                    onClick={() => handleInsert(template)}
                    className="inline-flex h-7 shrink-0 items-center gap-1 rounded-md border px-2 text-[11px] font-medium hover:bg-[var(--bg-elevated)]"
                    style={{
                      borderColor: "var(--border-strong)",
                      color: "var(--accent-amber)",
                    }}
                  >
                    <Plus className="h-3.5 w-3.5" />
                    Insert
                  </button>
                </div>

                <div
                  className="mt-2 flex flex-wrap items-center gap-1.5 text-[11px]"
                  style={{ color: "var(--text-muted)" }}
                >
                  {template.category && (
                    <span
                      className="rounded px-1.5 py-0.5"
                      style={{
                        backgroundColor: "var(--bg-panel)",
                        color: "var(--track-motion)",
                      }}
                    >
                      {template.category}
                    </span>
                  )}
                  <span className="inline-flex items-center gap-1">
                    <Clock className="h-3 w-3" />
                    {template.defaultDuration}s
                  </span>
                  <span>
                    {template.propSchema.length} props
                  </span>
                  {(template.tags ?? []).map((tag) => (
                    <span
                      key={tag}
                      className="rounded px-1.5 py-0.5"
                      style={{ backgroundColor: "var(--bg-panel)" }}
                    >
                      #{tag}
                    </span>
                  ))}
                  {wasInserted && (
                    <span style={{ color: "var(--accent-success)" }}>
                      Added to Motion GFX
                    </span>
                  )}
                </div>
              </article>
            );
          })}
        </div>
      </aside>
    </div>
  );
}

export default TemplateLibraryDrawer;
