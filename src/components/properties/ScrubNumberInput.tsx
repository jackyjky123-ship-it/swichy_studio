import { useEffect, useId, useRef, useState } from "react";
import type {
  KeyboardEvent as ReactKeyboardEvent,
  PointerEvent as ReactPointerEvent,
} from "react";

export interface ScrubNumberInputProps {
  /** Visible label. Also acts as a drag-to-scrub handle. */
  label: string;
  value: number;
  onChange: (value: number) => void;
  min?: number;
  max?: number;
  step?: number;
  /** Decimal places used for formatted display and emitted values. */
  precision?: number;
  suffix?: string;
  disabled?: boolean;
  id?: string;
  className?: string;
}

function decimalsFromStep(step: number): number {
  if (!Number.isFinite(step) || step <= 0) return 0;
  const text = step.toString();
  if (text.includes("e-")) {
    const exponent = Number(text.split("e-")[1]);
    return Number.isFinite(exponent)
      ? Math.min(6, Math.max(0, exponent))
      : 0;
  }
  const dot = text.indexOf(".");
  return dot >= 0 ? Math.min(6, text.length - dot - 1) : 0;
}

function clampValue(value: number, min?: number, max?: number): number {
  let next = value;
  if (typeof min === "number" && Number.isFinite(min)) {
    next = Math.max(min, next);
  }
  if (typeof max === "number" && Number.isFinite(max)) {
    next = Math.min(max, next);
  }
  return next;
}

function roundTo(value: number, precision: number): number {
  if (!Number.isFinite(value)) return 0;
  const places = Math.max(0, Math.min(8, Math.trunc(precision)));
  const factor = 10 ** places;
  return Math.round((value + Number.EPSILON) * factor) / factor;
}

/**
 * Numeric field with a label that acts as an EW drag-to-scrub handle.
 * Dragging adjusts the value by `step` per pixel of horizontal movement;
 * clicking into the input allows direct typing with min/max clamping.
 */
export function ScrubNumberInput({
  label,
  value,
  onChange,
  min,
  max,
  step = 1,
  precision,
  suffix,
  disabled = false,
  id,
  className,
}: ScrubNumberInputProps) {
  const autoId = useId();
  const inputId = id ?? `scrub-${autoId}`;
  const safeStep = Number.isFinite(step) && step > 0 ? step : 1;
  const safeValue = Number.isFinite(value) ? value : 0;
  const safePrecision = precision ?? decimalsFromStep(safeStep);

  const [draft, setDraft] = useState<string | null>(null);
  const [scrubbing, setScrubbing] = useState(false);
  const skipBlurCommitRef = useRef(false);

  const dragRef = useRef<{
    startX: number;
    startValue: number;
    lastEmitted: number;
  } | null>(null);

  const onChangeRef = useRef(onChange);
  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  const format = (n: number): string => {
    if (!Number.isFinite(n)) return (0).toFixed(safePrecision);
    const normalized =
      Object.is(n, -0) || Math.abs(n) < 1e-12 ? 0 : n;
    return normalized.toFixed(safePrecision);
  };

  const normalize = (raw: number): number =>
    roundTo(clampValue(raw, min, max), safePrecision);

  const emit = (raw: number) => {
    if (!Number.isFinite(raw)) return;
    const next = normalize(raw);
    if (next !== safeValue) onChangeRef.current(next);
  };

  useEffect(() => {
    if (!scrubbing) return;

    const handleMove = (event: PointerEvent) => {
      const drag = dragRef.current;
      if (!drag) return;
      const delta = event.clientX - drag.startX;
      const next = normalize(drag.startValue + delta * safeStep);
      if (next !== drag.lastEmitted) {
        drag.lastEmitted = next;
        onChangeRef.current(next);
      }
    };

    const stop = () => {
      dragRef.current = null;
      setScrubbing(false);
    };

    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", stop);
    window.addEventListener("pointercancel", stop);
    return () => {
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", stop);
      window.removeEventListener("pointercancel", stop);
    };
    // normalize/onChange are read through refs or recomputed from these deps.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scrubbing, safeStep, min, max, safePrecision]);

  const handlePointerDown = (event: ReactPointerEvent<HTMLElement>) => {
    if (disabled) return;
    if (typeof event.button === "number" && event.button !== 0) return;
    event.preventDefault();
    dragRef.current = {
      startX: event.clientX,
      startValue: safeValue,
      lastEmitted: safeValue,
    };
    setDraft(null);
    setScrubbing(true);
  };

  const handleInputChange = (raw: string) => {
    setDraft(raw);
    const trimmed = raw.trim();
    if (
      trimmed === "" ||
      trimmed === "-" ||
      trimmed === "." ||
      trimmed === "-."
    ) {
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isFinite(parsed)) return;
    emit(parsed);
  };

  const commitDraft = () => {
    if (draft === null) return;
    const trimmed = draft.trim();
    const parsed = Number(trimmed);
    if (trimmed !== "" && Number.isFinite(parsed)) {
      emit(parsed);
    }
    setDraft(null);
  };

  const handleBlur = () => {
    if (skipBlurCommitRef.current) {
      skipBlurCommitRef.current = false;
      setDraft(null);
      return;
    }
    commitDraft();
  };

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      event.currentTarget.blur();
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      skipBlurCommitRef.current = true;
      setDraft(null);
      event.currentTarget.blur();
      return;
    }
    if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      const typed =
        draft !== null && draft.trim() !== "" ? Number(draft) : safeValue;
      const base = Number.isFinite(typed) ? typed : safeValue;
      const direction = event.key === "ArrowUp" ? 1 : -1;
      const multiplier = event.shiftKey ? 10 : 1;
      const next = normalize(base + direction * safeStep * multiplier);
      setDraft(null);
      if (next !== safeValue) onChangeRef.current(next);
    }
  };

  return (
    <div
      className={[
        "flex min-w-0 items-center justify-between gap-1.5",
        className ?? "",
      ].join(" ")}
    >
      <label
        htmlFor={inputId}
        onPointerDown={handlePointerDown}
        title={disabled ? label : `${label} — drag to scrub`}
        className={[
          "flex w-[68px] shrink-0 select-none items-center gap-1 text-xs font-medium",
          "text-[var(--text-secondary)]",
          disabled
            ? "cursor-not-allowed opacity-50"
            : "cursor-ew-resize hover:text-[var(--text-primary)]",
          scrubbing ? "text-[var(--accent-amber)]" : "",
        ].join(" ")}
      >
        <span aria-hidden="true" className="text-[11px] leading-none opacity-60">
          ↔
        </span>
        <span className="truncate">{label}</span>
      </label>

      <div
        className={[
          "flex min-w-[54px] max-w-[84px] flex-1 items-center rounded-[var(--radius-md)] border bg-[var(--bg-surface)]",
          "transition-colors duration-100",
          scrubbing
            ? "border-[var(--accent-amber)] ring-1 ring-[var(--accent-amber)]"
            : "border-[var(--border-subtle)] focus-within:border-[var(--accent-amber)]",
          disabled ? "opacity-50" : "",
        ].join(" ")}
      >
        <input
          id={inputId}
          type="text"
          inputMode="decimal"
          aria-label={label}
          value={draft ?? format(safeValue)}
          disabled={disabled}
          onChange={(event) => handleInputChange(event.target.value)}
          onFocus={(event) => {
            if (draft === null) setDraft(format(safeValue));
            event.currentTarget.select();
          }}
          onBlur={handleBlur}
          onKeyDown={handleKeyDown}
          className="w-full min-w-0 bg-transparent px-1.5 py-1 text-right font-mono text-[11px] tabular-nums text-[var(--text-primary)] outline-none disabled:cursor-not-allowed"
        />
        {suffix ? (
          <span className="pr-1.5 font-mono text-[11px] font-medium text-[var(--text-muted)]">
            {suffix}
          </span>
        ) : null}
      </div>
    </div>
  );
}

export default ScrubNumberInput;
