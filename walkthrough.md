# CutCode Studio — Final Walkthrough

CutCode Studio is a Tauri v2 desktop AI video editor built on the **Project-as-Code** model: a workspace is a `project.json` manifest plus a `motion/*.ts` Canvas2D sandbox directory and an `assets/` folder. A Rust `notify` watcher keeps the React UI in bidirectional sync with local desktop AI coding agents (Claude Code, Codex, Antigravity, OpenCode), so both agents and the timeline/properties/keyframe tools can edit the same project.

## Verification Gate

All six required commands pass (run from the repository root unless noted):

| # | Command | Result |
|---|---------|--------|
| 1 | `cd src-tauri && cargo test --offline` | **116 passed**, 0 failed |
| 2 | `cd src-tauri && cargo clippy --all-targets --offline` | **clean** (no warnings) |
| 3 | `npx tsc --noEmit` | **clean** (strict, no unused locals/params) |
| 4 | `npx vitest run` | **195 passed** across 14 test files |
| 5 | `npm run build` | **success** (code-split, no chunk warnings) |
| 6 | `npx tauri build --debug --no-bundle` | **success** (`src-tauri/target/debug/cutcode-studio`) |

## What Was Built (Tasks 1–13)

### Rust backend (`src-tauri/src/`)
- **Models** (`models/`): canonical camelCase contracts (`ProjectManifest`, `Track`, `Clip`, `Keyframe`, agent + TTS types, IPC/event constants).
- **Project workspace & watcher** (`project/`): atomic `project.json` create/open/save (tmp + rename), motion-file read/write with path-traversal and symlink guards, `notify` watcher with SHA-256 echo suppression and debounce.
- **Media & export** (`media/`, `export/`): FFprobe metadata, waveform peak extraction, reference-video storyboard frames, FFmpeg export with progress events.
- **Agent bridge** (`agents/`): provider detection (Claude Code, Codex, Antigravity, OpenCode), interactive PTY sessions via `portable-pty`, one-shot prompt execution with streamed events.
- **TTS** (`tts/`): Gemini 3.8 TTS (`gemini-3.8-flash-lite-tts` default / `gemini-3.8-flash-tts`), 8 voices, vocal tags, disk cache, quota tracking, OS-keychain-backed API key status.
- **Command registration** (`lib.rs`): all **19 Tauri commands** and both managed states (`ProjectWatcherState`, `AgentState`) are registered.

### Frontend engines & store (`src/`)
- Timeline math, razor split, trim, magnetic snapping, keyframes/easing evaluation, and an undo/redo Zustand store (`src/store/useEditorStore.ts`).
- Canvas2D motion sandbox using `sucrase` to compile `motion/*.ts` live, with six built-in templates (`src/templates/builtinTemplates.ts`).
- Single IPC surface (`src/lib/tauriBridge.ts`) with load-bearing browser-preview fallbacks used by Vitest and `npm run dev`.

### Studio UI (`src/components/`)
- **AppShell** (`layout/`): resizable 4-zone layout — TopBar (new/open/save, undo/redo, Template Library), left AI workbench, center preview, right chat + inspector, bottom timeline. Loads an instant in-memory demo project on first launch.
- **Left workbench** (`terminal/`): `xterm.js` PTY terminal for AI agents (launch/stop/clear, provider selector) and Motion Code Viewer (file picker, live compile status, save + hot reload).
- **Center preview** (`preview/`): aspect-locked VideoStage (rAF transport clock, synced video/audio layers, Canvas2D motion overlay, safe zones, drag positioning), TransportBar (timecode, frame stepping, loop, zoom, audio), ExportModal (output path, progress, motion-overlay PNG pass).
- **Right panel** (`chat/`, `properties/`, `tts/`): AiChatPane (provider detection, reference-video chip, context pills, streaming transcript, stop), RightStudioPanel wrapping it above the PropertiesInspector (transform, timing, audio, dynamic template props, ◆ keyframes, easing), and the SpeechModal for Gemini TTS generation onto the Voice track.
- **Timeline** (`timeline/`): four tracks (Motion GFX, B-Cut, A-Cut, Voice) with adaptive ruler, magnetic snapping, trim/drag/razor split, waveforms, and an inline draggable keyframe diamond lane.
- **Template Library Drawer** (`templates/`): searchable slide-over of the six built-in motion templates; inserts a Motion GFX clip at the playhead with default props and selects it.
- **Hooks** (`hooks/`): `useKeyboardShortcuts` (Space, V/C, Ctrl/Cmd+X/C/V, Delete, N, K, +/−/Shift+Z, Ctrl/Cmd+Z/Shift+Z/Y, arrows/Home/End) and `useProjectSync` (external update reconciliation with echo suppression, motion file hot reload, debounced atomic autosave).

## Files Added/Changed in Task 13

- `src-tauri/src/lib.rs` — registers all 19 commands + `AgentState`
- `src/App.tsx` — renders `AppShell`
- `src/components/layout/{TopBar,AppShell}.tsx`
- `src/components/chat/RightStudioPanel.tsx`
- `src/components/templates/TemplateLibraryDrawer.tsx`
- `src/hooks/{useKeyboardShortcuts,useProjectSync}.ts`
- `src/templates/demoProject.ts`
- `src/__tests__/AppIntegration.test.tsx` — 7 integration tests
- `vite.config.ts` — vendor chunk splitting (`xterm`, `sucrase`, `react-vendor`, `icons`)
- `walkthrough.md` — this document

## Integration Test Coverage (`src/__tests__/AppIntegration.test.tsx`)

1. 4-zone shell renders with the instant demo project and all four tracks.
2. Play/pause, razor split via timeline tool, and undo/redo via button + keyboard.
3. Gemini TTS Speech modal opens/closes from the timeline toolbar.
4. Template Library drawer inserts a Motion GFX clip at the playhead.
5. Properties keyframe diamond toggles and dynamic template props edit.
6. External `project.json` watcher update reconciles into the store/UI with no save echo.
7. Watcher motion-file change streams into the Motion Code viewer.

## Manual Verification

1. **Browser preview (fastest):**
   ```bash
   npm run dev            # http://localhost:1420
   ```
   The demo project loads immediately. Try play/pause, split tool (`C`) on a clip, undo (`Ctrl+Z`), Templates → insert, select a clip → edit props/toggle ◆ keyframes, and open Speech from the timeline toolbar.

2. **Desktop app:**
   ```bash
   npm run tauri dev
   ```
   Verify provider detection and terminal launch (requires a provider CLI on `PATH`), New/Open project folder via native dialogs (writes `project.json` and starts the watcher), Save, and Export with FFmpeg on `PATH`.

3. **External AI sync:** with a desktop project open, edit `project.json` or a `motion/*.ts` file in another editor; the timeline/preview/motion viewer update within ~1s and do not bounce saves back.

## Notes / Known Limitations

- The demo project is in-memory; use **New** or **Open** in the desktop app to persist to disk and enable watcher sync.
- `src-tauri/tauri.conf.json` CSP allows only the Gemini TTS origin in addition to local sources; add any new API origin there.
- Media playback relies on the asset protocol scope (`**`) and `convertFileSrc`; keep using the bridge helper.
