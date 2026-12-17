# CutCode Studio — Blender-Style UI Redesign

**Date:** 2026-12-17  
**Reference:** `design/Editor, Blender-style layout.png`  
**Status:** Draft (pending user approval)

---

## 1. Intent & Why

Restyle CutCode Studio's existing 4-zone desktop video editor into the calm, high-density, neutral-graphite aesthetic and spatial structure of Blender's Video Sequence Editor (matching `design/Editor, Blender-style layout.png`), while preserving **100% of existing CutCode Studio functionality**—including the AI Assistant, Live Terminal, Motion **Code** viewer, **Speech (TTS)** generator, **Templates** library, keyframe animation, and MP4 **Export**.

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- **Visual fidelity to the reference:** Neutral charcoal/graphite surfaces separated by dark `#181818` gutters into rounded floating editor areas (`rounded-[8px]`), Blender blue (`#4772B3`) for active tabs/controls/playhead/Snap/Send/Play, and warm amber (`#F59E0B`) reserved for primary **Export**, active keyframe diamonds, selected strip outline, and the AI sparkle icon.
- **Full feature preservation:** Every existing action remains reachable and wired to the Zustand store and Tauri IPC bridge—especially **Code** (first-class tab in the left workbench) and **Speech (TTS)** (one-click button in the Sequencer header and accessible from the `Render` / `Add` menus).
- **Functional Blender chrome:** Top window menus (`File`, `Edit`, `Render`, `Window`, `Help`), Sequencer header menus (`View`, `Select`, `Add`, `Strip`), Preview left tool rail, Properties left category icon rail, relocated bottom Playback/Transport bar, and bottom shortcut status bar are all real, working controls.
- **Zero backend / IPC regressions:** Rust backend (`src-tauri/`), `tauriBridge.ts`, `useEditorStore.ts`, and `src/types/__tests__/contracts.test.ts` remain untouched.

### Non-Goals
- Building a new Media asset browser/library tab (the left workbench keeps `Assistant`, `Terminal`, and `Code`).
- Implementing 2D direct-manipulation gizmos on the HTML canvas (the Preview left tool rail switches real `toolMode` for Select/Split and focuses corresponding transform fields in Properties for Move/Rotate/Scale).
- Adding Blender's arbitrary area splitting/docking engine (the 4-zone resizable layout with `PanelResizer` and persisted `localStorage` sizes is retained).

### Anti-Goals
- Hiding or burying `Code` or `Speech (TTS)` behind deep menus.
- Breaking keyboard shortcuts (`useKeyboardShortcuts`), accessibility roles/labels, or leaving dead/decorative-only buttons.
- Introducing hardcoded colors outside CSS custom properties in `src/index.css`.

## 3. Approaches Considered

### Approach A — Full Blender-Style Shell with Wired Menus & Rails *(Chosen)*
- Redesign CSS tokens, rounded floating editor areas, and all 6 studio zones to match the reference closely.
- Replace cluttered flat button rows with working Blender-style dropdown menus (`File / Edit / Render / Window / Help` in TopBar; `View / Select / Add / Strip` in Sequencer), a Preview left tool rail, a Properties left category icon rail, collapsible Properties sub-panels, a relocated bottom Playback bar with Frame/Start/End readouts, and a bottom shortcut status bar.
- **Trade-off:** Touches ~15 frontend components and updates affected UI tests, in exchange for an authentic, uncluttered Blender workspace where every menu and rail is functional.

### Approach B — Visual Skin & Panel Relocation Only *(Rejected)*
- Apply the graphite palette, floating areas, top-bar Export, and bottom TransportBar without adding dropdown menus or vertical icon rails.
- **Trade-off:** Faster and fewer test edits, but retains toolbar clutter and misses the calm spatial hierarchy of the reference.

## 4. Design System & Tokens (`src/index.css`)

Keep existing CSS variable names so all components and modals automatically inherit the new theme, and add Blender-specific tokens:

| Token | Value | Role |
|---|---|---|
| `--bg-canvas` / `--bg-gutter` | `#181818` | Outer shell background and 4–5px gutters between floating editor areas |
| `--bg-sunken` | `#1D1D1D` | Deep recessed wells (viewport backdrop, sequencer track canvas, code/terminal well) |
| `--bg-panel` | `#282828` | Floating editor area body (`border-radius: 8px`, subtle `1px solid #353535` border) |
| `--bg-surface` | `#303030` | Panel headers, sub-panel headers, button defaults |
| `--bg-elevated` | `#3D3D3D` | Hover states, scrub/text inputs, segmented control idle surfaces |
| `--border-subtle` | `#3A3A3A` | Hairline dividers and input outlines |
| `--border-strong` | `#4E4E4E` | Active borders, ruler major ticks |
| `--text-primary` | `#E6E6E6` | Primary labels and values |
| `--text-secondary` | `#A6A6A6` | Secondary labels, menu items |
| `--text-muted` | `#737373` | Metadata, shortcut hints, inactive icons |
| `--accent-blue` | `#4772B3` | **Blender Blue**: active tabs, Play button, Snap toggle, Send button, playhead pill/line, visibility checkboxes, Motion GFX badge |
| `--accent-blue-hover` | `#5584C9` | Hover state for Blender Blue controls |
| `--accent-amber` | `#F59E0B` | **CutCode Amber**: Export CTA, active keyframe diamond, selected clip border, AI sparkle |
| `--accent-amber-hover` | `#FBBF24` | Hover state for Export CTA |
| `--track-motion` | `#38BDF8` (strip fill `#2A6E8C`) | Motion GFX strip |
| `--track-bcut` | `#FB923C` (strip fill `#8A562B`) | B-Cut strip |
| `--track-acut` | `#34D399` (strip fill `#2C7A5B`) | A-Cut strip |
| `--track-voice` | `#A78BFA` (strip fill `#5D4B8C`) | Voice / TTS strip |

- **Typography:** Keep `Hanken Grotesk Variable` for UI and `JetBrains Mono Variable` with `.tabular-nums` for timecodes, frame numbers, and scrub inputs.
- **Panel Header Height:** `--panel-header-h: 32px` (compact Blender header density).

## 5. Layout & Component Architecture

### 5.1 Shell (`AppShell.tsx` & `PanelResizer.tsx`)
- Root container uses `bg-[var(--bg-canvas)]` (`#181818`) with `p-1 gap-1` (4px gutters) around the 4 floating editor areas:
  1. **Top Bar** (full-width, 36px height, sits flush above the floating areas)
  2. **Upper Row** (flex-1): Left Workbench (`rounded-[8px] border`), Center Preview (`rounded-[8px] border`), Right Properties (`rounded-[8px] border`)
  3. **Bottom Area** (resizable height): Sequencer + integrated Playback Bar (`rounded-[8px] border`)
  4. **Status Bar** (full-width, 22px height, flush at the very bottom)
- `PanelResizer` becomes a slim 5px transparent hit target inside the gutter that highlights subtly (`--accent-blue`) on hover/drag.
- `ExportModal` state is lifted to `AppShell` (or triggered via a callback prop from `TopBar` and `PreviewPanel` so `PreviewPanel` standalone tests still work when `onOpenExport` is omitted).

### 5.2 Top Window Bar (`TopBar.tsx`)
- **Left:** Amber scissors/cut mark (`Scissors` icon in amber rounded square) + **CutCode Studio** title + interactive Blender-style dropdown menus (click to open, Escape / outside-click to close):
  - **File:** New Project, Open Project, Save Project, separator, Export Video…
  - **Edit:** Undo, Redo, separator, Cut, Paste, Delete Selected
  - **Render:** Export MP4…, Generate Speech (TTS)…
  - **Window:** Toggle Left Workbench, Toggle Properties Inspector, separator, Template Library…
  - **Help:** Keyboard Shortcuts (toggles a compact shortcuts overlay/popover)
- **Right:** Project name subtle badge (hidden on very narrow screens), Undo (`Undo2`) and Redo (`Redo2`) compact icon buttons, and the prominent amber **Export** button (`Download` icon + `Export`).
- Keep existing `aria-label`s (`Undo`, `Redo`, `New project`, `Open project`, `Save project`, `Template Library`, `Toggle assistant panel`, `Toggle inspector panel`) accessible inside the menus/bar and keep `data-testid="top-bar"` and `data-testid="topbar-status"`.

### 5.3 Left Editor Area (`LeftWorkbenchPanel.tsx` & `AiChatPane.tsx`)
- **Header:** Compact 32px header with Blender pill tabs (active tab filled with `--accent-blue` and white text; inactive tabs muted text with subtle hover):
  - **Assistant**
  - **Terminal** (with live status dot)
  - **Code** (with motion file count badge and compile OK/Error indicator — kept readable and prominent)
- **Assistant (`AiChatPane.tsx`):**
  - Provider selector bar rendered as compact horizontal pills (`Claude Code`, `Codex`, `Antigravity`, `OpenCode`) with active provider in `--accent-blue`, plus two subtle compact icon buttons (`Refresh` and `Settings` for custom CLI binary paths) at the right edge of the provider row so provider state stays local to `AiChatPane` *(designer call)*.
  - Subtle CLI install hint notice when the selected provider binary is unavailable.
  - Centered empty state with amber sparkle, `"Describe an edit to get started"`, subtitle, and 3 dark-surface (`#333333`) rounded prompt cards.
  - Bottom composer card (`#202020` sunken rounded box):
    - Top chip row: `Playhead`, `Selected clip`, and `Templates` remain their existing boolean prompt-context toggles (`includePlayheadContext`, `includeSelectedClipContext`, `includeTemplatesContext`), styled in Blender blue when enabled and neutral dark pill when disabled *(designer call — preserves all AI prompt context controls; `TemplateLibraryDrawer` opens from `Window → Template Library…` and `Sequencer → Add → Insert Template…`, plus a compact `Templates` icon button next to `Speech` in the Sequencer header)*.
    - Textarea (`Ask <Provider> to edit your timeline...`).
    - Bottom row: paperclip attach reference video button, `Playhead 3.20s` tabular readout, and Blender-blue `Send` button (or red Stop while streaming).

### 5.4 Center Editor Area (`PreviewPanel.tsx` & `VideoStage.tsx`)
- **Header (32px):**
  - Left: Editor badge (`Preview`) + aspect ratio segmented control (`Auto`, `16:9`, `9:16`, `1:1`) with active segment in `--accent-blue`.
  - Right: `Safe zones` toggle button + zoom segmented control (`Fit`, `50%`, `100%`) with active segment in `--accent-blue`. (Zoom moves here from `TransportBar`.)
- **Viewport Body:**
  - Deep sunken `#1D1D1D` backdrop.
  - **Left Vertical Tool Rail (34px wide, Blender `T`-shelf):**
    - `Select` (`MousePointer2`) — activates `toolMode = "select"` (highlighted in `--accent-blue` when active).
    - `Move` (`Move`) — activates `select` and focuses Properties `Transform -> X` input.
    - `Rotate` (`RotateCw`) — activates `select` and focuses Properties `Transform -> Rotation` input.
    - `Scale` (`Maximize2`) — activates `select` and focuses Properties `Transform -> Scale` input.
    - `Split / Cut` (`Scissors`) — activates `toolMode = "split"` (highlighted in `--accent-blue` when active).
  - **Top-left Canvas HUD:** Monospace muted overlay: `Canvas 2D · 1920×1080 · 30 fps · <N> active`.
  - **VideoStage:** Centered canvas with crisp `1px solid #3A3A3A` frame border.
- **Note on TransportBar:** Inside `AppShell`, the transport bar renders at the bottom of the Sequencer (matching the reference). `PreviewPanel` accepts a `hideTransport?: boolean` prop (default `false` so standalone `PreviewPanel` tests continue to render `TransportBar`, and `AppShell` passes `hideTransport` while rendering the unified Sequencer Playback bar below the timeline).

### 5.5 Right Editor Area (`RightStudioPanel.tsx`, `PropertiesInspector.tsx`, `ScrubNumberInput.tsx`)
- **Header (32px):** Editor badge (`Properties`).
- **Body Layout:** Split horizontally into:
  - **Left Vertical Category Icon Rail (30px wide, `#202020`):**
    - `Transform` (`SlidersHorizontal` / transform icon, active `--accent-blue` indicator)
    - `Timing` (`Clock`)
    - `Template` (`LayoutTemplate`, shown when template props exist)
    - `Audio` (`Volume2`, shown when audio section applies)
    - Clicking an icon scrolls/expands that section in the inspector and highlights the icon.
  - **Main Inspector Column:**
    - Selected clip header: bold truncated clip title + colored kind pill (`Motion GFX` in `--accent-blue`, `B-Cut` in amber-brown, `A-Cut` in green, `Voice` in violet).
    - **Collapsible Blender Sub-panels** (`v Transform`, `v Timing`, `v Template`, `v Audio`): dark `#2F2F2F` rounded section cards with chevron toggle headers.
    - **Blender-style Scrub Inputs (`ScrubNumberInput.tsx`):** Right-aligned label (`72px`), full-width rounded `#3D3D3D` dark pill input with centered/right-aligned tabular value and subtle suffix (`px`, `°`, `s`).
    - **Streamlined Keyframe Column:** Each keyframable row has a clean single diamond (`◆` / `◇`) button on the right edge—hollow muted outline when unkeyed, solid amber `#F59E0B` when keyed at playhead, amber outline when keyed elsewhere. When a property has keyframes, a compact secondary strip directly underneath shows prev/next keyframe arrows, keyframe chips, and the easing `<select>` so all existing keyframe editing controls remain intact without cluttering unkeyed rows.

### 5.6 Bottom Editor Area (`TimelinePanel.tsx`, `TimelineToolbar.tsx`, `TrackRow.tsx`, `ClipBlock.tsx`, `TimeRuler.tsx`, `TransportBar.tsx`)
- **Sequencer Header (32px, `TimelineToolbar.tsx`):**
  - Left: Editor badge (`Sequencer`) + working Blender-style dropdown menus:
    - `View` (Zoom In, Zoom Out, Fit Timeline, Toggle Keyframes)
    - `Select` (Clear Selection, Delete Selected)
    - `Add` (Generate Speech (TTS)…, Insert Template…)
    - `Strip` (Move Tool `V`, Split Tool `C`, Cut `Ctrl+X`, Paste `Ctrl+V`, Delete `Del`)
  - Right:
    - **Speech** pill button (violet-tinted, one-click trigger for `SpeechModal`, keeping TTS immediately accessible)
    - **Snap** pill toggle (`Magnet` icon + `Snap`, active in `--accent-blue`)
    - Compact `-` / `+` zoom buttons (plus Fit button on hover/tooltip)
- **Time Ruler (`TimeRuler.tsx`):**
  - Dark `#232323` bar with subtle vertical tick lines and `MM:SS` labels.
  - **Blender-blue playhead**: blue vertical line (`#4772B3`) topped by a rounded blue timecode pill (`00:03+06` showing `MM:SS+FF`).
- **Track Rows (`TrackRow.tsx`):**
  - Compact left track header (`112px` wide) displaying channel index + track name (`3 Moti...`, `2 B-Cut`, `1 A-Cut`, `0 Voice`), a Blender-blue visibility checkbox (`checked` = visible, unchecked = hidden), lock icon toggle, and mute icon toggle.
  - Subtle horizontal lane dividers and vertical second grid lines on `#1D1D1D` canvas.
- **Clips (`ClipBlock.tsx`):**
  - Solid saturated Blender-style strip fills (`#2A6E8C` Motion, `#8A562B` B-Cut, `#2C7A5B` A-Cut, `#5D4B8C` Voice) with crisp 1px lighter top/side border, bold white title on line 1, subtle metadata (`Motion 4s · 4 props` / `B-Cut 4s · studio-wide.mp4`) on line 2, and a crisp `1.5px` `#F59E0B` amber outline when selected.
- **Sequencer Playback Bar (bottom of Sequencer panel, `TransportBar.tsx`):**
  - Left: `Playback` pill label (volume/mute popover) + `Keying` toggle pill with amber diamond (`showKeyframes` toggle).
  - Center: Compact transport group (`SkipBack`, `ChevronLeft`, blue `Play/Pause`, `ChevronRight`, `SkipForward`, `Loop`) + dark recessed monospace timecode `00:00:03:06 / 00:00:12:00`.
  - Right: Blender-style numeric frame range pills: `Frame [96]`, `Start [0]`, `End [360]` (computed from `currentTime * fps` and `duration * fps`; editing `Frame` seeks to that frame).
- **Bottom Status Bar (22px, new `StatusBar.tsx`):**
  - Left: Keycap-styled shortcut hints (`Select Click`, `Move V`, `Split C`, `Snap N`, `Play Space`).
  - Right: Project resolution & framerate (`1920×1080 · 30 fps`).

## 6. Verification & Testing Plan

- Preserve existing `data-testid` and `aria-label` contracts wherever possible; update component tests (`PreviewPanel.test.tsx`, `PropertiesInspector.test.tsx`, `TimelinePanel.test.tsx`, `LeftWorkbenchPanel.test.tsx`, `AiChatPane.test.tsx`, `AppIntegration.test.tsx`) to match any intentional layout changes (e.g. zoom in Preview header, relocated transport bar, menu triggers).
- Run full verification gates after implementation:
  - `npx tsc --noEmit`
  - `npx vitest run`
  - `npm run build`
- Visually inspect the live app in the browser (`npm run dev` + browser screenshot) against `design/Editor, Blender-style layout.png` to verify spacing, contrast, and alignment.

## 7. Open / Left to the Builder

- Exact pixel tuning of menu popover z-index and keyboard arrow navigation inside menus.
- Responsive behavior below `1024px` (keep existing `leftOpen`/`rightOpen` collapse logic).
- Updating `ExportModal.tsx`, `SpeechModal.tsx`, and `TemplateLibraryDrawer.tsx` modal surfaces to naturally inherit the new graphite CSS tokens without structural changes.
