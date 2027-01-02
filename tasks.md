# Anakot Studio — Vector-Content Runtime Implementation Plan & Tasks

> **Status:** Phase 0 Complete; Phases 1–9 Planned (ready to execute phase by phase).
> **Scope:** New crates `anakot-vector`, `anakot-text`, `anakot-layout`; extended `anakot-core`, `anakot-gpu`, `anakot-export`, `anakot-mcp`, `anakot-ui`, `anakot-editor`.
> **Reference:** Read-only behavioral and architectural study of `/home/spiderweb/Downloads/crates` (FigCraft).
> **Clean-room rule:** Original Anakot Rust code, icons, strings, and assets only. Zero copied source, assets, file structures, or comments; zero build or runtime dependency on the reference tree. Never ship a dead or untested UI control.
> **Existing `plan.md`:** Left untouched. *(The previous completed milestone — Settings & Project Options Menu — is preserved in git history.)*
> **Total core estimate:** ~80–105 engineer-days (single senior engineer, Phases 0–9).

---

## Verified Baseline (Side-by-Side Findings)

| Area | Anakot Native Today (Verified) | Target Vector-Content Runtime |
|---|---|---|
| Workspace crates | **13 crates** (`anakot-slang-build`, `anakot-core`, `anakot-media`, `anakot-tts`, `anakot-project`, `anakot-agents`, `anakot-gpu`, `anakot-export`, `anakot-ui`, `anakot-editor`, `anakot-updater`, `anakot-mcp`, `anakot-settings`) | **+3 crates**: `anakot-vector`, `anakot-text`, `anakot-layout` (16 total) |
| Existing tests | **355 passed, 0 failed, 0 ignored** baseline (+9 Phase 0 tests added) | Golden PNG snapshot corpus + geometry/pathops/text/layout/command/pointer/export suites |
| UI toolkit | Custom pure-Rust GPU immediate-mode toolkit (`anakot-ui`: `UiBatchRenderer`, `TextRenderer`, `HitMap`, `InputState`, `taffy 0.7`, `winit 0.30`) | Design/Paint/Stroke/Effects/Typography/Layout/Shape panels in `anakot-ui` + `ui_overlay` stage handles/guides |
| Rendering & Export | Both `anakot-editor/src/renderer.rs` and `anakot-export/src/pipe_export.rs` composite via `StageCompositor` using 4096px-capped `ShapeRasterCache`, `TextRasterCache`, and `PaintRasterCache` | Shared `StageCompositor::render_vector_layer(...)` backed by viewport-clipped `512×512` tiled `anakot-gpu::vector_raster` (no 4096px cap) for preview + export parity |
| Undo / History | `HistoryStack<ProjectManifest>` (max depth 100) via `EditorState::commit_manifest` | Cheap structural sharing via `BTreeMap<VectorNodeId, Arc<VectorNode>>` + single-undo gesture transactions |
| Animation & Paint | Clip-local numeric/color/step keyframes (`shape.*`, `text.*`, `paint.*`) + cel-animated `PaintDrawingKeyframe` & prev/next onion-skinning | Legacy keyframe bridge + `node.<id>.*` keyframe paths; cel-animated Paint preserved via `VectorCelTrack` |
| Transitive crates in `Cargo.lock` | `cosmic-text 0.12.1`, `tiny-skia 0.11.4`, `skrifa 0.22.3`, `image 0.25.10`, `unicode-bidi 0.3.18`, `unicode-segmentation 1.14.0`, `taffy 0.7.7` | Only **`kurbo`** (Phase 1) and **`linesweeper`** (Phase 3) added as new core dependencies (`harfrust`/`icu_segmenter` deferred unless `cosmic-text` blocks variable axes/Thai-CJK parity) |

### Explicit Out-of-Scope (Not in Phases 0–9)
- Components, Component Sets, Instances, Overrides, and Variants
- Design Variables, Collections, and Modes
- Interactive Prototyping & Flow Playback
- Multi-user Collaboration / CRDT / Presence
- Whiteboard / Board tools (Sticky, Connector, Stamp, Mind Map, Tape, etc.)
- Plugin / Extension runtime
- `.fig`, Sketch, Penpot, PDF, and Android VectorDrawable importers/exporters

---

## Confirmed Architectural Decisions

1. **Project-level Scene Store:** Store vector nodes in `ProjectManifest.scene: SceneStore` (`BTreeMap<VectorNodeId, Arc<VectorNode>>` + monotonic `next_id` + `#[serde(skip)] DirtySet`), referenced from timeline clips via `Clip.vector: Option<VectorNodeId>`. Enables cross-clip copy/paste, shared image/pattern references, cheap `Arc::clone` history snapshots, and uniform node IDs for MCP.
2. **Manifest v3 Persistence Policy:** Bump saved manifests containing vector scenes from `"2.0.0"` to `"3.0.0"`. On **load**, `normalize_manifest` deterministically migrates legacy v2 `shape` / `text` / `paint` clips into `manifest.scene` + `clip.vector = Some(root_id)` whenever `clip.vector.is_none()`. On **save**, write v3 `scene` + `clip.vector` only (keep legacy fields strictly for loading v2 manifests to avoid dual-source-of-truth drift). Legacy v2 files remain loadable indefinitely.
3. **Cel-Animated Paint Preservation:** Absorb static/freehand stroke and fill geometry into `VectorNode` (`NodeKind::Vector` with `VectorNetwork`, `WidthProfile`, and `PaintKind::Pattern`/Image), and add `VectorCelTrack` (`time -> VectorNodeId` cel map) on `Clip` so frame-by-frame cel animation (`Jump`/future `Morph`), planar gap-closing bucket fills, repeating rotated textures, and prev/next onion-skinning continue working with zero regressions.
4. **Backdrop Blur & Glass Over Lower NLE Tracks:** Phase 6 implements full CPU `tiny-skia` underlay compositing for `BackgroundBlur` and `Glass` within the vector scene tree (100% deterministic in unit tests/export) **plus** an optional `StageCompositor` GPU backdrop-copy pass when a vector clip sets `needs_stage_underlay = true`, so frosted-glass overlays over lower video/image/background tracks blur the underlying track pixels.
5. **Acyclic Crate Layering via Trait Injection:** `anakot-core::commands::dispatch_command` accepts `&mut CommandServices<'_>` carrying `&dyn SceneTextMeasure` (implemented by `anakot-text`) and `&dyn SceneLayoutRunner` (implemented by `anakot-layout`). That keeps `anakot-editor`, `anakot-mcp`, and headless tests on one shared command path with zero circular crate dependencies.
6. **Tiled, Content-Hashed Raster Cache (No 4096px Cap):** `anakot-gpu::vector_raster` clips vector subtrees to visible stage/viewport bounds, partitions large bounds into `512×512` tiles, and caches per-node premultiplied `tiny-skia::Pixmap`s keyed by `(node_content_hash, scale_bucket, layout_generation)` under a bounded byte budget (e.g., 128 MiB default LRU).
7. **Unified Keyframe Bridge:** `evaluate_vector_clip_at(clip, scene, local_t)` evaluates both legacy clip keyframe paths (`shape.*`, `text.*`, `paint.*`) and structured node keyframe paths (`node.<id>.transform.x`, `node.<id>.fills.0.color`, `node.<id>.opacity`, `node.<id>.corners.tl`, `node.<id>.effects.0.blur`, etc.) non-destructively at render and export time.
8. **Feature-Flagged Cutover (No Big Bang):** Gate new rendering per clip type behind `VectorRuntimeFlags` (`shapes`, `text`, `paint`, `effects_experimental`, `layout_experimental`, env-overridable e.g. `ANAKOT_VECTOR_SHAPES=1`). Keep legacy `shape_raster.rs`, `text_raster.rs`, and `paint_raster.rs` until golden PNG snapshots match and parity gates pass in Phase 9.
9. **First-Ship Tool Scope Only (Zero Dead Controls):** Ship only `Move`, `Hand`, `Frame` (optional), `Rectangle`, `Ellipse`, `Polygon`, `Star`, `Line`, `Arrow`, `Pen`, `Pencil`, `Text`, `Paint`, and `Eyedropper` (`ShapeBuilder` deferred to Phase 8b once path-face arrangement is tested).
10. **Verification Cadence:** Full `cargo test --workspace` ran once as the Phase 0 baseline (355 passed, 0 failed). Phases 1–8 run targeted `-p <crate>` tests + `clippy --all-targets -- -D warnings` per phase. Full `--workspace` verification runs again in Phase 9 / before pushing to `main`.

---

## Architecture & Acyclic Crate Dependency Graph

```mermaid
flowchart TD
    V["anakot-vector (NEW, pure)\nkurbo, linesweeper, Color, Paint, StrokeProps, Effect, VectorNetwork, pathops"]
    C["anakot-core (MODIFY)\nscene::SceneStore, VectorNode, VectorTextData, AutoLayout,\nVectorCelTrack, migration, VectorRuntimeFlags, commands::dispatch_command"]
    T["anakot-text (NEW)\ncosmic-text, skrifa outlines, FontCatalog, rich runs,\ncaret/hit/IME geometry, impl SceneTextMeasure"]
    L["anakot-layout (NEW)\nAutoLayout (h/v/wrap/grid), hug/fill/fixed,\nconstraints, layout grids, impl SceneLayoutRunner"]
    G["anakot-gpu (MODIFY)\nvector_raster (tiny-skia walker, effects, node + 512px tile cache),\nStageCompositor::render_vector_layer"]
    E["anakot-export (MODIFY)\npipe_export calls render_vector_layer"]
    M["anakot-mcp (MODIFY)\nLiveBridgeCommand::ExecuteCommand + MCP command dispatch"]
    U["anakot-ui (MODIFY)\nDesign widgets: color/gradient picker, stack list, numeric scrubbers"]
    ED["anakot-editor (MODIFY)\ncommands.rs, tools/, stage overlays, ui_design/ panels"]

    V --> C
    V --> T
    C --> T
    V --> L
    C --> L
    V --> G
    C --> G
    T --> G
    L --> G
    G --> E
    C --> E
    C --> M
    T --> M
    L --> M
    G --> ED
    U --> ED
    C --> ED
    T --> ED
    L --> ED
```

### Unified Tool, Command, and Render Pipeline
```text
StagePointerEvent (canvas coords, y-down, modifiers, tool_id)
  -> anakot-editor::tools::ToolController (Gesture state machine)
  -> begin_gesture() (capture baseline once)
  -> anakot-core::commands::dispatch_command(manifest, selection, services, id, params)
  -> commit_gesture() (EXACTLY ONE undo entry per gesture in HistoryStack)
  -> DirtySet + OverlayHints (guides, handles, marquee, size/angle pill, cursor)
  -> anakot-gpu::vector_raster (dirty nodes + clipped 512×512 tiles) -> StageCompositor (preview + pipe_export)
```

---

## Phase 0 — Baseline & Guardrails (2 days) — COMPLETE

- [x] Inventory existing `shape_raster`, `text_raster`, and `paint_raster` public APIs and rendering call sites in `renderer.rs` and `pipe_export.rs`.
- [x] Run full workspace test baseline (`cargo test --workspace --config build.incremental=false`) and confirm 0 pre-existing failures.
- [x] Create 4 legacy v2 (`"version": "2.0.0"`) manifest fixtures under `crates/anakot-core/tests/fixtures/`:
  - `legacy_v2_shapes.json` (all 11 `ShapeKind`s, 3 `RoundingStrategy` modes, explicit `fill: null`, stroke, shadow, ellipse ring/arc, custom star/arrow/cross, keyframes)
  - `legacy_v2_text.json` (styled horizontal title, vertical text, legacy `Caption` with deprecated `bold`/`italic` + Cartesian shadow + numeric/color/step keyframes)
  - `legacy_v2_paint.json` (base drawing, 3 `Jump` cel keyframes, palette + texture options, pressure-varied `Distance`-tapered strokes, even-odd fill with inner hole, `strokeTransform`, keyframes)
  - `legacy_v2_mixed_timeline.json` (5-track NLE manifest mixing `Background`, `Movie`, `Image`, `Shape`, `Paint`, `Text`, `Sound`, transitions, visual modifiers, markers, `previewRange`, `colorManagement`)
- [x] Add `crates/anakot-core/tests/legacy_v2_fixtures.rs` verifying deserialization, idempotent `normalize_manifest`, lossless JSON round-trips, and deterministic keyframe resolution.
- [x] Add `crates/anakot-gpu/tests/golden_strip_snapshots.rs` (`ANAKOT_UPDATE_GOLDENS=1` regeneration; straight-alpha `SourceOver` over `#11111b`; thresholds `(0, 0.0)` for shape/paint and `(2, 0.5)` for text) and record 5 golden PNGs in `crates/anakot-gpu/tests/golden/`:
  - `shape_all_11_grid.png` (`640×480`)
  - `shape_variants_shadow.png` (`512×256`)
  - `text_horizontal_styled.png` (`640×240`)
  - `text_vertical.png` (`240×480`)
  - `paint_strokes_fills_onion.png` (`512×512`)
- [x] Visually inspect all 5 golden PNGs to confirm crisp, centered, unclipped output.
- [x] Add `crates/anakot-gpu/examples/strip_raster_bench.rs` and run in release mode to record 1080p/4K cold & warm timings in `/tmp/anakot_phase0_bench.txt`.
- [x] Run targeted post-change tests + `clippy -p anakot-core -p anakot-gpu --all-targets -- -D warnings`.

> **Phase 0 verified notes:**
> - **Workspace baseline:** `355 passed, 0 failed, 0 ignored` across all 13 crates + doc-tests (`anakot-agents`: 9, `anakot-core`: 49, `anakot-editor`: 143, `anakot-export`: 9, `anakot-gpu`: 22, `anakot-mcp`: 0 unit + 4 integration, `anakot-media`: 9, `anakot-project`: 13, `anakot-settings`: 33, `anakot-slang-build`: 4, `anakot-tts`: 11, `anakot-ui`: 24, `anakot-updater`: 25).
> - **Phase 0 tests & lint:** `legacy_v2_fixtures` (4/4), `anakot-core` strip filter (19 unit + 2 fixture), `golden_strip_snapshots` (5/5 without update env), `anakot-gpu` strip filter (12/12), `clippy -p anakot-core -p anakot-gpu --all-targets -- -D warnings` (0 warnings, 0 errors).
> - **Build notes:** Use `--config build.incremental=false` if a stale incremental dir (`os error 5`) appears after a restart. `anakot-gpu/build.rs` requires `/home/spiderweb/.local/bin/slangc`.
> - **Release benchmark baseline (`/tmp/anakot_phase0_bench.txt`):**
>   - `shape_cold_1080p`: **31.144 ms** (p95 36.685 ms) · `shape_warm_1080p`: **0.000 ms**
>   - `shape_11_batch_cold_1080p`: **3.294 ms** (p95 3.317 ms)
>   - `text_cold_1080p`: **52.200 ms** (p95 56.540 ms) · `text_warm_1080p`: **0.000 ms**
>   - `paint_20strokes_cold_1080p`: **24.195 ms** (p95 24.639 ms) · `paint_20strokes_warm_1080p`: **0.000 ms**
>   - `shape_cold_4K`: **104.617 ms** (p95 106.278 ms) · `shape_warm_4K`: **0.000 ms**
>   - `shape_11_batch_cold_4K`: **7.727 ms** (p95 7.820 ms)
>   - `text_cold_4K`: **131.735 ms** (p95 132.554 ms) · `text_warm_4K`: **0.000 ms**
>   - `paint_20strokes_cold_4K`: **88.531 ms** (p95 89.735 ms) · `paint_20strokes_warm_4K`: **0.000 ms**
> - **Git state:** Phase 0 files live untracked under `crates/anakot-core/tests/`, `crates/anakot-gpu/examples/`, and `crates/anakot-gpu/tests/` on branch `native-rust`, ready to commit before starting Phase 1.

**Exit criteria:** All baseline tests green, 4 v2 fixtures + 5 golden PNGs verified, 1080p/4K benchmark timings recorded.

---

## Phase 1 — Foundation (8–10 days)

- [ ] Commit Phase 0 baseline files on `native-rust` (or feature branch).
- [ ] Update root `Cargo.toml`: add members `"crates/anakot-vector"`, `"crates/anakot-text"`, `"crates/anakot-layout"`, and workspace deps (`kurbo`, `unicode-segmentation`, `unicode-bidi`, `image` with `png`/`jpeg`/`webp`).
- [ ] Create **`crates/anakot-vector`** (pure Layer 0, zero internal `anakot-*` deps):
  - `geom.rs`: `kurbo` re-exports, finite/clamped coordinate guards (`MAX_COORD = 1e9`, adaptive `arc_tolerance`), `CornerRadii`, `CornerStyle` (`Round`, `Chamfer`, `Concave`, `Notch`), `Corners` (with `smoothing`), placeholder/initial path builder signatures.
  - `color.rs`: non-premultiplied sRGB `Color`, `ColorSpace` (`Srgb`, `DisplayP3`), HSB/HSL/OKLCH/hex/CSS parsing, 17-mode `VectorBlendMode` (incl. `PassThrough`).
  - `paint.rs`: `Paint { visible, opacity, blend, kind }` with `PaintKind::{Solid, Gradient(Linear|Radial|Angular|Diamond), Image(Fill|Fit|Crop|Tile + ImageFilters), Pattern}`.
  - `stroke.rs`: `StrokeProps` (`weight`, `per_side`, `align`, `start_cap`/`end_cap` incl. arrowheads, `join`, `miter_limit`, `dashes`, `dash_offset`, `WidthProfile`, `DynamicStroke`).
  - `effect.rs`: `Effect { id, visible, kind }` with all 8 `EffectKind` variants (`DropShadow`, `InnerShadow`, `LayerBlur`, `BackgroundBlur`, `Noise`, `Texture`, `Glass`, `Shader`).
  - `vector_network.rs`: `VectorNetwork` (`VectorVertex`, `VectorSegment`, `VectorRegion`, `HandleMirroring`, winding rules).
- [ ] Create initial **`crates/anakot-text`** and **`crates/anakot-layout`** crates implementing trait stubs (`SceneTextMeasure`, `SceneLayoutRunner`) ready for Phases 5 and 7.
- [ ] Extend **`crates/anakot-core`** with `src/scene/`:
  - `node.rs`: `VectorNodeId(u64)`, `NodeKind` (`Frame`, `Group`, `Section`, `Rect`, `Ellipse`, `Polygon`, `Star`, `Line`, `Arrow`, `ParametricShape`, `Vector`, `Text`, `BooleanOp`, `Slice`), `VectorNode`, `SceneStore` (`BTreeMap<VectorNodeId, Arc<VectorNode>>`, `next_id`, `#[serde(skip)] DirtySet`), `Arc::make_mut` mutation helpers, cycle-proof reparenting, numeric sanitization.
  - `text_data.rs`: `VectorTextData`, `RunStyle`, `StyleRun`, `ParagraphStyle`, `TextAutoResize`, `VectorTextDirection`, variable axes, OpenType features.
  - `layout_data.rs`: `LayoutMode`, `AxisSizing`, `MainAlign`, `CrossAlign`, `ContentAlign`, `GridTrack`, `AutoLayout`, `ChildLayout`, `Constraints`, `LayoutGrid`.
  - `cel.rs`: `VectorCelTrack` (`time -> VectorNodeId` + `Jump`/`Morph` interpolation) for cel-animated Paint preservation.
  - `flags.rs`: `VectorRuntimeFlags` (`shapes`, `text`, `paint`, `effects_experimental`, `layout_experimental`) with env overrides.
  - `migrate.rs`: pure, deterministic, idempotent converters (`migrate_shape_clip`, `migrate_text_clip` incl. boxed text -> hug `AutoLayout` `Frame` + `Text`, `migrate_paint_clip` -> `VectorNode` + `VectorCelTrack`) and `evaluate_vector_clip_at(clip, scene, local_t)` bridging legacy (`shape.*`, `text.*`, `paint.*`) and `node.<id>.*` keyframes.
- [ ] Extend **`crates/anakot-core`** with `src/commands/`:
  - `CommandSpec`, `CommandCategory`, `CommandServices<'a> { text_measure, layout_runner }`, `CommandOutcome`, `CommandError`, and `dispatch_command(...)`.
  - Register core `node.*` commands (`create`, `delete`, `duplicate`, `rename`, `reparent`, `reorder`, `set_transform`, `resize`, `set_opacity`, `set_blend`, `set_visible`, `set_locked`, `set_clip`, `set_mask`, `group`, `ungroup`) with finite/clamped validation and undo support.
- [ ] Update `crates/anakot-core/src/project.rs`:
  - Add `ProjectManifest.scene: SceneStore`, `Clip.vector: Option<VectorNodeId>`, `Clip.vector_cels: Option<VectorCelTrack>`.
  - Hook sanitization, idempotent v2→v3 migration, and `clip.vector` reference validation into `normalize_manifest`.
  - Bump saved manifests with vector scenes to `"3.0.0"`; write `scene` + `clip.vector` only on save (drop redundant legacy fields once migrated).
- [ ] Add unit & integration tests:
  - Serde round-trip + sanitization (NaN/Inf/huge values) for `anakot-vector` and `anakot-core::scene`.
  - Migrate all 4 Phase 0 `legacy_v2_*.json` fixtures -> verify node counts, keyframe bridge outputs, cel tracks, idempotency, and v3 save round-trip.
  - Headless command dispatch + undo/redo (`HistoryStack`) tests.
- [ ] **Verify:**
  - `cargo test -p anakot-vector`
  - `cargo test -p anakot-core -- scene commands migrate legacy_v2_fixtures`
  - `cargo check -p anakot-text -p anakot-layout`
  - `cargo clippy -p anakot-vector -p anakot-core -p anakot-text -p anakot-layout --all-targets -- -D warnings`

**Exit criteria:** Serde round-trips pass; all 4 v2 fixtures migrate cleanly to v3 without losing keyframes or cels; headless commands execute and undo cleanly.

---

## Phase 2 — Vector Rasterizer (6–8 days)

- [ ] Add `anakot-vector`, `anakot-text`, `anakot-layout`, and `image` deps to `crates/anakot-gpu/Cargo.toml`.
- [ ] Create `crates/anakot-gpu/src/vector_raster/`:
  - `mod.rs`: `VectorRasterCache` with visible-stage clipping, **`512×512` tiling** (removes 4096px single-texture cap), and bounded byte-budget LRU cache (default 128 MiB) keyed by `(node_content_hash, scale_bucket, layout_generation)`.
  - `walker.rs`: ordered `tiny-skia` scene walker (solid fills, basic strokes, transforms, opacity, `clip_content`, sibling `is_mask` for `Alpha`/`Outline`/`Luminance` + `show_mask`, basic blend modes).
- [ ] Add `StageCompositor::render_vector_layer(...)` in `crates/anakot-gpu/src/compositor.rs` uploading only dirty tiles (keyed by tile content hash) through existing clip transform/blend/transition/`VisualModifier` pipeline.
- [ ] Wire `clip.vector` dispatch into `crates/anakot-editor/src/renderer.rs` and `crates/anakot-export/src/pipe_export.rs` gated by `VectorRuntimeFlags`.
- [ ] Add golden-image parity tests comparing migrated v2 scenes against Phase 0 baselines (`shape_*`, `text_*`, `paint_*`), plus >4096px tiled render test (e.g. `5000×2000` canvas clipped to visible tile region) and clip/mask/blend tests.
- [ ] Record Phase 2 benchmark numbers vs `/tmp/anakot_phase0_bench.txt` (1080p cold & warm budget).
- [ ] **Verify:**
  - `cargo test -p anakot-gpu -- vector_raster golden_strip_snapshots`
  - `cargo test -p anakot-export -- pipe_export`
  - `cargo clippy -p anakot-gpu -p anakot-export -p anakot-editor --all-targets -- -D warnings`

**Exit criteria:** Primitives/transforms/strokes/opacity/clip/mask/basic blends match Phase 0 goldens; >4096px tiling passes; 1080p frame budget recorded.

---

## Phase 3 — Shape & Path Engine (10–14 days)

- [ ] Add `linesweeper` to workspace root `Cargo.toml` and `crates/anakot-vector/Cargo.toml`.
- [ ] Complete `anakot-vector::geom`:
  - All node-kind path builders in y-down stage coords: `rect_path` (4 independent radii, `Round`/`Chamfer`/`Concave`/`Notch`, continuous squircle `smoothing`), `ellipse_arc_path` (start/sweep angle, inner hole ratio, pie/ring/arc), `polygon_path`, `star_path`, `line_path`, `arrow_path`, legacy `heart_path` & `cross_path` parity builders.
  - `simplify_path` (RDP / cubic fit) & `smooth_stroke` (streamline + pressure/velocity outline matching existing `perfect-freehand` feel).
  - `VectorNetwork <-> BezPath` conversion, vertex radius rounding, handle mirroring.
- [ ] Implement `anakot-vector::pathops`:
  - `BoolOp::{Union, Subtract, Intersect, Exclude}` via `linesweeper` with finite/degenerate-path pre-sanitization.
  - `outline_stroke(path, props, closed)` supporting `Inside`/`Center`/`Outside` alignment, dashes + offset, joins/miter, caps/arrowheads, per-side rectangle weights, variable `WidthProfile`, and `DynamicStroke` wobble.
  - `round_path_corners`.
- [ ] Wire `BooleanOp` nodes and `outline_stroke` into `anakot-gpu::vector_raster::walker`.
- [ ] Register & test `shape.*` (`set_corners`, `set_ellipse_arc`, `set_polygon_sides`, `set_star`, `boolean`, `flatten`, `outline_stroke`) and `vector.*` (`set_network`, `add_vertex`, `move_vertex`, `set_handles`, `delete_vertex`, `close_path`) commands in `anakot-core::commands`.
- [ ] Add geometry/pathops unit & edge-case tests (NaN, `1e9` huge radii, self-intersections, zero-length segments), pointer-drag shape creation unit tests, and visual golden snapshots for every primitive, corner style, boolean op, and aligned stroke case.
- [ ] Verify `VectorRuntimeFlags::shapes` parity against Phase 0 `shape_all_11_grid.png` and `shape_variants_shadow.png`.
- [ ] **Verify:**
  - `cargo test -p anakot-vector -- geom pathops`
  - `cargo test -p anakot-core -- commands::tests::shape commands::tests::vector`
  - `cargo test -p anakot-gpu -- vector_raster::tests::shape`
  - `cargo clippy -p anakot-vector -p anakot-core -p anakot-gpu --all-targets -- -D warnings`

**Exit criteria:** All primitives, corner styles, arcs, booleans, and aligned strokes pass unit & snapshot tests; `shapes` flag ready for parity cutover.

---

## Phase 4 — Paint & Stroke Model (8–12 days)

- [ ] Implement `anakot-gpu::vector_raster::paint`:
  - Ordered multi-fill and multi-stroke stacks with per-paint `visible`, `opacity`, and full 17 `VectorBlendMode`s.
  - `Solid` + 4 `GradientKind`s (`Linear`, `Radial`, `Angular`, `Diamond` — CPU pixel evaluators for angular/diamond) with 3 normalized handles (`start`, `end`, `width`).
  - `Image` paint (`Fill`, `Fit`, `Crop`, `Tile` + exposure/contrast/saturation/temperature/tint/highlights/shadows filters).
  - `Pattern` paint (`Grid`, `BrickHorizontal`, `BrickVertical`, scale, spacing, rotation, source node tiling).
- [ ] Full `StrokeProps` rendering parity (per-side weights, align, arrowheads, dash arrays/offset, variable width profiles, dynamic wobble, gradient strokes).
- [ ] Register `paint.*` (`add_fill`, `update_fill`, `remove_fill`, `reorder_fill`, `add_stroke`, `update_stroke`, `remove_stroke`, `sample_eyedropper`) and `stroke.set_props` commands in `anakot-core::commands`.
- [ ] Build `anakot-ui` design panels under `crates/anakot-editor/src/ui_design/`:
  - `paint_panel.rs`: fill/stroke stack list (add/remove/reorder/visibility/opacity/blend), color picker (HSB/Hex/OKLCH/swatches + Eyedropper), 4-type gradient editor + stops, Image picker + mode + filters, Pattern controls.
  - `stroke_panel.rs`: weight, per-side toggle, align, caps/arrowheads, joins/miter, dashes/offset, width presets, dynamic wobble.
- [ ] Implement Eyedropper sampling tool and on-canvas gradient stop/angle drag handles.
- [ ] Add serde round-trip tests, golden snapshots for all 4 gradients/image modes/patterns/blends/strokes, and `anakot-ui` panel interaction tests (zero dead controls).
- [ ] **Verify:**
  - `cargo test -p anakot-vector -- color paint stroke`
  - `cargo test -p anakot-gpu -- vector_raster::tests::paint`
  - `cargo test -p anakot-editor -- ui_design::paint ui_design::stroke`
  - `cargo clippy -p anakot-vector -p anakot-gpu -p anakot-editor --all-targets -- -D warnings`

**Exit criteria:** Multi-paint/stroke stacks, 4 gradients, image/pattern fills, full blends, Eyedropper, and both panels tested with zero dead controls.

---

## Phase 5 — Text Engine (15–20 days)

- [ ] Build **`anakot-text`**:
  - `font_catalog.rs`: system font discovery, family/weight/style enumeration, deterministic fallback chain (Latin -> Thai/CJK -> Symbol -> Emoji).
  - `layout.rs`: swappable `ShapingBackend` trait implemented on `cosmic-text` (`Buffer::set_rich_text`), multi-span `StyleRun`s, line breaking, `TextAutoResize` (`WidthAndHeight`, `Height`, `None`), `WrapStyle` (`Normal`, `Balance`), `max_lines` + ellipsis, `Horizontal` & `Vertical` flow, lists/indents, paragraph spacing, underline/strikethrough geometry.
  - `geometry.rs`: exact caret rect, hit-test `(x, y) -> byte_offset + affinity`, selection highlight rects, grapheme/word/line movement (`unicode-segmentation`), bidi (`unicode-bidi`), IME preedit composition range.
  - `outlines.rs`: glyph outline extraction to `kurbo::BezPath` via `skrifa` (for arbitrary `Paint` fills, aligned vector strokes, effects, and `shape.flatten` text-to-outlines), keeping color-emoji PNG strike fallback.
  - Implement `SceneTextMeasure` for `anakot-layout` hug/fill reflow.
  - Layout LRU cache keyed by content/style/constraint hash + font generation counter.
- [ ] *(Evaluate re-plan trigger)* If `cosmic-text 0.12` blocks glyph-ID table access for `skrifa` outlines or variable axes, pause and re-plan switching `ShapingBackend` directly to `harfrust` + `skrifa`.
- [ ] Register `text.*` commands (`set_characters`, `set_run_style`, `set_paragraph`, `set_auto_resize`, `insert_range`, `delete_range`).
- [ ] Rewrite `crates/anakot-editor/src/ui_text_edit.rs` on `anakot-text` geometry: exact glyph caret, click/drag/double-word/triple-line selection, grapheme/word/line keyboard nav, rich span styling on selected ranges, IME preedit underline, coalesced single-undo commits.
- [ ] Build `crates/anakot-editor/src/ui_design/typography_panel.rs`: searchable font picker, weight/style/variable axes, size, tracking, line height, paragraph spacing, align/justify/valign/direction, lists, auto-resize, max-lines/ellipsis, decoration/case.
- [ ] Add test corpus: caret/hit/wrap/bidi/Thai/CJK/emoji/editing-key tests, golden text parity vs Phase 0 `text_horizontal_styled.png` & `text_vertical.png` + rich-span snapshots, and large-paragraph perf benchmark.
- [ ] **Verify:**
  - `cargo test -p anakot-text`
  - `cargo test -p anakot-gpu -- vector_raster::tests::text`
  - `cargo test -p anakot-editor -- ui_text_edit ui_design::typography`
  - `cargo clippy -p anakot-text -p anakot-gpu -p anakot-editor --all-targets -- -D warnings`

**Exit criteria:** Text behavior corpus & rich-text snapshots green; `VectorRuntimeFlags::text` matches Phase 0 goldens; large-text perf benchmarked.

---

## Phase 6 — Effects Stack (8–12 days)

- [ ] Implement `anakot-gpu::vector_raster::effects` executing ordered `Vec<Effect>` for all 8 types:
  1. `DropShadow` (respecting `show_behind_transparent` knockout)
  2. `InnerShadow` (inverted alpha mask blurred & clipped inside node outline)
  3. `LayerBlur` (separable 3-pass box/Gaussian + progressive gradient blur)
  4. `BackgroundBlur` (within-scene CPU underlay + progressive blur)
  5. `Noise` (seeded deterministic grain)
  6. `Texture` (procedural bump/paper grain)
  7. `Glass` (refraction, dispersion, depth, frost, specular highlight)
  8. `Shader` (procedural patterns)
- [ ] Implement optional GPU stage-underlay backdrop copy in `StageCompositor::render_vector_layer` when `needs_stage_underlay = true` so `BackgroundBlur`/`Glass` blur lower NLE video/image/background tracks in both preview and `pipe_export.rs`.
- [ ] Register `effect.*` commands (`add`, `update`, `remove`, `reorder`, `toggle`).
- [ ] Build `crates/anakot-editor/src/ui_design/effects_panel.rs` (ordered stack, add from 8 types, toggle visibility, reorder, remove, type-specific params).
- [ ] Add effect-order unit tests, visual golden snapshots for all 8 effect types, backdrop-blur-over-video integration test (preview + export), and 1080p/4K perf checks against `/tmp/anakot_phase0_bench.txt`.
- [ ] **Verify:**
  - `cargo test -p anakot-gpu -- vector_raster::tests::effects`
  - `cargo test -p anakot-export -- vector_effects`
  - `cargo test -p anakot-editor -- ui_design::effects`
  - `cargo clippy -p anakot-gpu -p anakot-export -p anakot-editor --all-targets -- -D warnings`

**Exit criteria:** Ordered 8-effect stack matches snapshots, background blur works across vector siblings and lower video tracks, perf recorded.

---

## Phase 7 — Layout Engine (8–12 days)

- [ ] Build **`anakot-layout`** (pure Figma-semantics; do NOT use `taffy` as source of truth):
  - `flow.rs`: `Horizontal`, `Vertical`, `Wrap` auto-layout; `Fixed`/`Hug`/`Fill` sizing with min/max clamping; per-side padding; main gap / `SpaceBetween`; cross wrap gap; `strokes_included_in_layout`; absolute children; injected `&dyn SceneTextMeasure`.
  - `grid.rs`: 2D auto-layout grid (fixed/fr/hug tracks, row/col spans, occupancy packing, cell alignment, `GridGeometry` for overlay drop-cell).
  - `constraints.rs`: resize constraints (`Min`, `Max`, `MinMax`/Stretch, `Center`, `Scale`) and proportional group scaling.
  - `grids.rs`: visual `LayoutGrid` line/column/row geometry + `grid_snap_lines`.
  - Implement `SceneLayoutRunner`.
- [ ] Register `layout.*` commands (`enable`, `disable`, `set_props`, `set_child`, `set_constraints`, `add_grid`, `align`, `distribute`, `tidy`).
- [ ] Build `crates/anakot-editor/src/ui_design/layout_panel.rs` (auto-layout controls, Hug/Fill/Fixed, padding/gap, 3×3 align matrix, constraints widget, layout grids list, align/distribute/tidy actions).
- [ ] Build `crates/anakot-editor/src/ui_design/shape_panel.rs` (4 corner radii + link toggle + style + smoothing, ellipse arc/ring, polygon sides, star points/ratio, boolean op toolbar, Flatten / Outline Stroke).
- [ ] Add exhaustive unit tests for nested hug/fill, wrapping, grid spans, absolute children, constraints on resize, and text reflow under layout changes.
- [ ] **Verify:**
  - `cargo test -p anakot-layout`
  - `cargo test -p anakot-core -- commands::tests::layout`
  - `cargo test -p anakot-editor -- ui_design::layout ui_design::shape`
  - `cargo clippy -p anakot-layout -p anakot-core -p anakot-editor --all-targets -- -D warnings`

**Exit criteria:** Nested auto-layout/wrap/grid, constraints, text reflow, and layout commands/panel pass all tests.

---

## Phase 8 — Tool Interaction & Polish (10–14 days)

- [ ] Add `crates/anakot-editor/src/commands.rs`:
  - Connects `anakot_core::commands::dispatch_command` to `EditorState`, `HistoryStack`, `TextEngine`, and `LayoutEngine`.
  - `begin_gesture(label)` / `apply_gesture_command(id, params)` / `commit_gesture()` / `cancel_gesture()` guaranteeing **exactly one undo entry per drag/scrub gesture**.
  - Shortcut table & command palette dispatch.
- [ ] Add `crates/anakot-editor/src/tools/`:
  - `mod.rs`: first-parity `ToolId` enum (`Move`, `Hand`, `Frame` [opt], `Rectangle`, `Ellipse`, `Polygon`, `Star`, `Line`, `Arrow`, `Pen`, `Pencil`, `Text`, `Paint`, `Eyedropper`; `ShapeBuilder` behind Phase 8b flag).
  - `pointer.rs`: unified `StagePointerEvent` -> `ToolController` gesture state machine (`Idle`, `Marquee`, `Move`, `Resize`, `Rotate`, `Draw`, `HandleDrag`, `Pen`, `Pencil`, `PaintStroke`, `GradientHandle`, `TextSelect`, `Pan`).
  - `handles.rs`: 8 resize handles + corner rotate zones + parametric handles (4 corner radii, ellipse arc/inner ratio, star inner ratio/count, gradient stops/angle) with Shift (constrain aspect / 15° snap) and Alt (from center).
  - `snap.rs`: pixel grid, stage center/thirds/safe-area, sibling edge/center, spacing equality, and `LayoutGrid` snap lines + dimension pill metadata.
  - `pen.rs`: Pen tool (corner click, symmetric bezier drag, Alt breaks mirroring, close loop, ghost midpoint insert), double-click Vector Edit Mode (vertices/handles/segments), Pencil smoothed freehand, Paint cel integration (`VectorCelTrack` + onion-skin preview).
  - `overlay.rs`: renders `ToolOverlay` onto `StudioRenderer::ui_overlay` (`UiBatchRenderer` + `TextRenderer`) + expands `CursorKind` (resize/rotate/crosshair/hand/text/eyedropper).
- [ ] Extend preview tool rail cleanly in `crates/anakot-editor/src/ui_preview.rs` (compact flyout groups for shapes so rail fits cleanly at 960×600 with zero dead buttons).
- [ ] Add simulated pointer-event tests per tool, single-undo-per-gesture invariant tests, overlay hit/render snapshot tests, and timeline regression checks.
- [ ] **Verify:**
  - `cargo test -p anakot-editor -- tools commands ui_preview`
  - `cargo clippy -p anakot-editor --all-targets -- -D warnings`

**Exit criteria:** Every shipped tool passes simulated pointer tests, every drag produces exactly 1 undo step, overlays render cleanly, zero timeline regressions.

---

## Phase 9 — Hardening, Cutover & MCP Exposure (5–8 days)

- [ ] Extend `crates/anakot-mcp/src/bridge.rs` & `crates/anakot-mcp/src/tools.rs`:
  - Add `LiveBridgeCommand::ExecuteCommand { id, params }`, `anakot_execute_command`, and `anakot_list_commands` backed by `anakot_core::commands::dispatch_command`.
  - Confirm existing 21 MCP tools stay backward-compatible and synchronize migrated vector nodes.
- [ ] Run full visual regression suite across both live preview (`StudioRenderer`) and headless FFmpeg export (`pipe_export.rs`).
- [ ] Run large-scene release benchmarks (100+ nodes at 1080p and 4K, blurred glass card, 2,000-char rich text) and compare against `/tmp/anakot_phase0_bench.txt`.
- [ ] Verify v2 -> v3 migration round-trip suite across all 4 Phase 0 fixtures + real project samples.
- [ ] Remove finished `VectorRuntimeFlags` and retire legacy `shape_raster.rs`, `text_raster.rs`, and `paint_raster.rs` **only after** every parity gate passes.
- [ ] Document final parity matrix (capabilities, shipped commands, shipped tools, known gaps).
- [ ] **Final full-workspace gate (before pushing to `main`):**
  - `cargo test --workspace`
  - `cargo clippy --workspace --all-targets -- -D warnings`

**Exit criteria:** Full workspace tests & clippy green, visual regression suite passing, legacy rasterizers retired cleanly, MCP command tools live, parity matrix documented.

---

## Hard Rules & Re-Plan Triggers

### Hard Rules
- Work strictly phase by phase; verify baseline before starting each phase and run affected-crate tests + `clippy -D warnings` after each phase.
- Do **not** modify `plan.md` or unrelated user work.
- Every numeric field must be sanitized (finite / clamped) at model boundaries.
- All scene mutations flow through `anakot-core::commands` with a single undo entry per command/gesture.
- Never break legacy v2 project loading; never ship a dead or untested UI control.
- Never copy source, strings, icons, assets, or comments from `/home/spiderweb/Downloads/crates`.

### Re-Plan Triggers (Stop & Ask — Do Not Guess)
1. `cosmic-text 0.12` cannot expose glyph IDs / font tables needed by `skrifa` for vector text outlines or variable axes -> evaluate upgrading `cosmic-text` or switching `ShapingBackend` directly to `harfrust` + `skrifa` in Phase 5.
2. `linesweeper` hits stability/precision failures on degenerate self-intersecting user `VectorNetwork` curves -> add path pre-sanitization/subdivision or evaluate alternate boolean backend before closing Phase 3.
3. CPU `tiny-skia` rasterization of 4K multi-effect scenes exceeds interactive frame budget (>16 ms on animated layers even with per-node caching & `512×512` tiling) -> introduce drag-time preview LOD (exact 1:1 on settle/export) or selectively offload blur/glass/gradient passes to Slang shaders in `anakot-gpu`.
4. Any legacy v2 fixture fails golden snapshot comparison after migration -> block cutover flag flip and fix migration fidelity before proceeding.
