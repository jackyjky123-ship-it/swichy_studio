import { useState } from "react";
import {
  Clock,
  LayoutTemplate,
  Move,
  SlidersHorizontal,
  Volume2,
} from "lucide-react";
import {
  PropertiesInspector,
  type PropertiesCategory,
  type TransformFocusRequest,
} from "../properties/PropertiesInspector";

export interface RightStudioPanelProps {
  className?: string;
  focusRequest?: TransformFocusRequest | null;
}

interface CategoryDef {
  id: PropertiesCategory;
  label: string;
  icon: typeof Move;
}

const CATEGORIES: ReadonlyArray<CategoryDef> = [
  { id: "transform", label: "Transform", icon: Move },
  { id: "timing", label: "Timing", icon: Clock },
  { id: "template", label: "Template", icon: LayoutTemplate },
  { id: "audio", label: "Audio", icon: Volume2 },
];

/**
 * Right studio column: full-height properties & keyframes inspector with a
 * Blender-style vertical category icon rail.
 */
export function RightStudioPanel({
  className = "",
  focusRequest = null,
}: RightStudioPanelProps) {
  const [activeCategory, setActiveCategory] =
    useState<PropertiesCategory>("transform");

  return (
    <div
      data-testid="right-studio-panel"
      className={`flex h-full min-h-0 flex-col ${className}`}
      style={{ backgroundColor: "var(--bg-panel)" }}
    >
      <div
        className="flex shrink-0 items-center gap-2 border-b px-2.5 text-xs font-semibold"
        style={{
          height: "var(--panel-header-h)",
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
          color: "var(--text-primary)",
        }}
      >
        <SlidersHorizontal
          className="h-3.5 w-3.5 shrink-0"
          style={{ color: "var(--accent-blue)" }}
          aria-hidden="true"
        />
        <span>Properties</span>
      </div>

      <div className="flex min-h-0 flex-1">
        <div
          role="toolbar"
          aria-label="Property categories"
          aria-orientation="vertical"
          className="flex w-[30px] shrink-0 flex-col items-center gap-0.5 border-r py-1.5"
          style={{
            backgroundColor: "var(--bg-sunken)",
            borderColor: "var(--border-subtle)",
          }}
        >
          {CATEGORIES.map((category) => {
            const Icon = category.icon;
            const active = activeCategory === category.id;
            return (
              <button
                key={category.id}
                type="button"
                aria-label={category.label}
                aria-pressed={active}
                title={category.label}
                onClick={() => setActiveCategory(category.id)}
                className={[
                  "relative flex h-7 w-7 items-center justify-center rounded-[4px] transition-colors focus:outline-none",
                  active
                    ? "bg-[var(--accent-blue)] text-white"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]",
                ].join(" ")}
              >
                {active ? (
                  <span
                    aria-hidden="true"
                    className="absolute left-0 top-1/2 h-4 w-[2px] -translate-y-1/2 rounded-r bg-white/80"
                  />
                ) : null}
                <Icon className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            );
          })}
        </div>

        <div className="min-h-0 min-w-0 flex-1 overflow-hidden">
          <PropertiesInspector
            hidePanelTitle
            activeCategory={activeCategory}
            focusRequest={focusRequest}
            className="h-full"
          />
        </div>
      </div>
    </div>
  );
}

export default RightStudioPanel;
