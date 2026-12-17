import { useEffect, useRef, useState } from "react";
import type { ChangeEvent, ReactNode, Ref } from "react";
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  SlidersHorizontal,
} from "lucide-react";
import {
  EASING_TYPES,
  type Clip,
  type ClipTransform,
  type EasingType,
  type Keyframe,
  type KeyframableProperty,
  type PropSchemaField,
  type PropValue,
  type TemplateMeta,
} from "../../types/project";
import { findKeyframeAtTime } from "../../engine/keyframes";
import { BUILTIN_TEMPLATES } from "../../templates/builtinTemplates";
import { useEditorStore } from "../../store/useEditorStore";
import { ScrubNumberInput } from "./ScrubNumberInput";

export type PropertiesCategory = "transform" | "timing" | "template" | "audio";

export type PropertiesSectionId =
  | "transform"
  | "timing"
  | "audio"
  | "template";

export interface TransformFocusRequest {
  field: "x" | "rotation" | "scale";
  nonce: number;
}

export interface PropertiesInspectorProps {
  /** Override the selected clip (useful for tests and external control). */
  clipId?: string;
  /** Hide the top "Properties" title bar when hosted inside a titled panel. */
  hidePanelTitle?: boolean;
  /** Category selected from the right-hand icon rail; scrolls to that section. */
  activeCategory?: PropertiesCategory;
  /** Requests expanding Transform and focusing the matching field. */
  focusRequest?: TransformFocusRequest | null;
  className?: string;
}

const CATEGORY_SECTION: Record<PropertiesCategory, PropertiesSectionId> = {
  transform: "transform",
  timing: "timing",
  template: "template",
  audio: "audio",
};

const EASING_LABELS: Record<EasingType, string> = {
  linear: "Linear",
  easeIn: "Ease In",
  easeOut: "Ease Out",
  easeInOut: "Ease In/Out",
  spring: "Spring",
};

const KEYFRAME_TIME_TOLERANCE = 0.05;
const TIME_EPSILON = 1e-4;
const MIN_DURATION = 0.05;

function domId(...parts: string[]): string {
  return parts.join("-").replace(/[^a-zA-Z0-9_-]/g, "_");
}

function decimalsForStep(step: number | undefined): number {
  if (typeof step !== "number" || !Number.isFinite(step) || step <= 0) {
    return 0;
  }
  const text = step.toString();
  if (text.includes("e-")) {
    const exponent = Number(text.split("e-")[1]);
    return Number.isFinite(exponent)
      ? Math.min(4, Math.max(0, exponent))
      : 0;
  }
  const dot = text.indexOf(".");
  return dot >= 0 ? Math.min(4, text.length - dot - 1) : 0;
}

function matchesTemplate(
  clip: Clip,
  meta: TemplateMeta
): boolean {
  const modulePath = clip.motionModule?.trim();
  if (modulePath) {
    if (meta.modulePath) {
      if (
        modulePath === meta.modulePath ||
        modulePath.endsWith(meta.modulePath) ||
        meta.modulePath.endsWith(modulePath)
      ) {
        return true;
      }
    }
    if (modulePath === meta.id || modulePath === `${meta.id}.ts`) {
      return true;
    }
    if (meta.id && modulePath.includes(meta.id)) {
      return true;
    }
  }
  if (clip.name && meta.name && clip.name === meta.name) {
    return true;
  }
  return false;
}

function resolveTemplate(
  clip: Clip,
  templates: TemplateMeta[] | undefined
): TemplateMeta | undefined {
  if (templates && templates.length > 0) {
    const fromManifest = templates.find((meta) =>
      matchesTemplate(clip, meta)
    );
    if (fromManifest) return fromManifest;
  }
  return BUILTIN_TEMPLATES.find((meta) => matchesTemplate(clip, meta));
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function normalizeHexColor(value: string): string {
  if (/^#[0-9a-fA-F]{6}$/.test(value)) return value;
  if (/^#[0-9a-fA-F]{3}$/.test(value)) {
    const [, r, g, b] = value;
    return `#${r}${r}${g}${g}${b}${b}`;
  }
  return "#000000";
}

function Section({
  title,
  hint,
  open,
  onToggle,
  sectionRef,
  children,
}: {
  title: string;
  hint?: string;
  open: boolean;
  onToggle: () => void;
  sectionRef?: Ref<HTMLElement>;
  children: ReactNode;
}) {
  return (
    <section
      ref={sectionRef}
      className="rounded-[5px] border border-[var(--border-subtle)] bg-[var(--bg-surface)]"
      data-section={title}
    >
      <button
        type="button"
        aria-expanded={open}
        onClick={onToggle}
        className="flex w-full items-center justify-between gap-2 rounded-[5px] px-2.5 py-2 text-left transition-colors hover:bg-[var(--bg-elevated)] focus:outline-none"
      >
        <span className="flex min-w-0 items-center gap-1.5">
          <ChevronDown
            className={`h-3 w-3 shrink-0 transition-transform ${
              open ? "" : "-rotate-90"
            }`}
            aria-hidden="true"
            style={{ color: "var(--text-muted)" }}
          />
          <span className="truncate text-xs font-semibold text-[var(--text-primary)]">
            {title}
          </span>
        </span>
        {hint ? (
          <span className="truncate text-[10px] text-[var(--text-muted)]">
            {hint}
          </span>
        ) : null}
      </button>
      {open ? (
        <div className="space-y-2 border-t border-[var(--border-subtle)] px-2.5 py-2.5">
          {children}
        </div>
      ) : null}
    </section>
  );
}

export function PropertiesInspector({
  clipId,
  hidePanelTitle = false,
  activeCategory,
  focusRequest,
  className,
}: PropertiesInspectorProps) {
  const manifest = useEditorStore((state) => state.manifest);
  const selectedClipIds = useEditorStore((state) => state.selectedClipIds);
  const currentTime = useEditorStore((state) => state.currentTime);
  const selectedKeyframe = useEditorStore((state) => state.selectedKeyframe);

  const updateClip = useEditorStore((state) => state.updateClip);
  const updateClipTransform = useEditorStore(
    (state) => state.updateClipTransform
  );
  const updateClipProp = useEditorStore((state) => state.updateClipProp);
  const moveClip = useEditorStore((state) => state.moveClip);
  const addKeyframeForProperty = useEditorStore(
    (state) => state.addKeyframeForProperty
  );
  const removeKeyframe = useEditorStore((state) => state.removeKeyframe);
  const setCurrentTime = useEditorStore((state) => state.setCurrentTime);
  const selectKeyframe = useEditorStore((state) => state.selectKeyframe);

  const [openSections, setOpenSections] = useState<
    Record<PropertiesSectionId, boolean>
  >({
    transform: true,
    timing: true,
    audio: true,
    template: true,
  });
  const [pendingFocus, setPendingFocus] = useState<
    TransformFocusRequest["field"] | null
  >(null);
  const sectionRefs = useRef<
    Record<PropertiesSectionId, HTMLElement | null>
  >({
    transform: null,
    timing: null,
    audio: null,
    template: null,
  });

  const targetId =
    clipId ??
    (selectedClipIds.length === 1 ? selectedClipIds[0] : null);
  const clip =
    targetId && manifest
      ? manifest.clips.find((candidate) => candidate.id === targetId) ?? null
      : null;

  const activeClipId = clip?.id ?? null;
  useEffect(() => {
    if (selectedKeyframe && selectedKeyframe.clipId !== activeClipId) {
      selectKeyframe(null);
    }
  }, [activeClipId, selectedKeyframe, selectKeyframe]);

  const focusNonce = focusRequest?.nonce ?? null;
  const focusField = focusRequest?.field ?? null;
  useEffect(() => {
    if (focusNonce === null || !focusField) return;
    setOpenSections((prev) =>
      prev.transform ? prev : { ...prev, transform: true }
    );
    setPendingFocus(focusField);
  }, [focusNonce, focusField]);

  useEffect(() => {
    if (!pendingFocus || !openSections.transform || !clip) return;
    const input = document.getElementById(
      `property-field-${pendingFocus}`
    ) as HTMLInputElement | null;
    if (input) {
      input.focus();
      setPendingFocus(null);
    }
  }, [pendingFocus, openSections.transform, clip]);

  useEffect(() => {
    if (!activeCategory) return;
    const sectionId = CATEGORY_SECTION[activeCategory];
    setOpenSections((prev) =>
      prev[sectionId] ? prev : { ...prev, [sectionId]: true }
    );
    const node = sectionRefs.current[sectionId];
    if (node && typeof node.scrollIntoView === "function") {
      node.scrollIntoView({ behavior: "smooth", block: "start" });
    }
  }, [activeCategory]);

  const toggleSection = (sectionId: PropertiesSectionId) => {
    setOpenSections((prev) => ({
      ...prev,
      [sectionId]: !prev[sectionId],
    }));
  };

  if (!clip) {
    let emptyMessage: string;
    if (!clipId && selectedClipIds.length > 1) {
      emptyMessage =
        "Multiple clips selected — select a single clip to inspect its properties.";
    } else if (!clipId && (!manifest || selectedClipIds.length === 0)) {
      emptyMessage =
        "No clip selected — select a clip on the timeline to inspect its properties.";
    } else {
      emptyMessage = "Selected clip was not found in the project.";
    }
    return (
      <aside
        aria-label="Properties inspector"
        className={[
          "flex h-full min-h-0 flex-col bg-[var(--bg-panel)] text-[var(--text-primary)]",
          className ?? "",
        ].join(" ")}
      >
        {!hidePanelTitle ? (
          <header
            className="flex shrink-0 items-center gap-2 border-b border-[var(--border-subtle)] px-3"
            style={{ height: "var(--panel-header-h)" }}
          >
            <SlidersHorizontal
              size={14}
              className="text-[var(--accent-amber)]"
            />
            <h2 className="text-xs font-semibold text-[var(--text-primary)]">
              Inspector
            </h2>
          </header>
        ) : null}
        <div className="flex flex-1 items-center justify-center px-5 py-8 text-center">
          <p
            role="status"
            className="max-w-[220px] text-[13px] leading-relaxed text-[var(--text-muted)]"
          >
            {emptyMessage}
          </p>
        </div>
      </aside>
    );
  }

  const localTime = clamp(
    currentTime - clip.timelineStart,
    0,
    Math.max(0, clip.duration)
  );
  const template = resolveTemplate(clip, manifest?.templates);
  const showAudio =
    clip.kind === "voice" ||
    clip.kind === "a_cut" ||
    clip.kind === "b_cut" ||
    Boolean(clip.sourcePath);
  const clipVolume =
    typeof clip.volume === "number" && Number.isFinite(clip.volume)
      ? clip.volume
      : 1;

  const updateTransform = (
    key: keyof ClipTransform,
    value: number
  ): void => {
    updateClipTransform(clip.id, {
      [key]: value,
    } as Partial<ClipTransform>);
  };

  const keyframeControls = (
    property: KeyframableProperty,
    label: string,
    value: number
  ): { inline: ReactNode; detail: ReactNode } => {
    const frames = clip.keyframes?.[property] ?? [];
    const sortedFrames = [...frames].sort((a, b) => a.time - b.time);
    const atTime = findKeyframeAtTime(
      frames,
      localTime,
      KEYFRAME_TIME_TOLERANCE
    );
    const selectedForProperty =
      selectedKeyframe &&
      selectedKeyframe.clipId === clip.id &&
      selectedKeyframe.property === property
        ? sortedFrames.find(
            (kf) => kf.id === selectedKeyframe.keyframeId
          )
        : undefined;
    const easingTarget = selectedForProperty ?? atTime;
    const previous = [...sortedFrames]
      .reverse()
      .find((kf) => kf.time < localTime - TIME_EPSILON);
    const next = sortedFrames.find(
      (kf) => kf.time > localTime + TIME_EPSILON
    );

    const handleToggle = () => {
      if (atTime) {
        removeKeyframe(clip.id, property, atTime.id);
        return;
      }
      const safeValue = Number.isFinite(value) ? value : 0;
      const created = addKeyframeForProperty(clip.id, property, {
        time: localTime,
        value: safeValue,
        easing: "linear",
      });
      if (created) {
        selectKeyframe(clip.id, property, created.id);
      }
    };

    const jumpTo = (kf: Keyframe) => {
      selectKeyframe(clip.id, property, kf.id);
      setCurrentTime(clip.timelineStart + kf.time);
    };

    const handleEasingChange = (
      event: ChangeEvent<HTMLSelectElement>
    ) => {
      if (!easingTarget) return;
      const easing = event.target.value as EasingType;
      addKeyframeForProperty(clip.id, property, {
        id: easingTarget.id,
        time: easingTarget.time,
        value: easingTarget.value,
        easing,
      });
      selectKeyframe(clip.id, property, easingTarget.id);
    };

    const hasFrames = sortedFrames.length > 0;
    const inline = (
      <button
        type="button"
        aria-label={`${label} keyframe`}
        aria-pressed={Boolean(atTime)}
        data-testid={`keyframe-toggle-${property}`}
        title={
          atTime
            ? "Remove keyframe at playhead"
            : hasFrames
              ? "Add keyframe at playhead (property is keyed)"
              : "Add keyframe at playhead"
        }
        onClick={handleToggle}
        className={[
          "flex h-6 w-6 shrink-0 items-center justify-center rounded-[4px] text-[12px] leading-none transition-colors",
          "focus:outline-none focus-visible:ring-1 focus-visible:ring-[var(--accent-amber)]",
          atTime
            ? "bg-[var(--accent-amber)]/15 text-[var(--accent-amber)]"
            : hasFrames
              ? "text-[var(--accent-amber)] hover:bg-[var(--bg-elevated)]"
              : "text-[var(--text-muted)] hover:bg-[var(--bg-elevated)] hover:text-[var(--accent-amber)]",
        ].join(" ")}
      >
        <span aria-hidden="true">{atTime ? "◆" : "◇"}</span>
      </button>
    );

    const detail = hasFrames ? (
      <div className="space-y-1 rounded-[4px] border border-[var(--border-subtle)] bg-[var(--bg-panel)] px-1.5 py-1">
        <div className="flex items-center gap-1">
          <button
            type="button"
            aria-label={`Previous ${label} keyframe`}
            title="Previous keyframe"
            disabled={!previous}
            onClick={() => previous && jumpTo(previous)}
            className="flex h-5 w-4 shrink-0 items-center justify-center rounded-[3px] text-[var(--text-secondary)] transition-colors hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-30"
          >
            <ChevronLeft size={11} />
          </button>
          <button
            type="button"
            aria-label={`Next ${label} keyframe`}
            title="Next keyframe"
            disabled={!next}
            onClick={() => next && jumpTo(next)}
            className="flex h-5 w-4 shrink-0 items-center justify-center rounded-[3px] text-[var(--text-secondary)] transition-colors hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-30"
          >
            <ChevronRight size={11} />
          </button>
          <span
            data-testid={`keyframe-count-${property}`}
            aria-label={`${frames.length} keyframes`}
            title={`${frames.length} keyframe${frames.length === 1 ? "" : "s"}`}
            className="w-4 shrink-0 text-center font-mono text-[10px] tabular-nums text-[var(--text-muted)]"
          >
            {frames.length}
          </span>
          <select
            aria-label={`${label} easing`}
            title="Keyframe easing"
            value={easingTarget?.easing ?? "linear"}
            disabled={!easingTarget}
            onChange={handleEasingChange}
            className="h-5 min-w-0 flex-1 rounded-[3px] border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-1 text-[10px] text-[var(--text-secondary)] outline-none focus:border-[var(--accent-blue)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {EASING_TYPES.map((easing) => (
              <option key={easing} value={easing}>
                {EASING_LABELS[easing]}
              </option>
            ))}
          </select>
        </div>
        <div className="flex flex-wrap items-center gap-1">
          {sortedFrames.map((kf) => {
            const isSelected =
              selectedKeyframe?.clipId === clip.id &&
              selectedKeyframe.property === property &&
              selectedKeyframe.keyframeId === kf.id;
            return (
              <button
                key={kf.id}
                type="button"
                aria-label={`${label} keyframe at ${kf.time.toFixed(2)}s`}
                aria-pressed={isSelected}
                title={`${kf.value} @ ${kf.time.toFixed(2)}s — ${EASING_LABELS[kf.easing]}`}
                onClick={() => selectKeyframe(clip.id, property, kf.id)}
                className={[
                  "flex items-center gap-1 rounded-[3px] border px-1 py-0.5 font-mono text-[10px] tabular-nums transition-colors",
                  isSelected
                    ? "border-[var(--accent-amber)] bg-[var(--accent-amber)]/15 text-[var(--accent-amber)]"
                    : "border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]",
                ].join(" ")}
              >
                <span aria-hidden="true" className="text-[10px] leading-none">
                  ◆
                </span>
                {kf.time.toFixed(2)}s
              </button>
            );
          })}
        </div>
      </div>
    ) : null;

    return { inline, detail };
  };

  const renderScrubWithKeyframes = (
    property: KeyframableProperty,
    label: string,
    value: number,
    onChange: (next: number) => void,
    options: {
      min?: number;
      max?: number;
      step?: number;
      precision?: number;
      suffix?: string;
      id?: string;
    } = {}
  ): ReactNode => {
    const controls = keyframeControls(property, label, value);
    return (
      <div key={`${clip.id}-${property}`} className="space-y-1">
        <div className="flex items-center gap-1.5">
          <div className="min-w-0 flex-1">
            <ScrubNumberInput
              id={options.id}
              label={label}
              value={value}
              onChange={onChange}
              min={options.min}
              max={options.max}
              step={options.step}
              precision={options.precision}
              suffix={options.suffix}
            />
          </div>
          {controls.inline}
        </div>
        {controls.detail}
      </div>
    );
  };

  const renderPlainScrub = (
    key: string,
    label: string,
    value: number,
    onChange: (next: number) => void,
    options: {
      min?: number;
      max?: number;
      step?: number;
      precision?: number;
      suffix?: string;
    } = {}
  ): ReactNode => (
    <ScrubNumberInput
      key={`${clip.id}-${key}`}
      label={label}
      value={value}
      onChange={onChange}
      min={options.min}
      max={options.max}
      step={options.step}
      precision={options.precision}
      suffix={options.suffix}
    />
  );

  const renderTemplateField = (field: PropSchemaField): ReactNode => {
    const rawValue: PropValue =
      clip.props?.[field.key] !== undefined
        ? (clip.props[field.key] as PropValue)
        : field.defaultValue;
    const fieldId = domId("prop", clip.id, field.key);
    const currentNumber =
      typeof rawValue === "number"
        ? rawValue
        : typeof rawValue === "string" && rawValue.trim() !== ""
          ? Number(rawValue)
          : 0;
    const safeNumber = Number.isFinite(currentNumber) ? currentNumber : 0;

    switch (field.type) {
      case "text":
        return (
          <div key={field.key} className="flex items-center gap-2">
            <label
              htmlFor={fieldId}
              className="w-[76px] shrink-0 truncate text-xs font-medium text-[var(--text-secondary)]"
            >
              {field.label}
            </label>
            <input
              id={fieldId}
              type="text"
              value={String(rawValue)}
              onChange={(event) =>
                updateClipProp(clip.id, field.key, event.target.value)
              }
              className="min-w-0 flex-1 rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2 py-1 text-xs text-[var(--text-primary)] outline-none transition-colors focus:border-[var(--accent-amber)]"
            />
          </div>
        );

      case "color":
        return (
          <div key={field.key} className="flex items-center justify-between gap-2">
            <label
              htmlFor={fieldId}
              className="w-[76px] shrink-0 truncate text-xs font-medium text-[var(--text-secondary)]"
            >
              {field.label}
            </label>
            <div className="flex shrink-0 items-center gap-1.5">
              <span className="font-mono text-[11px] text-[var(--text-muted)]">
                {String(rawValue)}
              </span>
              <input
                id={fieldId}
                type="color"
                value={normalizeHexColor(String(rawValue))}
                onChange={(event) =>
                  updateClipProp(clip.id, field.key, event.target.value)
                }
                className="h-6 w-8 cursor-pointer rounded-[var(--radius-sm)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-0.5 outline-none focus:border-[var(--accent-amber)]"
              />
            </div>
          </div>
        );

      case "number": {
        const onChange = (next: number) =>
          updateClipProp(clip.id, field.key, next);
        const options = {
          min: field.min,
          max: field.max,
          step: field.step ?? 1,
          precision: decimalsForStep(field.step),
        };
        if (field.keyframable) {
          return renderScrubWithKeyframes(
            `prop.${field.key}` as KeyframableProperty,
            field.label,
            safeNumber,
            onChange,
            options
          );
        }
        return (
          <div key={field.key}>
            <ScrubNumberInput
              label={field.label}
              value={safeNumber}
              onChange={onChange}
              {...options}
            />
          </div>
        );
      }

      case "boolean":
        return (
          <label
            key={field.key}
            htmlFor={fieldId}
            className="flex cursor-pointer items-center justify-between gap-2 text-xs font-medium text-[var(--text-secondary)]"
          >
            <span className="min-w-0 truncate">{field.label}</span>
            <input
              id={fieldId}
              type="checkbox"
              checked={Boolean(rawValue)}
              onChange={(event) =>
                updateClipProp(clip.id, field.key, event.target.checked)
              }
              className="h-3.5 w-3.5 shrink-0 cursor-pointer accent-[var(--accent-amber)]"
            />
          </label>
        );

      case "select": {
        const options = Array.isArray(field.options)
          ? [...field.options]
          : [];
        const currentText = String(rawValue);
        if (!options.includes(currentText)) options.unshift(currentText);
        return (
          <div key={field.key} className="flex items-center gap-2">
            <label
              htmlFor={fieldId}
              className="w-[76px] shrink-0 truncate text-xs font-medium text-[var(--text-secondary)]"
            >
              {field.label}
            </label>
            <select
              id={fieldId}
              value={currentText}
              onChange={(event) =>
                updateClipProp(clip.id, field.key, event.target.value)
              }
              className="min-w-0 flex-1 rounded-[var(--radius-md)] border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-1.5 py-1 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent-amber)]"
            >
              {options.map((option) => (
                <option key={option} value={option}>
                  {option}
                </option>
              ))}
            </select>
          </div>
        );
      }

      default:
        return null;
    }
  };

  const maxDuration =
    typeof clip.sourceDuration === "number" &&
    Number.isFinite(clip.sourceDuration)
      ? Math.max(MIN_DURATION, clip.sourceDuration - clip.sourceIn)
      : undefined;

  const KIND_LABELS: Record<string, string> = {
    motion_gfx: "Motion GFX",
    b_cut: "B-Cut",
    a_cut: "A-Cut",
    voice: "Voice",
  };
  const KIND_COLORS: Record<string, string> = {
    motion_gfx: "var(--accent-blue)",
    b_cut: "var(--track-bcut-fill)",
    a_cut: "var(--track-acut-fill)",
    voice: "var(--track-voice-fill)",
  };
  const kindLabel = KIND_LABELS[clip.kind] ?? clip.kind.replace(/_/g, " ");
  const kindColor = KIND_COLORS[clip.kind] ?? "var(--bg-elevated)";

  return (
    <aside
      aria-label="Properties inspector"
      className={[
        "flex h-full min-h-0 flex-col bg-[var(--bg-panel)] text-[var(--text-primary)]",
        className ?? "",
      ].join(" ")}
    >
      <header className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-2">
        <div className="min-w-0">
          {!hidePanelTitle ? (
            <div className="mb-0.5 flex items-center gap-2">
              <SlidersHorizontal
                size={13}
                style={{ color: "var(--accent-blue)" }}
              />
              <h2 className="text-xs font-semibold text-[var(--text-secondary)]">
                Properties
              </h2>
            </div>
          ) : null}
          <p className="truncate text-[13px] font-bold text-[var(--text-primary)]">
            {clip.name}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          <span
            className="shrink-0 rounded-[3px] px-1.5 py-0.5 text-[10px] font-semibold leading-none text-white"
            style={{ backgroundColor: kindColor }}
          >
            {kindLabel}
          </span>
          <span className="font-mono text-[10px] tabular-nums text-[var(--text-muted)]">
            {localTime.toFixed(2)}s
          </span>
        </div>
      </header>

      <div className="min-h-0 flex-1 space-y-2 overflow-y-auto p-2">
        <Section
          title="Transform"
          open={openSections.transform}
          onToggle={() => toggleSection("transform")}
          sectionRef={(node) => {
            sectionRefs.current.transform = node;
          }}
        >
          {renderScrubWithKeyframes(
            "x",
            "X",
            clip.transform.x,
            (next) => updateTransform("x", next),
            { step: 1, precision: 0, suffix: "px", id: "property-field-x" }
          )}
          {renderScrubWithKeyframes(
            "y",
            "Y",
            clip.transform.y,
            (next) => updateTransform("y", next),
            { step: 1, precision: 0, suffix: "px" }
          )}
          {renderScrubWithKeyframes(
            "scale",
            "Scale",
            clip.transform.scale,
            (next) => updateTransform("scale", next),
            { min: 0, step: 0.01, precision: 2, id: "property-field-scale" }
          )}
          {renderScrubWithKeyframes(
            "rotation",
            "Rotation",
            clip.transform.rotation,
            (next) => updateTransform("rotation", next),
            {
              step: 1,
              precision: 0,
              suffix: "°",
              id: "property-field-rotation",
            }
          )}
          {renderScrubWithKeyframes(
            "opacity",
            "Opacity",
            clip.transform.opacity,
            (next) => updateTransform("opacity", next),
            { min: 0, max: 1, step: 0.01, precision: 2 }
          )}
        </Section>

        <Section
          title="Timing"
          open={openSections.timing}
          onToggle={() => toggleSection("timing")}
          sectionRef={(node) => {
            sectionRefs.current.timing = node;
          }}
        >
          {renderPlainScrub(
            "timelineStart",
            "Start",
            clip.timelineStart,
            (next) => moveClip(clip.id, Math.max(0, next)),
            { min: 0, step: 0.05, precision: 2, suffix: "s" }
          )}
          {renderPlainScrub(
            "duration",
            "Duration",
            clip.duration,
            (next) =>
              updateClip(clip.id, {
                duration: clamp(
                  next,
                  MIN_DURATION,
                  maxDuration ?? Number.POSITIVE_INFINITY
                ),
              }),
            {
              min: MIN_DURATION,
              max: maxDuration,
              step: 0.05,
              precision: 2,
              suffix: "s",
            }
          )}
          {renderPlainScrub(
            "sourceIn",
            "Source In",
            clip.sourceIn,
            (next) => updateClip(clip.id, { sourceIn: Math.max(0, next) }),
            { min: 0, step: 0.05, precision: 2, suffix: "s" }
          )}
        </Section>

        {showAudio ? (
          <Section
            title="Audio"
            open={openSections.audio}
            onToggle={() => toggleSection("audio")}
            sectionRef={(node) => {
              sectionRefs.current.audio = node;
            }}
          >
            {renderScrubWithKeyframes(
              "volume",
              "Volume",
              clipVolume,
              (next) =>
                updateClip(clip.id, {
                  volume: clamp(next, 0, 1),
                }),
              { min: 0, max: 1, step: 0.01, precision: 2 }
            )}
            {renderPlainScrub(
              "fadeIn",
              "Fade In",
              clip.fadeIn ?? 0,
              (next) =>
                updateClip(clip.id, {
                  fadeIn: clamp(next, 0, clip.duration),
                }),
              {
                min: 0,
                max: clip.duration,
                step: 0.05,
                precision: 2,
                suffix: "s",
              }
            )}
            {renderPlainScrub(
              "fadeOut",
              "Fade Out",
              clip.fadeOut ?? 0,
              (next) =>
                updateClip(clip.id, {
                  fadeOut: clamp(next, 0, clip.duration),
                }),
              {
                min: 0,
                max: clip.duration,
                step: 0.05,
                precision: 2,
                suffix: "s",
              }
            )}
            <label
              htmlFor={domId("mute", clip.id)}
              className="flex cursor-pointer items-center justify-between gap-2 pt-0.5 text-xs font-medium text-[var(--text-secondary)]"
            >
              <span>Mute</span>
              <input
                id={domId("mute", clip.id)}
                type="checkbox"
                checked={Boolean(clip.muted)}
                onChange={(event) =>
                  updateClip(clip.id, { muted: event.target.checked })
                }
                className="h-3.5 w-3.5 cursor-pointer accent-[var(--accent-amber)]"
              />
            </label>
          </Section>
        ) : null}

        {template && template.propSchema.length > 0 ? (
          <Section
            title="Template properties"
            hint={template.name}
            open={openSections.template}
            onToggle={() => toggleSection("template")}
            sectionRef={(node) => {
              sectionRefs.current.template = node;
            }}
          >
            {template.propSchema.map((field) =>
              renderTemplateField(field)
            )}
          </Section>
        ) : null}
      </div>
    </aside>
  );
}

export default PropertiesInspector;
