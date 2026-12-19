# AGENTS.md

CutCode Studio is a Tauri v2 desktop AI video editor (React 19 + TypeScript + Vite 6 frontend, Rust backend). `tasks.md` is the authoritative roadmap and contract spec.

## Current state

- All 13 tasks (Waves 0–3) are complete.
- Rust backend modules are implemented in `src-tauri/src/{models,project,media,export,agents,tts}/`. Frontend engines live in `src/engine/`, `src/store/useEditorStore.ts`, and `src/templates/`. Studio panels live in `src/components/{layout,terminal,preview,chat,properties,tts,timeline,templates}/`.
- AI agents get a bundled editing skill from `skills/cutcode-video-editor/` (embedded via `include_str!` in `src-tauri/src/agents/skill.rs`). It is materialized to `<project>/.ai-editor/skills/cutcode-video-editor/` on project creation and before every agent run, and the prompt preamble points at it plus `.ai-editor/CONTEXT.md`.
- All 19 Tauri commands + managed states (`ProjectWatcherState`, `AgentState`) are registered in `lib.rs`.
- `src/App.tsx` renders `AppShell` (resizable 4-zone studio with instant demo project, shortcuts, and live project sync hooks in `src/hooks/`).
- `graphify-out/` is generated output; don't hand-edit it.

## Commands

```bash
npm install
npm run dev                 # Vite only, http://localhost:1420 (strict port; Tauri expects it)
npm run tauri dev           # full desktop app
npm run build               # tsc --noEmit && vite build
npm test                    # vitest run
npx vitest run src/types    # single file/dir
cd src-tauri && cargo test  # Rust tests
cd src-tauri && cargo test models::   # single module
cd src-tauri && cargo clippy --all-targets
```

There is no ESLint/Prettier setup or `lint` script; typechecking (`tsc`) and `clippy` are the checks. Task 13 defines the full gate (`cargo test`, `cargo clippy --all-targets`, `npx tsc --noEmit`, `npx vitest run`, `npm run build`, `npx tauri build --debug --no-bundle`).

## Architecture / IPC

- Frontend lives in `src/`, Rust/Tauri in `src-tauri/`. Rust entrypoint is `src-tauri/src/lib.rs`; the crate is `cutcode-studio` with library `cutcode_studio_lib`.
- All Tauri commands must be registered in `lib.rs` (`invoke_handler` / managed state). Only the Task 2 project commands are wired so far; bridge calls for media/agents/TTS will fail in the desktop app until Task 13 registers them.
- `src/lib/tauriBridge.ts` is the single IPC surface. Its non-Tauri fallbacks are load-bearing: Vitest runs in jsdom with no Tauri runtime and the contract tests rely on the mock results.
- Contracts are duplicated deliberately: `src/types/*.ts` ↔ `src-tauri/src/models/*.rs`, using camelCase JSON (with snake_case enum wire values such as `TrackKind`). IPC names live in `src/types/ipc.ts`.
- `src/types/__tests__/contracts.test.ts` pins exactly 19 command names, 6 event names, enum values, and TTS constants. Update Rust, TS, and this test together when changing contracts.
- Vite ignores `src-tauri/**`; Rust checks must be run separately.
- Edit the bundled AI skill only under `skills/cutcode-video-editor/`; the copies under a project's `.ai-editor/skills/` are generated and ignored by git. Keep the prompt preamble in `src-tauri/src/agents/skill.rs`, the skill docs, and the `AGENT_GUIDE` templates in sync.

## Conventions and gotchas

- TypeScript is strict with `noUnusedLocals`/`noUnusedParameters`; `npm run build` fails on unused code.
- Tailwind CSS v4 via `@tailwindcss/vite`. Use the design tokens in `src/index.css` (`var(--track-motion)`, `var(--accent-amber)`, etc.) rather than hardcoded colors; the palette is locked in `tasks.md` Task 1.
- `@testing-library/jest-dom` is installed but no Vitest `setupFiles` is configured. Import matchers explicitly or add setup config before using `toBeInTheDocument`-style assertions.
- FFmpeg/FFprobe must be on `PATH` for the media/export tasks and their integration tests.
- The Tauri CSP only allows the Gemini TTS origin for `connect-src`; add any new API origin to `src-tauri/tauri.conf.json` or requests will be blocked.
- Media playback relies on the asset protocol (`assetProtocol` scope `**`) and `convertFileSrc`; keep using the bridge helper instead of raw file paths.
