import { Film, Sparkles, Terminal, Volume2 } from "lucide-react";

export function App() {
  return (
    <div
      className="flex h-screen w-screen flex-col overflow-hidden"
      style={{
        backgroundColor: "var(--bg-canvas)",
        color: "var(--text-primary)",
      }}
    >
      <header
        className="flex h-12 shrink-0 items-center justify-between border-b px-4"
        style={{
          backgroundColor: "var(--bg-panel)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="flex items-center gap-2.5">
          <div
            className="flex h-7 w-7 items-center justify-center rounded-md border"
            style={{
              backgroundColor: "var(--bg-surface)",
              borderColor: "var(--border-subtle)",
              color: "var(--accent-amber)",
            }}
          >
            <Film className="h-4 w-4" />
          </div>
          <span className="text-sm font-semibold tracking-tight">
            CutCode Studio
          </span>
          <span
            className="rounded px-1.5 py-0.5 font-mono text-[10px] uppercase tracking-wider"
            style={{
              backgroundColor: "var(--bg-surface)",
              color: "var(--text-secondary)",
            }}
          >
            Wave 0 Ready
          </span>
        </div>

        <div className="flex items-center gap-3 text-xs" style={{ color: "var(--text-secondary)" }}>
          <span className="flex items-center gap-1.5">
            <span className="h-2 w-2 rounded-full" style={{ backgroundColor: "var(--track-motion)" }} />
            Motion GFX
          </span>
          <span className="flex items-center gap-1.5">
            <span className="h-2 w-2 rounded-full" style={{ backgroundColor: "var(--track-bcut)" }} />
            B-Cut
          </span>
          <span className="flex items-center gap-1.5">
            <span className="h-2 w-2 rounded-full" style={{ backgroundColor: "var(--track-acut)" }} />
            A-Cut
          </span>
          <span className="flex items-center gap-1.5">
            <span className="h-2 w-2 rounded-full" style={{ backgroundColor: "var(--track-voice)" }} />
            Voice
          </span>
        </div>
      </header>

      <main className="grid flex-1 grid-cols-1 gap-3 p-3 md:grid-cols-3">
        <section
          className="flex flex-col justify-between rounded-lg border p-4"
          style={{
            backgroundColor: "var(--bg-panel)",
            borderColor: "var(--border-subtle)",
          }}
        >
          <div className="flex items-center gap-2 text-sm font-medium">
            <Terminal className="h-4 w-4" style={{ color: "var(--track-motion)" }} />
            AI Agent Workbench
          </div>
          <p className="text-xs" style={{ color: "var(--text-secondary)" }}>
            Live PTY terminal and motion code inspector mount here.
          </p>
        </section>

        <section
          className="flex flex-col items-center justify-center rounded-lg border p-4 text-center"
          style={{
            backgroundColor: "var(--bg-panel)",
            borderColor: "var(--border-subtle)",
          }}
        >
          <Sparkles className="mb-2 h-6 w-6" style={{ color: "var(--accent-amber)" }} />
          <h1 className="text-base font-semibold">CutCode Studio</h1>
          <p className="mt-1 max-w-xs text-xs" style={{ color: "var(--text-secondary)" }}>
            Broadcast Studio Dark foundation initialized. Canonical Rust and TypeScript data contracts active.
          </p>
        </section>

        <section
          className="flex flex-col justify-between rounded-lg border p-4"
          style={{
            backgroundColor: "var(--bg-panel)",
            borderColor: "var(--border-subtle)",
          }}
        >
          <div className="flex items-center gap-2 text-sm font-medium">
            <Volume2 className="h-4 w-4" style={{ color: "var(--track-voice)" }} />
            AI Chat &amp; Inspector
          </div>
          <p className="text-xs" style={{ color: "var(--text-secondary)" }}>
            Claude Code, Codex, Antigravity, OpenCode, and Gemini 3.8 TTS controls mount here.
          </p>
        </section>
      </main>
    </div>
  );
}

export default App;
