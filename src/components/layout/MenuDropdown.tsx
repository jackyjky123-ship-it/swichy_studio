import { useEffect, useRef, useState } from "react";
import { Check, ChevronDown } from "lucide-react";

export type MenuDropdownItem =
  | {
      kind: "action";
      label: string;
      ariaLabel?: string;
      shortcut?: string;
      disabled?: boolean;
      checked?: boolean;
      onSelect: () => void;
    }
  | { kind: "separator" };

export interface MenuDropdownProps {
  label: string;
  items: readonly MenuDropdownItem[];
  className?: string;
}

export function MenuDropdown({
  label,
  items,
  className = "",
}: MenuDropdownProps) {
  const [open, setOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;

    const firstItem = menuRef.current?.querySelector<HTMLButtonElement>(
      '[role="menuitem"]:not(:disabled)'
    );
    firstItem?.focus();

    const handleMouseDown = (event: MouseEvent) => {
      const container = containerRef.current;
      if (container && event.target instanceof Node && container.contains(event.target)) {
        return;
      }
      setOpen(false);
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      // Keep global editor shortcuts (Space, Delete, etc.) from firing while
      // a menu is open, even when a menu item has focus.
      event.stopPropagation();
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
        triggerRef.current?.focus();
        return;
      }
      if (event.key === "Tab") {
        setOpen(false);
        return;
      }
      const menuItems = Array.from(
        menuRef.current?.querySelectorAll<HTMLButtonElement>(
          '[role="menuitem"]:not(:disabled)'
        ) ?? []
      );
      if (menuItems.length === 0) return;
      const activeIndex = menuItems.indexOf(
        document.activeElement as HTMLButtonElement
      );
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const direction = event.key === "ArrowDown" ? 1 : -1;
        const nextIndex =
          activeIndex === -1
            ? direction === 1
              ? 0
              : menuItems.length - 1
            : (activeIndex + direction + menuItems.length) % menuItems.length;
        menuItems[nextIndex]?.focus();
      } else if (event.key === "Home") {
        event.preventDefault();
        menuItems[0]?.focus();
      } else if (event.key === "End") {
        event.preventDefault();
        menuItems[menuItems.length - 1]?.focus();
      }
    };

    document.addEventListener("mousedown", handleMouseDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handleMouseDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [open]);

  return (
    <div ref={containerRef} className={`relative ${className}`}>
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
        className="inline-flex h-7 items-center gap-0.5 rounded-[4px] px-2 text-xs font-medium transition-colors focus:outline-none"
        style={{
          backgroundColor: open ? "var(--bg-elevated)" : "transparent",
          color: open ? "var(--text-primary)" : "var(--text-secondary)",
        }}
        onMouseEnter={(event) => {
          if (!open) {
            event.currentTarget.style.backgroundColor = "var(--bg-elevated)";
          }
        }}
        onMouseLeave={(event) => {
          if (!open) {
            event.currentTarget.style.backgroundColor = "transparent";
          }
        }}
      >
        <span>{label}</span>
        <ChevronDown className="h-3 w-3 opacity-60" aria-hidden="true" />
      </button>

      {open ? (
        <div
          ref={menuRef}
          role="menu"
          aria-label={label}
          className="absolute left-0 top-full z-50 mt-1 min-w-[210px] rounded-[6px] border p-1 shadow-xl"
          style={{
            backgroundColor: "var(--bg-panel)",
            borderColor: "var(--border-strong)",
          }}
        >
          {items.map((item, index) => {
            if (item.kind === "separator") {
              return (
                <div
                  key={`separator-${index}`}
                  role="separator"
                  className="my-1 h-px"
                  style={{ backgroundColor: "var(--border-subtle)" }}
                />
              );
            }
            return (
              <button
                key={`${item.label}-${index}`}
                type="button"
                role="menuitem"
                aria-label={item.ariaLabel ?? item.label}
                disabled={item.disabled}
                onClick={() => {
                  setOpen(false);
                  item.onSelect();
                }}
                className="flex w-full items-center gap-2 rounded-[4px] px-2 py-1.5 text-left text-xs transition-colors hover:bg-[var(--bg-elevated)] focus:bg-[var(--bg-elevated)] focus:outline-none disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-transparent"
                style={{ color: "var(--text-secondary)" }}
              >
                <span className="flex h-3.5 w-3.5 shrink-0 items-center justify-center">
                  {item.checked ? (
                    <Check
                      className="h-3.5 w-3.5"
                      style={{ color: "var(--accent-blue)" }}
                      aria-hidden="true"
                    />
                  ) : null}
                </span>
                <span className="min-w-0 flex-1 truncate">{item.label}</span>
                {item.shortcut ? (
                  <span
                    className="shrink-0 font-mono text-[10px] tabular-nums"
                    style={{ color: "var(--text-muted)" }}
                  >
                    {item.shortcut}
                  </span>
                ) : null}
              </button>
            );
          })}
        </div>
      ) : null}
    </div>
  );
}

export default MenuDropdown;
