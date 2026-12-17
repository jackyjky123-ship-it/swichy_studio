# CutCode Studio — Blender-Style UI Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Redesign CutCode Studio's 4-zone studio interface into the Blender-style neutral-graphite floating-area layout shown in `design/Editor, Blender-style layout.png` while keeping 100% of existing functionality (including `Code`, `Speech (TTS)`, `Templates`, keyframing, and `Export`) wired and easy to reach.

**Architecture:** Update the CSS custom property palette in `src/index.css` to Blender Dark graphite + Blender Blue (`#4772B3`) + CutCode Amber (`#F59E0B`), introduce reusable `MenuDropdown` and `StatusBar` primitives, and refactor each of the 6 UI zones (`TopBar`, `LeftWorkbenchPanel`/`AiChatPane`, `PreviewPanel`, `RightStudioPanel`/`PropertiesInspector`, `TimelinePanel`, `TransportBar`/`AppShell`) with focused, testable components. Rust backend (`src-tauri/`), `tauriBridge.ts`, `useEditorStore.ts`, and `src/types/__tests__/contracts.test.ts` remain untouched.

**Tech Stack:** React 19, TypeScript (strict, `noUnusedLocals`/`noUnusedParameters`), Tailwind CSS v4, Lucide React icons, Zustand, Vitest + React Testing Library.

**Spec:** `docs/superpowers/specs/2026-12-17-blender-style-ui-design.md`

## Global Constraints

- Neutral graphite surfaces (`--bg-canvas: #181818`, `--bg-sunken: #1D1D1D`, `--bg-panel: #282828`, `--bg-surface: #303030`, `--bg-elevated: #3D3D3D`, `--border-subtle: #3A3A3A`, `--border-strong: #4E4E4E`), Blender Blue (`--accent-blue: #4772B3`, `--accent-blue-hover: #5584C9`), and CutCode Amber (`--accent-amber: #F59E0B`, `--accent-amber-hover: #FBBF24`). No hardcoded hex colors in components outside CSS variables.
- Keep `Hanken Grotesk Variable` for UI and `JetBrains Mono Variable` + `.tabular-nums` for timecodes, frame counters, and scrub inputs. `--panel-header-h: 32px`.
- Preserve 100% of existing features: `Assistant`, `Terminal`, `Code` tabs in the left workbench; `Speech (TTS)` one-click button in the Sequencer header and in `Render`/`Add` menus; `Templates` in `Window`/`Add` menus and Sequencer header; `Export` in `TopBar` and `File`/`Render` menus; all keyframe controls (toggle, prev/next, easing).
- Do not modify `src-tauri/`, `src/lib/tauriBridge.ts`, `src/store/useEditorStore.ts`, or `src/types/__tests__/contracts.test.ts`.
- TypeScript strict checks (`npx tsc --noEmit`), Vitest (`npx vitest run`), and production build (`npm run build`) must all pass with zero warnings/errors.

## Review Focus

1. **Menu dismissal & keyboard safety:** Clicking outside or pressing `Escape` closes any open `MenuDropdown` (in `TopBar` or `TimelineToolbar`) without triggering global editor shortcuts like `Space` or `Delete` while a menu item has focus.
2. **Invalid or out-of-range Frame input in Playback bar:** Typing negative numbers, NaN, or values beyond timeline end into the `Frame` input clamps cleanly to `[0, endFrame]` and does not call `setCurrentTime(NaN)`.
3. **Standalone component isolation:** `PreviewPanel` rendered without `hideTransport` or `onOpenExport` (as in unit tests) still renders its own `TransportBar` and `ExportModal` cleanly without throwing.
4. **Unkeyed vs. keyed Properties rows:** Unkeyed properties render only the single hollow diamond button on the right edge; once keyed, prev/next navigation, keyframe chips, and easing `<select>` appear immediately so zero keyframe editing capability is lost.
5. **Narrow viewport & narrow sidebars:** All 4 provider pills plus `Refresh` and `Settings` icons in `AiChatPane` fit cleanly at `280px` width without overlapping or clipping the composer.

---

## File Structure Map

- **Modify:** `src/index.css` — Blender Dark graphite palette, `--accent-blue`, strip fill tokens, `--panel-header-h: 32px`.
- **Create:** `src/components/layout/MenuDropdown.tsx` — Reusable Blender-style header menu dropdown (click-to-open, outside-click & Escape dismiss, keyboard navigation, optional shortcut hint).
- **Create:** `src/components/layout/StatusBar.tsx` — Thin 22px bottom bar with shortcut keycaps (`Select Click`, `Move V`, `Split C`, `Snap N`, `Play Space`) and project resolution/fps.
- **Modify:** `src/components/layout/PanelResizer.tsx` — Gutter-integrated 5px hit target with `--accent-blue` hover/drag highlight.
- **Modify:** `src/components/layout/TopBar.tsx` — Amber scissors brand, `File / Edit / Render / Window / Help` `MenuDropdown`s, Shortcuts popover, right-aligned Undo/Redo + amber `Export` button.
- **Modify:** `src/components/terminal/LeftWorkbenchPanel.tsx` — 32px header with Blender Blue pill tabs (`Assistant`, `Terminal`, `Code`).
- **Modify:** `src/components/chat/AiChatPane.tsx` — Horizontal provider pill bar with compact `Refresh`/`Settings` icons on right, Blender-styled empty state cards and sunken composer box with blue active chips (`Playhead`, `Selected clip`, `Templates`) and blue `Send` button.
- **Modify:** `src/components/preview/PreviewPanel.tsx` — Blender header (`Preview`, `Auto / 16:9 / 9:16 / 1:1`, `Safe zones`, `Fit / 50% / 100%`), left vertical tool rail (`Select`, `Move`, `Rotate`, `Scale`, `Split`), optional `hideTransport` and `onOpenExport` props, optional `onFocusTransformField` callback.
- **Modify:** `src/components/preview/VideoStage.tsx` — Deep `#1D1D1D` backdrop, top-left monospace canvas HUD (`Canvas 2D · 1920×1080 · 30 fps · N active`), crisp frame border.
- **Modify:** `src/components/chat/RightStudioPanel.tsx` — 32px `Properties` header + left vertical category icon rail (`Transform`, `Timing`, `Template`, `Audio`) paired with `PropertiesInspector`.
- **Modify:** `src/components/properties/PropertiesInspector.tsx` — Collapsible Blender sub-panels (`Transform`, `Timing`, `Template`, `Audio`), colored clip kind pill, single-diamond keyframe column with expandable detail row when keyed, section ref/focus support.
- **Modify:** `src/components/properties/ScrubNumberInput.tsx` — Blender-style right-aligned label + full-width `#3D3D3D` rounded scrub pill input.
- **Modify:** `src/components/timeline/TimelineToolbar.tsx` — 32px Sequencer header with `Sequencer` badge, `View / Select / Add / Strip` `MenuDropdown`s, right-side `Speech` pill, compact `Templates` button, Blender-blue `Snap` pill, and `-` / `+` zoom buttons.
- **Modify:** `src/components/timeline/TimeRuler.tsx` — `#232323` ruler with Blender-blue playhead line and `MM:SS+FF` blue pill cap.
- **Modify:** `src/components/timeline/TrackRow.tsx` — Compact `112px` track header with bottom-up channel number, Blender-blue visibility checkbox, lock toggle, and mute toggle.
- **Modify:** `src/components/timeline/ClipBlock.tsx` — Solid saturated Blender strip fills with 1px highlight edge, clean 2-line typography, and `1.5px` amber selection outline.
- **Modify:** `src/components/timeline/TimelinePanel.tsx` — Integrates Sequencer header, blue playhead line, optional footer slot for `TransportBar`, and `onOpenTemplates` prop.
- **Modify:** `src/components/preview/TransportBar.tsx` — Blender Playback footer layout (`Playback` volume popover + `Keying` amber diamond pill on left, centered transport with blue Play button + timecode, `Frame / Start / End` numeric readouts on right; supports `variant="sequencer" | "compact"`).
- **Modify:** `src/components/layout/AppShell.tsx` — `#181818` guttered floating rounded areas (`rounded-[8px]`), lifts `ExportModal`, wires `TopBar` + `PreviewPanel` (`hideTransport`) + `TimelinePanel` (with `TransportBar` footer) + `StatusBar`.

---

### Task 1: Blender Dark Design Tokens, Gutter Resizer & StatusBar

**Files:**
- Modify: `src/index.css:1-104`
- Modify: `src/components/layout/PanelResizer.tsx:83-118`
- Create: `src/components/layout/StatusBar.tsx`
- Create: `src/components/layout/__tests__/StatusBar.test.tsx`

**Interfaces:**
- Consumes: `useEditorStore` (`manifest.width`, `manifest.height`, `manifest.fps`).
- Produces:
  - CSS custom properties in `src/index.css`: `--bg-canvas`, `--bg-sunken`, `--bg-panel`, `--bg-surface`, `--bg-elevated`, `--border-subtle`, `--border-strong`, `--text-primary`, `--text-secondary`, `--text-muted`, `--accent-blue`, `--accent-blue-hover`, `--accent-amber`, `--accent-amber-hover`, `--track-motion-fill`, `--track-bcut-fill`, `--track-acut-fill`, `--track-voice-fill`, `--panel-header-h: 32px`.
  - `StatusBar({ className?: string }): JSX.Element` with `data-testid="status-bar"`.

- [ ] **Step 1: Write the failing test for `StatusBar`**

Create `src/components/layout/__tests__/StatusBar.test.tsx`:
```tsx
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { useEditorStore } from "../../../store/useEditorStore";
import { createDemoManifest } from "../../../templates/demoProject";
import { StatusBar } from "../StatusBar";

describe("StatusBar", () => {
  afterEach(() => {
    cleanup();
    useEditorStore.getState().reset();
  });

  it("renders keyboard shortcut hints and project resolution/fps", () => {
    useEditorStore.getState().loadProject(createDemoManifest());
    render(<StatusBar />);
    const bar = screen.getByTestId("status-bar");
    expect(bar).toHaveTextContent("Select");
    expect(bar).toHaveTextContent("Play");
    expect(bar).toHaveTextContent("1920×1080");
    expect(bar).toHaveTextContent("30 fps");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `npx vitest run src/components/layout/__tests__/StatusBar.test.tsx`
Expected: FAIL because `../StatusBar` does not exist.

- [ ] **Step 3: Update `src/index.css` with Blender Dark tokens and update `PanelResizer.tsx`**

Update `:root` in `src/index.css` to the exact palette table in the spec (`--bg-canvas: #181818`, `--bg-sunken: #1D1D1D`, `--bg-panel: #282828`, `--bg-surface: #303030`, `--bg-elevated: #3D3D3D`, `--border-subtle: #3A3A3A`, `--border-strong: #4E4E4E`, `--text-primary: #E6E6E6`, `--text-secondary: #A6A6A6`, `--text-muted: #737373`, `--accent-blue: #4772B3`, `--accent-blue-hover: #5584C9`, `--accent-amber: #F59E0B`, `--accent-amber-hover: #FBBF24`, `--track-motion-fill: #2A6E8C`, `--track-bcut-fill: #8A562B`, `--track-acut-fill: #2C7A5B`, `--track-voice-fill: #5D4B8C`, `--panel-header-h: 32px`). Update scrollbar colors to use `--bg-canvas` and `--border-subtle`.

Update `PanelResizer.tsx` so the separator is a 5px gutter hit-target (`w-[5px]` vertical / `h-[5px]` horizontal) with a transparent resting background and a centered 2px `--accent-blue` highlight bar on hover/drag.

- [ ] **Step 4: Implement `StatusBar.tsx`**

Create `src/components/layout/StatusBar.tsx` exporting `StatusBar({ className?: string })`:
- Renders a 22px `<footer data-testid="status-bar">` with `--bg-canvas` background and subtle top border.
- Left side: shortcut hint pairs (`Select` `Click`, `Move` `V`, `Split` `C`, `Snap` `N`, `Play` `Space`) with muted labels and slightly brighter monospace key hints.
- Right side: tabular monospace `${width}×${height} · ${fps} fps` derived from `useEditorStore(s => s.manifest)` (fallback `1920×1080 · 30 fps`).

- [ ] **Step 5: Run test to verify it passes**

Run: `npx vitest run src/components/layout/__tests__/StatusBar.test.tsx`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add src/index.css src/components/layout/PanelResizer.tsx src/components/layout/StatusBar.tsx src/components/layout/__tests__/StatusBar.test.tsx
git commit -m "feat(ui): add Blender Dark tokens, gutter resizer, and StatusBar"
```

---

### Task 2: Reusable `MenuDropdown` & Blender-Style `TopBar`

**Files:**
- Create: `src/components/layout/MenuDropdown.tsx`
- Modify: `src/components/layout/TopBar.tsx:1-293`
- Create: `src/components/layout/__tests__/TopBar.test.tsx`

**Interfaces:**
- Consumes: `useEditorStore` (`manifest`, `undo`, `redo`, `history`, `cutSelected`, `pasteClipboard`, `deleteSelected`).
- Produces:
  - `MenuDropdownItem = { kind: "action"; label: string; ariaLabel?: string; shortcut?: string; disabled?: boolean; checked?: boolean; onSelect: () => void } | { kind: "separator" }`
  - `MenuDropdown({ label: string; items: readonly MenuDropdownItem[]; className?: string }): JSX.Element`
  - `TopBarProps` adds `onOpenExport?: () => void` and `onOpenSpeech?: () => void` while keeping all existing props (`onOpenTemplates`, `onNewProject`, `onOpenProject`, `onSaveProject`, `saving`, `statusMessage`, `errorMessage`, `leftOpen`, `rightOpen`, `onToggleLeft`, `onToggleRight`).

- [ ] **Step 1: Write the failing test for `MenuDropdown` and `TopBar`**

Create `src/components/layout/__tests__/TopBar.test.tsx`:
```tsx
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TopBar } from "../TopBar";

describe("TopBar (Blender-style)", () => {
  afterEach(() => cleanup());

  it("renders File/Edit/Render/Window/Help menus and right-aligned Export CTA", () => {
    const onOpenExport = vi.fn();
    const onNewProject = vi.fn();
    const onOpenTemplates = vi.fn();
    render(
      <TopBar
        onOpenTemplates={onOpenTemplates}
        onNewProject={onNewProject}
        onOpenExport={onOpenExport}
      />
    );

    expect(screen.getByRole("button", { name: "File" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Render" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Window" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Help" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Export/i }));
    expect(onOpenExport).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "File" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /New project/i }));
    expect(onNewProject).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("closes an open menu on Escape and outside click", () => {
    render(<TopBar onOpenTemplates={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Window" }));
    expect(screen.getByRole("menu")).toBeInTheDocument();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Window" }));
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `npx vitest run src/components/layout/__tests__/TopBar.test.tsx`
Expected: FAIL because `File` menu button does not exist yet.

- [ ] **Step 3: Implement `MenuDropdown.tsx`**

Create `src/components/layout/MenuDropdown.tsx`:
- Trigger button (`aria-haspopup="menu"`, `aria-expanded={open}`) styled with subtle Blender hover/open surface (`--bg-elevated`).
- Clicking toggles a `role="menu"` popover (`z-50`, `--bg-panel`, `border-[var(--border-strong)]`, `rounded-[6px]`, shadow) with `role="menuitem"` buttons showing label, optional checkmark, and right-aligned muted shortcut hint.
- Registers `document` `mousedown` and `keydown` (`Escape`) listeners while open; stops propagation on `Escape` so global shortcuts do not fire. Clicking any action item runs `onSelect()` and closes the menu.

- [ ] **Step 4: Refactor `TopBar.tsx` to Blender window bar**

Update `src/components/layout/TopBar.tsx`:
- Height `h-9` (36px), `bg-[var(--bg-panel)]`, subtle bottom border `border-[var(--border-subtle)]`.
- Left: Amber rounded square (`bg-[var(--accent-amber)] text-[#181818]`) with `Scissors` icon + `CutCode Studio` title + 5 `MenuDropdown`s:
  - `File`: New Project (`onNewProject`), Open Project (`onOpenProject`), Save Project (`onSaveProject`), separator, Export Video (`onOpenExport`).
  - `Edit`: Undo (`Ctrl+Z`), Redo (`Ctrl+Shift+Z`), separator, Cut (`Ctrl+X`), Paste (`Ctrl+V`), Delete (`Del`).
  - `Render`: Export MP4 (`onOpenExport`), Generate Speech (TTS) (`onOpenSpeech`).
  - `Window`: Assistant Workbench (checked=`leftOpen`, `onToggleLeft`), Properties Inspector (checked=`rightOpen`, `onToggleRight`), separator, Template Library (`onOpenTemplates`).
  - `Help`: Keyboard Shortcuts (opens a clean dismissible shortcuts popover listing all editor shortcuts).
- Right: Subtle project name (`data-testid="topbar-project-name"`), compact `Undo` and `Redo` icon buttons (`aria-label="Undo"`, `aria-label="Redo"`), and prominent amber **Export** button (`bg-[var(--accent-amber)] hover:bg-[var(--accent-amber-hover)] text-[#181818] font-semibold`).
- Keep `data-testid="top-bar"` and `data-testid="topbar-status"` toast banner.

- [ ] **Step 5: Run test to verify it passes**

Run: `npx vitest run src/components/layout/__tests__/TopBar.test.tsx`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add src/components/layout/MenuDropdown.tsx src/components/layout/TopBar.tsx src/components/layout/__tests__/TopBar.test.tsx
git commit -m "feat(ui): add Blender-style TopBar menus and top-right Export CTA"
```

---

### Task 3: Left Workbench Pill Tabs & Blender-Styled AI Assistant

**Files:**
- Modify: `src/components/terminal/LeftWorkbenchPanel.tsx:85-242`
- Modify: `src/components/chat/AiChatPane.tsx` (header/provider row, empty state, composer card)
- Test: `src/components/terminal/__tests__/LeftWorkbenchPanel.test.tsx`
- Test: `src/components/chat/__tests__/AiChatPane.test.tsx`

**Interfaces:**
- Consumes: CSS tokens `--accent-blue`, `--bg-panel`, `--bg-sunken`, `--bg-surface`, `--bg-elevated`.
- Produces: Unchanged prop signatures for `LeftWorkbenchPanel` and `AiChatPane` (preserving `role="tab"`, `aria-selected`, `data-testid="motion-file-count"`, `data-testid="terminal-live-indicator"`, and all `AiChatPane` context chip toggles and provider settings).

- [ ] **Step 1: Run existing LeftWorkbenchPanel and AiChatPane tests as baseline**

Run: `npx vitest run src/components/terminal/__tests__/LeftWorkbenchPanel.test.tsx src/components/chat/__tests__/AiChatPane.test.tsx`
Expected: PASS.

- [ ] **Step 2: Restyle `LeftWorkbenchPanel.tsx` header to Blender pill tabs**

Update `src/components/terminal/LeftWorkbenchPanel.tsx`:
- Compact 32px (`var(--panel-header-h)`) header with `bg-[var(--bg-surface)]`, `px-2 gap-1 items-center`, `border-b border-[var(--border-subtle)]`.
- Each tab (`Assistant`, `Terminal`, `Code`) renders as a compact rounded pill (`h-6 rounded-[4px] px-2.5 text-xs font-medium`):
  - Active tab: `bg-[var(--accent-blue)] text-white` (no bottom amber underline).
  - Inactive tab: `bg-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]`.
- Keep `Terminal`'s live indicator dot and `Code`'s file count badge + compile status badge crisp and readable.

- [ ] **Step 3: Restyle `AiChatPane.tsx` to match the Blender reference**

Update `src/components/chat/AiChatPane.tsx`:
- Replace the tall sub-header with a single compact horizontal provider pill row (`Claude Code`, `Codex`, `Antigravity`, `OpenCode`) where the active provider pill uses `bg-[var(--accent-blue)] text-white` and inactive pills use `text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)]`. Place the existing `Refresh` and `Settings` (custom CLI paths) buttons as two compact 22×22px icon buttons pinned to the right edge of this row (`shrink-0`) with the pills scrolling/truncating cleanly so everything fits inside `280px`.
- Style the unavailable-provider notice as a clean muted inline row below the provider pills (matching the reference's subtle info icon + hint text).
- Style the empty state with the centered amber `Sparkles` icon, `"Describe an edit to get started"`, muted subtitle, and 3 dark-surface (`bg-[var(--bg-surface)] hover:bg-[var(--bg-elevated)] border border-[var(--border-subtle)] rounded-[5px]`) prompt suggestion buttons.
- Style the bottom composer as a recessed `#202020` (`bg-[var(--bg-sunken)]`) rounded card (`rounded-[6px] border border-[var(--border-subtle)]`):
  - Top row: `Playhead`, `Selected clip`, and `Templates` context toggle chips — active in `bg-[var(--accent-blue)] text-white`, inactive in `bg-[var(--bg-elevated)] text-[var(--text-secondary)]`.
  - Textarea with transparent background and muted placeholder (`Ask ${activeProviderName} to edit your timeline...`).
  - Footer row: paperclip attach button, `Playhead ${currentTime.toFixed(2)}s` readout, and Blender-blue `Send` button (`bg-[var(--accent-blue)] hover:bg-[var(--accent-blue-hover)] text-white`).

- [ ] **Step 4: Run tests to verify all LeftWorkbenchPanel & AiChatPane tests pass**

Run: `npx vitest run src/components/terminal/__tests__/LeftWorkbenchPanel.test.tsx src/components/chat/__tests__/AiChatPane.test.tsx`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/components/terminal/LeftWorkbenchPanel.tsx src/components/chat/AiChatPane.tsx
git commit -m "feat(ui): style LeftWorkbenchPanel pill tabs and Blender-style AiChatPane"
```

---

### Task 4: Center Preview Header (with Zoom), Canvas HUD & Left Tool Rail

**Files:**
- Modify: `src/components/preview/PreviewPanel.tsx:1-198`
- Modify: `src/components/preview/VideoStage.tsx` (backdrop color & top-left HUD)
- Test: `src/components/preview/__tests__/PreviewPanel.test.tsx`

**Interfaces:**
- Consumes: `useEditorStore` (`toolMode`, `setToolMode`, `manifest`, `currentTime`).
- Produces:
  - `PreviewPanelProps` adds:
    - `hideTransport?: boolean` (default `false` — keeps standalone `PreviewPanel` tests passing)
    - `onOpenExport?: () => void` (when omitted, PreviewPanel still manages its own `ExportModal`; when provided, TopBar owns the Export trigger)
    - `onFocusTransformField?: (field: "x" | "rotation" | "scale") => void`

- [ ] **Step 1: Add failing test cases in `PreviewPanel.test.tsx` for header zoom, HUD, and tool rail**

Add tests to `src/components/preview/__tests__/PreviewPanel.test.tsx`:
- Renders `Fit`, `50%`, `100%` zoom buttons inside the Preview header (`role="group" aria-label="Preview zoom"`).
- Renders the left tool rail (`aria-label="Viewport tools"`) with `Select` and `Split` buttons that toggle `useEditorStore.getState().toolMode` between `"select"` and `"split"`.
- Clicking `Move`, `Rotate`, or `Scale` calls `onFocusTransformField("x" | "rotation" | "scale")`.
- Passing `hideTransport` omits `data-testid="transport-bar"` while keeping zoom controls visible in the header.

- [ ] **Step 2: Run test to verify new assertions fail**

Run: `npx vitest run src/components/preview/__tests__/PreviewPanel.test.tsx`
Expected: FAIL on missing `Viewport tools` rail and header zoom when `hideTransport` is true.

- [ ] **Step 3: Update `PreviewPanel.tsx` and `VideoStage.tsx`**

Update `src/components/preview/PreviewPanel.tsx`:
- 32px header (`bg-[var(--bg-surface)] border-b border-[var(--border-subtle)]`):
  - Left: `Preview` editor badge (monitor icon + `"Preview"`) + aspect ratio segmented control (`Auto`, `16:9`, `9:16`, `1:1`) with active segment in `bg-[var(--accent-blue)] text-white`.
  - Right: `Safe zones` toggle button (active in `--accent-blue`) + `Fit / 50% / 100%` zoom segmented control (`role="group" aria-label="Preview zoom"`, active in `--accent-blue`). Only show the inline `Export` button if `onOpenExport` is NOT provided (and `hideTransport` is false) so standalone tests keep working while `AppShell` uses `TopBar`'s Export button.
- Body: `flex min-h-0 flex-1 bg-[var(--bg-sunken)]`:
  - Left vertical tool rail (`w-[34px] shrink-0 flex flex-col items-center gap-1 py-1.5 border-r border-[var(--border-subtle)] bg-[var(--bg-panel)]`, `aria-label="Viewport tools"`):
    - `Select` (`MousePointer2`, active blue when `toolMode === "select"`)
    - `Move` (`Move`, sets `toolMode = "select"` + calls `onFocusTransformField?.("x")`)
    - `Rotate` (`RotateCw`, sets `toolMode = "select"` + calls `onFocusTransformField?.("rotation")`)
    - `Scale` (`Maximize2`, sets `toolMode = "select"` + calls `onFocusTransformField?.("scale")`)
    - `Split` (`Scissors`, active blue when `toolMode === "split"`)
  - Center stage container (`relative flex-1 min-w-0 min-h-0`):
    - Top-left monospace HUD (`Canvas 2D · ${width}×${height} · ${fps} fps · ${activeCount} active`).
    - `<VideoStage ... />`.
- Render `<TransportBar zoom={zoom} onZoomChange={setZoom} />` only when `!hideTransport`.

Update `src/components/preview/VideoStage.tsx`:
- Ensure the stage backdrop uses `var(--bg-sunken)` (`#1D1D1D`) and the canvas wrapper uses a subtle `1px solid var(--border-subtle)` frame border without redundant duplicate resolution badges.

- [ ] **Step 4: Run PreviewPanel tests to verify they pass**

Run: `npx vitest run src/components/preview/__tests__/PreviewPanel.test.tsx`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/components/preview/PreviewPanel.tsx src/components/preview/VideoStage.tsx src/components/preview/__tests__/PreviewPanel.test.tsx
git commit -m "feat(ui): add Blender Preview header zoom, canvas HUD, and left tool rail"
```

---

### Task 5: Right Properties Icon Rail, Collapsible Sub-Panels & Single-Diamond Keyframing

**Files:**
- Modify: `src/components/chat/RightStudioPanel.tsx:1-41`
- Modify: `src/components/properties/PropertiesInspector.tsx:1-824`
- Modify: `src/components/properties/ScrubNumberInput.tsx:214-274`
- Test: `src/components/properties/__tests__/PropertiesInspector.test.tsx`

**Interfaces:**
- Consumes: `useEditorStore`, `BUILTIN_TEMPLATES`, `findKeyframeAtTime`.
- Produces:
  - `PropertiesCategory = "transform" | "timing" | "template" | "audio"`
  - `RightStudioPanelProps = { className?: string; focusRequest?: { field: "x" | "rotation" | "scale"; nonce: number } | null }`
  - `PropertiesInspectorProps` adds `activeCategory?: PropertiesCategory`, `focusRequest?: { field: "x" | "rotation" | "scale"; nonce: number } | null`.

- [ ] **Step 1: Add failing test in `PropertiesInspector.test.tsx` for collapsible sub-panels and single-diamond unkeyed layout**

Add tests to `src/components/properties/__tests__/PropertiesInspector.test.tsx`:
- Clicking the `Transform` section header collapses its fields (`aria-expanded="false"`); clicking again expands them (`aria-expanded="true"`).
- When a property (`X`) has 0 keyframes, its keyframe toggle (`data-testid="keyframe-toggle-x"`) is rendered as a single diamond button and the easing `<select>` is hidden until a keyframe is added; once clicked to add a keyframe, prev/next buttons, keyframe chip, and easing `<select>` appear immediately.

- [ ] **Step 2: Run test to verify new assertions fail**

Run: `npx vitest run src/components/properties/__tests__/PropertiesInspector.test.tsx`
Expected: FAIL because `Section` is not collapsible yet and easing `<select>` is always rendered.

- [ ] **Step 3: Restyle `ScrubNumberInput.tsx`, `PropertiesInspector.tsx`, and `RightStudioPanel.tsx`**

Update `src/components/properties/ScrubNumberInput.tsx`:
- Right-aligned muted label (`w-[64px] text-right text-[11px] font-medium text-[var(--text-secondary)]`) that retains `cursor-ew-resize` drag-to-scrub.
- Full-width dark rounded input pill (`flex-1 h-[22px] rounded-[4px] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] focus-within:border-[var(--accent-blue)]`) with centered/right tabular monospace value and muted suffix (`px`, `°`, `s`).

Update `src/components/properties/PropertiesInspector.tsx`:
- Convert `Section` into a collapsible Blender sub-panel (`bg-[var(--bg-surface)] rounded-[5px] border border-[var(--border-subtle)]`) with a clickable chevron button (`aria-expanded={open}`) that toggles the body.
- Clip header bar: bold truncated clip name + colored kind badge (`Motion GFX` in `--accent-blue`, `B-Cut` in `--track-bcut-fill`, `A-Cut` in `--track-acut-fill`, `Voice` in `--track-voice-fill`).
- Streamlined keyframe column:
  - Right edge of each keyframable row renders only the single diamond button (`data-testid="keyframe-toggle-${property}"`): hollow `◇` muted when unkeyed, filled amber `◆` when keyed at playhead, amber `◇` when keyed elsewhere.
  - When `sortedFrames.length > 0`, render the compact detail strip underneath containing `Previous`/`Next` keyframe buttons, `data-testid="keyframe-count-${property}"`, easing `<select>`, and clickable keyframe time chips.
- Support `focusRequest` prop (when `nonce` changes, expand `Transform` and focus the matching `X`, `Rotation`, or `Scale` input).

Update `src/components/chat/RightStudioPanel.tsx`:
- 32px header (`bg-[var(--bg-surface)] border-b border-[var(--border-subtle)]`) with `Properties` badge.
- Horizontal split body:
  - Left 30px vertical category icon rail (`bg-[var(--bg-sunken)] border-r border-[var(--border-subtle)]`, `aria-label="Property categories"`): icons for `Transform`, `Timing`, `Template`, `Audio` with active `--accent-blue` left accent/background. Clicking selects the category and scrolls the inspector to that section.
  - Right flex-1 `PropertiesInspector`.

- [ ] **Step 4: Run PropertiesInspector tests to verify they pass**

Run: `npx vitest run src/components/properties/__tests__/PropertiesInspector.test.tsx`
Expected: PASS (update any existing test that asserted easing `<select>` was disabled before adding a keyframe so it adds a keyframe first or checks unkeyed state).

- [ ] **Step 5: Commit**

```bash
git add src/components/chat/RightStudioPanel.tsx src/components/properties/PropertiesInspector.tsx src/components/properties/ScrubNumberInput.tsx src/components/properties/__tests__/PropertiesInspector.test.tsx
git commit -m "feat(ui): add Blender Properties icon rail, collapsible sections, and single-diamond keyframing"
```

---

### Task 6: Sequencer Header Menus, Numbered Tracks, Solid Strips & Blue Playhead Pill

**Files:**
- Modify: `src/components/timeline/TimelineToolbar.tsx:1-238`
- Modify: `src/components/timeline/TimeRuler.tsx:1-249`
- Modify: `src/components/timeline/TrackRow.tsx:1-242`
- Modify: `src/components/timeline/ClipBlock.tsx:315-494`
- Modify: `src/components/timeline/TimelinePanel.tsx:1-272`
- Test: `src/components/timeline/__tests__/TimelinePanel.test.tsx`

**Interfaces:**
- Consumes: `MenuDropdown` from `../layout/MenuDropdown`, `useEditorStore`.
- Produces:
  - `TimelineToolbarProps` adds `onOpenTemplates?: () => void`.
  - `TimelinePanelProps` adds `onOpenTemplates?: () => void` and `footer?: ReactNode` (for the relocated `TransportBar` inside the Sequencer card).
  - `TRACK_HEADER_WIDTH = 116`.

- [ ] **Step 1: Add failing test cases in `TimelinePanel.test.tsx` for Sequencer menus, Speech/Snap pills, and numbered tracks**

Add tests to `src/components/timeline/__tests__/TimelinePanel.test.tsx`:
- Renders `Sequencer` header with `View`, `Select`, `Add`, `Strip` menus, visible `Speech` button (`data-testid="toolbar-speech"`), and `Snap` toggle (`aria-label="Magnet"` or `"Snap"`).
- Renders the Blender-blue playhead time pill on `TimeRuler` (`data-testid="playhead-handle"`).
- Renders track rows with channel index labels and visibility/lock controls.

- [ ] **Step 2: Run test to verify new assertions fail**

Run: `npx vitest run src/components/timeline/__tests__/TimelinePanel.test.tsx`
Expected: FAIL on missing `View`/`Strip` menus.

- [ ] **Step 3: Refactor `TimelineToolbar.tsx`, `TimeRuler.tsx`, `TrackRow.tsx`, `ClipBlock.tsx`, and `TimelinePanel.tsx`**

Update `src/components/timeline/TimelineToolbar.tsx`:
- 32px header (`bg-[var(--bg-surface)] border-b border-[var(--border-subtle)]`):
  - Left: `Sequencer` editor badge + 4 `MenuDropdown`s:
    - `View`: Zoom In (`+`), Zoom Out (`-`), Fit Timeline (`Shift+Z`), separator, Show Keyframes (`K`, checked=`showKeyframes`).
    - `Select`: Clear Selection, Delete Selected (`Del`).
    - `Add`: Generate Speech (TTS)… (`onOpenSpeech`), Insert Template… (`onOpenTemplates`).
    - `Strip`: Move Tool (`V`, checked=`toolMode === "select"`), Split Tool (`C`, checked=`toolMode === "split"`), separator, Cut (`Ctrl+X`), Paste (`Ctrl+V`), Delete (`Del`).
  - Right:
    - Compact `Templates` icon button (`aria-label="Templates"`, `onClick={onOpenTemplates}`)
    - Visible `Speech` pill (`data-testid="toolbar-speech"`, `aria-label="Speech"`, violet-tinted pill, `onClick={onOpenSpeech}`)
    - `Snap` pill toggle (`aria-label="Magnet"`, `aria-pressed={magnetEnabled}`, active in `bg-[var(--accent-blue)] text-white`, shows `Magnet` icon + `"Snap"`)
    - Compact `-` (`aria-label="Zoom Out"`) and `+` (`aria-label="Zoom In"`) segmented buttons.

Update `src/components/timeline/TimeRuler.tsx`:
- Dark `#232323` (`var(--bg-panel)`) ruler with subtle tick lines.
- Playhead vertical line in `var(--accent-blue)` (`#4772B3`).
- `data-testid="playhead-handle"` styled as a rounded Blender-blue pill (`bg-[var(--accent-blue)] text-white font-mono text-[10px] px-1.5 rounded-[3px]`) displaying `MM:SS+FF` (derived from `currentTime` and `fps`, default 30).

Update `src/components/timeline/TrackRow.tsx`:
- `TRACK_HEADER_WIDTH = 116`.
- Accept optional `channelNumber?: number` (passed bottom-up from `TimelinePanel`: `tracks.length - index`).
- Single-row compact track header: muted channel number, truncated track name, Blender-blue visibility checkbox (`aria-label="Hide ${track.name}"`, `aria-pressed={track.hidden}`, blue checked square when visible), compact lock icon (`aria-label="Lock ${track.name}"`), and mute icon (`aria-label="Mute ${track.name}"`).

Update `src/components/timeline/ClipBlock.tsx`:
- Solid Blender strip fills (`var(--track-motion-fill)`, `var(--track-bcut-fill)`, `var(--track-acut-fill)`, `var(--track-voice-fill)`) with `1px solid color-mix(in srgb, ${color} 55%, transparent)` border, clean white bold title, muted light subtitle (`Motion 4s · 4 props` / `B-Cut 4s · file.mp4`), and `1.5px solid var(--accent-amber)` border when selected.

Update `src/components/timeline/TimelinePanel.tsx`:
- Pass `onOpenTemplates` to `TimelineToolbar`.
- Pass bottom-up `channelNumber={tracks.length - index}` to each `TrackRow`.
- Use `var(--accent-blue)` for `data-testid="timeline-playhead"`.
- Render `{footer}` at the bottom of the `<section>` when provided.

- [ ] **Step 4: Run TimelinePanel tests to verify they pass**

Run: `npx vitest run src/components/timeline/__tests__/TimelinePanel.test.tsx`
Expected: PASS (update any test that clicked toolbar buttons directly if they moved into `Strip` menu, or keep `Move`/`Split` accessible via `Strip` menu and Preview rail).

- [ ] **Step 5: Commit**

```bash
git add src/components/timeline/TimelineToolbar.tsx src/components/timeline/TimeRuler.tsx src/components/timeline/TrackRow.tsx src/components/timeline/ClipBlock.tsx src/components/timeline/TimelinePanel.tsx src/components/timeline/__tests__/TimelinePanel.test.tsx
git commit -m "feat(ui): restyle Sequencer header menus, numbered tracks, solid strips, and blue playhead"
```

---

### Task 7: Unified Sequencer Playback Bar (`TransportBar.tsx`) & Floating-Area `AppShell`

**Files:**
- Modify: `src/components/preview/TransportBar.tsx:1-305`
- Modify: `src/components/layout/AppShell.tsx:1-430`
- Test: `src/components/preview/__tests__/PreviewPanel.test.tsx`
- Test: `src/__tests__/AppIntegration.test.tsx`

**Interfaces:**
- Consumes: `TopBar`, `LeftWorkbenchPanel`, `PreviewPanel`, `RightStudioPanel`, `TimelinePanel`, `TransportBar`, `StatusBar`, `ExportModal`, `SpeechModal`, `TemplateLibraryDrawer`.
- Produces:
  - `TransportBarProps` adds `variant?: "compact" | "sequencer"` (default `"compact"` so standalone `PreviewPanel` tests keep working; `AppShell` passes `variant="sequencer"` inside `TimelinePanel`'s `footer`).

- [ ] **Step 1: Add failing tests for `TransportBar` sequencer variant (Frame/Start/End + Keying) and `AppIntegration` Blender shell**

Add tests to `src/__tests__/AppIntegration.test.tsx`:
- Renders `data-testid="status-bar"` at the bottom of the shell.
- Clicking `Export` in `TopBar` opens `ExportModal`.
- `TransportBar` in the Sequencer footer displays `Frame`, `Start`, `End` inputs and typing an invalid/negative frame clamps to `0` while typing `90` at 30fps seeks `currentTime` to `3`.
- Clicking `Keying` toggles `useEditorStore.getState().showKeyframes`.

- [ ] **Step 2: Run tests to verify new assertions fail**

Run: `npx vitest run src/__tests__/AppIntegration.test.tsx`
Expected: FAIL on missing `status-bar`, `Frame` input, and `Keying` button.

- [ ] **Step 3: Upgrade `TransportBar.tsx` with `variant="sequencer"`**

Update `src/components/preview/TransportBar.tsx`:
- Play/Pause button uses `bg-[var(--accent-blue)] hover:bg-[var(--accent-blue-hover)] text-white`.
- When `variant === "sequencer"`:
  - **Left:** `Playback` mute/volume pill button (clicking opens compact volume slider popover, or inline mute toggle) + `Keying` toggle pill with amber diamond (`aria-label="Keyframes"`, `aria-pressed={showKeyframes}`, calls `toggleKeyframes()`).
  - **Center:** Transport buttons (`Start`, `Step back 1 frame`, blue `Play/Pause`, `Step forward 1 frame`, `End`, `Loop playback`) + dark recessed timecode `00:00:03:06 / 00:00:12:00` (`data-testid="transport-current-time"` / `data-testid="transport-total-time"`).
  - **Right:** Blender-style compact frame readouts: `Frame` editable numeric input (`aria-label="Current frame"`, clamped to `[0, endFrame]`, commits on Enter/blur by calling `setCurrentTime(clampedFrame / effectiveFps)`), `Start` (`0`), and `End` (`Math.round(effectiveDuration * effectiveFps)`).
- When `variant === "compact"` (default): keep zoom + volume controls so standalone `PreviewPanel` tests stay green.

- [ ] **Step 4: Wire floating-area `AppShell.tsx`**

Update `src/components/layout/AppShell.tsx`:
- Lift `exportOpen` state into `AppShell` and render `<ExportModal open={exportOpen} onClose={() => setExportOpen(false)} ... />`.
- Pass `onOpenExport={() => setExportOpen(true)}` and `onOpenSpeech={() => setSpeechOpen(true)}` to `TopBar`.
- Wrap the 4 editor areas inside a `#181818` (`bg-[var(--bg-canvas)]`) guttered container (`p-1 gap-0` with 5px `PanelResizer` gutters) where each editor area (`LeftWorkbenchPanel`, `PreviewPanel`, `RightStudioPanel`, `TimelinePanel`) is a `rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-panel)] overflow-hidden`.
- Pass `hideTransport`, `onOpenExport={() => setExportOpen(true)}`, and `onFocusTransformField` to `PreviewPanel`; pass `focusRequest` to `RightStudioPanel`.
- Pass `onOpenTemplates={() => setTemplatesOpen(true)}` and `footer={<TransportBar variant="sequencer" />}` to `TimelinePanel`.
- Render `<StatusBar />` flush at the bottom of the shell.

- [ ] **Step 5: Run integration and preview tests to verify they pass**

Run: `npx vitest run src/__tests__/AppIntegration.test.tsx src/components/preview/__tests__/PreviewPanel.test.tsx`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add src/components/preview/TransportBar.tsx src/components/layout/AppShell.tsx src/__tests__/AppIntegration.test.tsx
git commit -m "feat(ui): assemble Blender floating-area AppShell with Sequencer Playback bar and StatusBar"
```

---

### Task 8: Full Verification Gate & Visual Comparison

**Files:**
- Verify all modified files (no new source files).

- [ ] **Step 1: Run TypeScript typecheck**

Run: `npx tsc --noEmit`
Expected: Exit code 0 with zero errors.

- [ ] **Step 2: Run full Vitest suite (including contracts test)**

Run: `npx vitest run`
Expected: All test files PASS (including `src/types/__tests__/contracts.test.ts`).

- [ ] **Step 3: Run production Vite build**

Run: `npm run build`
Expected: Exit code 0, clean bundle output.

- [ ] **Step 4: Visual comparison against `design/Editor, Blender-style layout.png`**

Start Vite dev server (`npm run dev`), open `http://localhost:1420` in the browser, inspect layout spacing, contrast, floating panel radii, blue/amber accents, `Code` tab, `Speech` modal trigger, and `Export` modal against `design/Editor, Blender-style layout.png`, and fix any visual polish issues before final commit.
