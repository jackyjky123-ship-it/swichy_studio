//! Viewport-clipped, `512×512` tiled vector scene rasterizer backed by `tiny-skia`
//! with a bounded byte-budget LRU cache (no 4096px single-texture cap).

pub mod effects;
pub mod freehand_helpers;
pub(crate) mod legacy_text_cache;
pub mod paint;
pub mod walker;

pub use anakot_vector;

use crate::vector_raster::freehand_helpers::PaintOnionSkinFlags;
use crate::vector_raster::legacy_text_cache::TextRasterCache;
use anakot_core::{
    Clip, EvaluatedVectorClip, NodeKind, SceneStore, TextHorizontalAlign, TextVerticalAlign,
    VectorNode,
};
use anakot_layout::LayoutEngine;
use anakot_text::TextEngine;
use anakot_vector::{EffectKind, StrokeProps};
use image::GenericImageView;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tiny_skia::{Pixmap, PremultipliedColorU8};

/// World-aligned tile edge length in pixels (removes the legacy 4096px cap).
pub const VECTOR_TILE_SIZE: u32 = 512;
/// Default bounded CPU LRU cache budget across node pixmaps and tiles (128 MiB).
pub const DEFAULT_VECTOR_CACHE_BUDGET_BYTES: usize = 128 * 1024 * 1024;

/// Axis-aligned rectangle in stage pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewportRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl ViewportRect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn from_size(width: f64, height: f64) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 > x0 && y1 > y0 {
            Some(Self::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }
}

/// How a clip's root vector node anchors onto stage pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorStagePlacement {
    /// Root `(0, 0)` maps to stage `(0, 0)` (Paint clips, native full-stage vector Frames).
    TopLeft,
    /// Root nominal box is centered on the stage (migrated legacy Shape clips).
    StageCentered,
    /// Anchored by legacy text alignment rules (migrated legacy Text / text-box clips).
    TextAligned {
        align: TextHorizontalAlign,
        valign: TextVerticalAlign,
    },
}

impl VectorStagePlacement {
    /// Infer placement semantics from clip metadata created by `migrate.rs`.
    pub fn infer_for_clip(clip: &Clip, scene: &SceneStore) -> Self {
        let Some(root_id) = clip.vector else {
            return Self::TopLeft;
        };
        let Some(root) = scene.get(root_id) else {
            return Self::TopLeft;
        };
        match root.metadata.get("legacyClipType").map(String::as_str) {
            Some("shape") => Self::StageCentered,
            Some("text") => {
                if let NodeKind::Text { data } = &root.kind {
                    Self::TextAligned {
                        align: data.paragraph.align,
                        valign: data.paragraph.valign,
                    }
                } else {
                    Self::StageCentered
                }
            }
            Some("text_box") => {
                if let Some(child) = root.children.first().and_then(|id| scene.get(*id)) {
                    if let NodeKind::Text { data } = &child.kind {
                        return Self::TextAligned {
                            align: data.paragraph.align,
                            valign: data.paragraph.valign,
                        };
                    }
                }
                Self::StageCentered
            }
            _ => Self::TopLeft,
        }
    }
}

/// Cache key for standalone premultiplied node pixmaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeCacheKey {
    pub node_content_hash: u64,
    pub scale_bucket: u16,
    pub layout_generation: u64,
}

/// Cache key for world-aligned `512×512` straight-alpha RGBA8 raster tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileCacheKey {
    pub clip_content_hash: u64,
    pub tile_x: i32,
    pub tile_y: i32,
    pub tile_w: u32,
    pub tile_h: u32,
    pub scale_bucket: u16,
    pub layout_generation: u64,
    pub onion_bits: u8,
}

/// Single straight-alpha RGBA8 tile produced by [`VectorRasterCache::render_evaluated_clip`].
#[derive(Debug, Clone)]
pub struct RasterizedTile {
    pub tile_x: i32,
    pub tile_y: i32,
    pub stage_x: f64,
    pub stage_y: f64,
    /// Extent covered in full project stage coordinates (`== width`/`height` at `render_scale = 1.0`).
    pub stage_width: f64,
    pub stage_height: f64,
    /// Effective raster scale used to produce `rgba` (`0.125..=4.0`).
    pub render_scale: f64,
    pub width: u32,
    pub height: u32,
    /// Deterministic hash over pixel contents (used by `StageCompositor` for dirty-only uploads).
    pub content_hash: u64,
    pub rgba: Arc<Vec<u8>>,
}

/// Output of planning and rasterizing the visible tiles of a vector clip.
#[derive(Debug, Clone, Default)]
pub struct VectorRenderPlan {
    pub stage_bounds: ViewportRect,
    pub tiles: Vec<RasterizedTile>,
}

struct CachedNodePixmap {
    pixmap: Arc<Pixmap>,
    origin_offset: [f32; 2],
    byte_size: usize,
    last_used: u64,
}

struct CachedTileEntry {
    tile: RasterizedTile,
    byte_size: usize,
    last_used: u64,
}

struct CachedImageEntry {
    pixmap: Arc<Pixmap>,
}

/// Quantize a render scale factor into a stable cache bucket.
pub fn quantize_scale_bucket(scale: f64) -> u16 {
    let s = if scale.is_finite() {
        scale.clamp(0.05, 16.0)
    } else {
        1.0
    };
    (s * 64.0).round() as u16
}

/// Bounded LRU CPU cache of per-node premultiplied pixmaps, decoded images,
/// text glyph caches, and world-aligned `512×512` straight-alpha RGBA8 tiles.
pub struct VectorRasterCache {
    node_entries: HashMap<NodeCacheKey, CachedNodePixmap>,
    tile_entries: HashMap<TileCacheKey, CachedTileEntry>,
    image_entries: HashMap<PathBuf, Option<CachedImageEntry>>,
    pub(crate) text_cache: TextRasterCache,
    text_engine: OnceLock<TextEngine>,
    layout_engine: LayoutEngine,
    budget_bytes: usize,
    current_bytes: usize,
    tick: u64,
    hits: u64,
    misses: u64,
}

impl Default for VectorRasterCache {
    fn default() -> Self {
        Self::new()
    }
}

impl VectorRasterCache {
    pub fn new() -> Self {
        Self::with_budget(DEFAULT_VECTOR_CACHE_BUDGET_BYTES)
    }

    pub fn with_budget(budget_bytes: usize) -> Self {
        Self {
            node_entries: HashMap::new(),
            tile_entries: HashMap::new(),
            image_entries: HashMap::new(),
            text_cache: TextRasterCache::new(),
            text_engine: OnceLock::new(),
            layout_engine: LayoutEngine::new(),
            budget_bytes: budget_bytes.max(1024),
            current_bytes: 0,
            tick: 0,
            hits: 0,
            misses: 0,
        }
    }

    pub fn clear(&mut self) {
        self.node_entries.clear();
        self.tile_entries.clear();
        self.image_entries.clear();
        self.text_cache.clear();
        self.current_bytes = 0;
        self.hits = 0;
        self.misses = 0;
    }

    pub fn clear_images(&mut self) {
        self.image_entries.clear();
    }

    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    pub fn cached_bytes(&self) -> usize {
        self.current_bytes
    }

    pub fn cached_node_count(&self) -> usize {
        self.node_entries.len()
    }

    pub fn cached_tile_count(&self) -> usize {
        self.tile_entries.len()
    }

    pub fn cache_hits(&self) -> u64 {
        self.hits
    }

    pub fn cache_misses(&self) -> u64 {
        self.misses
    }

    /// Expose the shared `anakot-text` engine (lazily initialized on first rich-text use).
    pub fn text_engine(&self) -> &TextEngine {
        self.text_engine.get_or_init(TextEngine::new)
    }

    /// True once the lazy `anakot-text` engine has been initialized.
    pub fn is_text_engine_initialized(&self) -> bool {
        self.text_engine.get().is_some()
    }

    /// Expose the shared `anakot-layout` engine stub wired for Phase 7 solving.
    pub fn layout_engine(&self) -> &LayoutEngine {
        &self.layout_engine
    }

    /// System font families discovered by the embedded text cache.
    pub fn available_font_families(&self) -> &[String] {
        self.text_cache.available_font_families()
    }

    pub(crate) fn get_node_pixmap(&mut self, key: &NodeCacheKey) -> Option<(Arc<Pixmap>, [f32; 2])> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        if let Some(entry) = self.node_entries.get_mut(key) {
            entry.last_used = tick;
            self.hits += 1;
            return Some((Arc::clone(&entry.pixmap), entry.origin_offset));
        }
        None
    }

    pub(crate) fn insert_node_pixmap(
        &mut self,
        key: NodeCacheKey,
        pixmap: Arc<Pixmap>,
        origin_offset: [f32; 2],
    ) {
        let byte_size = pixmap.data().len();
        if byte_size > self.budget_bytes {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        if let Some(prev) = self.node_entries.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(prev.byte_size);
        }
        self.node_entries.insert(
            key,
            CachedNodePixmap {
                pixmap,
                origin_offset,
                byte_size,
                last_used: self.tick,
            },
        );
        self.current_bytes = self.current_bytes.saturating_add(byte_size);
        self.evict_to_budget();
    }

    pub(crate) fn load_image_pixmap(
        &mut self,
        asset_path: &str,
        project_root: Option<&Path>,
    ) -> Option<Arc<Pixmap>> {
        let trimmed = asset_path.trim();
        if trimmed.is_empty() {
            return None;
        }
        let path = resolve_asset_path(trimmed, project_root);
        if let Some(cached) = self.image_entries.get(&path) {
            return cached.as_ref().map(|e| Arc::clone(&e.pixmap));
        }
        let decoded = decode_image_to_pixmap(&path).map(|pixmap| CachedImageEntry {
            pixmap: Arc::new(pixmap),
        });
        let ret = decoded.as_ref().map(|e| Arc::clone(&e.pixmap));
        self.image_entries.insert(path, decoded);
        ret
    }

    fn evict_to_budget(&mut self) {
        while self.current_bytes > self.budget_bytes {
            let oldest_tile = self
                .tile_entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(&k, e)| (k, e.last_used));
            let oldest_node = self
                .node_entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(&k, e)| (k, e.last_used));

            match (oldest_tile, oldest_node) {
                (Some((tk, tt)), Some((nk, nt))) => {
                    if tt <= nt {
                        if let Some(removed) = self.tile_entries.remove(&tk) {
                            self.current_bytes =
                                self.current_bytes.saturating_sub(removed.byte_size);
                        }
                    } else if let Some(removed) = self.node_entries.remove(&nk) {
                        self.current_bytes = self.current_bytes.saturating_sub(removed.byte_size);
                    }
                }
                (Some((tk, _)), None) => {
                    if let Some(removed) = self.tile_entries.remove(&tk) {
                        self.current_bytes = self.current_bytes.saturating_sub(removed.byte_size);
                    }
                }
                (None, Some((nk, _))) => {
                    if let Some(removed) = self.node_entries.remove(&nk) {
                        self.current_bytes = self.current_bytes.saturating_sub(removed.byte_size);
                    }
                }
                (None, None) => break,
            }
        }
    }

    /// Plan and rasterize only the `512×512` tiles intersecting `visible_viewport`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_evaluated_clip(
        &mut self,
        clip: &Clip,
        scene: &SceneStore,
        evaluated: &EvaluatedVectorClip,
        stage_width: u32,
        stage_height: u32,
        visible_viewport: ViewportRect,
        placement: VectorStagePlacement,
        scale: f64,
        onion: PaintOnionSkinFlags,
        project_root: Option<&Path>,
    ) -> VectorRenderPlan {
        self.render_evaluated_clip_with_underlay(
            clip,
            scene,
            evaluated,
            stage_width,
            stage_height,
            visible_viewport,
            placement,
            scale,
            onion,
            project_root,
            None,
        )
    }

    /// Plan and rasterize visible `512×512` tiles with an optional straight-alpha
    /// stage underlay `(rgba8, width, height, clip_offset_xy)` sampled by
    /// `BackgroundBlur` and `Glass` effects.
    #[allow(clippy::too_many_arguments)]
    pub fn render_evaluated_clip_with_underlay(
        &mut self,
        clip: &Clip,
        scene: &SceneStore,
        evaluated: &EvaluatedVectorClip,
        stage_width: u32,
        stage_height: u32,
        visible_viewport: ViewportRect,
        placement: VectorStagePlacement,
        scale: f64,
        onion: PaintOnionSkinFlags,
        project_root: Option<&Path>,
        stage_underlay: Option<(&[u8], u32, u32, [f64; 2])>,
    ) -> VectorRenderPlan {
        let Some(root) = evaluated.node(scene, evaluated.root_id) else {
            return VectorRenderPlan::default();
        };

        let sw = stage_width.max(1) as f64;
        let sh = stage_height.max(1) as f64;
        let safe_scale = if scale.is_finite() {
            scale.clamp(0.125, 4.0)
        } else {
            1.0
        };
        let is_paint = clip.vector_cels.is_some() && evaluated.active_cel_id.is_some();
        let has_underlay = stage_underlay.is_some();

        // Legacy simple Text / boxed-Text clip path: preserve exact fractional GPU quad
        // coordinates from `compute_text_stage_quad` (no integer floor snapping) and
        // slice straight-alpha RGBA8 directly out of `TextRasterCache` into <=512px tiles.
        // Rich-span, gradient/image/pattern, decorated, outlined, or effected Text nodes
        // bypass this fast path and render via `anakot-text` + `skrifa` + `paint` + `effects`.
        if !is_paint
            && !has_underlay
            && (safe_scale - 1.0).abs() < 1e-3
            && matches!(placement, VectorStagePlacement::TextAligned { .. })
            && walker::is_simple_legacy_text_clip(scene, evaluated)
        {
            let Some(resolved) = walker::build_resolved_text_from_node(scene, evaluated) else {
                return VectorRenderPlan::default();
            };
            let scale_bucket = quantize_scale_bucket(scale);
            let layout_generation = scene.dirty().generation();
            let clip_hash = mix_clip_cache_hash(
                walker::compute_subtree_hash(scene, evaluated),
                stage_width,
                stage_height,
                placement,
                root,
                clip,
            );
            let mut inserted_any = false;
            let plan = {
                let Some(rast) = self
                    .text_cache
                    .get_or_rasterize(&resolved, stage_width, stage_height)
                else {
                    return VectorRenderPlan::default();
                };
                let quad = legacy_text_cache::compute_text_stage_quad(
                    &resolved,
                    rast,
                    stage_width.max(2) as f32,
                    stage_height.max(2) as f32,
                    [0.0, 0.0],
                );
                let stage_bounds = ViewportRect::new(
                    quad[0] as f64,
                    quad[1] as f64,
                    rast.width as f64,
                    rast.height as f64,
                );
                let Some(clipped) = stage_bounds.intersect(&visible_viewport) else {
                    return VectorRenderPlan {
                        stage_bounds,
                        tiles: Vec::new(),
                    };
                };
                let bx0 = (clipped.x - quad[0] as f64)
                    .floor()
                    .clamp(0.0, rast.width as f64) as u32;
                let by0 = (clipped.y - quad[1] as f64)
                    .floor()
                    .clamp(0.0, rast.height as f64) as u32;
                let bx1 = (clipped.right() - quad[0] as f64)
                    .ceil()
                    .clamp(0.0, rast.width as f64) as u32;
                let by1 = (clipped.bottom() - quad[1] as f64)
                    .ceil()
                    .clamp(0.0, rast.height as f64) as u32;
                if bx1 <= bx0 || by1 <= by0 {
                    return VectorRenderPlan {
                        stage_bounds,
                        tiles: Vec::new(),
                    };
                }

                let tile_sz = VECTOR_TILE_SIZE;
                let tx_start = bx0 / tile_sz;
                let tx_end = (bx1 - 1) / tile_sz;
                let ty_start = by0 / tile_sz;
                let ty_end = (by1 - 1) / tile_sz;
                let stride = rast.width as usize * 4;
                let mut tiles = Vec::new();
                for ty in ty_start..=ty_end {
                    for tx in tx_start..=tx_end {
                        let gx0 = tx * tile_sz;
                        let gy0 = ty * tile_sz;
                        let lx0 = bx0.max(gx0);
                        let ly0 = by0.max(gy0);
                        let lx1 = bx1.min(gx0 + tile_sz);
                        let ly1 = by1.min(gy0 + tile_sz);
                        let tw = lx1 - lx0;
                        let th = ly1 - ly0;
                        if tw == 0 || th == 0 {
                            continue;
                        }

                        let key = TileCacheKey {
                            clip_content_hash: clip_hash,
                            tile_x: tx as i32,
                            tile_y: ty as i32,
                            tile_w: tw,
                            tile_h: th,
                            scale_bucket,
                            layout_generation,
                            onion_bits: 0,
                        };
                        self.tick = self.tick.wrapping_add(1);
                        let tick = self.tick;
                        if let Some(entry) = self.tile_entries.get_mut(&key) {
                            entry.last_used = tick;
                            self.hits += 1;
                            tiles.push(entry.tile.clone());
                            continue;
                        }
                        self.misses += 1;

                        let row_bytes = tw as usize * 4;
                        let mut rgba = vec![0u8; row_bytes * th as usize];
                        for row in 0..th as usize {
                            let src_off = (ly0 as usize + row) * stride + lx0 as usize * 4;
                            let dst_off = row * row_bytes;
                            rgba[dst_off..dst_off + row_bytes]
                                .copy_from_slice(&rast.rgba[src_off..src_off + row_bytes]);
                        }
                        let content_hash =
                            hash_tile_bytes(clip_hash, lx0 as i64, ly0 as i64, tw, th, &rgba);
                        let byte_size = rgba.len();
                        let tile = RasterizedTile {
                            tile_x: tx as i32,
                            tile_y: ty as i32,
                            stage_x: quad[0] as f64 + lx0 as f64,
                            stage_y: quad[1] as f64 + ly0 as f64,
                            stage_width: tw as f64,
                            stage_height: th as f64,
                            render_scale: 1.0,
                            width: tw,
                            height: th,
                            content_hash,
                            rgba: Arc::new(rgba),
                        };

                        if byte_size <= self.budget_bytes {
                            self.tile_entries.insert(
                                key,
                                CachedTileEntry {
                                    tile: tile.clone(),
                                    byte_size,
                                    last_used: tick,
                                },
                            );
                            self.current_bytes = self.current_bytes.saturating_add(byte_size);
                            inserted_any = true;
                        }
                        tiles.push(tile);
                    }
                }
                VectorRenderPlan {
                    stage_bounds,
                    tiles,
                }
            };
            if inserted_any {
                self.evict_to_budget();
            }
            return plan;
        }

        // Compute clip nominal + decoration bounds in stage coordinates.
        let stage_bounds = if is_paint {
            ViewportRect::from_size(sw, sh)
        } else {
            compute_root_stage_bounds(&self.text_engine, root, scene, evaluated, sw, sh, placement)
        };

        let Some(clipped) = stage_bounds.intersect(&visible_viewport) else {
            return VectorRenderPlan {
                stage_bounds,
                tiles: Vec::new(),
            };
        };

        let min_x = clipped.x.floor() as i64;
        let min_y = clipped.y.floor() as i64;
        let max_x = clipped.right().ceil() as i64;
        let max_y = clipped.bottom().ceil() as i64;
        if max_x <= min_x || max_y <= min_y {
            return VectorRenderPlan {
                stage_bounds,
                tiles: Vec::new(),
            };
        }

        let tile_sz = VECTOR_TILE_SIZE as i64;
        let tx_start = min_x.div_euclid(tile_sz);
        let tx_end = (max_x - 1).div_euclid(tile_sz);
        let ty_start = min_y.div_euclid(tile_sz);
        let ty_end = (max_y - 1).div_euclid(tile_sz);

        let scale_bucket = quantize_scale_bucket(safe_scale);
        let layout_generation = scene.dirty().generation();
        let onion_bits = if is_paint { onion.to_bits() } else { 0 };
        let clip_hash = mix_clip_cache_hash(
            walker::compute_subtree_hash(scene, evaluated),
            stage_width,
            stage_height,
            placement,
            root,
            clip,
        );

        let mut tiles = Vec::new();
        for ty in ty_start..=ty_end {
            for tx in tx_start..=tx_end {
                let grid_x0 = tx * tile_sz;
                let grid_y0 = ty * tile_sz;
                let rx0 = min_x.max(grid_x0);
                let ry0 = min_y.max(grid_y0);
                let rx1 = max_x.min(grid_x0 + tile_sz);
                let ry1 = max_y.min(grid_y0 + tile_sz);
                let tw_stage = (rx1 - rx0) as f64;
                let th_stage = (ry1 - ry0) as f64;
                if tw_stage <= 0.0 || th_stage <= 0.0 {
                    continue;
                }
                let tw = (tw_stage * safe_scale).ceil().max(1.0) as u32;
                let th = (th_stage * safe_scale).ceil().max(1.0) as u32;

                let key = TileCacheKey {
                    clip_content_hash: clip_hash,
                    tile_x: tx as i32,
                    tile_y: ty as i32,
                    tile_w: tw,
                    tile_h: th,
                    scale_bucket,
                    layout_generation,
                    onion_bits,
                };

                self.tick = self.tick.wrapping_add(1);
                let tick = self.tick;
                if !has_underlay {
                    if let Some(entry) = self.tile_entries.get_mut(&key) {
                        entry.last_used = tick;
                        self.hits += 1;
                        tiles.push(entry.tile.clone());
                        continue;
                    }
                }
                self.misses += 1;

                let tile_stage_x = rx0 as f64;
                let tile_stage_y = ry0 as f64;
                let Some(mut pixmap) = Pixmap::new(tw, th) else {
                    continue;
                };

                let tile_underlay = stage_underlay.and_then(|(buf, uw, uh, off)| {
                    if (safe_scale - 1.0).abs() < 1e-3 {
                        straight_rgba_slice_to_pixmap(
                            buf,
                            uw,
                            uh,
                            (tile_stage_x + off[0]).round() as i64,
                            (tile_stage_y + off[1]).round() as i64,
                            tw,
                            th,
                        )
                    } else {
                        straight_rgba_slice_to_pixmap_scaled(
                            buf,
                            uw,
                            uh,
                            tile_stage_x + off[0],
                            tile_stage_y + off[1],
                            tw_stage,
                            th_stage,
                            tw,
                            th,
                        )
                    }
                });

                walker::render_clip_into_tile(
                    self,
                    clip,
                    scene,
                    evaluated,
                    &mut pixmap,
                    stage_width,
                    stage_height,
                    tile_stage_x,
                    tile_stage_y,
                    placement,
                    safe_scale,
                    scale_bucket,
                    layout_generation,
                    onion,
                    project_root,
                    tile_underlay.as_ref(),
                );

                let rgba = unpremultiply_pixmap(&pixmap);
                let content_hash = hash_tile_bytes(clip_hash, rx0, ry0, tw, th, &rgba);
                let byte_size = rgba.len();
                let tile = RasterizedTile {
                    tile_x: tx as i32,
                    tile_y: ty as i32,
                    stage_x: tile_stage_x,
                    stage_y: tile_stage_y,
                    stage_width: tw_stage,
                    stage_height: th_stage,
                    render_scale: safe_scale,
                    width: tw,
                    height: th,
                    content_hash,
                    rgba: Arc::new(rgba),
                };

                if !has_underlay && byte_size <= self.budget_bytes {
                    self.tile_entries.insert(
                        key,
                        CachedTileEntry {
                            tile: tile.clone(),
                            byte_size,
                            last_used: tick,
                        },
                    );
                    self.current_bytes = self.current_bytes.saturating_add(byte_size);
                    self.evict_to_budget();
                }

                tiles.push(tile);
            }
        }

        VectorRenderPlan {
            stage_bounds,
            tiles,
        }
    }

    /// Convenience helper rendering the clipped visible region of a vector clip
    /// directly into a straight-alpha RGBA8 buffer sized `(viewport.width, viewport.height)`.
    #[allow(clippy::too_many_arguments)]
    pub fn rasterize_clip_viewport_rgba8(
        &mut self,
        clip: &Clip,
        scene: &SceneStore,
        evaluated: &EvaluatedVectorClip,
        stage_width: u32,
        stage_height: u32,
        visible_viewport: ViewportRect,
        placement: VectorStagePlacement,
        onion: PaintOnionSkinFlags,
        project_root: Option<&Path>,
    ) -> (u32, u32, Vec<u8>) {
        let out_w = visible_viewport.width.ceil().max(1.0) as u32;
        let out_h = visible_viewport.height.ceil().max(1.0) as u32;
        let mut out = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
        let plan = self.render_evaluated_clip(
            clip,
            scene,
            evaluated,
            stage_width,
            stage_height,
            visible_viewport,
            placement,
            1.0,
            onion,
            project_root,
        );
        let vx0 = visible_viewport.x.floor() as i64;
        let vy0 = visible_viewport.y.floor() as i64;
        for tile in &plan.tiles {
            let dx0 = tile.stage_x.round() as i64 - vx0;
            let dy0 = tile.stage_y.round() as i64 - vy0;
            for sy in 0..tile.height {
                let dy = dy0 + sy as i64;
                if dy < 0 || dy >= out_h as i64 {
                    continue;
                }
                for sx in 0..tile.width {
                    let dx = dx0 + sx as i64;
                    if dx < 0 || dx >= out_w as i64 {
                        continue;
                    }
                    let si = ((sy * tile.width + sx) * 4) as usize;
                    let di = ((dy as u32 * out_w + dx as u32) * 4) as usize;
                    out[di..di + 4].copy_from_slice(&tile.rgba[si..si + 4]);
                }
            }
        }
        (out_w, out_h, out)
    }
}

/// Compute symmetric/asymmetric decoration outset `[left, top, right, bottom]`
/// for a node's stroke and drop shadows.
pub fn node_decoration_outset(node: &VectorNode) -> [f64; 4] {
    let mut left = 2.0_f64;
    let mut top = 2.0_f64;
    let mut right = 2.0_f64;
    let mut bottom = 2.0_f64;

    if !node.strokes.is_empty() && node.stroke.weight > 0.0 {
        let half_sw = stroke_outset_margin(&node.stroke);
        left = left.max(half_sw);
        top = top.max(half_sw);
        right = right.max(half_sw);
        bottom = bottom.max(half_sw);
    }

    for eff in &node.effects {
        if !eff.visible {
            continue;
        }
        match eff.kind {
            EffectKind::DropShadow {
                offset_x,
                offset_y,
                blur,
                spread,
                ..
            } => {
                let sw_pad = if !node.strokes.is_empty() && node.stroke.weight > 0.0 {
                    node.stroke.weight * 0.5 + spread.max(0.0)
                } else {
                    spread.max(0.0)
                };
                // Match shape_raster.rs symmetric shadow outset formula for crisp blur tails.
                let blur_pad = (blur * 2.5).max(0.0);
                let sym_x = (sw_pad + offset_x.abs() + blur_pad + 2.0).ceil();
                let sym_y = (sw_pad + offset_y.abs() + blur_pad + 2.0).ceil();
                left = left.max(sym_x);
                right = right.max(sym_x);
                top = top.max(sym_y);
                bottom = bottom.max(sym_y);
            }
            EffectKind::LayerBlur {
                radius,
                progressive,
            } => {
                let eff_r = progressive
                    .map(|p| radius.max(p.start_radius).max(p.end_radius))
                    .unwrap_or(radius);
                let blur_pad = (eff_r.clamp(0.0, 250.0) * 2.5 + 2.0).ceil();
                left = left.max(blur_pad);
                right = right.max(blur_pad);
                top = top.max(blur_pad);
                bottom = bottom.max(blur_pad);
            }
            _ => {}
        }
    }

    [left.ceil(), top.ceil(), right.ceil(), bottom.ceil()]
}

fn stroke_outset_margin(stroke: &StrokeProps) -> f64 {
    let base_w = stroke.per_side.map_or(stroke.weight, |ps| {
        ps.top.max(ps.right).max(ps.bottom).max(ps.left).max(stroke.weight)
    });
    let w = base_w.max(0.0);
    let align_mul = match stroke.align {
        anakot_vector::StrokeAlign::Outside => 1.0,
        anakot_vector::StrokeAlign::Center => 0.5,
        anakot_vector::StrokeAlign::Inside => 0.0,
    };
    let miter = stroke.miter_limit.clamp(1.0, 10.0);
    let cap_pad = if matches!(
        stroke.start_cap,
        anakot_vector::StrokeCap::ArrowLines
            | anakot_vector::StrokeCap::ArrowEquilateral
            | anakot_vector::StrokeCap::ArrowTriangle
            | anakot_vector::StrokeCap::Diamond
            | anakot_vector::StrokeCap::Circle
    ) || matches!(
        stroke.end_cap,
        anakot_vector::StrokeCap::ArrowLines
            | anakot_vector::StrokeCap::ArrowEquilateral
            | anakot_vector::StrokeCap::ArrowTriangle
            | anakot_vector::StrokeCap::Diamond
            | anakot_vector::StrokeCap::Circle
    ) {
        w * 3.0
    } else {
        0.0
    };
    (w * align_mul * miter.min(2.0) + cap_pad + 2.0).ceil()
}

fn compute_root_stage_bounds(
    text_engine: &OnceLock<TextEngine>,
    root: &VectorNode,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    stage_w: f64,
    stage_h: f64,
    placement: VectorStagePlacement,
) -> ViewportRect {
    let (base_x, base_y) = match placement {
        VectorStagePlacement::StageCentered => (
            (stage_w - root.transform.width) * 0.5 - root.transform.x,
            (stage_h - root.transform.height) * 0.5 - root.transform.y,
        ),
        VectorStagePlacement::TextAligned { .. } | VectorStagePlacement::TopLeft => (0.0, 0.0),
    };

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    let mut stack = vec![(root.id, base_x, base_y)];
    let mut visited = std::collections::HashSet::new();
    while let Some((nid, ox, oy)) = stack.pop() {
        if !visited.insert(nid) {
            continue;
        }
        let Some(node) = evaluated.node(scene, nid) else {
            continue;
        };
        if !node.visible {
            continue;
        }
        let (nw, nh) = match &node.kind {
            NodeKind::Text { data } if node.transform.width <= 0.5 || node.transform.height <= 0.5 => {
                let max_w = (node.transform.width > 0.5).then_some(node.transform.width);
                let max_h = (node.transform.height > 0.5).then_some(node.transform.height);
                let layout = text_engine.get_or_init(TextEngine::new).layout(data, max_w, max_h);
                (
                    node.transform.width.max(layout.width),
                    node.transform.height.max(layout.height),
                )
            }
            _ => (node.transform.width, node.transform.height),
        };
        let nx = ox + node.transform.x;
        let ny = oy + node.transform.y;
        let [ol, ot, or, ob] = node_decoration_outset(node);

        // Expand slightly for rotation around center so rotated children stay inside bounds.
        let (x0, y0, x1, y1) = if node.transform.rotation_deg.abs() > 1e-4 {
            let cx = nx + nw * 0.5;
            let cy = ny + nh * 0.5;
            let hw = nw * 0.5 + ol.max(or);
            let hh = nh * 0.5 + ot.max(ob);
            let rad = hw.hypot(hh);
            (cx - rad, cy - rad, cx + rad, cy + rad)
        } else {
            (nx - ol, ny - ot, nx + nw + or, ny + nh + ob)
        };

        min_x = min_x.min(x0);
        min_y = min_y.min(y0);
        max_x = max_x.max(x1);
        max_y = max_y.max(y1);

        // Clipping containers and BooleanOp nodes bound their descendants to their own rect.
        if !node.clip_content && !matches!(node.kind, NodeKind::BooleanOp { .. }) {
            for &child in &node.children {
                stack.push((child, nx, ny));
            }
        }
    }

    if !min_x.is_finite() || !min_y.is_finite() || max_x <= min_x || max_y <= min_y {
        ViewportRect::default()
    } else {
        ViewportRect::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }
}

fn mix_clip_cache_hash(
    eval_hash: u64,
    stage_w: u32,
    stage_h: u32,
    placement: VectorStagePlacement,
    root: &VectorNode,
    clip: &Clip,
) -> u64 {
    let mut h = eval_hash;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        *h = h.rotate_left(13);
    };
    mix(&mut h, ((stage_w as u64) << 32) | stage_h as u64);
    mix(
        &mut h,
        match placement {
            VectorStagePlacement::TopLeft => 1,
            VectorStagePlacement::StageCentered => 2,
            VectorStagePlacement::TextAligned { .. } => 3,
        },
    );
    mix(&mut h, root.transform.width.to_bits());
    mix(&mut h, root.transform.height.to_bits());
    mix(&mut h, root.transform.x.to_bits());
    mix(&mut h, root.transform.y.to_bits());
    mix(&mut h, root.transform.rotation_deg.to_bits());
    mix(&mut h, u64::from(root.opacity.to_bits()));
    if let Some(cels) = &clip.vector_cels {
        mix(&mut h, cels.revision);
        mix(&mut h, u64::from(cels.stroke_transform.x.to_bits()));
        mix(&mut h, u64::from(cels.stroke_transform.y.to_bits()));
        mix(&mut h, u64::from(cels.stroke_transform.scale_x.to_bits()));
        mix(&mut h, u64::from(cels.stroke_transform.scale_y.to_bits()));
        mix(
            &mut h,
            u64::from(cels.stroke_transform.rotation_degrees.to_bits()),
        );
        mix(&mut h, u64::from(cels.stroke_options.width.to_bits()));
    }
    h
}

fn hash_tile_bytes(clip_hash: u64, x: i64, y: i64, w: u32, h: u32, rgba: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ clip_hash;
    for b in x.to_le_bytes()
        .into_iter()
        .chain(y.to_le_bytes())
        .chain(w.to_le_bytes())
        .chain(h.to_le_bytes())
    {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    // Sample every 16-byte word plus endpoints for fast deterministic dirty detection.
    let len = rgba.len();
    if len <= 4096 {
        for &b in rgba {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    } else {
        for chunk in rgba.chunks(8).step_by(2) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            hash ^= u64::from_le_bytes(word);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= len as u64;
    }
    hash
}

fn resolve_asset_path(asset_path: &str, project_root: Option<&Path>) -> PathBuf {
    let p = Path::new(asset_path);
    if p.is_absolute() {
        p.to_path_buf()
    } else if let Some(root) = project_root {
        root.join(p)
    } else {
        p.to_path_buf()
    }
}

fn decode_image_to_pixmap(path: &Path) -> Option<Pixmap> {
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let (w, h) = dyn_img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let rgba = dyn_img.into_rgba8();
    let mut pixmap = Pixmap::new(w, h)?;
    let dst = pixmap.pixels_mut();
    for (px, chunk) in dst.iter_mut().zip(rgba.as_raw().as_chunks::<4>().0) {
        let a = chunk[3];
        *px = PremultipliedColorU8::from_rgba(
            premul_u8(chunk[0], a),
            premul_u8(chunk[1], a),
            premul_u8(chunk[2], a),
            a,
        )
        .unwrap_or(PremultipliedColorU8::TRANSPARENT);
    }
    Some(pixmap)
}

#[inline]
pub(crate) fn premul_u8(c: u8, a: u8) -> u8 {
    ((c as u16 * a as u16 + 127) / 255) as u8
}

/// Slice a `(dst_w, dst_h)` region at `(src_x0, src_y0)` out of a straight-alpha
/// RGBA8 stage underlay buffer, premultiplying into a `tiny_skia::Pixmap`.
fn straight_rgba_slice_to_pixmap(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    src_x0: i64,
    src_y0: i64,
    dst_w: u32,
    dst_h: u32,
) -> Option<Pixmap> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return None;
    }
    let expected_len = (src_w as usize).checked_mul(src_h as usize)?.checked_mul(4)?;
    if src_rgba.len() != expected_len {
        return None;
    }
    let mut pm = Pixmap::new(dst_w, dst_h)?;
    let dst = pm.pixels_mut();
    let sw = src_w as i64;
    let sh = src_h as i64;
    for dy in 0..dst_h as i64 {
        let sy = (src_y0 + dy).clamp(0, sh - 1) as usize;
        let row_src = sy * (src_w as usize) * 4;
        let row_dst = (dy as usize) * (dst_w as usize);
        for dx in 0..dst_w as i64 {
            let sx = (src_x0 + dx).clamp(0, sw - 1) as usize;
            let si = row_src + sx * 4;
            let a = src_rgba[si + 3];
            dst[row_dst + dx as usize] = PremultipliedColorU8::from_rgba(
                premul_u8(src_rgba[si], a),
                premul_u8(src_rgba[si + 1], a),
                premul_u8(src_rgba[si + 2], a),
                a,
            )
            .unwrap_or(PremultipliedColorU8::TRANSPARENT);
        }
    }
    Some(pm)
}

/// Bilinear-sampled slice of a stage-space underlay sub-rect `(src_x0, src_y0, src_w_stage, src_h_stage)`
/// directly into an LOD-sized `(dst_w, dst_h)` premultiplied `Pixmap`.
#[allow(clippy::too_many_arguments)]
fn straight_rgba_slice_to_pixmap_scaled(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    src_x0: f64,
    src_y0: f64,
    src_w_stage: f64,
    src_h_stage: f64,
    dst_w: u32,
    dst_h: u32,
) -> Option<Pixmap> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return None;
    }
    let expected_len = (src_w as usize).checked_mul(src_h as usize)?.checked_mul(4)?;
    if src_rgba.len() != expected_len {
        return None;
    }
    let mut pm = Pixmap::new(dst_w, dst_h)?;
    let dst = pm.pixels_mut();
    let max_x = (src_w - 1) as f64;
    let max_y = (src_h - 1) as f64;
    let inv_dw = src_w_stage / dst_w as f64;
    let inv_dh = src_h_stage / dst_h as f64;
    let sw = src_w as usize;

    for dy in 0..dst_h {
        let sy = (src_y0 + (dy as f64 + 0.5) * inv_dh - 0.5).clamp(0.0, max_y);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(src_h as usize - 1);
        let fy = (sy - y0 as f64) as f32;
        let wy0 = 1.0 - fy;
        let row_dst = (dy as usize) * (dst_w as usize);
        for dx in 0..dst_w {
            let sx = (src_x0 + (dx as f64 + 0.5) * inv_dw - 0.5).clamp(0.0, max_x);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = (sx - x0 as f64) as f32;
            let wx0 = 1.0 - fx;

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let sample = |ch: usize| -> u8 {
                let top = src_rgba[i00 + ch] as f32 * wx0 + src_rgba[i10 + ch] as f32 * fx;
                let bot = src_rgba[i01 + ch] as f32 * wx0 + src_rgba[i11 + ch] as f32 * fx;
                (top * wy0 + bot * fy).round().clamp(0.0, 255.0) as u8
            };
            let a = sample(3);
            dst[row_dst + dx as usize] = PremultipliedColorU8::from_rgba(
                premul_u8(sample(0), a),
                premul_u8(sample(1), a),
                premul_u8(sample(2), a),
                a,
            )
            .unwrap_or(PremultipliedColorU8::TRANSPARENT);
        }
    }
    Some(pm)
}

/// Convert premultiplied RGBA8 `Pixmap` pixels to straight-alpha RGBA8 bytes.
pub(crate) fn unpremultiply_pixmap(pm: &Pixmap) -> Vec<u8> {
    let src = pm.data();
    let mut out = vec![0u8; src.len()];
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = s[3];
        if a == 0 {
            d[0] = 0;
            d[1] = 0;
            d[2] = 0;
            d[3] = 0;
        } else if a == 255 {
            d[0] = s[0];
            d[1] = s[1];
            d[2] = s[2];
            d[3] = 255;
        } else {
            let inv = 255.0 / (a as f32);
            d[0] = ((s[0] as f32) * inv).round().clamp(0.0, 255.0) as u8;
            d[1] = ((s[1] as f32) * inv).round().clamp(0.0, 255.0) as u8;
            d[2] = ((s[2] as f32) * inv).round().clamp(0.0, 255.0) as u8;
            d[3] = a;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::{evaluate_vector_clip_at, TrackKind};
    use anakot_vector::{Color, Corners, NodeTransform, Paint};

    #[test]
    fn lazy_text_engine_and_lod_tiles_preserve_stage_bounds() {
        let mut cache = VectorRasterCache::new();
        assert!(
            !cache.is_text_engine_initialized(),
            "TextEngine should remain lazy on VectorRasterCache::new()"
        );

        let mut scene = SceneStore::default();
        let rid = scene.insert_root(VectorNode {
            transform: NodeTransform::new(0.0, 0.0, 640.0, 480.0),
            fills: vec![Paint::solid(Color::from_rgba8(80, 160, 240, 255))],
            ..VectorNode::new(
                anakot_core::VectorNodeId(0),
                "LodRect",
                NodeKind::Rect {
                    corners: Corners::default(),
                },
            )
        });
        let mut clip = Clip::new("lod-clip", "v1", TrackKind::Video, "Lod", 0.0, 4.0);
        clip.vector = Some(rid);
        let ev = evaluate_vector_clip_at(&clip, &scene, 0.0).unwrap();
        let vp = ViewportRect::from_size(640.0, 480.0);

        let full = cache.render_evaluated_clip(
            &clip,
            &scene,
            &ev,
            640,
            480,
            vp,
            VectorStagePlacement::TopLeft,
            1.0,
            PaintOnionSkinFlags::NONE,
            None,
        );
        let half = cache.render_evaluated_clip(
            &clip,
            &scene,
            &ev,
            640,
            480,
            vp,
            VectorStagePlacement::TopLeft,
            0.5,
            PaintOnionSkinFlags::NONE,
            None,
        );
        let quarter = cache.render_evaluated_clip(
            &clip,
            &scene,
            &ev,
            640,
            480,
            vp,
            VectorStagePlacement::TopLeft,
            0.25,
            PaintOnionSkinFlags::NONE,
            None,
        );

        assert!(
            !cache.is_text_engine_initialized(),
            "shape-only rendering must not initialize TextEngine"
        );
        assert_eq!(full.tiles.len(), half.tiles.len());
        assert_eq!(full.tiles.len(), quarter.tiles.len());
        assert_eq!(full.stage_bounds, half.stage_bounds);
        assert_eq!(full.stage_bounds, quarter.stage_bounds);
        for ((tf, th), tq) in full.tiles.iter().zip(&half.tiles).zip(&quarter.tiles) {
            assert_eq!((tf.stage_x, tf.stage_y), (th.stage_x, th.stage_y));
            assert_eq!((tf.stage_width, tf.stage_height), (th.stage_width, th.stage_height));
            assert_eq!((tf.stage_width, tf.stage_height), (tq.stage_width, tq.stage_height));
            assert_eq!((tf.width as f64, tf.height as f64), (tf.stage_width, tf.stage_height));
            assert!(th.width < tf.width && th.height < tf.height);
            assert!(tq.width < th.width && tq.height < th.height);
        }
    }
}
