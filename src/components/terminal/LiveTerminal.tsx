import { useCallback, useEffect, useRef, useState } from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { Eraser, Play, Square } from "lucide-react";
import {
  onPtyExit,
  onPtyOutput,
  ptyKill,
  ptyResize,
  ptySpawn,
  ptyWrite,
  type UnlistenFn,
} from "../../lib/tauriBridge";
import type { AiProviderId } from "../../types/agent";

export interface TerminalProviderOption {
  id: AiProviderId;
  displayName: string;
}

export const DEFAULT_TERMINAL_PROVIDERS: readonly TerminalProviderOption[] = [
  { id: "claude", displayName: "Claude Code" },
  { id: "codex", displayName: "Codex" },
  { id: "agy", displayName: "Antigravity" },
  { id: "opencode", displayName: "OpenCode" },
] as const;

export interface LiveTerminalProps {
  /** Working directory used when launching the PTY session. */
  projectRoot?: string;
  /** Selected AI provider id; `null` launches a plain system shell. */
  providerId?: AiProviderId | null;
  /** Provider options shown in the selector (defaults to the four built-ins). */
  providers?: readonly TerminalProviderOption[];
  onProviderChange?: (providerId: AiProviderId | null) => void;
  /** Optional label shown next to the status pill (e.g. "Claude Code"). */
  activeProviderName?: string;
  /** Notifies the parent when the PTY session starts/stops running. */
  onRunningChange?: (running: boolean) => void;
  /** Whether the terminal panel is currently visible (prevents xterm fit errors while hidden). */
  visible?: boolean;
  className?: string;
}

export type TerminalStatus = "idle" | "running" | "exited";

function readCssVar(name: string, fallback: string): string {
  if (typeof window === "undefined" || typeof document === "undefined") {
    return fallback;
  }
  try {
    const value = window
      .getComputedStyle(document.documentElement)
      .getPropertyValue(name)
      .trim();
    return value || fallback;
  } catch {
    return fallback;
  }
}

function createSessionId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `pty-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function ignoreRejected(result: unknown): void {
  try {
    void Promise.resolve(result).catch(() => {});
  } catch {
    // Ignore synchronous bridge failures.
  }
}

function trackUnlisten(
  subscription: Promise<UnlistenFn> | UnlistenFn | void,
  cancelled: () => boolean,
  unlisteners: UnlistenFn[],
): void {
  if (!subscription) return;
  if (typeof subscription === "function") {
    if (cancelled()) {
      try {
        subscription();
      } catch {
        // Ignore cleanup errors.
      }
    } else {
      unlisteners.push(subscription);
    }
    return;
  }
  Promise.resolve(subscription)
    .then((unlisten) => {
      if (typeof unlisten !== "function") return;
      if (cancelled()) {
        try {
          unlisten();
        } catch {
          // Ignore cleanup errors.
        }
      } else {
        unlisteners.push(unlisten);
      }
    })
    .catch(() => {});
}

export function LiveTerminal({
  projectRoot = "",
  providerId = null,
  providers = DEFAULT_TERMINAL_PROVIDERS,
  onProviderChange,
  activeProviderName,
  onRunningChange,
  visible = true,
  className = "",
}: LiveTerminalProps) {
  const [status, setStatus] = useState<TerminalStatus>("idle");
  const [selectedProvider, setSelectedProvider] = useState<AiProviderId | null>(
    providerId ?? null,
  );
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const containerRef = useRef<HTMLDivElement | null>(null);
  const terminalRef = useRef<XTerm | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const sessionIdRef = useRef<string | null>(null);
  const statusRef = useRef<TerminalStatus>("idle");
  const visibleRef = useRef(visible);
  const onRunningChangeRef = useRef(onRunningChange);

  useEffect(() => {
    visibleRef.current = visible;
    if (!visible) return;
    const container = containerRef.current;
    const fitAddon = fitAddonRef.current;
    const term = terminalRef.current;
    if (!container || !fitAddon || !term) return;
    const frame = requestAnimationFrame(() => {
      if (!visibleRef.current) return;
      try {
        fitAddon.fit();
      } catch {
        // Ignore fit failures in headless environments.
      }
      const cols = Math.max(2, Math.floor(Number(term.cols) || 80));
      const rows = Math.max(1, Math.floor(Number(term.rows) || 24));
      const sessionId = sessionIdRef.current;
      if (sessionId) {
        try {
          ignoreRejected(ptyResize(sessionId, cols, rows));
        } catch {
          // Ignore resize errors.
        }
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [visible]);

  useEffect(() => {
    onRunningChangeRef.current = onRunningChange;
  }, [onRunningChange]);

  useEffect(() => {
    setSelectedProvider(providerId ?? null);
  }, [providerId]);

  const applyStatus = useCallback((next: TerminalStatus) => {
    if (statusRef.current === next) return;
    statusRef.current = next;
    setStatus(next);
    onRunningChangeRef.current?.(next === "running");
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    let term: XTerm;
    let fitAddon: FitAddon;
    try {
      term = new XTerm({
        cursorBlink: true,
        convertEol: true,
        fontFamily:
          '"JetBrains Mono Variable", ui-monospace, monospace',
        fontSize: 12,
        lineHeight: 1.25,
        scrollback: 5000,
        theme: {
          background: readCssVar("--bg-sunken", "#0B0D10"),
          foreground: readCssVar("--text-primary", "#F1F5F9"),
          cursor: readCssVar("--track-motion", "#38BDF8"),
          cursorAccent: readCssVar("--bg-canvas", "#0B0D10"),
          selectionBackground: "rgba(56, 189, 248, 0.3)",
          black: "#0B0D10",
          red: readCssVar("--accent-danger", "#EF4444"),
          green: readCssVar("--accent-success", "#10B981"),
          yellow: readCssVar("--accent-amber", "#F59E0B"),
          blue: readCssVar("--track-motion", "#38BDF8"),
          magenta: readCssVar("--track-voice", "#A78BFA"),
          cyan: "#22D3EE",
          white: "#E2E8F0",
        },
      });
      fitAddon = new FitAddon();
    } catch {
      return;
    }

    terminalRef.current = term;
    fitAddonRef.current = fitAddon;

    try {
      term.loadAddon(fitAddon);
    } catch {
      // Addon support is unavailable (e.g. partial jsdom mock).
    }
    try {
      term.open(container);
    } catch {
      // xterm requires a canvas-capable DOM; keep the panel mounted regardless.
    }

    let disposed = false;
    const isCancelled = () => disposed;

    const fitAndResize = () => {
      if (!visibleRef.current) return;
      try {
        fitAddon.fit();
      } catch {
        // Ignore fit failures in headless environments.
      }
      const cols = Math.max(2, Math.floor(Number(term.cols) || 80));
      const rows = Math.max(1, Math.floor(Number(term.rows) || 24));
      const sessionId = sessionIdRef.current;
      if (sessionId) {
        try {
          ignoreRejected(ptyResize(sessionId, cols, rows));
        } catch {
          // Ignore resize errors.
        }
      }
    };

    fitAndResize();

    let dataDisposable: { dispose?: () => void } | undefined;
    try {
      if (typeof term.onData === "function") {
        dataDisposable = term.onData((data: string) => {
          const sessionId = sessionIdRef.current;
          if (!sessionId) return;
          try {
            ignoreRejected(ptyWrite(sessionId, data));
          } catch {
            // Ignore write errors.
          }
        });
      }
    } catch {
      // Ignore input wiring errors.
    }

    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      try {
        observer = new ResizeObserver(() => fitAndResize());
        observer.observe(container);
      } catch {
        observer = null;
      }
    }
    const handleWindowResize = () => fitAndResize();
    window.addEventListener("resize", handleWindowResize);

    const unlisteners: UnlistenFn[] = [];

    try {
      const outputSub = onPtyOutput((event) => {
        if (disposed || !event) return;
        if (event.sessionId !== sessionIdRef.current) return;
        try {
          term.write(event.data);
        } catch {
          // Ignore terminal write failures.
        }
      });
      trackUnlisten(outputSub, isCancelled, unlisteners);
    } catch {
      // Ignore subscription failures outside Tauri.
    }

    try {
      const exitSub = onPtyExit((event) => {
        if (disposed || !event) return;
        if (event.sessionId !== sessionIdRef.current) return;
        sessionIdRef.current = null;
        const suffix =
          typeof event.exitCode === "number" ? ` (code ${event.exitCode})` : "";
        try {
          term.writeln(`\r\n[process exited${suffix}]`);
        } catch {
          // Ignore terminal write failures.
        }
        applyStatus("exited");
      });
      trackUnlisten(exitSub, isCancelled, unlisteners);
    } catch {
      // Ignore subscription failures outside Tauri.
    }

    return () => {
      disposed = true;
      window.removeEventListener("resize", handleWindowResize);
      try {
        observer?.disconnect();
      } catch {
        // Ignore observer cleanup errors.
      }
      for (const unlisten of unlisteners) {
        try {
          unlisten();
        } catch {
          // Ignore cleanup errors.
        }
      }
      try {
        dataDisposable?.dispose?.();
      } catch {
        // Ignore cleanup errors.
      }
      const activeSession = sessionIdRef.current;
      if (activeSession) {
        sessionIdRef.current = null;
        try {
          ignoreRejected(ptyKill(activeSession));
        } catch {
          // Ignore kill errors during teardown.
        }
      }
      try {
        term.dispose();
      } catch {
        // Ignore disposal errors.
      }
      terminalRef.current = null;
      fitAddonRef.current = null;
    };
  }, [applyStatus]);

  const handleLaunch = useCallback(async () => {
    if (statusRef.current === "running") return;
    const term = terminalRef.current;
    const fitAddon = fitAddonRef.current;
    if (visibleRef.current) {
      try {
        fitAddon?.fit();
      } catch {
        // Ignore fit failures.
      }
    }
    const cols = Math.max(2, Math.floor(Number(term?.cols) || 80));
    const rows = Math.max(1, Math.floor(Number(term?.rows) || 24));
    const sessionId = createSessionId();
    sessionIdRef.current = sessionId;
    setErrorMessage(null);
    applyStatus("running");
    try {
      await ptySpawn(sessionId, projectRoot, selectedProvider, cols, rows);
      if (sessionIdRef.current === sessionId) {
        try {
          term?.focus?.();
        } catch {
          // Ignore focus errors.
        }
      }
    } catch (error) {
      if (sessionIdRef.current !== sessionId) return;
      sessionIdRef.current = null;
      applyStatus("exited");
      const message = error instanceof Error ? error.message : String(error);
      setErrorMessage(`Failed to launch CLI: ${message}`);
      try {
        term?.writeln?.(`\r\n[launch failed] ${message}`);
      } catch {
        // Ignore write errors.
      }
    }
  }, [applyStatus, projectRoot, selectedProvider]);

  const handleStop = useCallback(async () => {
    const sessionId = sessionIdRef.current;
    if (!sessionId) {
      applyStatus("exited");
      return;
    }
    sessionIdRef.current = null;
    applyStatus("exited");
    try {
      await ptyKill(sessionId);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setErrorMessage(`Failed to stop CLI: ${message}`);
    }
  }, [applyStatus]);

  const handleClear = useCallback(() => {
    const term = terminalRef.current;
    if (!term) return;
    try {
      term.clear();
    } catch {
      // Ignore clear errors.
    }
    try {
      term.write("\x1b[2J\x1b[H");
    } catch {
      // Ignore write errors.
    }
  }, []);

  const handleProviderChange = (value: string) => {
    const next = (value || null) as AiProviderId | null;
    setSelectedProvider(next);
    onProviderChange?.(next);
  };

  const statusLabel =
    status === "running" ? "Running" : status === "exited" ? "Exited" : "Idle";
  const statusColor =
    status === "running"
      ? "var(--accent-success)"
      : status === "exited"
        ? "var(--accent-amber)"
        : "var(--text-secondary)";

  return (
    <div
      className={`flex h-full min-h-0 min-w-0 flex-1 flex-col ${className}`}
      data-testid="live-terminal"
      style={{ backgroundColor: "var(--bg-panel)" }}
    >
      <div
        className="flex shrink-0 items-center justify-between gap-2 border-b px-2.5 py-2"
        style={{
          borderColor: "var(--border-subtle)",
          backgroundColor: "var(--bg-panel)",
        }}
      >
        <div className="flex min-w-0 items-center gap-1.5">
          <span
            className={`h-1.5 w-1.5 shrink-0 rounded-full ${status === "running" ? "animate-pulse" : ""}`}
            style={{
              backgroundColor:
                status === "running"
                  ? "var(--accent-success)"
                  : "var(--text-muted)",
            }}
          />
          <span
            className="truncate text-[11px] font-semibold"
            style={{ color: "var(--text-primary)" }}
          >
            {activeProviderName ?? "AI Terminal"}
          </span>
        </div>
        <span
          data-testid="terminal-status"
          className="shrink-0 rounded-[3px] px-1.5 py-0.5 text-[10px] font-semibold leading-none"
          style={{
            color: statusColor,
            backgroundColor: "var(--bg-surface)",
          }}
        >
          {statusLabel}
        </span>
      </div>

      <div
        className="flex shrink-0 flex-col gap-1.5 border-b px-2 py-2"
        style={{
          borderColor: "var(--border-subtle)",
          backgroundColor: "var(--bg-surface)",
        }}
      >
        <div className="flex min-w-0 items-center gap-1.5">
          <label
            htmlFor="terminal-provider-select"
            className="shrink-0 text-[10px] font-semibold uppercase tracking-[0.08em]"
            style={{ color: "var(--text-muted)" }}
          >
            CLI
          </label>
          <select
            id="terminal-provider-select"
            aria-label="AI provider"
            className="h-7 min-w-0 flex-1 rounded-[4px] border px-1.5 text-[11px] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-blue)] disabled:cursor-not-allowed disabled:opacity-60"
            style={{
              backgroundColor: "var(--bg-sunken)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-primary)",
            }}
            value={selectedProvider ?? ""}
            disabled={status === "running"}
            onChange={(event) => handleProviderChange(event.target.value)}
          >
            <option value="">System Shell</option>
            {providers.map((provider) => (
              <option key={provider.id} value={provider.id}>
                {provider.displayName}
              </option>
            ))}
          </select>
        </div>

        <div className="flex flex-wrap items-center gap-1">
          <button
            type="button"
            onClick={() => void handleLaunch()}
            disabled={status === "running"}
            title="Launch the selected CLI in the project folder"
            className="flex h-7 items-center gap-1 rounded-[var(--radius-sm)] border px-2 text-[11px] font-semibold transition-opacity disabled:cursor-not-allowed disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-blue)] focus-visible:ring-offset-1 focus-visible:ring-offset-[var(--bg-surface)]"
            style={{
              backgroundColor: "var(--accent-blue)",
              borderColor: "var(--accent-blue)",
              color: "white",
            }}
          >
            <Play className="h-3 w-3" aria-hidden="true" />
            Launch CLI
          </button>
          <button
            type="button"
            onClick={() => void handleStop()}
            disabled={status !== "running"}
            title="Stop the running CLI process"
            className="flex h-7 items-center gap-1 rounded-[var(--radius-sm)] border px-2 text-[11px] font-semibold transition-opacity disabled:cursor-not-allowed disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-blue)] focus-visible:ring-offset-1 focus-visible:ring-offset-[var(--bg-surface)]"
            style={{
              backgroundColor: "var(--bg-elevated)",
              borderColor: "var(--border-subtle)",
              color: "var(--accent-danger)",
            }}
          >
            <Square className="h-3 w-3" aria-hidden="true" />
            Stop
          </button>
          <button
            type="button"
            onClick={handleClear}
            title="Clear terminal output"
            className="flex h-7 items-center gap-1 rounded-[var(--radius-sm)] border px-2 text-[11px] font-semibold transition-colors hover:bg-[var(--bg-elevated)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-blue)] focus-visible:ring-offset-1 focus-visible:ring-offset-[var(--bg-surface)]"
            style={{
              backgroundColor: "var(--bg-elevated)",
              borderColor: "var(--border-subtle)",
              color: "var(--text-secondary)",
            }}
          >
            <Eraser className="h-3 w-3" aria-hidden="true" />
            Clear
          </button>
        </div>
      </div>

      {errorMessage ? (
        <div
          role="alert"
          className="shrink-0 border-b px-2.5 py-1.5 text-[11px]"
          style={{
            borderColor: "var(--border-subtle)",
            backgroundColor: "var(--bg-sunken)",
            color: "var(--accent-danger)",
          }}
        >
          {errorMessage}
        </div>
      ) : null}

      <div
        className="relative min-h-0 flex-1"
        style={{ backgroundColor: "var(--bg-sunken)" }}
      >
        <div
          ref={containerRef}
          data-testid="xterm-container"
          className="h-full w-full overflow-hidden px-1.5 py-1"
        />
      </div>
    </div>
  );
}

export default LiveTerminal;
