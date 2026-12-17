import { useEffect } from "react";
import { useEditorStore } from "../store/useEditorStore";

export interface UseKeyboardShortcutsOptions {
  enabled?: boolean;
}

/** True when keyboard input should go to a focused form field instead of the NLE. */
export function isEditableTarget(target: EventTarget | null): boolean {
  if (!target || typeof target !== "object") return false;
  const element = target as HTMLElement;
  if (typeof element.tagName !== "string") return false;
  const tag = element.tagName.toUpperCase();
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  if (element.isContentEditable) return true;
  return Boolean(
    typeof element.closest === "function" &&
      element.closest("[contenteditable='true']"),
  );
}

/**
 * Global NLE keyboard shortcuts (single source of truth for the studio).
 *
 * - Space: play/pause
 * - V / C: select / split tools
 * - Ctrl/Cmd+X, V, C: cut / paste / copy
 * - Delete/Backspace: remove selected keyframe or clips
 * - N: toggle magnet snapping
 * - K: toggle keyframe lane
 * - - / + / Shift+Z: zoom out / in / fit
 * - Ctrl/Cmd+Z / Ctrl/Cmd+Shift+Z / Ctrl+Y: undo / redo
 * - Arrow left/right: step one frame; Home/End: jump to start/end
 */
export function useKeyboardShortcuts(
  options: UseKeyboardShortcutsOptions = {},
): void {
  const { enabled = true } = options;

  useEffect(() => {
    if (!enabled || typeof window === "undefined") return;

    const handler = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (isEditableTarget(event.target)) return;
      if (event.altKey) return;

      const store = useEditorStore.getState();
      if (!store.manifest) return;

      const key = event.key;
      const lower = key.toLowerCase();
      const mod = event.metaKey || event.ctrlKey;

      const consume = () => {
        event.preventDefault();
        event.stopPropagation();
      };

      if (mod) {
        if (lower === "z") {
          consume();
          if (event.shiftKey) store.redo();
          else store.undo();
          return;
        }
        if (lower === "y") {
          consume();
          store.redo();
          return;
        }
        if (lower === "x") {
          consume();
          store.cutSelected();
          return;
        }
        if (lower === "v") {
          consume();
          store.pasteClipboard();
          return;
        }
        if (lower === "c") {
          consume();
          store.copySelected();
          return;
        }
        return;
      }

      if (key === " ") {
        consume();
        store.togglePlayback();
        return;
      }

      if (key === "Delete" || key === "Backspace") {
        consume();
        if (store.selectedKeyframe) store.removeSelectedKeyframe();
        else store.deleteSelected();
        return;
      }

      if (lower === "v") {
        consume();
        store.setToolMode("select");
        return;
      }
      if (lower === "c") {
        consume();
        store.setToolMode("split");
        return;
      }
      if (lower === "n") {
        consume();
        store.toggleMagnet();
        return;
      }
      if (lower === "k") {
        consume();
        store.toggleKeyframes();
        return;
      }
      if (lower === "z" && event.shiftKey) {
        consume();
        store.zoomFit();
        return;
      }
      if (key === "-" || key === "_") {
        consume();
        store.zoomOut();
        return;
      }
      if (key === "+" || key === "=") {
        consume();
        store.zoomIn();
        return;
      }
      if (key === "ArrowLeft" || key === "ArrowRight") {
        consume();
        const fps = store.manifest.fps > 0 ? store.manifest.fps : 30;
        const direction = key === "ArrowLeft" ? -1 : 1;
        store.setCurrentTime(store.currentTime + direction / fps);
        return;
      }
      if (key === "Home") {
        consume();
        store.setCurrentTime(0);
        return;
      }
      if (key === "End") {
        consume();
        store.setCurrentTime(store.duration);
      }
    };

    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [enabled]);
}
