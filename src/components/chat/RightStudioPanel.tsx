import { SlidersHorizontal } from "lucide-react";
import { PropertiesInspector } from "../properties/PropertiesInspector";

export interface RightStudioPanelProps {
  className?: string;
}

/**
 * Right studio column: full-height properties & keyframes inspector.
 */
export function RightStudioPanel({ className = "" }: RightStudioPanelProps) {
  return (
    <div
      data-testid="right-studio-panel"
      className={`flex h-full min-h-0 flex-col ${className}`}
      style={{ backgroundColor: "var(--bg-panel)" }}
    >
      <div
        className="flex shrink-0 items-center gap-2 border-b px-3 text-xs font-semibold"
        style={{
          height: "var(--panel-header-h)",
          backgroundColor: "var(--bg-surface)",
          borderColor: "var(--border-subtle)",
          color: "var(--text-primary)",
        }}
      >
        <SlidersHorizontal
          className="h-3.5 w-3.5 shrink-0"
          style={{ color: "var(--accent-amber)" }}
          aria-hidden="true"
        />
        <span>Inspector</span>
      </div>
      <div className="min-h-0 flex-1 overflow-hidden">
        <PropertiesInspector hidePanelTitle className="h-full" />
      </div>
    </div>
  );
}

export default RightStudioPanel;
