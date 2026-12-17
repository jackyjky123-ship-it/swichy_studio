import { useState, type KeyboardEvent, type MouseEvent as ReactMouseEvent } from "react";

export interface PanelResizerProps {
  orientation: "vertical" | "horizontal";
  label: string;
  value: number;
  min: number;
  max: number;
  defaultValue: number;
  /** When true, dragging/arrowing toward start (left/up) increases the panel size. */
  invert?: boolean;
  onChange: (next: number) => void;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

const KEYBOARD_STEP = 16;

export function PanelResizer({
  orientation,
  label,
  value,
  min,
  max,
  defaultValue,
  invert = false,
  onChange,
}: PanelResizerProps) {
  const [dragging, setDragging] = useState(false);
  const [hovered, setHovered] = useState(false);
  const isVertical = orientation === "vertical";

  const handleMouseDown = (event: ReactMouseEvent<HTMLDivElement>) => {
    event.preventDefault();
    const startPos = isVertical ? event.clientX : event.clientY;
    const startValue = value;
    setDragging(true);

    const handleMove = (moveEvent: MouseEvent) => {
      const currentPos = isVertical ? moveEvent.clientX : moveEvent.clientY;
      const delta = currentPos - startPos;
      const signedDelta = invert ? -delta : delta;
      onChange(clamp(startValue + signedDelta, min, max));
    };

    const handleUp = () => {
      window.removeEventListener("mousemove", handleMove);
      window.removeEventListener("mouseup", handleUp);
      setDragging(false);
    };

    window.addEventListener("mousemove", handleMove);
    window.addEventListener("mouseup", handleUp);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    let delta = 0;
    if (isVertical) {
      if (event.key === "ArrowRight") delta = invert ? -KEYBOARD_STEP : KEYBOARD_STEP;
      else if (event.key === "ArrowLeft") delta = invert ? KEYBOARD_STEP : -KEYBOARD_STEP;
    } else {
      if (event.key === "ArrowDown") delta = invert ? -KEYBOARD_STEP : KEYBOARD_STEP;
      else if (event.key === "ArrowUp") delta = invert ? KEYBOARD_STEP : -KEYBOARD_STEP;
    }
    if (delta !== 0) {
      event.preventDefault();
      onChange(clamp(value + delta, min, max));
    } else if (event.key === "Home") {
      event.preventDefault();
      onChange(min);
    } else if (event.key === "End") {
      event.preventDefault();
      onChange(max);
    }
  };

  const handleDoubleClick = () => {
    onChange(clamp(defaultValue, min, max));
  };

  const active = dragging || hovered;

  return (
    <div
      role="separator"
      tabIndex={0}
      aria-orientation={orientation}
      aria-label={label}
      aria-valuenow={Math.round(value)}
      aria-valuemin={min}
      aria-valuemax={max}
      title={`${label} (double-click to reset)`}
      onMouseDown={handleMouseDown}
      onKeyDown={handleKeyDown}
      onDoubleClick={handleDoubleClick}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className={`group relative flex shrink-0 select-none items-center justify-center focus:outline-none ${
        isVertical ? "w-[5px] cursor-col-resize" : "h-[5px] cursor-row-resize"
      }`}
      style={{ backgroundColor: "transparent" }}
    >
      <div
        aria-hidden="true"
        className={`rounded-full transition-colors ${
          isVertical ? "h-10 w-[2px]" : "h-[2px] w-10"
        }`}
        style={{
          backgroundColor: active ? "var(--accent-blue)" : "transparent",
        }}
      />
    </div>
  );
}

export default PanelResizer;
