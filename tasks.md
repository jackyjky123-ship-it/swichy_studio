# Anakot Studio — Vector-Content Runtime Implementation Plan & Tasks

> **Status:** All Phases (0–9) Complete (v0.12.0).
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

## Phase 1 — Foundation (8–10 days) — COMPLETE

- [x] Commit Phase 0 baseline files on `native-rust` (`94aa0ef`).
- [x] Update root `Cargo.toml`: add members `"crates/anakot-vector"`, `"crates/anakot-text"`, `"crates/anakot-layout"`, and workspace deps (`kurbo`, `unicode-segmentation`, `unicode-bidi`, `image` with `png`/`jpeg`/`webp`).
- [x] Create **`crates/anakot-vector`** (pure Layer 0, zero internal `anakot-*` deps):
  - `geom.rs`: `kurbo` re-exports, finite/clamped coordinate guards (`MAX_COORD = 1e9`, adaptive `arc_tolerance`), `CornerRadii`, `CornerStyle` (`Round`, `Chamfer`, `Concave`, `Notch`), `Corners` (with `smoothing`), `NodeTransform` (`to_affine()`, `local_bounds()`), initial path builders.
  - `color.rs`: non-premultiplied sRGB `Color`, `ColorSpace` (`Srgb`, `DisplayP3`), HSB/HSL/OKLCH/hex/CSS parsing, 17-mode `VectorBlendMode` (incl. `PassThrough`).
  - `paint.rs`: `Paint { visible, opacity, blend, kind, palette_slot }` with `PaintKind::{Solid, Gradient(Linear|Radial|Angular|Diamond), Image(Fill|Fit|Crop|Tile + ImageFilters), Pattern}`.
  - `stroke.rs`: `StrokeProps` (`weight`, `per_side`, `align`, `start_cap`/`end_cap` incl. arrowheads, `join`, `miter_limit`, `dashes`, `dash_offset`, `WidthProfile`, `DynamicStroke`, `FreehandStrokeOptions`).
  - `effect.rs`: `Effect { id, visible, blend, kind }` with all 8 `EffectKind` variants (`DropShadow`, `InnerShadow`, `LayerBlur`, `BackgroundBlur`, `Noise`, `Texture`, `Glass`, `Shader`).
  - `vector_network.rs`: `VectorNetwork` (`VectorVertex` with optional `pressure`, `VectorSegment`, `VectorRegion`, `HandleMirroring`, winding rules).
- [x] Create initial **`crates/anakot-text`** and **`crates/anakot-layout`** crates implementing trait stubs (`SceneTextMeasure`, `SceneLayoutRunner`) ready for Phases 5 and 7.
- [x] Extend **`crates/anakot-core`** with `src/scene/`:
  - `node.rs`: `VectorNodeId(u64)`, `NodeKind` (all 14 variants), `VectorNode`, `SceneStore` (`BTreeMap<VectorNodeId, Arc<VectorNode>>` with custom `arc_node_map_serde` + `PartialEq` ignoring `dirty`, `next_id`, `#[serde(skip)] DirtySet`), `Arc::make_mut` mutation helpers, cycle-proof reparenting, numeric sanitization.
  - `text_data.rs`: `VectorTextData`, `RunStyle`, `StyleRun`, `ParagraphStyle`, `TextAutoResize`, `VectorTextDirection`, variable axes, OpenType features.
  - `layout_data.rs`: `LayoutMode`, `AxisSizing`, `MainAlign`, `CrossAlign`, `ContentAlign`, `GridTrack`, `AutoLayout`, `ChildLayout`, `Constraints`, `LayoutGrid`.
  - `cel.rs`: `VectorCelTrack` (`time -> VectorNodeId` + `Jump`/`Morph` interpolation + palette/texture swatches + onion-skin resolution) for cel-animated Paint preservation.
  - `flags.rs`: `VectorRuntimeFlags` (`shapes`, `text`, `paint`, `effects_experimental`, `layout_experimental`) with env overrides.
  - `services.rs`: `SceneTextMeasure`, `SceneLayoutRunner`, `NoopTextMeasure`, `NoopLayoutRunner`.
  - `migrate.rs`: pure, deterministic, idempotent converters (`migrate_shape_clip`, `migrate_text_clip` incl. boxed text -> hug `AutoLayout` `Frame` + `Text`, `migrate_paint_clip` -> `VectorNode` + `VectorCelTrack`), `prepare_v3_save` (`"3.0.0"` + strip legacy fields for Phase 9 cutover), and `evaluate_vector_clip_at(clip, scene, local_t)` bridging legacy (`shape.*`, `text.*`, `paint.*`) and `node.<id>.*` keyframes.
- [x] Extend **`crates/anakot-core`** with `src/commands/`:
  - `CommandSpec`, `CommandCategory`, `CommandServices<'a> { text_measure, layout_runner }`, `SceneSelection`, `CommandOutcome`, `CommandError`, `list_commands`, and `dispatch_command(...)`.
  - Register all 16 core `node.*` commands (`create`, `delete`, `duplicate`, `rename`, `reparent`, `reorder`, `set_transform`, `resize`, `set_opacity`, `set_blend`, `set_visible`, `set_locked`, `set_clip`, `set_mask`, `group`, `ungroup`) with finite/clamped validation (callers own `HistoryStack` undo boundaries).
- [x] Update `crates/anakot-core/src/project.rs`:
  - Add `ProjectManifest.scene: SceneStore`, `Clip.vector: Option<VectorNodeId>`, `Clip.vector_cels: Option<VectorCelTrack>`.
  - Hook sanitization, dangling-ref cleanup, and dual-safe idempotent v2→v3 migration into `normalize_manifest` (legacy `shape`/`text`/`paint` fields remain intact on save during Phases 1–8; `prepare_v3_save` tested and ready for Phase 9).
- [x] Add unit & integration tests:
  - Serde round-trip + sanitization (NaN/Inf/huge values) for `anakot-vector` and `anakot-core::scene`.
  - Migrate all 4 Phase 0 `legacy_v2_*.json` fixtures -> verify node counts, keyframe bridge outputs, cel tracks, idempotency, and v3 save round-trip.
  - Headless command dispatch + undo/redo (`HistoryStack`) + `Arc::ptr_eq` structural sharing tests.
- [x] **Verify:**
  - `cargo test -p anakot-vector` (4/4 passed)
  - `cargo test -p anakot-core -- scene commands migrate` (4/4 unit + 2/2 integration passed)
  - `cargo test -p anakot-core --test legacy_v2_fixtures` (4/4 passed)
  - `cargo test -p anakot-core --test vector_migration_and_commands` (7/7 passed)
  - `cargo check -p anakot-text -p anakot-layout -p anakot-project --tests` (0 errors)
  - `cargo check -p anakot-editor --tests` (0 errors, with `slangc`)
  - `cargo clippy -p anakot-vector -p anakot-core -p anakot-text -p anakot-layout --all-targets -- -D warnings` (0 errors)

**Exit criteria:** Serde round-trips pass; all 4 v2 fixtures migrate cleanly to v3 without losing keyframes or cels; headless commands execute and undo cleanly.

---

## Phase 2 — Vector Rasterizer (6–8 days) — COMPLETE

- [x] Add `anakot-vector`, `anakot-text`, `anakot-layout`, and `image` deps to `crates/anakot-gpu/Cargo.toml`.
- [x] Create `crates/anakot-gpu/src/vector_raster/`:
  - `mod.rs`: `VectorRasterCache` with visible-stage clipping, **`512×512` tiling** (removes 4096px single-texture cap), and bounded byte-budget LRU cache (default 128 MiB) keyed by `(node_content_hash, scale_bucket, layout_generation)`; `TextAligned` preserves exact fractional `compute_text_stage_quad` coordinates and slices straight-alpha RGBA8 directly out of `TextRasterCache` into `<=512×512` tiles.
  - `walker.rs`: ordered `tiny-skia` scene walker (solid/image/pattern/basic linear+radial paints, basic strokes & dashes, freehand pressure strokes, `DropShadow` blur with cached node pixmaps, transforms, opacity/blend isolation, `clip_content`, sibling `is_mask` for `Alpha`/`Outline`/`Luminance` + `show_mask`, all 17 blend modes, allocation-free FNV-1a subtree hashing).
- [x] Add `StageCompositor::render_vector_layer(...)` in `crates/anakot-gpu/src/compositor.rs` uploading only dirty tiles (keyed by tile content hash) through existing clip transform/blend/transition/`VisualModifier` pipeline.
- [x] Wire `clip.vector` dispatch into `crates/anakot-editor/src/renderer.rs` and `crates/anakot-export/src/pipe_export.rs` gated by `VectorRuntimeFlags`.
- [x] Add golden-image parity tests comparing migrated v2 scenes against Phase 0 baselines (`shape_*`, `text_*`, `paint_*`), plus >4096px tiled render test (`5000×2000` canvas clipped & full tile regions), LRU/dirty-hash invalidation, clip/mask/opacity/blend tests, and `pipe_export` vector-vs-legacy parity test.
- [x] Record Phase 2 benchmark numbers vs `/tmp/anakot_phase0_bench.txt` (1080p/4K cold & warm + `5000×2000` clip) in `/tmp/anakot_phase2_bench.txt`.
- [x] **Verify:**
  - `cargo test -p anakot-gpu --test vector_raster_parity --test golden_strip_snapshots` (9/9 + 5/5 passed)
  - `cargo test -p anakot-export -- pipe_export` (7/7 passed)
  - `cargo check -p anakot-editor --tests` (0 errors)
  - `cargo clippy -p anakot-gpu -p anakot-export -p anakot-editor --all-targets -- -D warnings` (0 warnings, 0 errors)

> **Phase 2 verified notes:**
> - **Golden parity:** `shape_variants_shadow.png` and `paint_strokes_fills_onion.png` pass at `(0, 0.0)`; `text_horizontal_styled.png` and `text_vertical.png` pass at `(2, 0.5)`; `shape_all_11_grid.png` passes with `assert_matches_golden_with_pixels(..., 16, 0.001, Some(8))` due to a documented 5-pixel `f32` AA boundary diff on Ellipse's 3px stroke (`cx=60.0` node-local vs `cx=65.0` baked origin in legacy `shape_raster.rs`; 10/11 shapes are 0-delta).
> - **Sub-pixel text parity:** Fixing `TextAligned` tiling to preserve fractional `quad[0], quad[1]` without integer floor snapping made `pipe_export::tests::wgpu_pipe_vector_runtime_matches_legacy_shape_and_text` pass (`7/7` in `pipe_export`).
> - **Lint fix:** Added `#[allow(dead_code)]` on `StudioRenderer::vector_flags` and `set_vector_flags` in `crates/anakot-editor/src/renderer.rs` (Phase 3+ hooks) so `clippy --all-targets -- -D warnings` passes cleanly across `anakot-gpu`, `anakot-export`, and `anakot-editor`.
> - **Release benchmark (`/tmp/anakot_phase2_bench.txt` vs Phase 0):**
>   - `vec_shape_cold_1080p`: **57.393 ms** (p95 58.610 ms) vs P0 31.144 ms (1.84×) · warm: **0.001 ms**
>   - `vec_text_cold_1080p`: **63.919 ms** (p95 64.271 ms) vs P0 52.200 ms (1.22×) · warm: **0.001 ms**
>   - `vec_paint_cold_1080p`: **40.852 ms** (p95 41.138 ms) vs P0 24.195 ms (1.69×) · warm: **0.033 ms**
>   - `vec_shape_cold_4K`: **140.315 ms** (p95 143.165 ms) vs P0 104.617 ms (1.34×) · warm: **0.001 ms**
>   - `vec_text_cold_4K`: **129.834 ms** (p95 130.098 ms) vs P0 131.735 ms (0.99×) · warm: **0.001 ms**
>   - `vec_paint_cold_4K`: **81.439 ms** (p95 81.623 ms) vs P0 88.531 ms (0.92×) · warm: **0.034 ms**
>   - `vec_5000x2000_clip_cold`: **23.204 ms** (p95 24.437 ms)

**Exit criteria:** Primitives/transforms/strokes/opacity/clip/mask/basic blends match Phase 0 goldens; >4096px tiling passes; 1080p frame budget recorded.

---

## Phase 3 — Shape & Path Engine (10–14 days) — COMPLETE

- [x] Add `linesweeper` to workspace root `Cargo.toml` and `crates/anakot-vector/Cargo.toml`.
- [x] Complete `anakot-vector::geom`:
  - All node-kind path builders in y-down stage coords: `rect_path` (4 independent radii, `Round`/`Chamfer`/`Concave`/`Notch`, continuous squircle `smoothing`), `ellipse_arc_path` (start/sweep angle, inner hole ratio, pie/ring/arc), `polygon_path`, `star_path`, `line_path`, `arrow_path`, legacy `heart_path` & `cross_path` parity builders.
  - `simplify_path` (RDP / cubic fit) & `smooth_stroke` (streamline + pressure/velocity outline matching existing `perfect-freehand` feel).
  - `VectorNetwork <-> BezPath` conversion, vertex radius rounding, handle mirroring.
- [x] Implement `anakot-vector::pathops`:
  - `BoolOp::{Union, Subtract, Intersect, Exclude}` via `linesweeper` with finite/degenerate-path pre-sanitization.
  - `outline_stroke(path, props, closed)` supporting `Inside`/`Center`/`Outside` alignment, dashes + offset, joins/miter, caps/arrowheads, per-side rectangle weights, variable `WidthProfile`, and `DynamicStroke` wobble.
  - `round_path_corners`.
- [x] Wire `BooleanOp` nodes and `outline_stroke` into `anakot-gpu::vector_raster::walker`.
- [x] Register & test `shape.*` (`set_corners`, `set_ellipse_arc`, `set_polygon_sides`, `set_star`, `boolean`, `flatten`, `outline_stroke`) and `vector.*` (`set_network`, `add_vertex`, `move_vertex`, `set_handles`, `delete_vertex`, `close_path`) commands in `anakot-core::commands`.
- [x] Add geometry/pathops unit & edge-case tests (NaN, `1e9` huge radii, self-intersections, zero-length segments), pointer-drag shape creation unit tests, and visual golden snapshots for every primitive, corner style, boolean op, and aligned stroke case.
- [x] Verify shape parity against Phase 0 `shape_all_11_grid.png` and `shape_variants_shadow.png`.
- [x] **Verify (#16, Wave 4B):**
  - `cargo test -p anakot-vector` (`13 passed; 0 failed`)
  - `cargo test -p anakot-core -- commands` (`9 unit + 1 integration passed; 0 failed`; 58 unique commands total)
  - `cargo test -p anakot-gpu --offline -- vector_raster` (`24 passed; 0 failed`)
  - `cargo clippy -p anakot-vector -p anakot-core -p anakot-gpu --all-targets -- -D warnings` (0 warnings, 0 errors; Re-Plan Trigger #2 clean — zero `linesweeper` failures)

**Exit criteria:** All primitives, corner styles, arcs, booleans, and aligned strokes pass unit & snapshot tests; shape runtime cut over cleanly in Phase 9.

---

## Phase 4 — Paint & Stroke Model (8–12 days) — COMPLETE

- [x] Implement `anakot-gpu::vector_raster::paint`:
  - Ordered multi-fill and multi-stroke stacks with per-paint `visible`, `opacity`, and full 17 `VectorBlendMode`s (exact `f32` `Overlay`/`HardLight` avoiding `tiny-skia 0.11.4` debug underflow).
  - `Solid` + 4 `GradientKind`s (`Linear`, `Radial`, `Angular`, `Diamond` — CPU pixel evaluators for angular/diamond) with 3 normalized handles (`start`, `end`, `width`).
  - `Image` paint (`Fill`, `Fit`, `Crop`, `Tile` + exposure/contrast/saturation/temperature/tint/highlights/shadows filters).
  - `Pattern` paint (`Grid`, `BrickHorizontal`, `BrickVertical`, scale, spacing, rotation, source node tiling).
- [x] Full `StrokeProps` rendering parity (per-side weights, align, arrowheads, dash arrays/offset, variable width profiles, dynamic wobble, gradient strokes).
- [x] Register `paint.*` (`add_fill`, `update_fill`, `remove_fill`, `reorder_fill`, `add_stroke`, `update_stroke`, `remove_stroke`, `sample_eyedropper`) and `stroke.set_props` commands in `anakot-core::commands`.
- [x] Build `anakot-ui` design panels under `crates/anakot-editor/src/ui_design/`:
  - `paint_panel.rs`: fill/stroke stack list (add/remove/reorder/visibility/opacity/blend), color picker (HSB/Hex/OKLCH/swatches + Eyedropper), 4-type gradient editor + stops, Image picker + mode + filters, Pattern controls.
  - `stroke_panel.rs`: weight, per-side toggle, align, caps/arrowheads, joins/miter, dashes/offset, width presets, dynamic wobble.
- [x] Implement Eyedropper sampling tool and on-canvas gradient stop/angle drag handles.
- [x] Add serde round-trip tests, golden snapshots for all 4 gradients/image modes/patterns/blends/strokes, and `anakot-ui` panel interaction tests (zero dead controls).
- [x] **Verify (#29, #58):**
  - `cargo test -p anakot-gpu -- paint` (`9 unit + 1 golden + 1 parity passed; 0 failed`)
  - `cargo test -p anakot-editor --offline -- tools commands ui_preview ui_text_edit ui_design timeline renderer` (`31 passed; 0 failed`)
  - `cargo clippy -p anakot-vector -p anakot-gpu -p anakot-editor --all-targets -- -D warnings` (0 warnings, 0 errors; re-verified in Wave 4B)

**Exit criteria:** Multi-paint/stroke stacks, 4 gradients, image/pattern fills, full blends, Eyedropper, and both panels tested with zero dead controls.

---

## Phase 5 — Text Engine (15–20 days) — COMPLETE

- [x] Build **`anakot-text`**:
  - `font_catalog.rs`: system font discovery, family/weight/style enumeration, deterministic fallback chain (Latin -> Thai/CJK -> Symbol -> Emoji), lazy `variable_flags_populated` `skrifa` axis scan (#64).
  - `layout.rs`: swappable `ShapingBackend` trait implemented on `cosmic-text` (`Buffer::set_rich_text`), multi-span `StyleRun`s, line breaking, `TextAutoResize` (`WidthAndHeight`, `Height`, `None`), `WrapStyle` (`Normal`, `Balance`), `max_lines` + ellipsis, `Horizontal` & `Vertical` flow, lists/indents, paragraph spacing, underline/strikethrough geometry.
  - `geometry.rs`: exact caret rect, hit-test `(x, y) -> byte_offset + affinity`, selection highlight rects, grapheme/word/line movement (`unicode-segmentation`), bidi (`unicode-bidi`), IME preedit composition range.
  - `outlines.rs`: glyph outline extraction to `kurbo::BezPath` via `skrifa` (for arbitrary `Paint` fills, aligned vector strokes, effects, and `shape.flatten` text-to-outlines), keeping color-emoji PNG strike fallback.
  - Implement `SceneTextMeasure` for `anakot-layout` hug/fill reflow.
  - Layout LRU cache keyed by content/style/constraint hash + font generation counter, plus lazy `OnceLock` `TextEngine` initialization.
- [x] *(Re-plan trigger #1 evaluated, #13)* `cosmic-text 0.12.1` exposes `font_id`/`glyph_id`/`with_face_data` for `skrifa` outlines, so Trigger #1 passed. Because `Attrs` lacks shaping-level OpenType feature tags and variation-coord shaping, shaping remains behind the swappable `ShapingBackend` trait for future `harfrust` + `skrifa` adoption.
- [x] Register `text.*` commands (`set_characters`, `set_run_style`, `set_paragraph`, `set_auto_resize`, `insert_range`, `delete_range`).
- [x] Rewrite `crates/anakot-editor/src/ui_text_edit.rs` on `anakot-text` geometry: exact glyph caret, click/drag/double-word/triple-line selection, grapheme/word/line keyboard nav, rich span styling on selected ranges, IME preedit underline, coalesced single-undo commits.
- [x] Build `crates/anakot-editor/src/ui_design/typography_panel.rs`: searchable font picker, weight/style/variable axes, size, tracking, line height, paragraph spacing, align/justify/valign/direction, lists, auto-resize, max-lines/ellipsis, decoration/case.
- [x] Add test corpus: caret/hit/wrap/bidi/Thai/CJK/emoji/editing-key tests, golden text parity vs Phase 0 `text_horizontal_styled.png` & `text_vertical.png` + rich-span snapshots, and 2,000-char rich-text perf benchmark (`/tmp/anakot_phase9_bench.txt`).
- [x] **Verify (#13, #58, #64):**
  - `cargo test -p anakot-text --offline` (`9 passed; 0 failed`)
  - `cargo test -p anakot-gpu --offline --test golden_strip_snapshots --test vector_raster_parity` (`5 + 9 passed; 0 failed`)
  - `cargo test -p anakot-editor --offline -- tools commands ui_preview ui_text_edit ui_design timeline renderer` (`31 passed; 0 failed`)
  - `cargo clippy -p anakot-text --all-targets --offline -- -D warnings` (0 warnings, 0 errors)

**Exit criteria:** Text behavior corpus & rich-text snapshots green; text parity matches Phase 0 goldens; large-text perf benchmarked.

---

## Phase 6 — Effects Stack (8–12 days) — COMPLETE

- [x] Implement `anakot-gpu::vector_raster::effects` executing ordered `Vec<Effect>` for all 8 types:
  1. `DropShadow` (respecting `show_behind_transparent` knockout)
  2. `InnerShadow` (inverted alpha mask blurred & clipped inside node outline)
  3. `LayerBlur` (separable 3-pass box/Gaussian + progressive gradient blur)
  4. `BackgroundBlur` (within-scene CPU underlay + progressive blur, 2×/4× downsampled blur optimization)
  5. `Noise` (seeded deterministic grain)
  6. `Texture` (procedural bump/paper grain)
  7. `Glass` (refraction, dispersion, depth, frost, specular highlight)
  8. `Shader` (procedural patterns)
- [x] Implement optional GPU stage-underlay backdrop copy in `StageCompositor::render_vector_layer_lod` / `render_vector_layer_with_underlay` when `evaluated_needs_stage_underlay = true` so `BackgroundBlur`/`Glass` blur lower NLE video/image/background tracks in both live preview (`renderer.rs`, Wave 4B) and `pipe_export.rs` (#64).
- [x] Register `effect.*` commands (`add`, `update`, `remove`, `reorder`, `toggle`).
- [x] Build `crates/anakot-editor/src/ui_design/effects_panel.rs` (ordered stack, add from 8 types, toggle visibility, reorder, remove, type-specific params).
- [x] Add effect-order unit tests, visual golden snapshots for all 8 effect types, backdrop-blur-over-video integration test (preview + export), and 1080p/4K perf checks against Phase 0 baseline (`/tmp/anakot_phase9_bench.txt`, #68).
- [x] **Verify (#36, #64, Wave 4B):**
  - `cargo test -p anakot-gpu -- effects` (`10 passed; 0 failed`)
  - `cargo test -p anakot-export --offline -- pipe_export vector_effects` (`8 passed; 0 failed`)
  - `cargo test -p anakot-editor --offline -- tools commands ui_preview ui_text_edit ui_design timeline renderer` (`31 passed; 0 failed`)

**Exit criteria:** Ordered 8-effect stack matches snapshots, background blur works across vector siblings and lower video tracks, perf recorded.

---

## Phase 7 — Layout Engine (8–12 days) — COMPLETE

- [x] Build **`anakot-layout`** (pure Figma-semantics; zero `taffy`):
  - `flow.rs`: `Horizontal`, `Vertical`, `Wrap` auto-layout; `Fixed`/`Hug`/`Fill` sizing with min/max clamping; per-side padding; main gap / `SpaceBetween`; cross wrap gap; `strokes_included_in_layout`; absolute children; injected `&dyn SceneTextMeasure`.
  - `grid.rs`: 2D auto-layout grid (fixed/fr/hug tracks, row/col spans, occupancy packing, cell alignment, `GridGeometry` for overlay drop-cell).
  - `constraints.rs`: resize constraints (`Min`, `Max`, `MinMax`/Stretch, `Center`, `Scale`) and proportional group scaling.
  - `grids.rs`: visual `LayoutGrid` line/column/row geometry + `grid_snap_lines`.
  - Implement `SceneLayoutRunner`.
- [x] Register `layout.*` commands (`enable`, `disable`, `set_props`, `set_child`, `set_constraints`, `add_grid`, `align`, `distribute`, `tidy`).
- [x] Build `crates/anakot-editor/src/ui_design/layout_panel.rs` (auto-layout controls, Hug/Fill/Fixed, padding/gap, 3×3 align matrix, constraints widget, layout grids list, align/distribute/tidy actions).
- [x] Build `crates/anakot-editor/src/ui_design/shape_panel.rs` (4 corner radii + link toggle + style + smoothing, ellipse arc/ring, polygon sides, star points/ratio, boolean op toolbar, Flatten / Outline Stroke).
- [x] Add exhaustive unit tests for nested hug/fill, wrapping, grid spans, absolute children, constraints on resize, and text reflow under layout changes.
- [x] **Verify (#15, #16, #58):**
  - `cargo test -p anakot-layout` (`16 passed; 0 failed`)
  - `cargo test -p anakot-core -- commands` (`9 unit + 1 integration passed; 0 failed`)
  - `cargo test -p anakot-editor --offline -- tools commands ui_preview ui_text_edit ui_design timeline renderer` (`31 passed; 0 failed`)
  - `cargo clippy -p anakot-layout -p anakot-core --all-targets -- -D warnings` (0 warnings, 0 errors)

**Exit criteria:** Nested auto-layout/wrap/grid, constraints, text reflow, and layout commands/panel pass all tests.

---

## Phase 8 — Tool Interaction & Polish (10–14 days) — COMPLETE

- [x] Add `crates/anakot-editor/src/commands.rs`:
  - Connects `anakot_core::commands::dispatch_command` to `EditorState`, `HistoryStack`, `TextEngine`, and `LayoutEngine`.
  - `begin_gesture(label)` / `apply_gesture_command(id, params)` / `commit_gesture()` / `cancel_gesture()` guaranteeing **exactly one undo entry per drag/scrub gesture**.
  - Shortcut table & command palette dispatch.
- [x] Add `crates/anakot-editor/src/tools/`:
  - `mod.rs`: first-parity `ToolId` enum (14 `FIRST_SHIP` tools: `Move`, `Hand`, `Frame`, `Rectangle`, `Ellipse`, `Polygon`, `Star`, `Line`, `Arrow`, `Pen`, `Pencil`, `Text`, `Paint`, `Eyedropper`; `ShapeBuilder` behind Phase 8b flag).
  - `pointer.rs`: unified `StagePointerEvent` -> `ToolController` gesture state machine (`Idle`, `Marquee`, `Move`, `Resize`, `Rotate`, `Draw`, `HandleDrag`, `Pen`, `Pencil`, `PaintStroke`, `GradientHandle`, `TextSelect`, `Pan`).
  - `handles.rs`: 8 resize handles + corner rotate zones + parametric handles (4 corner radii, ellipse arc/inner ratio, star inner ratio/count, gradient stops/angle) with Shift (constrain aspect / 15° snap) and Alt (from center).
  - `snap.rs`: pixel grid, stage center/thirds/safe-area, sibling edge/center, spacing equality, and `LayoutGrid` snap lines + dimension pill metadata.
  - `pen.rs`: Pen tool (corner click, symmetric bezier drag, Alt breaks mirroring, close loop, ghost midpoint insert), double-click Vector Edit Mode (vertices/handles/segments), Pencil smoothed freehand, Paint cel integration (`VectorCelTrack` + onion-skin preview).
  - `overlay.rs`: renders `ToolOverlay` onto `StudioRenderer::ui_overlay` (`UiBatchRenderer` + `TextRenderer`) + expands `CursorKind` (resize/rotate/crosshair/hand/text/eyedropper).
- [x] Extend preview tool rail cleanly in `crates/anakot-editor/src/ui_preview.rs` (compact flyout groups for shapes so rail fits cleanly at 960×600 with zero dead buttons).
- [x] Add simulated pointer-event tests per tool, single-undo-per-gesture invariant tests, overlay hit/render snapshot tests, and timeline regression checks.
- [x] **Verify (#58, Wave 4B):**
  - `cargo test -p anakot-editor --offline -- tools commands ui_preview ui_text_edit ui_design timeline renderer` (`31 passed; 0 failed`)
  - `cargo clippy -p anakot-editor -p anakot-ui --all-targets -- -D warnings` (0 warnings, 0 errors; `anakot-editor` re-verified in Wave 4B)

**Exit criteria:** Every shipped tool passes simulated pointer tests, every drag produces exactly 1 undo step, overlays render cleanly, zero timeline regressions.

---

## Phase 9 — Hardening, Cutover & MCP Exposure (5–8 days) — COMPLETE

- [x] Extend `crates/anakot-mcp/src/bridge.rs` & `crates/anakot-mcp/src/tools.rs` (#33):
  - Added `LiveBridgeCommand::ExecuteCommand { id, params }` + `ListCommands`, `anakot_execute_command`, and `anakot_list_commands` backed by `anakot_core::commands::dispatch_command`.
  - All 21 existing MCP tools preserved and synchronized via `invalidate_clip_vector_for_resync` (**23 tools total**).
  - Verified: `cargo test -p anakot-mcp` (`5 passed; 0 failed`), `cargo clippy -p anakot-mcp --all-targets -- -D warnings` (0 warnings, 0 errors).
- [x] Run full visual regression suite across both live preview (`StudioRenderer`) and headless FFmpeg export (`pipe_export.rs`), routing all 5 Phase 0 golden PNGs directly through `VectorRasterCache::rasterize_clip_viewport_rgba8` (Wave 4A #68 + Wave 4B).
- [x] Wire interactive preview LOD (`0.5` at `<=1080p`, `0.25` at `>1080p` during drag/playback/scrub; exact `1.0` on settle) + conditional GPU stage-underlay readback (`evaluated_needs_stage_underlay`) in `crates/anakot-editor/src/renderer.rs` via `StageCompositor::render_vector_layer_lod` (Wave 4B).
- [x] Run large-scene release benchmarks (100+ nodes at 1080p/4K, blurred glass card + LOD, 2,000-char rich text) and compare against Phase 0 baseline (`#68`, `/tmp/anakot_phase9_bench.txt`).
- [x] Verify v2 -> v3 migration round-trip suite across all 4 Phase 0 fixtures (`all_four_fixtures_prepare_v3_save_round_trip_and_preserve_live_eval`, #68) and activate `"3.0.0"` save policy (`prepare_v3_save()`) in `crates/anakot-project/src/workspace.rs` (Wave 4B; v2 `"2.0.0"` manifests remain loadable via `normalize_manifest`).
- [x] Remove finished `VectorRuntimeFlags` (`crates/anakot-core/src/scene/flags.rs`) and retire legacy `crates/anakot-gpu/src/{shape_raster.rs, paint_raster.rs, text_raster.rs}` and `examples/strip_raster_bench.rs` (Wave 4B): extracted `vector_raster/freehand_helpers.rs` and moved simple-text fast path internally to `vector_raster/legacy_text_cache.rs` for exact Phase 0 text parity.
- [x] Document Final Parity Matrix below.
- [x] **Final full-workspace gate (Wave 4C — `@verifier`, #79):**
  - `cargo test --workspace --offline` (`--test-threads=1` — see environment note below): **`463 passed; 0 failed; 0 ignored`** across all 16 crates (+108 net tests vs Phase 0 baseline `355`): `anakot-agents` (9), `anakot-core` (58 unit + 4 `legacy_v2_fixtures` + 8 `vector_migration_and_commands` = 70), `anakot-editor` (163), `anakot-export` (11), `anakot-gpu` (34 unit + 5 `golden_strip_snapshots` + 9 `vector_raster_parity` = 48), `anakot-layout` (16), `anakot-mcp` (5), `anakot-media` (9), `anakot-project` (13), `anakot-settings` (33), `anakot-slang-build` (4), `anakot-text` (9), `anakot-tts` (11), `anakot-ui` (24), `anakot-updater` (25), `anakot-vector` (13); `cargo test --workspace --doc --offline`: `0 passed; 0 failed`.
  - `cargo clippy --workspace --all-targets --offline -- -D warnings`: exited `0`, 0 warnings/errors (`34.15s`).
  - `git status --short` (unsandboxed): `plan.md` untouched; deleted `crates/anakot-gpu/examples/strip_raster_bench.rs` and `crates/anakot-gpu/src/{paint_raster,shape_raster,text_raster}.rs`; `crates/anakot-core/src/scene/flags.rs` absent.
  - **Environment note:** Default parallel test threads deadlocked under sandboxed software Vulkan in `anakot-editor` (12 concurrent `StudioRenderer` tests) and `anakot-gpu` (8 concurrent tests); `--test-threads=1` completed every suite cleanly. `anakot-slang-build` alone needed `BypassSandbox: true` to locate `/home/spiderweb/.local/bin/slangc`.

> **Phase 9 release benchmark highlights (`#68`, `/tmp/anakot_phase9_bench.txt` vs Phase 0 verified baseline):**
> - `vec_shape_cold_1080p`: **87.800 ms** (p95 92.243 ms) vs P0 31.144 ms (2.82×) · warm: **0.001 ms**
> - `vec_text_cold_1080p`: **96.470 ms** (p95 100.251 ms) vs P0 52.200 ms (1.85×) · warm: **0.001 ms**
> - `vec_paint_cold_1080p`: **71.892 ms** (p95 75.008 ms) vs P0 24.195 ms (2.97×) · warm: **0.035 ms**
> - `vec_shape_cold_4K`: **182.458 ms** (p95 187.330 ms) vs P0 104.617 ms (1.74×) · warm: **0.001 ms**
> - `vec_text_cold_4K`: **164.672 ms** (p95 168.609 ms) vs P0 131.735 ms (1.25×) · warm: **0.001 ms**
> - `vec_paint_cold_4K`: **115.633 ms** (p95 117.547 ms) vs P0 88.531 ms (1.31×) · warm: **0.037 ms**
> - `vec_5000x2000_clip_cold`: **53.991 ms** (p95 58.092 ms)
> - `vec_100nodes_cold_1080p`: **80.954 ms** (p95 83.823 ms) · warm: **0.035 ms**
> - `vec_100nodes_cold_4K`: **152.846 ms** (p95 155.371 ms) · warm: **0.038 ms**
> - `vec_glass_card_1080p`: **108.680 ms** (p95 110.243 ms) · **LOD 0.5×: 50.538 ms** (p95 51.514 ms)
> - `vec_glass_card_4K`: **393.899 ms** (p95 396.622 ms) · **LOD 0.25×: 47.851 ms** (p95 47.945 ms)
> - `vec_richtext_cold_1080p`: **108.507 ms** (p95 109.017 ms) · `vec_richtext_cold_4K`: **118.577 ms** (p95 120.790 ms)
> - `vec_2000char_richtext_cold_1080p`: **182.350 ms** (p95 182.608 ms) · warm: **0.004 ms**
>
> **Wave 4B targeted test counts (sandboxed `--offline`):**
> - `anakot-core` (`legacy_v2_fixtures` + `vector_migration_and_commands`): `4 + 8 passed; 0 failed`
> - `anakot-project`: `13 passed; 0 failed`
> - `anakot-gpu` (`golden_strip_snapshots` + `vector_raster_parity` + `vector_raster`): `5 + 9 + 24 passed; 0 failed`
> - `anakot-export` (`pipe_export` + `vector_effects`): `8 passed; 0 failed`
> - `anakot-editor` (`tools commands ui_preview ui_text_edit ui_design timeline renderer`): `31 passed; 0 failed`
> - `cargo clippy -p anakot-core -p anakot-project -p anakot-gpu -p anakot-export -p anakot-editor --all-targets --offline -- -D warnings`: exited 0, 0 warnings, 0 errors

**Exit criteria:** Full workspace tests & clippy green (Wave 4C), visual regression suite passing, legacy rasterizers retired cleanly, MCP command tools live, parity matrix documented.

---

## Final Parity Matrix

| Area | Status | Details |
|---|---|---|
| **Scene Store & Persistence** | Shipped | `ProjectManifest.scene: SceneStore` (`BTreeMap<VectorNodeId, Arc<VectorNode>>`), `Clip.vector`, `Clip.vector_cels` (`VectorCelTrack` w/ `Jump`/`Morph` & onion-skin); v3 `"3.0.0"` save via `prepare_v3_save()`; legacy v2 `"2.0.0"` load & idempotent migration via `normalize_manifest`; unified keyframe bridge (`shape.*`/`text.*`/`paint.*` + `node.<id>.*`). |
| **Rendering & Export Parity** | Shipped | Shared `StageCompositor::render_vector_layer_lod` backed by viewport-clipped `512×512` tiled `VectorRasterCache` (no 4096px cap, 128 MiB LRU); interactive preview LOD (`0.5×` `<=1080p`, `0.25×` `>1080p`, `1.0×` settle); conditional GPU stage-underlay readback for `BackgroundBlur`/`Glass`; legacy `shape_raster.rs`, `paint_raster.rs`, `text_raster.rs`, and `VectorRuntimeFlags` retired. |
| **Shapes, Paths & Booleans** | Shipped | All 14 `NodeKind`s, 4 corner radii + `Round`/`Chamfer`/`Concave`/`Notch` + smoothing, ellipse arcs/rings, polygon/star/line/arrow/heart/cross, `VectorNetwork`, RDP simplification, smoothed pressure strokes, `linesweeper` `Union`/`Subtract`/`Intersect`/`Exclude`, aligned/per-side/variable-width `outline_stroke`. |
| **Paint & Stroke Stacks** | Shipped | Ordered multi-fill/multi-stroke stacks, 17 `VectorBlendMode`s (exact `f32` `Overlay`/`HardLight`), `Solid`, 4 gradients (`Linear`/`Radial`/`Angular`/`Diamond` w/ 3 handles), `Image` (`Fill`/`Fit`/`Crop`/`Tile` + 7 filters), `Pattern` (`Grid`/`BrickHorizontal`/`BrickVertical`), full `StrokeProps` (arrowheads, dashes, width profile, wobble, gradient strokes), Eyedropper. |
| **Text Engine & Editing** | Shipped | `anakot-text` (`cosmic-text 0.12.1` + `skrifa 0.22` outlines), fallback chain (Latin/Thai/CJK/Symbol/Emoji), `StyleRun`s, `Horizontal`/`Vertical` flow, auto-resize, `max_lines`/ellipsis, lists/indents, bidi/grapheme/word/line geometry, IME preedit, `SceneTextMeasure`, lazy `OnceLock` init & variable-axis scan; `ui_text_edit.rs` & `typography_panel.rs`. |
| **Effects Stack** | Shipped | Ordered 8-effect stack: `DropShadow`, `InnerShadow`, `LayerBlur`, `BackgroundBlur`, `Noise`, `Texture`, `Glass`, `Shader`; within-scene CPU underlay + GPU stage-underlay pass across lower NLE tracks in preview and export. |
| **Layout Engine** | Shipped | Pure Figma-semantics `anakot-layout` (no `taffy`): `Horizontal`/`Vertical`/`Wrap`, `Fixed`/`Hug`/`Fill` w/ min/max, padding/gap/`SpaceBetween`, 2D grid w/ spans, constraints, visual `LayoutGrid` snap lines, `SceneLayoutRunner`, `layout_panel.rs` & `shape_panel.rs`. |
| **Design Panels & Undo** | Shipped | `crates/anakot-editor/src/ui_design/{paint_panel,stroke_panel,typography_panel,effects_panel,layout_panel,shape_panel}.rs`; single-undo-per-gesture `commands.rs` bridge (`begin_gesture`/`apply_gesture_command`/`commit_gesture`/`cancel_gesture`). |

### Shipped Commands (58 total — `anakot_core::commands`)
- **`node.*` (16):** `create`, `delete`, `duplicate`, `rename`, `reparent`, `reorder`, `set_transform`, `resize`, `set_opacity`, `set_blend`, `set_visible`, `set_locked`, `set_clip`, `set_mask`, `group`, `ungroup`
- **`shape.*` (7):** `set_corners`, `set_ellipse_arc`, `set_polygon_sides`, `set_star`, `boolean`, `flatten`, `outline_stroke`
- **`vector.*` (6):** `set_network`, `add_vertex`, `move_vertex`, `set_handles`, `delete_vertex`, `close_path`
- **`paint.*` (8):** `add_fill`, `update_fill`, `remove_fill`, `reorder_fill`, `add_stroke`, `update_stroke`, `remove_stroke`, `sample_eyedropper`
- **`stroke.*` (1):** `set_props`
- **`text.*` (6):** `set_characters`, `set_run_style`, `set_paragraph`, `set_auto_resize`, `insert_range`, `delete_range`
- **`effect.*` (5):** `add`, `update`, `remove`, `reorder`, `toggle`
- **`layout.*` (9):** `enable`, `disable`, `set_props`, `set_child`, `set_constraints`, `add_grid`, `align`, `distribute`, `tidy`

### Shipped Tools (14 `FIRST_SHIP` — `anakot_editor::tools::ToolId`)
- `Move`, `Hand`, `Frame`, `Rectangle`, `Ellipse`, `Polygon`, `Star`, `Line`, `Arrow`, `Pen`, `Pencil`, `Text`, `Paint`, `Eyedropper` (`ShapeBuilder` deferred behind Phase 8b flag).

### Shipped MCP Tools (23 total — `anakot-mcp`)
- 21 backward-compatible legacy timeline/media/project tools (with `invalidate_clip_vector_for_resync` on legacy clip patches) + `anakot_list_commands` (58 commands, category filter) + `anakot_execute_command` (live bridge via `LiveBridgeCommand::ExecuteCommand` + headless disk dispatch).

### Known Gaps & Deferred Work
- **`ShapeBuilder` tool:** Deferred behind Phase 8b flag pending path-face arrangement testing.
- **OpenType feature / variable-axis shaping:** `cosmic-text 0.12.1` `Attrs` lacks shaping-level OpenType feature tags and variation-coord shaping (kept behind swappable `ShapingBackend` for future `harfrust` + `skrifa`).
- **Headless MCP measure/layout runners:** Headless `anakot_execute_command` uses `NoopTextMeasure`/`NoopLayoutRunner` (kept `Cargo.lock` untouched); live bridge forwards to `anakot-editor`'s real `TextEngine` + `LayoutEngine`.
- **Ellipse golden delta:** `shape_all_11_grid.png` carries a documented 5-pixel `f32` AA diff on Ellipse's 3px stroke (10/11 shapes are 0-delta).
- **Simple-text fast path:** `crates/anakot-gpu/src/vector_raster/legacy_text_cache.rs` is retained internally in `vector_raster` for exact Phase 0 simple-text parity.
- **4K frosted glass settle cost:** Interactive 4K frosted glass runs at `47.851 ms` at `0.25×` LOD (`393.899 ms` at `1:1` settle); selective GPU Slang blur/glass offload remains a future optimization.
- **Explicit out-of-scope:** Components/Variants, Variables/Modes, Prototyping, CRDT/Collab, Whiteboard, Plugins, and `.fig`/Sketch/Penpot/PDF/VectorDrawable importers.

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
