import { SlidersHorizontal } from "lucide-react";
import { PropertiesInspector } from "../properties/PropertiesInspector";
import { AiChatPane } from "./AiChatPane";

export interface RightStudioPanelProps {
  projectRoot?: string;
  className?: string;
}

/**
 * Right studio column: AI chat on top, properties & keyframes inspector below.
 */
export function RightStudioPanel({
  projectRoot,
  className = "",
}: RightStudioPanelProps) {
  return (
    <div
      data-testid="right-studio-panel"
      className={`flex h-full min-h-0 flex-col ${className}`}
      style={{ backgroundColor: "var(--bg-panel)" }}
    >
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
        <AiChatPane projectRoot={projectRoot} />
      </div>
      <div
        className="flex min-h-0 shrink-0 flex-col border-t"
        style={{
          borderColor: "var(--border-subtle)",
          maxHeight: "48%",
        }}
      >
        <div
          className="flex h-7 shrink-0 items-center gap-1.5 border-b px-2.5 text-[11px] font-semibold uppercase tracking-wider"
          style={{
            backgroundColor: "var(--bg-surface)",
            borderColor: "var(--border-subtle)",
            color: "var(--text-secondary)",
          }}
        >
          <SlidersHorizontal className="h-3.5 w-3.5" />
          Properties &amp; Keyframes
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <PropertiesInspector />
        </div>
      </div>
    </div>
  );
}

export default RightStudioPanel;
