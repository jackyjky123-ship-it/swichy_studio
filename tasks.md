# CutCode Studio — AI Video Editor Tasks (13 Tasks Total)

> **Status: ✅ COMPLETE — all 13 tasks (Waves 0–3) are implemented, integrated, and verified.**
> Final gate: `cargo test` (116 passed) · `cargo clippy --all-targets` (clean) · `npx tsc --noEmit` (clean) · `npx vitest run` (195 passed) · `npm run build` (success) · `npx tauri build --debug --no-bundle` (success). See `walkthrough.md` for the full report and manual verification steps.

**Tech Stack:** React 19 + TypeScript + Vite 6 + Tailwind CSS v4 + Tauri v2 (Rust) + `portable-pty` + `xterm.js` + `ffmpeg`/`ffprobe` + Canvas2D Motion Sandbox (`sucrase`) + Gemini 3.8 TTS Interactions API (`gemini-3.8-flash-lite-tts` default / `gemini-3.8-flash-tts`).

**Architecture:** Project-as-Code NLE workspace (`project.json` + `motion/*.ts` + `assets/`) kept in live bidirectional sync via a Rust `notify` watcher so local desktop AI coding agents (**Claude Code**, **Codex**, **Antigravity**, **OpenCode**) and manual timeline/keyframe/property tools work seamlessly together.

---

## Master Progress Checklist (13 Tasks / 4 Waves)

### Wave 0 — Foundation Gate (Sequential)
- [x] **Task 1:** Project Scaffold, Tauri v2 Config & Canonical Data Contracts

### Wave 1 — Core Backend & Frontend Engines (6 Parallel Agents)
- [x] **Task 2:** Rust Project Workspace & Bidirectional File Watcher
- [x] **Task 3:** Rust Media Engine (FFprobe, Waveforms, Reference Video & FFmpeg Export)
- [x] **Task 4:** Rust AI Desktop Agent Bridge (`Claude Code`, `Codex`, `Antigravity`, `OpenCode`) & Interactive PTY Terminal
- [x] **Task 5:** Rust Gemini 3.8 TTS Free-Tier Service
- [x] **Task 6:** Frontend Timeline Math, Keyframe Engine, Magnet Snapping & Undo/Redo Store
- [x] **Task 7:** Canvas2D Motion Graphics Sandbox & 6 Built-In Reusable Templates

### Wave 2 — Studio UI Panels (5 Parallel Agents)
- [x] **Task 8:** Left Panel — Live AI Terminal (`xterm.js`) & Motion Code Viewer
- [x] **Task 9:** Center Panel — Video Preview Compositor & Export Modal
- [x] **Task 10:** Right Panel — AI Chat & Reference Video Input
- [x] **Task 11:** Properties & Keyframes Inspector + Gemini TTS Speech Modal
- [x] **Task 12:** Bottom Panel — Multi-Track NLE Timeline (Motion GFX, B-Cut, A-Cut, Voice), Tools, Magnet & Keyframe Lane

### Wave 3 — Integration & Verification Gate (Lead + Reviewer)
- [x] **Task 13:** Studio AppShell, Template Library Drawer, Keyboard Shortcuts, Demo Project & Full Build/Test Verification

---

## Task 1: Project Scaffold, Tauri v2 Config & Canonical Data Contracts

- **Wave:** Wave 0 (Foundation Gate)
- **Depends On:** None
- **Unblocks:** Tasks 2, 3, 4, 5, 6, 7

### Goal
Initialize the React + TypeScript + Vite + Tailwind CSS v4 frontend and Tauri v2 (Rust) backend in `/home/spiderweb/Documents/AiVideoEditor`, lock all shared data structures (`ProjectManifest`, `Track`, `Clip`, `Keyframe`, `AiProvider`, `TtsRequest/Response`) and IPC command/event constants, and pass baseline Rust + Vitest smoke checks.

### Files
- Create: `package.json`, `tsconfig.json`, `vite.config.ts`, `index.html`, `src/index.css`, `src/main.tsx`, `src/App.tsx`
- Create: `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json`, `src-tauri/build.rs`, `src-tauri/src/main.rs`, `src-tauri/src/lib.rs`
- Create: `src-tauri/src/models/{mod,project,agent,tts}.rs`
- Create placeholder stubs (prevents Wave 1 `lib.rs` collisions): `src-tauri/src/{project,media,export,agents,tts}/mod.rs`
- Create: `src/types/{project,agent,tts,ipc}.ts`, `src/lib/tauriBridge.ts`
- Test: `src/types/__tests__/contracts.test.ts`, `src-tauri/src/models/project.rs` (`#[cfg(test)]`)

### Locked Contracts
- **Tauri Security (`tauri.conf.json`):** `app.security.assetProtocol: { enable: true, scope: ["**"] }` so `<video>` / `<audio>` can stream local media via `convertFileSrc`.
- **Canonical Types (`camelCase` JSON across Rust & TS):**
  - `TrackKind`: `"motion_gfx" | "b_cut" | "a_cut" | "voice"`
  - `ToolMode`: `"select" | "split"`
  - `EasingType`: `"linear" | "easeIn" | "easeOut" | "easeInOut" | "spring"`
  - `KeyframableProperty`: `"x" | "y" | "scale" | "rotation" | "opacity" | "volume" | "prop.${string}"`
  - `Clip`, `Track`, `Keyframe`, `ClipTransform`, `TemplateMeta`, `PropSchemaField`, `ProjectManifest`
  - `AiProviderId`: `"claude" | "codex" | "agy" | "opencode"`, `AiProviderInfo`, `AgentPromptRequest`, `AgentChatEvent`, `PtyOutputEvent`
  - `TtsModelId`: `"gemini-3.8-flash-lite-tts" | "gemini-3.8-flash-tts"`, `TtsSynthesizeRequest`, `TtsSynthesizeResponse`, `TtsQuotaStatus`, `TtsApiKeyStatus`
- **Design Tokens (`src/index.css`):** Broadcast Studio Dark (`#0B0D10` canvas, `#12161C` panel, `#1A2029` surface, `#262F3D` border, `#F59E0B` amber snap/playhead, `#38BDF8` Motion GFX, `#FB923C` B-Cut, `#34D399` A-Cut, `#A78BFA` Voice).

### Steps
- [x] Run `git init`, scaffold frontend + `src-tauri/`, and install npm dependencies.
- [x] Implement `src/types/{project,agent,tts,ipc}.ts` and `src/lib/tauriBridge.ts`.
- [x] Implement `src-tauri/src/models/{mod,project,agent,tts}.rs` and empty module stubs in `lib.rs`.
- [x] Write Rust serde round-trip tests and Vitest contract schema tests.
- [x] Verify `cd src-tauri && cargo test models::` and `npx vitest run src/types` pass.

---

## Task 2: Rust Project Workspace & Bidirectional File Watcher

- **Wave:** Wave 1 (Parallel)
- **Depends On:** Task 1
- **Unblocks:** Task 13

### Goal
Implement local project folder creation, opening, atomic `project.json` persistence, `.ai-editor/AGENT_GUIDE.md` scaffolding, `motion/*.ts` reading/writing, and a live `notify` filesystem watcher that streams external AI edits back to React without self-save feedback loops.

### Files
- Modify: `src-tauri/src/project/mod.rs`
- Create: `src-tauri/src/project/workspace.rs`, `src-tauri/src/project/watcher.rs`

### Interfaces Produced
- Tauri commands: `create_project`, `open_project`, `save_project`, `read_motion_files`, `write_motion_file`
- Tauri events: `project:external-update` (`ProjectManifest`), `motion:file-changed` (`MotionFileEntry`)

### Edge Cases Pinned
- Atomic save writes `project.json.tmp` then renames to `project.json`.
- SHA-256 hash suppression cache (2s TTL) prevents self-writes from firing `project:external-update`.
- `write_motion_file` rejects path traversal escaping `<root_dir>/motion/`.
- `create_project` scaffolds `assets/{a-cut,b-cut,voice,refs}/`, `motion/`, `templates/`, and `.ai-editor/AGENT_GUIDE.md`.

### Steps
- [x] Write unit tests in `workspace.rs` and `watcher.rs` (atomic save, path traversal guard, watcher suppression vs external edit).
- [x] Implement `workspace.rs` and `watcher.rs`.
- [x] Export Tauri command wrappers in `project/mod.rs`.
- [x] Run `cd src-tauri && cargo test project::` and confirm 100% pass.

---

## Task 3: Rust Media Engine (FFprobe, Waveforms, Reference Video & FFmpeg Export)

- **Wave:** Wave 1 (Parallel)
- **Depends On:** Task 1
- **Unblocks:** Task 13

### Goal
Build the Rust FFmpeg/FFprobe media pipeline: probing imported footage/audio, generating normalized waveform peak arrays for the Voice track, extracting an 8-frame visual storyboard from attached reference videos for AI Chat, and exporting edited multi-track timelines + rendered motion-graphics overlay sequences to `.mp4`.

### Files
- Modify: `src-tauri/src/media/mod.rs`, `src-tauri/src/export/mod.rs`
- Create: `src-tauri/src/media/{probe,waveform,reference}.rs`, `src-tauri/src/export/ffmpeg.rs`

### Interfaces Produced
- Tauri commands: `import_media`, `extract_reference_video`, `export_video`
- Tauri events: `export:progress`
- Tested helpers: `compute_peaks_from_pcm_i16`, `build_ffmpeg_export_args`

### Steps
- [x] Write unit tests for fractional FPS parsing, PCM peak bucketing (200 buckets), and FFmpeg `filter_complex` argument generation (A-cut, B-cut, Voice audio mix, optional overlay PNG sequence).
- [x] Implement `probe.rs`, `waveform.rs`, `reference.rs`, and `ffmpeg.rs`.
- [x] Add live local `ffmpeg` synthetic 1-second clip integration test proving probe + waveform + reference storyboard + MP4 export work end-to-end.
- [x] Run `cd src-tauri && cargo test media:: export::` and confirm 100% pass.

---

## Task 4: Rust AI Desktop Agent Bridge & Interactive PTY Terminal

- **Wave:** Wave 1 (Parallel)
- **Depends On:** Task 1
- **Unblocks:** Task 13

### Goal
Connect directly to local desktop AI coding agents (**Claude Code**, **Codex**, **Antigravity**, **OpenCode**) with binary auto-detection, live interactive `portable-pty` terminal streaming for the left panel, `.ai-editor/CONTEXT.md` generation, and structured prompt dispatch from the right AI Chat panel.

### Files
- Modify: `src-tauri/src/agents/mod.rs`
- Create: `src-tauri/src/agents/{providers,context_builder,pty_manager,dispatcher}.rs`

### Interfaces Produced
- Tauri commands: `detect_ai_providers`, `pty_spawn`, `pty_write`, `pty_resize`, `pty_kill`, `agent_send_prompt`, `agent_stop`
- Tauri events: `agent:pty-output`, `agent:pty-exit`, `agent:chat-event`

### Verified CLI Adapters
| Provider | Binary | Prompt Mode Flags | Interactive PTY |
| :--- | :--- | :--- | :--- |
| `claude` | `claude` | `-p <prompt> --output-format stream-json --verbose --permission-mode acceptEdits` | `claude` |
| `agy` | `agy` | `--print --output-format stream-json --mode accept-edits <prompt>` | `agy` |
| `opencode` | `opencode` | `run --format json --auto <prompt>` | `opencode` |
| `codex` | `codex` | `exec --json <prompt>` | `codex` |

### Edge Cases Pinned
- Missing CLI binaries (e.g., `codex`) return clean availability status + actionable error without panicking.
- `pty_kill` / `agent_stop` cleanly terminate child processes leaving zero orphans.
- `.ai-editor/CONTEXT.md` injects timeline snapshot, playhead, selected clip, templates, and reference video storyboard frame paths.

### Steps
- [x] Write unit tests for all 4 CLI arg builders, `CONTEXT.md` builder, NDJSON stream parser, and PTY spawn/write/read/kill lifecycle.
- [x] Implement `providers.rs`, `context_builder.rs`, `pty_manager.rs`, `dispatcher.rs`, and `agents/mod.rs`.
- [x] Run `cd src-tauri && cargo test agents::` and confirm 100% pass.

---

## Task 5: Rust Gemini 3.8 TTS Free-Tier Service

- **Wave:** Wave 1 (Parallel)
- **Depends On:** Task 1
- **Unblocks:** Task 13

### Goal
Implement native Rust speech synthesis for the **Speech** button using the Gemini Interactions REST API (`gemini-3.8-flash-lite-tts` default for free-tier quota efficiency, plus `gemini-3.8-flash-tts`), with SHA-256 disk caching, sentence chunking + 24kHz WAV stitching, waveform peaks, and graceful `429` handling.

### Files
- Modify: `src-tauri/src/tts/mod.rs`
- Create: `src-tauri/src/tts/{chunker,wav_stitcher,quota_cache,gemini_client}.rs`

### Interfaces Produced
- Tauri commands: `tts_synthesize`, `tts_get_quota`, `tts_save_api_key`, `tts_get_api_key_status`
- Endpoint: `POST https://generativelanguage.googleapis.com/v1beta/interactions`
- Voices: `Kore`, `Puck`, `Charon`, `Fenrir`, `Aoede`, `Leda`, `Orus`, `Zephyr`

### Edge Cases Pinned
- Scripts > `1200` chars split cleanly on sentence boundaries without breaking `<short pause>` / `<laugh>` vocal tags.
- Multi-chunk RIFF WAV responses stitch seamlessly into a single valid 24kHz WAV with exact duration + 200 waveform peaks.
- Local SHA-256 disk cache (`<projectRoot>/.cache/tts/`) eliminates duplicate API calls.
- HTTP `429` returns structured `RATE_LIMITED:<secs>:<msg>` error; API key resolves from `~/.config/cutcode-studio/secrets.json` (`0600`) or `GEMINI_API_KEY`.

### Steps
- [x] Write unit tests for `chunk_script`, `stitch_wav_chunks` + `extract_wav_peaks`, SHA-256 cache & quota counter, and Interactions JSON / `429` parsing.
- [x] Implement `chunker.rs`, `wav_stitcher.rs`, `quota_cache.rs`, `gemini_client.rs`, and `tts/mod.rs`.
- [x] Run `cd src-tauri && cargo test tts::` and confirm 100% pass offline.

---

## Task 6: Frontend Timeline Math, Keyframe Engine, Magnet Snapping & Undo/Redo Store

- **Wave:** Wave 1 (Parallel)
- **Depends On:** Task 1
- **Unblocks:** Tasks 8, 9, 10, 11, 12, 13

### Goal
Build the pure TypeScript NLE editing engine (keyframe interpolation across 5 easings, split/delete/cut/paste/trim/move clip ops, magnetic snapping math) and central Zustand store with undo/redo history, clipboard, playback state, and external AI update reconciliation.

### Files
- Create: `src/engine/{keyframes,timelineOps,magnet}.ts`, `src/store/useEditorStore.ts`
- Test: `src/engine/__tests__/{keyframes,timelineOps,magnet}.test.ts`, `src/store/__tests__/useEditorStore.test.ts`

### Interfaces Produced
- `keyframes.ts`: `applyEasing`, `evaluateKeyframes`, `resolveClipStateAtTime`, `findKeyframeAtTime`
- `timelineOps.ts`: `MIN_CLIP_DURATION = 0.05`, `splitClipAtTime`, `deleteClips`, `trimClipEdge`, `moveClip`, `upsertKeyframe`, `removeKeyframe`, `retimeKeyframe`, `getTimelineDuration`
- `magnet.ts`: `computeMagneticSnap` (snaps clip left/right edges to playhead, neighbor clip edges, and `0.0s`)
- `useEditorStore.ts`: full editor state, actions, clipboard (`cut`/`paste`), and undo/redo history stack

### Edge Cases Pinned
- Boundary splits within `MIN_CLIP_DURATION` are safe no-ops; valid splits partition keyframes accurately across left/right halves.
- Trims clamp to `MIN_CLIP_DURATION` and `sourceDuration` (never negative `sourceIn`).
- Deleting a clip prunes stale `selectedClipIds` and `selectedKeyframe`.

### Steps
- [x] Write failing Vitest suites for `keyframes.ts`, `timelineOps.ts`, `magnet.ts`, and `useEditorStore.ts`.
- [x] Implement all 4 modules.
- [x] Run `npx vitest run src/engine src/store` and confirm 100% pass.

---

## Task 7: Canvas2D Motion Graphics Sandbox & 6 Built-In Reusable Templates

- **Wave:** Wave 1 (Parallel)
- **Depends On:** Task 1
- **Unblocks:** Tasks 8, 9, 11, 13

### Goal
Build the hot-reloading, error-isolated Canvas2D runtime (`sucrase` TS transpiler + safe render wrapper) for AI-written `motion/*.ts` modules, plus 6 reusable motion-graphics templates and the AI agent guide generator.

### Files
- Create: `src/engine/motionRunner.ts`, `src/templates/{builtinTemplates,agentGuide}.ts`
- Test: `src/engine/__tests__/motionRunner.test.ts`, `src/templates/__tests__/builtinTemplates.test.ts`

### 6 Reusable Templates
1. `kinetic-lower-third` — Animated accent bar + bold title & subtitle reveal
2. `caption-pop` — High-contrast social/explainer caption pill with word emphasis
3. `metric-counter` — Animated KPI stat counter (`0 → targetValue`) with trend badge
4. `title-reveal` — Masked cinematic center title with expanding hairline rule
5. `callout-badge` — Animated corner callout arrow + glowing label card
6. `broll-frame` — Rounded picture-in-picture / split-screen frame border with tag

### Edge Cases Pinned
- Syntax errors or missing `render` exports never throw; `compileMotionSource` returns an error-flagged module.
- Runtime exceptions inside `render(ctx, state)` are caught with guaranteed `ctx.restore()` and draw an inline diagnostic error box (`drawMotionErrorBadge`).

### Steps
- [x] Write failing Vitest tests for valid TS compilation, syntax/runtime error recovery, and compiling/rendering all 6 templates at `progress = 0, 0.5, 1.0`.
- [x] Implement `motionRunner.ts`, `builtinTemplates.ts`, and `agentGuide.ts`.
- [x] Run `npx vitest run src/engine/__tests__/motionRunner.test.ts src/templates` and confirm 100% pass.

---

## Task 8: Left Panel — Live AI Terminal (`xterm.js`) & Motion Code Viewer

- **Wave:** Wave 2 (Parallel)
- **Depends On:** Tasks 1, 6, 7
- **Unblocks:** Task 13

### Goal
Build the left workbench panel showing real-time AI work and CLI code generation inside an interactive `xterm.js` PTY terminal, plus a **Motion Code** tab to inspect/edit AI-written `motion/*.ts` files live.

### Files
- Create: `src/components/terminal/{LeftWorkbenchPanel,LiveTerminal,MotionCodeViewer}.tsx`
- Test: `src/components/terminal/__tests__/LeftWorkbenchPanel.test.tsx`

### Features
- Tabs: **Live Terminal** (live pulse indicator when AI is active) | **Motion Code** (file count & compile status badge).
- Interactive `xterm.js` + `FitAddon` + `ResizeObserver` connected to `ptySpawn`/`ptyWrite`/`ptyResize`/`ptyKill`, with **Launch CLI**, **Stop**, and **Clear** controls.
- `MotionCodeViewer`: File picker for `motion/*.ts`, live compile status (`OK` / `Error`), editable code view, and **Save & Hot-Reload**.

### Steps
- [x] Write Vitest tests for tab switching, Stop/Clear IPC calls, and MotionCodeViewer compile status + save.
- [x] Implement `LiveTerminal.tsx`, `MotionCodeViewer.tsx`, and `LeftWorkbenchPanel.tsx`.
- [x] Run `npx vitest run src/components/terminal` and confirm 100% pass.

---

## Task 9: Center Panel — Video Preview Compositor & Export Modal

- **Wave:** Wave 2 (Parallel)
- **Depends On:** Tasks 1, 6, 7
- **Unblocks:** Task 13

### Goal
Build the center video preview monitor compositing hardware-accelerated A-cut & B-cut `<video>` layers, synced Voice `<audio>`, and 60fps AI Canvas2D motion graphics with live keyframed transforms, plus transport controls and the MP4 Export Modal.

### Files
- Create: `src/components/preview/{PreviewPanel,VideoStage,TransportBar,ExportModal}.tsx`
- Test: `src/components/preview/__tests__/PreviewPanel.test.tsx`

### Features
- `VideoStage`: Aspect-ratio locked monitor (`16:9` / `9:16` / `1:1`), `requestAnimationFrame` clock, synced `<video>`/`<audio>` + 60fps `<canvas>` motion overlay, safe-zone toggle, and interactive canvas drag to reposition selected clip `x`/`y`.
- `TransportBar`: Start / Step -1f / Play-Pause / Step +1f / End / Loop, tabular `HH:MM:SS:FF` timecode, Fit/50%/100% zoom, volume/mute.
- `ExportModal`: Output path selector, offscreen Canvas2D overlay PNG pass for `motion_gfx`, FFmpeg `exportVideo` invocation, and live progress bar.

### Steps
- [x] Write Vitest tests for `formatTimecode`, transport actions, active clip resolution, and ExportModal progress/error states.
- [x] Implement `VideoStage.tsx`, `TransportBar.tsx`, `ExportModal.tsx`, and `PreviewPanel.tsx`.
- [x] Run `npx vitest run src/components/preview` and confirm 100% pass.

---

## Task 10: Right Panel — AI Chat & Reference Video Input

- **Wave:** Wave 2 (Parallel)
- **Depends On:** Tasks 1, 6
- **Unblocks:** Task 13

### Goal
Build the right-panel AI Chat where users select their connected desktop AI tool (**Claude Code**, **Codex**, **Antigravity**, **OpenCode**), attach a **Reference Video** to copy style/motion/pacing, toggle timeline context chips, and send prompts that drive live edits and code generation.

### Files
- Create: `src/components/chat/{AiChatPane,ReferenceVideoChip}.tsx`
- Test: `src/components/chat/__tests__/AiChatPane.test.tsx`

### Features
- Provider selector bar with live green/zinc detection dots + custom binary path settings popover.
- **Attach Reference Video** button & drag-drop triggering `extractReferenceVideo`, rendering an 8-frame storyboard preview chip.
- Context pills (`Playhead`, `Selected Clip`, `Templates`), starter prompt chips, streaming chat transcript with file-change badges, and **Stop** button.

### Steps
- [x] Write Vitest tests for provider switching, reference video attachment thumbnails, `agentSendPrompt` payload with context, and `agentStop`.
- [x] Implement `ReferenceVideoChip.tsx` and `AiChatPane.tsx`.
- [x] Run `npx vitest run src/components/chat` and confirm 100% pass.

---

## Task 11: Properties & Keyframes Inspector + Gemini TTS Speech Modal

- **Wave:** Wave 2 (Parallel)
- **Depends On:** Tasks 1, 6, 7
- **Unblocks:** Task 13

### Goal
Build the **Properties & Keyframes Inspector** (transform, timing, audio, and dynamic AI template props with `◆` keyframe toggles and easing selector) and the **Gemini TTS Speech Modal** triggered by the **Speech** button.

### Files
- Create: `src/components/properties/{ScrubNumberInput,PropertiesInspector}.tsx`
- Create: `src/components/tts/SpeechModal.tsx`
- Test: `src/components/properties/__tests__/PropertiesInspector.test.tsx`, `src/components/tts/__tests__/SpeechModal.test.tsx`

### Features
- `PropertiesInspector`: Scrubbable inputs for `X`, `Y`, `Scale`, `Rotation`, `Opacity`, `Start/Duration/SourceIn`, `Volume/FadeIn/FadeOut/Mute`, and dynamic controls from `meta.propSchema` — each keyframable property features a `◆` toggle, Prev/Next keyframe navigation, and Easing dropdown.
- `SpeechModal`: `gemini-3.8-flash-lite-tts` (default Free-Tier Friendly) & `gemini-3.8-flash-tts`, 8 prebuilt voices, script box + clickable vocal tag chips (`<short pause>`, `<laugh>`, `<sigh>`, `<gasp>`), style prompt, daily quota counter + API key setup, audio preview, `429` cooldown display, and **"Generate & Add to Voice Track"**.

### Steps
- [x] Write Vitest tests for keyframe `◆` toggle + dynamic template prop updates, and SpeechModal Voice-track insertion + `429` error preservation.
- [x] Implement `ScrubNumberInput.tsx`, `PropertiesInspector.tsx`, and `SpeechModal.tsx`.
- [x] Run `npx vitest run src/components/properties src/components/tts` and confirm 100% pass.

---

## Task 12: Bottom Panel — Multi-Track NLE Timeline, Tools, Magnet & Keyframe Lane

- **Wave:** Wave 2 (Parallel)
- **Depends On:** Tasks 1, 6
- **Unblocks:** Task 13

### Goal
Build the full multi-track NLE timeline at the bottom with **Motion GFX**, **B-Cut**, **A-Cut**, and **Voice** tracks, editing toolbar (**Move**, **Split**, **Cut**, **Delete**, **Magnet**, **Keyframes**, **Zoom In/Out/Fit**, **Speech**), magnetic snap guide lines, waveform bars on Voice clips, and an interactive inline **Keyframe Diamond Lane**.

### Files
- Create: `src/components/timeline/{TimelinePanel,TimelineToolbar,TimeRuler,TrackRow,ClipBlock,KeyframeLane}.tsx`
- Test: `src/components/timeline/__tests__/TimelinePanel.test.tsx`

### Features
- Toolbar: Move (`V`), Split (`C`), Cut (`Ctrl+X`), Paste (`Ctrl+V`), Delete (`Del`), Magnet (`N`), Keyframes (`K`), Zoom Out (`-`), Zoom Slider, Zoom In (`+`), Fit (`Shift+Z`), and quick **Speech (TTS)** trigger.
- Time ruler with adaptive ticks, draggable playhead needle, and dashed amber magnetic snap guide lines.
- 4 tracks (`Motion GFX`, `B-Cut`, `A-Cut`, `Voice`) with Mute/Hide/Lock controls, clip drag-to-move with magnetic snap, left/right edge trim handles, razor split click cursor, and SVG waveform bars on Voice clips.
- Expandable inline `KeyframeLane` displaying draggable `◆` keyframe diamonds per property (click to select, drag to retime, double-click to add, `Del` to remove).

### Steps
- [x] Write Vitest tests for toolbar tool activation, razor-split clip action, delete clip action, zoom in/out, magnet toggle, and keyframe diamond lane interactions.
- [x] Implement `TimelineToolbar.tsx`, `TimeRuler.tsx`, `ClipBlock.tsx`, `KeyframeLane.tsx`, `TrackRow.tsx`, and `TimelinePanel.tsx`.
- [x] Run `npx vitest run src/components/timeline` and confirm 100% pass.

---

## Task 13: Studio Integration, Template Library Drawer, Shortcuts & Full Verification Gate

- **Wave:** Wave 3 (Final Integration & Verification)
- **Depends On:** Tasks 2–12

### Goal
Assemble all Rust modules and React studio panels into the complete resizable 4-zone **CutCode Studio** desktop application, register all 19 Tauri IPC commands, add the **Reusable Template Library Drawer**, global NLE shortcuts, live bidirectional sync hook, an instant interactive demo project on first launch, and pass the entire build & test verification suite.

### Files
- Modify: `src-tauri/src/lib.rs`, `src/App.tsx`
- Create: `src/components/layout/{TopBar,AppShell}.tsx`, `src/components/chat/RightStudioPanel.tsx`, `src/components/templates/TemplateLibraryDrawer.tsx`, `src/hooks/{useKeyboardShortcuts,useProjectSync}.ts`, `src/templates/demoProject.ts`
- Test: `src/__tests__/AppIntegration.test.tsx`

### Full Verification Gate
```bash
cd src-tauri && cargo test
cd src-tauri && cargo clippy --all-targets
npx tsc --noEmit
npx vitest run
npm run build
npx tauri build --debug --no-bundle
```

### Steps
- [x] Register all 19 Tauri commands + managed states (`ProjectWatcherState`, `AgentState`) in `src-tauri/src/lib.rs`.
- [x] Implement `TopBar.tsx`, `RightStudioPanel.tsx`, `TemplateLibraryDrawer.tsx`, `useKeyboardShortcuts.ts`, `useProjectSync.ts`, `demoProject.ts`, `AppShell.tsx`, and `App.tsx`.
- [x] Write `src/__tests__/AppIntegration.test.tsx` verifying 4-zone render, playback/split/undo, Speech modal, Template drawer insert, Properties keyframe toggle, and external AI update sync.
- [x] Run all 6 verification commands above and fix any errors/warnings until 100% green.
- [x] Produce final `walkthrough.md` artifact summarizing results and manual verification instructions.
