//! Vector text engine for Anakot Studio: system font catalog with
//! deterministic fallback chains, swappable rich-text shaping & layout engine
//! backed by `cosmic-text` (`Buffer::set_rich_text`) with LRU caching,
//! caret/hit-test/selection/bidi/IME geometry, and `skrifa` glyph outline
//! extraction with color-emoji strike fallback.

pub mod font_catalog;
pub mod geometry;
pub mod layout;
pub mod outlines;

pub use font_catalog::{
    classify_char_script, scripts_in_text, FallbackChain, FontAxisInfo, FontCatalog, FontFaceInfo,
    FontFamilySummary, FontScript,
};
pub use geometry::{
    bidi_levels, caret_rect, clamp_char_boundary, hit_test, is_rtl_at, line_end, line_range_at,
    line_start, move_caret, move_vertical, next_grapheme, next_word, prev_grapheme, prev_word,
    selection_rects, word_range_at, Affinity, CaretRect, EditKeyMotion, ImePreedit, PreeditRange,
    SelectionRect, TextPosition,
};
pub use layout::{
    hash_text_data, CacheStats, CosmicShapingBackend, DecorationRect, GlyphDecorationKind,
    LayoutCache, LayoutLine, LayoutRequest, ListPrefix, PositionedGlyph, ShapingBackend,
    TextLayout, DEFAULT_LAYOUT_CACHE_CAPACITY,
};
pub use outlines::{
    extract_single_glyph_outline, extract_text_outlines, ColorEmojiStrike, ExtractedTextOutlines,
    GlyphOutline,
};

use anakot_core::{SceneTextMeasure, TextMeasureResult, VectorTextData};
use cosmic_text::{fontdb, FontSystem, SwashCache};
use std::fmt;
use std::sync::{Arc, Mutex};

struct TextEngineInner {
    font_system: FontSystem,
    swash_cache: SwashCache,
    catalog: FontCatalog,
    backend: Box<dyn ShapingBackend + Send>,
    cache: LayoutCache,
}

/// Thread-safe text shaping, measurement, catalog, and outline engine.
///
/// Implements [`SceneTextMeasure`] using [`layout::LayoutCache`] backed by
/// [`CosmicShapingBackend`]. Keeps `TextEngine::new()` and `Default`
/// backward-compatible with `anakot-gpu`.
pub struct TextEngine {
    inner: Mutex<TextEngineInner>,
}

impl fmt::Debug for TextEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("TextEngine")
            .field("families", &guard.catalog.families().len())
            .field("font_generation", &guard.catalog.generation())
            .field("cache", &guard.cache.stats())
            .finish()
    }
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// Creates a new `TextEngine` initialized with system fonts and the default LRU cache.
    pub fn new() -> Self {
        Self::with_cache_capacity(DEFAULT_LAYOUT_CACHE_CAPACITY)
    }

    /// Creates a new `TextEngine` with a custom layout LRU cache entry limit.
    pub fn with_cache_capacity(max_entries: usize) -> Self {
        let font_system = FontSystem::new();
        let catalog = FontCatalog::from_font_system(&font_system);
        Self {
            inner: Mutex::new(TextEngineInner {
                font_system,
                swash_cache: SwashCache::new(),
                catalog,
                backend: Box::new(CosmicShapingBackend),
                cache: LayoutCache::new(max_entries),
            }),
        }
    }

    /// Creates a `TextEngine` with a custom [`ShapingBackend`] implementation.
    pub fn with_backend(backend: Box<dyn ShapingBackend + Send>, max_entries: usize) -> Self {
        let font_system = FontSystem::new();
        let catalog = FontCatalog::from_font_system(&font_system);
        Self {
            inner: Mutex::new(TextEngineInner {
                font_system,
                swash_cache: SwashCache::new(),
                catalog,
                backend,
                cache: LayoutCache::new(max_entries),
            }),
        }
    }

    /// Shapes and lays out `data` using the LRU cache (returning `Arc<TextLayout>`).
    pub fn layout(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        max_height: Option<f64>,
    ) -> Arc<TextLayout> {
        self.layout_with_preedit(data, max_width, max_height, None)
    }

    /// Shapes and lays out `data` with an optional active IME preedit range.
    pub fn layout_with_preedit(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        max_height: Option<f64>,
        preedit: Option<PreeditRange>,
    ) -> Arc<TextLayout> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let font_gen = guard.catalog.generation();
        let TextEngineInner {
            ref mut font_system,
            ref catalog,
            ref mut backend,
            ref mut cache,
            ..
        } = *guard;
        cache.get_or_insert_with(data, max_width, max_height, font_gen, preedit.as_ref(), || {
            let req = LayoutRequest {
                data,
                max_width,
                max_height,
                preedit: preedit.clone(),
            };
            backend.shape_and_layout(font_system, catalog, &req)
        })
    }

    /// Shapes and lays out `data` bypassing the LRU cache.
    pub fn layout_uncached(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        max_height: Option<f64>,
        preedit: Option<PreeditRange>,
    ) -> TextLayout {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let TextEngineInner {
            ref mut font_system,
            ref catalog,
            ref mut backend,
            ..
        } = *guard;
        let req = LayoutRequest {
            data,
            max_width,
            max_height,
            preedit,
        };
        backend.shape_and_layout(font_system, catalog, &req)
    }

    /// Extracts vector outlines (`skrifa`) and color-emoji strikes (`SwashCache`) for `data`.
    pub fn extract_outlines(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        max_height: Option<f64>,
    ) -> ExtractedTextOutlines {
        let layout = self.layout(data, max_width, max_height);
        self.extract_outlines_for_layout(data, &layout)
    }

    /// Extracts vector outlines and color-emoji strikes for an already computed [`TextLayout`].
    pub fn extract_outlines_for_layout(
        &self,
        data: &VectorTextData,
        layout: &TextLayout,
    ) -> ExtractedTextOutlines {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let TextEngineInner {
            ref mut font_system,
            ref mut swash_cache,
            ..
        } = *guard;
        extract_text_outlines(font_system, swash_cache, data, layout)
    }

    /// Returns a cloned snapshot of discovered system font family names.
    pub fn available_font_families(&self) -> Vec<String> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.catalog.families().to_vec()
    }

    /// Returns aggregated weight/style/variable-axis metadata per font family.
    /// Lazily probes OpenType `fvar` flags once per font generation.
    pub fn font_family_summaries(&self) -> Vec<FontFamilySummary> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let TextEngineInner {
            ref font_system,
            ref mut catalog,
            ..
        } = *guard;
        catalog.populate_variable_axis_flags(font_system);
        catalog.summaries().to_vec()
    }

    /// Returns the deterministic fallback chain derived from installed fonts.
    pub fn fallback_chain(&self) -> FallbackChain {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.catalog.fallback_chain().clone()
    }

    /// Reads OpenType variable font axes (`fvar`) for `family` via `skrifa`.
    pub fn variable_axes_for_family(&self, family: &str) -> Vec<FontAxisInfo> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .catalog
            .variable_axes_for_family(&guard.font_system, family)
    }

    /// Looks up a font face covering `ch` using the deterministic script fallback chain.
    pub fn fallback_font_for_char(&self, ch: char, preferred: Option<&str>) -> Option<fontdb::ID> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .catalog
            .fallback_font_for_char(&guard.font_system, ch, preferred)
    }

    /// Current font catalog generation counter (bumped on [`Self::reload_system_fonts`]).
    pub fn font_generation(&self) -> u64 {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.catalog.generation()
    }

    /// Returns layout LRU cache hit/miss/entry counters.
    pub fn cache_stats(&self) -> CacheStats {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.cache.stats()
    }

    /// Clears all cached layouts.
    pub fn clear_cache(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.cache.clear();
    }

    /// Reloads system fonts, bumps `font_generation`, and clears stale cached layouts.
    pub fn reload_system_fonts(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.font_system.db_mut().load_system_fonts();
        let TextEngineInner {
            ref font_system,
            ref mut catalog,
            ref mut cache,
            ..
        } = *guard;
        catalog.refresh(font_system);
        cache.clear();
    }
}

impl SceneTextMeasure for TextEngine {
    fn measure_text(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        max_height: Option<f64>,
    ) -> TextMeasureResult {
        self.layout(data, max_width, max_height).measure_result()
    }
}
