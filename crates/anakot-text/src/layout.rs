//! Swappable text shaping/layout engine backed by `cosmic-text`
//! (`Buffer::set_rich_text`), supporting multi-span `StyleRun`s, line breaking,
//! `TextAutoResize`, `TextWrapStyle::{Normal, Balance}`, `max_lines` + ellipsis,
//! `Horizontal` & `Vertical` flow, lists/indents, paragraph spacing,
//! underline/strikethrough/IME-preedit decorations, and a content-hashed LRU cache.

use crate::font_catalog::FontCatalog;
use crate::geometry::{clamp_char_boundary, PreeditRange};
use anakot_core::{
    ParagraphStyle, RunStyle, TextAutoResize, TextCase, TextDecoration, TextFontStyle,
    TextHorizontalAlign, TextListStyle, TextMeasureResult, TextVerticalAlign, TextWrapStyle,
    VectorTextData, VectorTextDirection,
};
use anakot_vector::{sanitize_f64, Color, Paint, PaintKind};
use cosmic_text::{
    fontdb, Attrs, Buffer, CacheKeyFlags, Color as CosmicColor, Family, FontSystem, Metrics,
    Shaping, Style, Weight, Wrap,
};
use std::collections::HashMap;
use std::sync::Arc;

/// Default layout LRU entry cap.
pub const DEFAULT_LAYOUT_CACHE_CAPACITY: usize = 128;

/// Inputs supplied to a [`ShapingBackend`].
#[derive(Debug, Clone)]
pub struct LayoutRequest<'a> {
    pub data: &'a VectorTextData,
    pub max_width: Option<f64>,
    pub max_height: Option<f64>,
    pub preedit: Option<PreeditRange>,
}

/// Decoration segment kind emitted alongside laid-out text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlyphDecorationKind {
    Underline,
    Strikethrough,
    PreeditUnderline,
}

/// Underline, strikethrough, or IME preedit bar in node-local y-down coords.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecorationRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub kind: GlyphDecorationKind,
    pub run_style_index: Option<usize>,
    pub color: Color,
}

/// Positioned glyph with full font/outline identity and original byte mapping.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedGlyph {
    pub byte_start: usize,
    pub byte_end: usize,
    pub font_id: fontdb::ID,
    pub glyph_id: u16,
    /// Visual left X coordinate in node-local y-down space.
    pub x: f64,
    /// Baseline Y coordinate in node-local y-down space.
    pub y: f64,
    /// Visual horizontal hitbox width / advance.
    pub advance: f64,
    pub font_size: f64,
    pub line_index: usize,
    pub bidi_level: u8,
    pub x_offset_px: f64,
    pub y_offset_px: f64,
    pub is_rtl: bool,
    pub run_style_index: Option<usize>,
    pub color: Color,
    pub fake_italic: bool,
}

/// Synthetic bullet or numbered marker drawn before a paragraph's first line.
#[derive(Debug, Clone, PartialEq)]
pub struct ListPrefix {
    pub text: String,
    pub x: f64,
    pub baseline_y: f64,
    pub width: f64,
    pub font_size: f64,
    pub glyphs: Vec<PositionedGlyph>,
}

/// One visual line (horizontal mode) or column (vertical mode).
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutLine {
    pub index: usize,
    pub paragraph_index: usize,
    /// Start byte offset in original `characters`.
    pub byte_start: usize,
    /// End byte offset in original `characters` (excluding trailing `\n`).
    pub byte_end: usize,
    pub x: f64,
    pub y: f64,
    pub baseline_y: f64,
    pub width: f64,
    pub height: f64,
    pub ascent: f64,
    pub descent: f64,
    pub glyphs: Vec<PositionedGlyph>,
    pub is_truncated: bool,
    pub list_prefix: Option<ListPrefix>,
}

/// Complete laid-out text result produced by a [`ShapingBackend`].
#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    pub width: f64,
    pub height: f64,
    pub content_width: f64,
    pub content_height: f64,
    pub baseline: f64,
    pub direction: VectorTextDirection,
    pub auto_resize: TextAutoResize,
    pub lines: Vec<LayoutLine>,
    pub decorations: Vec<DecorationRect>,
    pub truncated: bool,
    pub font_generation: u64,
    pub content_hash: u64,
}

impl TextLayout {
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn glyph_count(&self) -> usize {
        self.lines.iter().map(|l| l.glyphs.len()).sum()
    }

    pub fn measure_result(&self) -> TextMeasureResult {
        TextMeasureResult {
            width: self.width,
            height: self.height,
            baseline: self.baseline,
            line_count: self.lines.len().max(1),
        }
    }
}

/// Swappable shaping backend interface (currently backed by `cosmic-text 0.12`).
///
/// Designing layout behind this trait keeps a future move to direct
/// `harfrust` + `skrifa` shaping localized to one module if shaping-time
/// variation axes or OpenType feature tags become required.
pub trait ShapingBackend {
    fn shape_and_layout(
        &mut self,
        font_system: &mut FontSystem,
        catalog: &FontCatalog,
        request: &LayoutRequest<'_>,
    ) -> TextLayout;
}

/// Default [`ShapingBackend`] implemented on `cosmic-text` (`Buffer::set_rich_text`).
#[derive(Debug, Default)]
pub struct CosmicShapingBackend;

impl ShapingBackend for CosmicShapingBackend {
    fn shape_and_layout(
        &mut self,
        font_system: &mut FontSystem,
        catalog: &FontCatalog,
        request: &LayoutRequest<'_>,
    ) -> TextLayout {
        let mut sanitized = request.data.clone();
        sanitized.sanitize();
        let data = &sanitized;
        let max_w = sanitize_constraint(request.max_width);
        let max_h = sanitize_constraint(request.max_height);
        let preedit = request.preedit.as_ref().map(|p| p.clamped(&data.characters));
        let content_hash = hash_text_data(data);

        match data.paragraph.direction {
            VectorTextDirection::Horizontal => layout_horizontal(
                font_system,
                catalog,
                data,
                max_w,
                max_h,
                preedit.as_ref(),
                content_hash,
            ),
            VectorTextDirection::Vertical => layout_vertical(
                font_system,
                catalog,
                data,
                max_w,
                max_h,
                preedit.as_ref(),
                content_hash,
            ),
        }
    }
}

/// Snapshot of layout LRU cache activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStats {
    pub entries: usize,
    pub hits: u64,
    pub misses: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct LayoutCacheKey {
    content_hash: u64,
    max_width_bits: Option<u64>,
    max_height_bits: Option<u64>,
    font_generation: u64,
    preedit_hash: u64,
}

struct LayoutCacheEntry {
    layout: Arc<TextLayout>,
    last_used: u64,
}

/// Bounded LRU cache of [`Arc<TextLayout>`] keyed by content/style/constraint hash
/// plus the active [`FontCatalog`] generation counter.
pub struct LayoutCache {
    entries: HashMap<LayoutCacheKey, LayoutCacheEntry>,
    max_entries: usize,
    tick: u64,
    hits: u64,
    misses: u64,
}

impl Default for LayoutCache {
    fn default() -> Self {
        Self::new(DEFAULT_LAYOUT_CACHE_CAPACITY)
    }
}

impl LayoutCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(max_entries.min(64)),
            max_entries: max_entries.max(4),
            tick: 0,
            hits: 0,
            misses: 0,
        }
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            entries: self.entries.len(),
            hits: self.hits,
            misses: self.misses,
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.tick = 0;
    }

    pub fn get_or_insert_with(
        &mut self,
        data: &VectorTextData,
        max_width: Option<f64>,
        max_height: Option<f64>,
        font_generation: u64,
        preedit: Option<&PreeditRange>,
        compute: impl FnOnce() -> TextLayout,
    ) -> Arc<TextLayout> {
        let key = LayoutCacheKey {
            content_hash: hash_text_data(data),
            max_width_bits: sanitize_constraint(max_width).map(canon_f64_bits),
            max_height_bits: sanitize_constraint(max_height).map(canon_f64_bits),
            font_generation,
            preedit_hash: hash_preedit(preedit),
        };
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;

        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = tick;
            self.hits = self.hits.wrapping_add(1);
            return Arc::clone(&entry.layout);
        }

        self.misses = self.misses.wrapping_add(1);
        let layout = Arc::new(compute());
        if self.entries.len() >= self.max_entries {
            if let Some((&oldest_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used) {
                self.entries.remove(&oldest_key);
            }
        }
        self.entries.insert(
            key,
            LayoutCacheEntry {
                layout: Arc::clone(&layout),
                last_used: tick,
            },
        );
        layout
    }
}

/// Deterministic FNV-1a 64-bit hash over text characters, base style, runs, paragraph,
/// and auto-resize settings.
pub fn hash_text_data(data: &VectorTextData) -> u64 {
    let mut h = FnvHasher::new();
    h.write_str(&data.characters);
    hash_run_style(&mut h, &data.base_style);
    h.write_usize(data.runs.len());
    for run in &data.runs {
        h.write_usize(run.start);
        h.write_usize(run.end);
        hash_run_style(&mut h, &run.style);
    }
    hash_paragraph(&mut h, &data.paragraph);
    h.write_u8(match data.auto_resize {
        TextAutoResize::WidthAndHeight => 0,
        TextAutoResize::Height => 1,
        TextAutoResize::None => 2,
    });
    h.finish()
}

// ---------------------------------------------------------------------------
// Horizontal layout (cosmic-text Buffer::set_rich_text)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ResolvedSpan<'a> {
    orig_start: usize,
    orig_end: usize,
    run_style_index: Option<usize>,
    style: &'a RunStyle,
}

struct SpanMeta {
    orig_start: usize,
    orig_end: usize,
    transformed_start: usize,
    transformed_end: usize,
    byte_map: Option<Vec<usize>>,
    run_style_index: Option<usize>,
    tracking: f64,
    color: Color,
}

impl SpanMeta {
    fn map_to_orig(&self, transformed_byte: usize, text_len: usize) -> usize {
        if let Some(map) = &self.byte_map {
            let rel = transformed_byte.saturating_sub(self.transformed_start);
            if rel < map.len() {
                map[rel].min(text_len)
            } else {
                self.orig_end.min(text_len)
            }
        } else {
            let rel = transformed_byte.saturating_sub(self.transformed_start);
            (self.orig_start + rel).min(self.orig_end).min(text_len)
        }
    }
}

struct ShapedParagraph {
    lines: Vec<LayoutLine>,
    para_spacing_after: f64,
}

fn layout_horizontal(
    font_system: &mut FontSystem,
    catalog: &FontCatalog,
    data: &VectorTextData,
    max_width: Option<f64>,
    max_height: Option<f64>,
    preedit: Option<&PreeditRange>,
    content_hash: u64,
) -> TextLayout {
    let text = &data.characters;
    let para_spacing =
        sanitize_f64(data.paragraph.spacing * data.paragraph.paragraph_scale, 0.0, 0.0, 10_000.0);
    let indent = sanitize_f64(data.paragraph.indent, 0.0, 0.0, 1000.0);

    let wrap_limit = match data.auto_resize {
        TextAutoResize::WidthAndHeight => max_width,
        TextAutoResize::Height | TextAutoResize::None => max_width,
    };

    let paragraphs = split_paragraphs(text);
    let mut all_lines: Vec<LayoutLine> = Vec::new();
    let mut cursor_y = 0.0_f64;
    let mut max_line_w = 0.0_f64;
    let mut truncated = false;

    for (para_idx, (p_start, p_end)) in paragraphs.iter().copied().enumerate() {
        let is_last_para = para_idx + 1 == paragraphs.len();
        let para_spans = slice_spans_for_range(data, p_start, p_end);
        let para_max_w = wrap_limit.map(|w| (w - indent).max(1.0));

        // Compute synthetic list prefix (bullet / numbered) outside editable byte ranges.
        let prefix_text = match data.paragraph.list_style {
            TextListStyle::None => None,
            TextListStyle::Bullet => Some("• ".to_string()),
            TextListStyle::Numbered => Some(format!("{}. ", para_idx + 1)),
        };
        let list_prefix_info = prefix_text.as_deref().map(|pt| {
            let lead_style = para_spans
                .first()
                .map(|s| s.style)
                .unwrap_or(&data.base_style);
            shape_list_prefix(font_system, catalog, pt, lead_style)
        });
        let prefix_w = list_prefix_info.as_ref().map(|p| p.width).unwrap_or(0.0);
        let body_wrap_w = para_max_w.map(|w| (w - prefix_w).max(1.0));

        let mut shaped = shape_paragraph_horizontal(
            font_system,
            catalog,
            data,
            text,
            para_idx,
            p_start,
            p_end,
            &para_spans,
            body_wrap_w,
        );

        // Apply balanced line wrapping for multi-line paragraphs when requested.
        if data.paragraph.wrap_style == TextWrapStyle::Balance {
            if let Some(target_w) = body_wrap_w {
                if shaped.lines.len() >= 2 {
                    let target_count = shaped.lines.len();
                    let mut lo = (target_w * 0.45).max(1.0);
                    let mut hi = target_w;
                    let mut best = shaped;
                    for _ in 0..8 {
                        let mid = (lo + hi) * 0.5;
                        let cand = shape_paragraph_horizontal(
                            font_system,
                            catalog,
                            data,
                            text,
                            para_idx,
                            p_start,
                            p_end,
                            &para_spans,
                            Some(mid),
                        );
                        if cand.lines.len() <= target_count {
                            best = cand;
                            hi = mid;
                        } else {
                            lo = mid;
                        }
                    }
                    shaped = best;
                }
            }
        }

        // Position lines vertically and apply first-line indent + list prefix offset.
        let para_line_count = shaped.lines.len();
        for (li, mut line) in shaped.lines.into_iter().enumerate() {
            let is_first = li == 0;
            let x_shift = if is_first { indent + prefix_w } else { prefix_w };
            line.x = x_shift;
            line.y = cursor_y;
            line.baseline_y = cursor_y + line.ascent;
            for glyph in &mut line.glyphs {
                glyph.x += x_shift;
                glyph.y = line.baseline_y;
            }
            if is_first {
                if let Some(mut lp) = list_prefix_info.clone() {
                    lp.x = indent;
                    lp.baseline_y = line.baseline_y;
                    for g in &mut lp.glyphs {
                        g.x += indent;
                        g.y = line.baseline_y;
                    }
                    line.list_prefix = Some(lp);
                }
            }
            let total_line_w = x_shift + line.width;
            max_line_w = max_line_w.max(total_line_w);
            cursor_y += line.height;
            all_lines.push(line);

            if is_last_para && li + 1 == para_line_count {
                // No paragraph spacing after the final paragraph.
            }
        }

        if !is_last_para {
            cursor_y += shaped.para_spacing_after.max(para_spacing);
        }
    }

    // Enforce `max_lines` and fixed-box `max_height` truncation + ellipsis.
    let mut keep_count = all_lines.len();
    if let Some(max_lines) = data.paragraph.max_lines {
        let cap = max_lines.max(1) as usize;
        if keep_count > cap {
            keep_count = cap;
            truncated = true;
        }
    }
    if data.auto_resize == TextAutoResize::None {
        if let Some(mh) = max_height {
            let mut fit = 0usize;
            for line in all_lines.iter().take(keep_count) {
                if fit == 0 || line.y + line.height <= mh + 0.01 {
                    fit += 1;
                } else {
                    truncated = true;
                    break;
                }
            }
            keep_count = fit.max(1).min(all_lines.len());
        }
    }

    if truncated && keep_count < all_lines.len() {
        all_lines.truncate(keep_count);
    }

    // Apply ellipsis on last visible line when truncated.
    if truncated && data.paragraph.ellipsis {
        if let Some(last_line) = all_lines.last_mut() {
            let tail_style = last_line
                .glyphs
                .last()
                .and_then(|g| g.run_style_index)
                .and_then(|idx| data.runs.get(idx))
                .map(|r| &r.style)
                .unwrap_or(&data.base_style);
            let avail_w = wrap_limit.map(|w| (w - last_line.x).max(1.0));
            append_ellipsis(font_system, catalog, last_line, tail_style, avail_w);
            max_line_w = max_line_w.max(last_line.x + last_line.width);
        }
    }

    // Recompute content height after truncation and re-index lines sequentially.
    let content_height = all_lines
        .last()
        .map(|l| l.y + l.height)
        .unwrap_or_else(|| {
            let fs = data.base_style.font_size;
            (fs * data.base_style.line_height).max(fs * 0.6)
        });
    let content_width = max_line_w.max(0.0);

    let box_width = match data.auto_resize {
        TextAutoResize::WidthAndHeight => content_width,
        TextAutoResize::Height | TextAutoResize::None => wrap_limit.unwrap_or(content_width),
    };
    let box_height = match data.auto_resize {
        TextAutoResize::WidthAndHeight | TextAutoResize::Height => content_height,
        TextAutoResize::None => max_height.unwrap_or(content_height),
    };

    // Apply horizontal alignment (including Justified on non-final lines of a paragraph).
    let total_lines = all_lines.len();
    for i in 0..total_lines {
        let is_last_in_para = i + 1 == total_lines
            || all_lines[i + 1].paragraph_index != all_lines[i].paragraph_index;
        let line = &mut all_lines[i];
        line.index = i;
        let line_span_w = line.x + line.width;
        let extra = (box_width - line_span_w).max(0.0);

        match data.paragraph.align {
            TextHorizontalAlign::Left => {}
            TextHorizontalAlign::Center => {
                let dx = extra * 0.5;
                shift_line_x(line, dx);
            }
            TextHorizontalAlign::Right => {
                shift_line_x(line, extra);
            }
            TextHorizontalAlign::Justified => {
                if !is_last_in_para && !line.is_truncated && extra > 0.5 {
                    justify_line(text, line, extra);
                }
            }
        }
        for g in &mut line.glyphs {
            g.line_index = i;
        }
    }

    // Apply vertical alignment inside resolved box height.
    let v_offset = match data.paragraph.valign {
        TextVerticalAlign::Top => 0.0,
        TextVerticalAlign::Middle => ((box_height - content_height) * 0.5).max(0.0),
        TextVerticalAlign::Bottom => (box_height - content_height).max(0.0),
    };
    if v_offset.abs() > 1e-6 {
        for line in &mut all_lines {
            line.y += v_offset;
            line.baseline_y += v_offset;
            for g in &mut line.glyphs {
                g.y += v_offset;
            }
            if let Some(lp) = &mut line.list_prefix {
                lp.baseline_y += v_offset;
                for g in &mut lp.glyphs {
                    g.y += v_offset;
                }
            }
        }
    }

    let decorations = build_decorations_horizontal(data, &all_lines, preedit);
    let baseline = all_lines
        .first()
        .map(|l| l.baseline_y)
        .unwrap_or_else(|| data.base_style.font_size * 0.8 + v_offset);

    TextLayout {
        width: box_width,
        height: box_height,
        content_width,
        content_height,
        baseline,
        direction: VectorTextDirection::Horizontal,
        auto_resize: data.auto_resize,
        lines: all_lines,
        decorations,
        truncated,
        font_generation: catalog.generation(),
        content_hash,
    }
}

#[allow(clippy::too_many_arguments)]
fn shape_paragraph_horizontal(
    font_system: &mut FontSystem,
    catalog: &FontCatalog,
    data: &VectorTextData,
    full_text: &str,
    para_idx: usize,
    p_start: usize,
    p_end: usize,
    spans: &[ResolvedSpan<'_>],
    wrap_width: Option<f64>,
) -> ShapedParagraph {
    let base_fs = data.base_style.font_size as f32;
    let base_lh = (base_fs * data.base_style.line_height as f32).max(base_fs * 0.6);

    // Empty paragraph: emit a single blank line preserving base line metrics.
    if p_start >= p_end {
        let ascent = f64::from(base_fs) * 0.82;
        let height = f64::from(base_lh);
        let descent = (height - ascent).max(0.0);
        return ShapedParagraph {
            lines: vec![LayoutLine {
                index: 0,
                paragraph_index: para_idx,
                byte_start: p_start,
                byte_end: p_start,
                x: 0.0,
                y: 0.0,
                baseline_y: ascent,
                width: 0.0,
                height,
                ascent,
                descent,
                glyphs: Vec::new(),
                is_truncated: false,
                list_prefix: None,
            }],
            para_spacing_after: 0.0,
        };
    }

    struct RichSegment {
        text: String,
        meta_idx: usize,
        font_size: f32,
        line_height: f32,
        family: String,
        weight: u16,
        style: Style,
        color: CosmicColor,
    }

    // Build transformed rich-text segments + SpanMeta map for `Buffer::set_rich_text`.
    let mut rich_strings: Vec<RichSegment> = Vec::with_capacity(spans.len());
    let mut metas: Vec<SpanMeta> = Vec::with_capacity(spans.len());
    let mut transformed_cursor = 0usize;

    for span in spans {
        let raw = &full_text[span.orig_start..span.orig_end];
        let trimmed_raw = raw.trim_end_matches('\r');
        if trimmed_raw.is_empty() {
            continue;
        }
        let (pieces, _) = apply_text_case(trimmed_raw, span.orig_start, span.style.text_case);
        for (piece_text, orig_s, orig_e, scale_factor, byte_map) in pieces {
            if piece_text.is_empty() {
                continue;
            }
            let fs = (span.style.font_size * scale_factor).clamp(1.0, 512.0) as f32;
            let lh = (span.style.font_size * span.style.line_height).max(span.style.font_size * 0.5)
                as f32;
            let family = resolve_family_name(
                catalog,
                &span.style.font_family,
                &span.style.fallback_families,
                &piece_text,
            );
            let style = map_font_style(span.style.font_style);
            let color = primary_fill_color(&span.style.fills);
            let [cr, cg, cb, ca] = color.to_rgba8();
            let meta_idx = metas.len();
            let t_start = transformed_cursor;
            transformed_cursor += piece_text.len();
            let t_end = transformed_cursor;
            metas.push(SpanMeta {
                orig_start: orig_s,
                orig_end: orig_e,
                transformed_start: t_start,
                transformed_end: t_end,
                byte_map,
                run_style_index: span.run_style_index,
                tracking: span.style.tracking,
                color,
            });
            rich_strings.push(RichSegment {
                text: piece_text,
                meta_idx,
                font_size: fs,
                line_height: lh,
                family,
                weight: span.style.font_weight.clamp(100, 900),
                style,
                color: CosmicColor::rgba(cr, cg, cb, ca),
            });
        }
    }

    if rich_strings.is_empty() {
        let ascent = f64::from(base_fs) * 0.82;
        let height = f64::from(base_lh);
        let descent = (height - ascent).max(0.0);
        return ShapedParagraph {
            lines: vec![LayoutLine {
                index: 0,
                paragraph_index: para_idx,
                byte_start: p_start,
                byte_end: p_end,
                x: 0.0,
                y: 0.0,
                baseline_y: ascent,
                width: 0.0,
                height,
                ascent,
                descent,
                glyphs: Vec::new(),
                is_truncated: false,
                list_prefix: None,
            }],
            para_spacing_after: 0.0,
        };
    }

    let metrics = Metrics::new(base_fs, base_lh);
    let mut buffer = Buffer::new(font_system, metrics);
    if let Some(w) = wrap_width {
        buffer.set_wrap(font_system, Wrap::WordOrGlyph);
        buffer.set_size(font_system, Some(w.max(1.0) as f32), None);
    } else {
        buffer.set_wrap(font_system, Wrap::None);
        buffer.set_size(font_system, None, None);
    }

    let default_family_str = resolve_family_name(
        catalog,
        &data.base_style.font_family,
        &data.base_style.fallback_families,
        &full_text[p_start..p_end],
    );
    let default_attrs = Attrs::new()
        .family(to_cosmic_family(&default_family_str))
        .weight(Weight(data.base_style.font_weight.clamp(100, 900)))
        .style(map_font_style(data.base_style.font_style));

    let rich_iter = rich_strings.iter().map(|seg| {
        let attrs = Attrs::new()
            .family(to_cosmic_family(&seg.family))
            .weight(Weight(seg.weight))
            .style(seg.style)
            .color(seg.color)
            .metadata(seg.meta_idx)
            .metrics(Metrics::new(seg.font_size, seg.line_height));
        (seg.text.as_str(), attrs)
    });

    buffer.set_rich_text(font_system, rich_iter, default_attrs, Shaping::Advanced);
    buffer.shape_until_scroll(font_system, false);

    let mut lines = Vec::new();
    for run in buffer.layout_runs() {
        let mut glyphs: Vec<PositionedGlyph> = Vec::with_capacity(run.glyphs.len());
        let mut line_byte_start = p_end;
        let mut line_byte_end = p_start;
        let mut max_ascent = f64::from(base_fs) * 0.8;
        let mut tracking_shift = 0.0_f64;
        let mut prev_cluster: Option<(usize, usize)> = None;
        let mut last_tracking = 0.0_f64;

        for (gi, g) in run.glyphs.iter().enumerate() {
            let meta = metas.get(g.metadata).unwrap_or(&metas[0]);
            // Find matching transformed range for safety if cosmic-text merged across spans.
            let mapped_start = meta.map_to_orig(g.start, full_text.len());
            let mapped_end = {
                let raw_end = if g.end <= meta.transformed_end {
                    meta.map_to_orig(g.end, full_text.len())
                } else {
                    find_meta_for_byte(&metas, g.end)
                        .map(|m| m.map_to_orig(g.end, full_text.len()))
                        .unwrap_or(meta.orig_end)
                };
                raw_end.max(mapped_start)
            };

            let cur_cluster = (mapped_start, mapped_end);
            if gi > 0 && prev_cluster != Some(cur_cluster) {
                tracking_shift += last_tracking;
            }
            prev_cluster = Some(cur_cluster);
            last_tracking = meta.tracking;

            line_byte_start = line_byte_start.min(mapped_start);
            line_byte_end = line_byte_end.max(mapped_end);
            max_ascent = max_ascent.max(f64::from(g.font_size) * 0.82);

            let x_off = f64::from(g.x_offset) * f64::from(g.font_size);
            let y_off = f64::from(g.y_offset) * f64::from(g.font_size);

            glyphs.push(PositionedGlyph {
                byte_start: mapped_start,
                byte_end: mapped_end,
                font_id: g.font_id,
                glyph_id: g.glyph_id,
                x: f64::from(g.x) + tracking_shift,
                y: 0.0,
                advance: f64::from(g.w),
                font_size: f64::from(g.font_size),
                line_index: 0,
                bidi_level: g.level.number(),
                x_offset_px: x_off,
                y_offset_px: y_off,
                is_rtl: g.level.is_rtl(),
                run_style_index: meta.run_style_index,
                color: meta.color,
                fake_italic: g.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC),
            });
        }

        if glyphs.is_empty() {
            line_byte_start = p_start;
            line_byte_end = p_start;
        }

        let line_h = f64::from(run.line_height).max(f64::from(base_lh) * 0.5);
        let ascent = f64::from(run.line_y - run.line_top).max(max_ascent).min(line_h);
        let descent = (line_h - ascent).max(0.0);
        let computed_w = glyphs
            .iter()
            .map(|g| g.x + g.advance)
            .fold(0.0_f64, f64::max)
            .max(f64::from(run.line_w));

        lines.push(LayoutLine {
            index: 0,
            paragraph_index: para_idx,
            byte_start: clamp_char_boundary(full_text, line_byte_start),
            byte_end: clamp_char_boundary(full_text, line_byte_end.max(line_byte_start)),
            x: 0.0,
            y: 0.0,
            baseline_y: ascent,
            width: computed_w,
            height: line_h,
            ascent,
            descent,
            glyphs,
            is_truncated: false,
            list_prefix: None,
        });
    }

    if lines.is_empty() {
        let ascent = f64::from(base_fs) * 0.82;
        let height = f64::from(base_lh);
        let descent = (height - ascent).max(0.0);
        lines.push(LayoutLine {
            index: 0,
            paragraph_index: para_idx,
            byte_start: p_start,
            byte_end: p_end,
            x: 0.0,
            y: 0.0,
            baseline_y: ascent,
            width: 0.0,
            height,
            ascent,
            descent,
            glyphs: Vec::new(),
            is_truncated: false,
            list_prefix: None,
        });
    }

    ShapedParagraph {
        lines,
        para_spacing_after: 0.0,
    }
}

// ---------------------------------------------------------------------------
// Vertical layout (stacked top-to-bottom columns)
// ---------------------------------------------------------------------------

fn layout_vertical(
    font_system: &mut FontSystem,
    catalog: &FontCatalog,
    data: &VectorTextData,
    max_width: Option<f64>,
    max_height: Option<f64>,
    preedit: Option<&PreeditRange>,
    content_hash: u64,
) -> TextLayout {
    let text = &data.characters;
    let base_fs = data.base_style.font_size;
    let col_advance = (base_fs * data.base_style.line_height).max(base_fs * 0.9);
    let para_spacing =
        sanitize_f64(data.paragraph.spacing * data.paragraph.paragraph_scale, 0.0, 0.0, 10_000.0);
    let indent = sanitize_f64(data.paragraph.indent, 0.0, 0.0, 1000.0);

    let paragraphs = split_paragraphs(text);
    let mut cols: Vec<LayoutLine> = Vec::new();
    let mut max_col_h = 0.0_f64;

    for (para_idx, (p_start, p_end)) in paragraphs.iter().copied().enumerate() {
        let mut cursor_y = indent;
        let mut col_glyphs = Vec::new();
        let spans = slice_spans_for_range(data, p_start, p_end);
        let mut max_fs_in_col = base_fs;

        let prefix = match data.paragraph.list_style {
            TextListStyle::None => None,
            TextListStyle::Bullet => Some("•".to_string()),
            TextListStyle::Numbered => Some(format!("{}", para_idx + 1)),
        };
        let list_prefix = prefix.map(|pt| {
            let lead_style = spans.first().map(|s| s.style).unwrap_or(&data.base_style);
            let mut lp = shape_list_prefix(font_system, catalog, &pt, lead_style);
            lp.baseline_y = cursor_y + lead_style.font_size * 0.85;
            for g in &mut lp.glyphs {
                g.y = lp.baseline_y;
            }
            cursor_y += lead_style.font_size * 1.05;
            lp
        });

        for span in spans {
            let slice = &text[span.orig_start..span.orig_end];
            let fs = span.style.font_size;
            let char_step = (fs * 1.05 + span.style.tracking).max(fs * 0.45);
            max_fs_in_col = max_fs_in_col.max(fs);
            let family = resolve_family_name(
                catalog,
                &span.style.font_family,
                &span.style.fallback_families,
                slice,
            );
            let color = primary_fill_color(&span.style.fills);
            let attrs = Attrs::new()
                .family(to_cosmic_family(&family))
                .weight(Weight(span.style.font_weight.clamp(100, 900)))
                .style(map_font_style(span.style.font_style));
            let metrics = Metrics::new(fs as f32, (fs * 1.2) as f32);

            let mut char_offset = span.orig_start;
            for ch in slice.chars() {
                let ch_start = char_offset;
                let ch_end = ch_start + ch.len_utf8();
                char_offset = ch_end;

                if ch == '\r' {
                    continue;
                }
                if ch.is_whitespace() {
                    cursor_y += char_step * 0.72;
                    continue;
                }

                let mut buf = [0u8; 4];
                let ch_str = match span.style.text_case {
                    TextCase::Upper | TextCase::SmallCaps => ch.to_uppercase().to_string(),
                    TextCase::Lower => ch.to_lowercase().to_string(),
                    TextCase::Original | TextCase::Title => ch.encode_utf8(&mut buf).to_string(),
                };
                let mut cb = Buffer::new(font_system, metrics);
                cb.set_wrap(font_system, Wrap::None);
                cb.set_size(font_system, Some((fs * 4.0) as f32), None);
                cb.set_text(font_system, &ch_str, attrs, Shaping::Advanced);
                cb.shape_until_scroll(font_system, false);

                for run in cb.layout_runs() {
                    let lw = f64::from(run.line_w).max(fs * 0.25);
                    let dx = (col_advance - lw) * 0.5;
                    for g in run.glyphs {
                        col_glyphs.push(PositionedGlyph {
                            byte_start: ch_start,
                            byte_end: ch_end,
                            font_id: g.font_id,
                            glyph_id: g.glyph_id,
                            x: dx + f64::from(g.x),
                            y: cursor_y + f64::from(run.line_y),
                            advance: f64::from(g.w),
                            font_size: f64::from(g.font_size),
                            line_index: para_idx,
                            bidi_level: g.level.number(),
                            x_offset_px: f64::from(g.x_offset) * f64::from(g.font_size),
                            y_offset_px: f64::from(g.y_offset) * f64::from(g.font_size),
                            is_rtl: g.level.is_rtl(),
                            run_style_index: span.run_style_index,
                            color,
                            fake_italic: g.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC),
                        });
                    }
                }
                cursor_y += char_step;
            }
        }

        let col_h = cursor_y.max(max_fs_in_col);
        max_col_h = max_col_h.max(col_h);
        cols.push(LayoutLine {
            index: para_idx,
            paragraph_index: para_idx,
            byte_start: p_start,
            byte_end: p_end,
            x: 0.0,
            y: 0.0,
            baseline_y: max_fs_in_col * 0.85,
            width: col_advance,
            height: col_h,
            ascent: max_fs_in_col * 0.85,
            descent: max_fs_in_col * 0.15,
            glyphs: col_glyphs,
            is_truncated: false,
            list_prefix,
        });
    }

    let mut truncated = false;
    if let Some(max_cols) = data.paragraph.max_lines {
        let cap = max_cols.max(1) as usize;
        if cols.len() > cap {
            cols.truncate(cap);
            truncated = true;
        }
    }

    let num_cols = cols.len().max(1);
    let content_w = (num_cols as f64) * col_advance + ((num_cols - 1) as f64) * para_spacing;
    let content_h = max_col_h.max(base_fs);
    let box_w = match data.auto_resize {
        TextAutoResize::WidthAndHeight => content_w,
        TextAutoResize::Height | TextAutoResize::None => max_width.unwrap_or(content_w),
    };
    let box_h = match data.auto_resize {
        TextAutoResize::WidthAndHeight | TextAutoResize::Height => content_h,
        TextAutoResize::None => max_height.unwrap_or(content_h),
    };

    let rtl_cols = matches!(data.paragraph.align, TextHorizontalAlign::Right);
    for (idx, col) in cols.iter_mut().enumerate() {
        col.index = idx;
        let visual_col = if rtl_cols { num_cols - 1 - idx } else { idx };
        let col_x = (visual_col as f64) * (col_advance + para_spacing);
        let col_dy = match data.paragraph.valign {
            TextVerticalAlign::Top => 0.0,
            TextVerticalAlign::Middle => ((box_h - col.height) * 0.5).max(0.0),
            TextVerticalAlign::Bottom => (box_h - col.height).max(0.0),
        };
        col.x = col_x;
        col.y = col_dy;
        for g in &mut col.glyphs {
            g.x += col_x;
            g.y += col_dy;
            g.line_index = idx;
        }
        if let Some(lp) = &mut col.list_prefix {
            lp.x = col_x + (col_advance - lp.width) * 0.5;
            lp.baseline_y += col_dy;
            for g in &mut lp.glyphs {
                g.x += lp.x;
                g.y = lp.baseline_y;
            }
        }
    }

    let decorations = build_decorations_vertical(data, &cols, preedit);
    TextLayout {
        width: box_w,
        height: box_h,
        content_width: content_w,
        content_height: content_h,
        baseline: base_fs * 0.85,
        direction: VectorTextDirection::Vertical,
        auto_resize: data.auto_resize,
        lines: cols,
        decorations,
        truncated,
        font_generation: catalog.generation(),
        content_hash,
    }
}

// ---------------------------------------------------------------------------
// Decoration bars, ellipsis, justification, list prefix, span slicing
// ---------------------------------------------------------------------------

fn shift_line_x(line: &mut LayoutLine, dx: f64) {
    line.x += dx;
    for g in &mut line.glyphs {
        g.x += dx;
    }
    if let Some(lp) = &mut line.list_prefix {
        lp.x += dx;
        for g in &mut lp.glyphs {
            g.x += dx;
        }
    }
}

fn justify_line(text: &str, line: &mut LayoutLine, extra_w: f64) {
    let mut space_indices = Vec::new();
    for (i, g) in line.glyphs.iter().enumerate() {
        if let Some(slice) = text.get(g.byte_start..g.byte_end) {
            if !slice.is_empty() && slice.chars().all(|c| c.is_whitespace()) {
                space_indices.push(i);
            }
        }
    }
    if space_indices.is_empty() {
        return;
    }
    let add_per_gap = extra_w / (space_indices.len() as f64);
    let mut gap_cursor = 0usize;
    let mut shift = 0.0_f64;
    for (i, g) in line.glyphs.iter_mut().enumerate() {
        g.x += shift;
        if gap_cursor < space_indices.len() && space_indices[gap_cursor] == i {
            shift += add_per_gap;
            gap_cursor += 1;
        }
    }
    line.width += extra_w;
}

fn shape_list_prefix(
    font_system: &mut FontSystem,
    catalog: &FontCatalog,
    prefix_text: &str,
    style: &RunStyle,
) -> ListPrefix {
    let fs = style.font_size as f32;
    let lh = (style.font_size * style.line_height).max(style.font_size * 0.6) as f32;
    let family = resolve_family_name(catalog, &style.font_family, &style.fallback_families, prefix_text);
    let color = primary_fill_color(&style.fills);
    let attrs = Attrs::new()
        .family(to_cosmic_family(&family))
        .weight(Weight(style.font_weight.clamp(100, 900)))
        .style(map_font_style(style.font_style));
    let mut buf = Buffer::new(font_system, Metrics::new(fs, lh));
    buf.set_wrap(font_system, Wrap::None);
    buf.set_size(font_system, None, None);
    buf.set_text(font_system, prefix_text, attrs, Shaping::Advanced);
    buf.shape_until_scroll(font_system, false);

    let mut glyphs = Vec::new();
    let mut width = 0.0_f64;
    for run in buf.layout_runs() {
        width = width.max(f64::from(run.line_w));
        for g in run.glyphs {
            glyphs.push(PositionedGlyph {
                byte_start: 0,
                byte_end: 0,
                font_id: g.font_id,
                glyph_id: g.glyph_id,
                x: f64::from(g.x),
                y: 0.0,
                advance: f64::from(g.w),
                font_size: f64::from(g.font_size),
                line_index: 0,
                bidi_level: g.level.number(),
                x_offset_px: f64::from(g.x_offset) * f64::from(g.font_size),
                y_offset_px: f64::from(g.y_offset) * f64::from(g.font_size),
                is_rtl: g.level.is_rtl(),
                run_style_index: None,
                color,
                fake_italic: g.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC),
            });
        }
    }
    ListPrefix {
        text: prefix_text.to_string(),
        x: 0.0,
        baseline_y: 0.0,
        width: width.max(style.font_size * 0.4),
        font_size: style.font_size,
        glyphs,
    }
}

fn append_ellipsis(
    font_system: &mut FontSystem,
    catalog: &FontCatalog,
    line: &mut LayoutLine,
    style: &RunStyle,
    max_body_width: Option<f64>,
) {
    let fs = style.font_size as f32;
    let lh = (style.font_size * style.line_height).max(style.font_size * 0.6) as f32;
    let family = resolve_family_name(catalog, &style.font_family, &style.fallback_families, "…");
    let color = primary_fill_color(&style.fills);
    let attrs = Attrs::new()
        .family(to_cosmic_family(&family))
        .weight(Weight(style.font_weight.clamp(100, 900)))
        .style(map_font_style(style.font_style));

    let mut buf = Buffer::new(font_system, Metrics::new(fs, lh));
    buf.set_wrap(font_system, Wrap::None);
    buf.set_size(font_system, None, None);
    buf.set_text(font_system, "…", attrs, Shaping::Advanced);
    buf.shape_until_scroll(font_system, false);

    let mut ell_glyphs = Vec::new();
    let mut ell_w = 0.0_f64;
    for run in buf.layout_runs() {
        ell_w = ell_w.max(f64::from(run.line_w));
        for g in run.glyphs {
            ell_glyphs.push(PositionedGlyph {
                byte_start: line.byte_end,
                byte_end: line.byte_end,
                font_id: g.font_id,
                glyph_id: g.glyph_id,
                x: f64::from(g.x),
                y: line.baseline_y,
                advance: f64::from(g.w),
                font_size: f64::from(g.font_size),
                line_index: line.index,
                bidi_level: g.level.number(),
                x_offset_px: f64::from(g.x_offset) * f64::from(g.font_size),
                y_offset_px: f64::from(g.y_offset) * f64::from(g.font_size),
                is_rtl: g.level.is_rtl(),
                run_style_index: None,
                color,
                fake_italic: g.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC),
            });
        }
    }

    if let Some(limit) = max_body_width {
        while let Some(last) = line.glyphs.last() {
            let right_edge = (last.x + last.advance) - line.x;
            if right_edge + ell_w <= limit + 0.01 {
                break;
            }
            line.glyphs.pop();
        }
    }

    let anchor_x = line
        .glyphs
        .last()
        .map(|g| g.x + g.advance)
        .unwrap_or(line.x);
    for mut g in ell_glyphs {
        g.x += anchor_x;
        line.glyphs.push(g);
    }
    line.width = line
        .glyphs
        .iter()
        .map(|g| (g.x + g.advance) - line.x)
        .fold(0.0_f64, f64::max);
    line.is_truncated = true;
}

fn build_decorations_horizontal(
    data: &VectorTextData,
    lines: &[LayoutLine],
    preedit: Option<&PreeditRange>,
) -> Vec<DecorationRect> {
    struct ActiveDecoration {
        kind: GlyphDecorationKind,
        run_style_index: Option<usize>,
        color: Color,
        x0: f64,
        x1: f64,
        y: f64,
        height: f64,
    }
    impl ActiveDecoration {
        fn into_rect(self) -> DecorationRect {
            DecorationRect {
                x: self.x0,
                y: self.y,
                width: (self.x1 - self.x0).max(0.0),
                height: self.height,
                kind: self.kind,
                run_style_index: self.run_style_index,
                color: self.color,
            }
        }
    }

    let mut rects = Vec::new();
    for line in lines {
        let mut active: Option<ActiveDecoration> = None;
        for g in &line.glyphs {
            let style = g
                .run_style_index
                .and_then(|idx| data.runs.get(idx))
                .map(|r| &r.style)
                .unwrap_or(&data.base_style);
            let kind = match style.decoration {
                TextDecoration::None => None,
                TextDecoration::Underline => Some(GlyphDecorationKind::Underline),
                TextDecoration::Strikethrough => Some(GlyphDecorationKind::Strikethrough),
            };
            if let Some(k) = kind {
                let thickness = (g.font_size * 0.065).max(1.0);
                let y = match k {
                    GlyphDecorationKind::Underline => g.y + (g.font_size * 0.12).max(1.0),
                    GlyphDecorationKind::Strikethrough => g.y - g.font_size * 0.30,
                    GlyphDecorationKind::PreeditUnderline => g.y + (g.font_size * 0.16).max(1.0),
                };
                if let Some(cur) = active.as_mut() {
                    if cur.kind == k
                        && cur.run_style_index == g.run_style_index
                        && cur.color == g.color
                        && g.x <= cur.x1 + 2.0
                    {
                        cur.x1 = cur.x1.max(g.x + g.advance);
                        continue;
                    }
                    rects.push(active.take().expect("checked some").into_rect());
                }
                active = Some(ActiveDecoration {
                    kind: k,
                    run_style_index: g.run_style_index,
                    color: g.color,
                    x0: g.x,
                    x1: g.x + g.advance,
                    y,
                    height: thickness,
                });
            } else if let Some(prev) = active.take() {
                rects.push(prev.into_rect());
            }
        }
        if let Some(prev) = active.take() {
            rects.push(prev.into_rect());
        }

        // IME preedit composition underline.
        if let Some(pre) = preedit {
            let mut p_start_x: Option<f64> = None;
            let mut p_end_x = 0.0_f64;
            let mut p_y = line.baseline_y + 2.0;
            let mut p_h = 1.5_f64;
            let mut p_color = primary_fill_color(&data.base_style.fills);
            for g in &line.glyphs {
                if g.byte_end > pre.range.start && g.byte_start < pre.range.end {
                    p_start_x = Some(p_start_x.map_or(g.x, |x0| x0.min(g.x)));
                    p_end_x = p_end_x.max(g.x + g.advance);
                    p_y = g.y + (g.font_size * 0.16).max(1.5);
                    p_h = (g.font_size * 0.075).max(1.5);
                    p_color = g.color;
                }
            }
            if let Some(x0) = p_start_x {
                rects.push(DecorationRect {
                    x: x0,
                    y: p_y,
                    width: (p_end_x - x0).max(0.0),
                    height: p_h,
                    kind: GlyphDecorationKind::PreeditUnderline,
                    run_style_index: None,
                    color: p_color,
                });
            }
        }
    }
    rects
}

fn build_decorations_vertical(
    data: &VectorTextData,
    cols: &[LayoutLine],
    preedit: Option<&PreeditRange>,
) -> Vec<DecorationRect> {
    let mut rects = Vec::new();
    for col in cols {
        for g in &col.glyphs {
            let style = g
                .run_style_index
                .and_then(|idx| data.runs.get(idx))
                .map(|r| &r.style)
                .unwrap_or(&data.base_style);
            let thickness = (g.font_size * 0.06).max(1.0);
            let top = g.y - g.font_size * 0.85;
            match style.decoration {
                TextDecoration::None => {}
                TextDecoration::Underline => rects.push(DecorationRect {
                    x: col.x + col.width - thickness,
                    y: top,
                    width: thickness,
                    height: g.font_size.max(1.0),
                    kind: GlyphDecorationKind::Underline,
                    run_style_index: g.run_style_index,
                    color: g.color,
                }),
                TextDecoration::Strikethrough => rects.push(DecorationRect {
                    x: col.x + (col.width - thickness) * 0.5,
                    y: top,
                    width: thickness,
                    height: g.font_size.max(1.0),
                    kind: GlyphDecorationKind::Strikethrough,
                    run_style_index: g.run_style_index,
                    color: g.color,
                }),
            }
            if let Some(pre) = preedit {
                if g.byte_end > pre.range.start && g.byte_start < pre.range.end {
                    rects.push(DecorationRect {
                        x: col.x + col.width - thickness,
                        y: top,
                        width: thickness.max(1.5),
                        height: g.font_size.max(1.0),
                        kind: GlyphDecorationKind::PreeditUnderline,
                        run_style_index: None,
                        color: g.color,
                    });
                }
            }
        }
    }
    rects
}

fn split_paragraphs(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for (idx, ch) in text.char_indices() {
        if ch == '\n' {
            out.push((start, idx));
            start = idx + 1;
        }
    }
    out.push((start, text.len()));
    out
}

/// Sweeps sorted `data.runs` across `range_start..range_end` so overlapping runs
/// resolve deterministically (later run overrides earlier run).
fn slice_spans_for_range(
    data: &VectorTextData,
    range_start: usize,
    range_end: usize,
) -> Vec<ResolvedSpan<'_>> {
    let text = &data.characters;
    let rs = clamp_char_boundary(text, range_start);
    let re = clamp_char_boundary(text, range_end.max(rs));
    if rs == re {
        return Vec::new();
    }

    let mut bounds = vec![rs, re];
    for run in &data.runs {
        let s = clamp_char_boundary(text, run.start);
        let e = clamp_char_boundary(text, run.end);
        if e > rs && s < re {
            bounds.push(s.clamp(rs, re));
            bounds.push(e.clamp(rs, re));
        }
    }
    bounds.sort_unstable();
    bounds.dedup();

    let mut out = Vec::new();
    for pair in bounds.windows(2) {
        let s = pair[0];
        let e = pair[1];
        if e <= s {
            continue;
        }
        let winning = data
            .runs
            .iter()
            .enumerate()
            .rev()
            .find(|(_, r)| clamp_char_boundary(text, r.start) <= s && clamp_char_boundary(text, r.end) >= e);
        match winning {
            Some((idx, run)) => out.push(ResolvedSpan {
                orig_start: s,
                orig_end: e,
                run_style_index: Some(idx),
                style: &run.style,
            }),
            None => out.push(ResolvedSpan {
                orig_start: s,
                orig_end: e,
                run_style_index: None,
                style: &data.base_style,
            }),
        }
    }
    out
}

type CasePiece = (String, usize, usize, f64, Option<Vec<usize>>);

/// Transforms a slice according to `TextCase`, tracking exact source-byte mapping
/// whenever byte offsets change.
fn apply_text_case(input: &str, orig_base: usize, case: TextCase) -> (Vec<CasePiece>, bool) {
    match case {
        TextCase::Original => (
            vec![(input.to_string(), orig_base, orig_base + input.len(), 1.0, None)],
            false,
        ),
        TextCase::Upper => {
            let mut out = String::with_capacity(input.len());
            let mut map = Vec::with_capacity(input.len());
            for (ci, ch) in input.char_indices() {
                let src = orig_base + ci;
                for up in ch.to_uppercase() {
                    let mut b = [0u8; 4];
                    let s = up.encode_utf8(&mut b);
                    out.push_str(s);
                    for _ in 0..s.len() {
                        map.push(src);
                    }
                }
            }
            (
                vec![(out, orig_base, orig_base + input.len(), 1.0, Some(map))],
                true,
            )
        }
        TextCase::Lower => {
            let mut out = String::with_capacity(input.len());
            let mut map = Vec::with_capacity(input.len());
            for (ci, ch) in input.char_indices() {
                let src = orig_base + ci;
                for lo in ch.to_lowercase() {
                    let mut b = [0u8; 4];
                    let s = lo.encode_utf8(&mut b);
                    out.push_str(s);
                    for _ in 0..s.len() {
                        map.push(src);
                    }
                }
            }
            (
                vec![(out, orig_base, orig_base + input.len(), 1.0, Some(map))],
                true,
            )
        }
        TextCase::Title => {
            let mut out = String::with_capacity(input.len());
            let mut map = Vec::with_capacity(input.len());
            let mut at_word_start = true;
            for (ci, ch) in input.char_indices() {
                let src = orig_base + ci;
                if ch.is_alphanumeric() {
                    if at_word_start {
                        for up in ch.to_uppercase() {
                            let mut b = [0u8; 4];
                            let s = up.encode_utf8(&mut b);
                            out.push_str(s);
                            for _ in 0..s.len() {
                                map.push(src);
                            }
                        }
                        at_word_start = false;
                    } else {
                        let mut b = [0u8; 4];
                        let s = ch.encode_utf8(&mut b);
                        out.push_str(s);
                        for _ in 0..s.len() {
                            map.push(src);
                        }
                    }
                } else {
                    at_word_start = true;
                    let mut b = [0u8; 4];
                    let s = ch.encode_utf8(&mut b);
                    out.push_str(s);
                    for _ in 0..s.len() {
                        map.push(src);
                    }
                }
            }
            (
                vec![(out, orig_base, orig_base + input.len(), 1.0, Some(map))],
                true,
            )
        }
        TextCase::SmallCaps => {
            let mut pieces = Vec::new();
            let mut cur_str = String::new();
            let mut cur_map = Vec::new();
            let mut cur_small = false;
            let mut cur_start = orig_base;
            let mut cur_end = orig_base;

            for (ci, ch) in input.char_indices() {
                let src = orig_base + ci;
                let src_end = src + ch.len_utf8();
                let is_small = ch.is_lowercase();
                if !cur_str.is_empty() && cur_small != is_small {
                    let scale = if cur_small { 0.8 } else { 1.0 };
                    pieces.push((
                        std::mem::take(&mut cur_str),
                        cur_start,
                        cur_end,
                        scale,
                        Some(std::mem::take(&mut cur_map)),
                    ));
                    cur_start = src;
                }
                if cur_str.is_empty() {
                    cur_start = src;
                    cur_small = is_small;
                }
                if is_small {
                    for up in ch.to_uppercase() {
                        let mut b = [0u8; 4];
                        let s = up.encode_utf8(&mut b);
                        cur_str.push_str(s);
                        for _ in 0..s.len() {
                            cur_map.push(src);
                        }
                    }
                } else {
                    let mut b = [0u8; 4];
                    let s = ch.encode_utf8(&mut b);
                    cur_str.push_str(s);
                    for _ in 0..s.len() {
                        cur_map.push(src);
                    }
                }
                cur_end = src_end;
            }
            if !cur_str.is_empty() {
                let scale = if cur_small { 0.8 } else { 1.0 };
                pieces.push((cur_str, cur_start, cur_end, scale, Some(cur_map)));
            }
            (pieces, true)
        }
    }
}

fn find_meta_for_byte(metas: &[SpanMeta], byte: usize) -> Option<&SpanMeta> {
    metas
        .iter()
        .find(|m| byte >= m.transformed_start && byte <= m.transformed_end)
}

fn resolve_family_name(
    catalog: &FontCatalog,
    primary: &str,
    fallbacks: &[String],
    text: &str,
) -> String {
    let trimmed = primary.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "sans-serif" | "sans" | "system-ui" => return "sans-serif".to_string(),
        "serif" => return "serif".to_string(),
        "monospace" | "mono" => return "monospace".to_string(),
        "cursive" => return "cursive".to_string(),
        "fantasy" => return "fantasy".to_string(),
        _ => {}
    }
    catalog
        .resolve_primary_family(primary, fallbacks, text)
        .map(str::to_string)
        .unwrap_or_else(|| "sans-serif".to_string())
}

fn to_cosmic_family(name: &str) -> Family<'_> {
    match name {
        "sans-serif" => Family::SansSerif,
        "serif" => Family::Serif,
        "monospace" => Family::Monospace,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        other => Family::Name(other),
    }
}

fn map_font_style(style: TextFontStyle) -> Style {
    match style {
        TextFontStyle::Normal => Style::Normal,
        TextFontStyle::Italic => Style::Italic,
        TextFontStyle::Oblique => Style::Oblique,
    }
}

fn primary_fill_color(fills: &[Paint]) -> Color {
    for paint in fills {
        if !paint.visible {
            continue;
        }
        let op = paint.opacity.clamp(0.0, 1.0);
        match &paint.kind {
            PaintKind::Solid { color } => {
                let [r, g, b, a] = color.to_rgba_f32();
                return Color::from_rgba_f32(r, g, b, (a * op).clamp(0.0, 1.0));
            }
            PaintKind::Gradient(grad) => {
                if let Some(stop) = grad.stops.first() {
                    let [r, g, b, a] = stop.color.to_rgba_f32();
                    return Color::from_rgba_f32(r, g, b, (a * op).clamp(0.0, 1.0));
                }
            }
            PaintKind::Image(_) | PaintKind::Pattern(_) => {}
        }
    }
    Color::from_rgba_array([0.941, 0.941, 0.961, 1.0])
}

fn sanitize_constraint(value: Option<f64>) -> Option<f64> {
    value.and_then(|v| {
        if v.is_finite() && v > 0.0 {
            Some(v.min(1_000_000.0))
        } else {
            None
        }
    })
}

fn canon_f64_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

fn hash_preedit(preedit: Option<&PreeditRange>) -> u64 {
    let Some(p) = preedit else {
        return 0;
    };
    let mut h = FnvHasher::new();
    h.write_u8(1);
    h.write_usize(p.range.start);
    h.write_usize(p.range.end);
    h.write_u8(u8::from(p.cursor_offset.is_some()));
    if let Some(c) = p.cursor_offset {
        h.write_usize(c);
    }
    h.finish()
}

fn hash_run_style(h: &mut FnvHasher, style: &RunStyle) {
    h.write_str(&style.font_family);
    h.write_usize(style.fallback_families.len());
    for f in &style.fallback_families {
        h.write_str(f);
    }
    h.write_f64(style.font_size);
    h.write_u16(style.font_weight);
    h.write_u8(match style.font_style {
        TextFontStyle::Normal => 0,
        TextFontStyle::Italic => 1,
        TextFontStyle::Oblique => 2,
    });
    h.write_f64(style.tracking);
    h.write_f64(style.line_height);
    h.write_u8(match style.decoration {
        TextDecoration::None => 0,
        TextDecoration::Underline => 1,
        TextDecoration::Strikethrough => 2,
    });
    h.write_u8(match style.text_case {
        TextCase::Original => 0,
        TextCase::Upper => 1,
        TextCase::Lower => 2,
        TextCase::Title => 3,
        TextCase::SmallCaps => 4,
    });
    let col = primary_fill_color(&style.fills);
    for c in col.to_rgba_f32() {
        h.write_u32(if c == 0.0 { 0 } else { c.to_bits() });
    }
    h.write_usize(style.variable_axes.len());
    for (k, v) in &style.variable_axes {
        h.write_str(k);
        h.write_u32(if *v == 0.0 { 0 } else { v.to_bits() });
    }
    h.write_usize(style.opentype_features.len());
    for (k, v) in &style.opentype_features {
        h.write_str(k);
        h.write_u8(u8::from(*v));
    }
}

fn hash_paragraph(h: &mut FnvHasher, p: &ParagraphStyle) {
    h.write_u8(match p.align {
        TextHorizontalAlign::Left => 0,
        TextHorizontalAlign::Center => 1,
        TextHorizontalAlign::Right => 2,
        TextHorizontalAlign::Justified => 3,
    });
    h.write_u8(match p.valign {
        TextVerticalAlign::Top => 0,
        TextVerticalAlign::Middle => 1,
        TextVerticalAlign::Bottom => 2,
    });
    h.write_u8(match p.direction {
        VectorTextDirection::Horizontal => 0,
        VectorTextDirection::Vertical => 1,
    });
    h.write_u8(match p.wrap_style {
        TextWrapStyle::Normal => 0,
        TextWrapStyle::Balance => 1,
    });
    h.write_u8(match p.list_style {
        TextListStyle::None => 0,
        TextListStyle::Bullet => 1,
        TextListStyle::Numbered => 2,
    });
    h.write_f64(p.spacing);
    h.write_f64(p.indent);
    h.write_u8(u8::from(p.max_lines.is_some()));
    if let Some(m) = p.max_lines {
        h.write_u32(m);
    }
    h.write_u8(u8::from(p.ellipsis));
    h.write_f64(p.paragraph_scale);
}

struct FnvHasher(u64);

impl FnvHasher {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.write_bytes(&[v]);
    }

    fn write_u16(&mut self, v: u16) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_usize(&mut self, v: usize) {
        self.write_bytes(&(v as u64).to_le_bytes());
    }

    fn write_f64(&mut self, v: f64) {
        self.write_bytes(&canon_f64_bits(v).to_le_bytes());
    }

    fn write_str(&mut self, s: &str) {
        self.write_usize(s.len());
        self.write_bytes(s.as_bytes());
    }

    fn finish(self) -> u64 {
        self.0
    }
}
