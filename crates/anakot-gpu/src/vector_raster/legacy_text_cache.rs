//! CPU-to-GPU typography rasterizer (`cosmic-text` + `tiny-skia`) and
//! content-hashed [`TextRasterCache`] for `StripType::Text` clips.
//!
//! Produces straight-alpha RGBA8 textures with rounded background boxes,
//! smooth radial outlines, and blurred drop shadows with decoration outset so
//! Text clips composite through `StageCompositor` in true channel order with
//! blend modes, transitions, and visual modifiers in both preview and export.

use anakot_core::{ResolvedText, TextAlign, TextDirection, TextFontStyle, TextValign};
use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent, Weight,
    Wrap,
};
use std::collections::HashMap;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

const MAX_TEX_DIM: u32 = 4096;
const DEFAULT_CACHE_CAPACITY: usize = 128;

/// Rasterized text bitmap ready to upload to `StageCompositor` as an RGBA8 texture.
#[derive(Debug, Clone)]
pub struct RasterizedText {
    /// Total texture width in pixels (core content + decoration outset).
    pub width: u32,
    /// Total texture height in pixels (core content + decoration outset).
    pub height: u32,
    /// `[outset_left, outset_top]` from texture top-left `(0, 0)` to the core
    /// text/box origin so outlines & drop shadows never shift text alignment.
    pub content_offset_xy: [f32; 2],
    /// `[core_width, core_height]` of the text + background box excluding shadow/outline outset.
    pub content_size: [f32; 2],
    /// Tightly-packed straight-alpha RGBA8 pixel buffer (`width * height * 4`).
    pub rgba: Vec<u8>,
}

struct CacheEntry {
    raster: RasterizedText,
    last_used: u64,
}

/// Content-hashed LRU cache of rasterized [`ResolvedText`] RGBA8 bitmaps backed
/// by a shared `cosmic-text` [`FontSystem`] and [`SwashCache`].
pub struct TextRasterCache {
    font_system: FontSystem,
    swash_cache: SwashCache,
    available_families: Vec<String>,
    entries: HashMap<u64, CacheEntry>,
    lru_tick: u64,
    max_entries: usize,
}

impl Default for TextRasterCache {
    fn default() -> Self {
        Self::new()
    }
}

impl TextRasterCache {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_CACHE_CAPACITY)
    }

    pub fn with_capacity(max_entries: usize) -> Self {
        let font_system = FontSystem::new();
        let available_families = collect_sorted_families(&font_system);
        Self {
            font_system,
            swash_cache: SwashCache::new(),
            available_families,
            entries: HashMap::with_capacity(max_entries.min(64)),
            lru_tick: 0,
            max_entries: max_entries.max(8),
        }
    }

    /// Alphabetically sorted unique font family names discovered on this system.
    pub fn available_font_families(&self) -> &[String] {
        &self.available_families
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Look up or rasterize `resolved` for a stage of `(max_stage_width, max_stage_height)`.
    /// Returns `None` when `resolved.content` is empty or cannot produce visible bounds.
    pub fn get_or_rasterize(
        &mut self,
        resolved: &ResolvedText,
        max_stage_width: u32,
        max_stage_height: u32,
    ) -> Option<&RasterizedText> {
        if resolved.is_empty() {
            return None;
        }
        let key = cache_key(resolved.content_hash, max_stage_width, max_stage_height);
        self.lru_tick = self.lru_tick.wrapping_add(1);
        let tick = self.lru_tick;

        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = tick;
            return self.entries.get(&key).map(|e| &e.raster);
        }

        let raster = self.rasterize_uncached(resolved, max_stage_width, max_stage_height)?;
        if self.entries.len() >= self.max_entries {
            if let Some((&oldest_key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used) {
                self.entries.remove(&oldest_key);
            }
        }
        self.entries.insert(
            key,
            CacheEntry {
                raster,
                last_used: tick,
            },
        );
        self.entries.get(&key).map(|e| &e.raster)
    }

    /// Rasterize `resolved` directly without reading or inserting into the LRU cache.
    pub fn rasterize_uncached(
        &mut self,
        resolved: &ResolvedText,
        max_stage_width: u32,
        max_stage_height: u32,
    ) -> Option<RasterizedText> {
        if resolved.is_empty() {
            return None;
        }

        let stage_w = max_stage_width.clamp(32, MAX_TEX_DIM) as f32;
        let _stage_h = max_stage_height.clamp(32, MAX_TEX_DIM) as f32;

        let font_size = resolved.font_size.clamp(4.0, 512.0);
        let line_height_px = (font_size * resolved.line_height.clamp(0.5, 4.0)).max(font_size * 0.6);
        let tracking = resolved.tracking.clamp(-100.0, 200.0);

        let family_resolved = resolve_cosmic_family(&self.available_families, &resolved.font_families);
        let family = match &family_resolved {
            ResolvedFamily::Generic(f) => *f,
            ResolvedFamily::Named(name) => Family::Name(name.as_str()),
        };
        let style = match resolved.font_style {
            TextFontStyle::Normal => Style::Normal,
            TextFontStyle::Italic => Style::Italic,
            TextFontStyle::Oblique => Style::Oblique,
        };
        let attrs = Attrs::new()
            .family(family)
            .weight(Weight(resolved.font_weight.clamp(100, 900)))
            .style(style);

        let laid_out = match resolved.direction {
            TextDirection::Horizontal => layout_horizontal(
                &mut self.font_system,
                &resolved.content,
                attrs,
                font_size,
                line_height_px,
                tracking,
                resolved.align,
                resolved
                    .wrap_width
                    .map(|w| w.clamp(20.0, stage_w * 0.98))
                    .unwrap_or_else(|| (stage_w * 0.88).max(64.0)),
            ),
            TextDirection::Vertical => layout_vertical(
                &mut self.font_system,
                &resolved.content,
                attrs,
                font_size,
                line_height_px,
                tracking,
                resolved.align,
                resolved.valign,
            ),
        };

        let text_w = laid_out.width.max(font_size * 0.35);
        let text_h = laid_out.height.max(line_height_px * 0.6);

        let pad = if resolved.box_enabled {
            resolved.box_margin.clamp(0.0, 200.0)
        } else {
            0.0
        };
        let core_w = (text_w + pad * 2.0).ceil().max(1.0);
        let core_h = (text_h + pad * 2.0).ceil().max(1.0);

        let [out_l, out_t, out_r, out_b] = resolved.decoration_outset();
        let tex_w = ((core_w + out_l + out_r).ceil() as u32).clamp(1, MAX_TEX_DIM);
        let tex_h = ((core_h + out_t + out_b).ceil() as u32).clamp(1, MAX_TEX_DIM);

        let origin_x = out_l + pad;
        let origin_y = out_t + pad;

        // 1. Rasterize all shaped glyphs into a coverage mask + optional color-emoji layer.
        let mut glyph_alpha = vec![0u8; (tex_w as usize) * (tex_h as usize)];
        let mut color_rgba: Option<Vec<u8>> = None;

        for pg in &laid_out.glyphs {
            let Some(img) = self
                .swash_cache
                .get_image(&mut self.font_system, pg.cache_key)
            else {
                continue;
            };
            let gw = img.placement.width as i32;
            let gh = img.placement.height as i32;
            if gw <= 0 || gh <= 0 {
                continue;
            }
            let dst_x0 = (origin_x + pg.x).round() as i32 + img.placement.left;
            let dst_y0 = (origin_y + pg.y).round() as i32 - img.placement.top;

            match img.content {
                SwashContent::Mask => {
                    for gy in 0..gh {
                        let py = dst_y0 + gy;
                        if py < 0 || py >= tex_h as i32 {
                            continue;
                        }
                        let row_dst = (py as usize) * (tex_w as usize);
                        let row_src = (gy as usize) * (gw as usize);
                        for gx in 0..gw {
                            let px = dst_x0 + gx;
                            if px < 0 || px >= tex_w as i32 {
                                continue;
                            }
                            let src_a = img.data[row_src + gx as usize];
                            if src_a == 0 {
                                continue;
                            }
                            let idx = row_dst + px as usize;
                            glyph_alpha[idx] = blend_alpha_u8(glyph_alpha[idx], src_a);
                        }
                    }
                }
                SwashContent::SubpixelMask => {
                    for gy in 0..gh {
                        let py = dst_y0 + gy;
                        if py < 0 || py >= tex_h as i32 {
                            continue;
                        }
                        let row_dst = (py as usize) * (tex_w as usize);
                        let row_src = (gy as usize) * (gw as usize) * 3;
                        for gx in 0..gw {
                            let px = dst_x0 + gx;
                            if px < 0 || px >= tex_w as i32 {
                                continue;
                            }
                            let s = row_src + (gx as usize) * 3;
                            if s + 2 >= img.data.len() {
                                continue;
                            }
                            let cov = ((img.data[s] as u16
                                + img.data[s + 1] as u16
                                + img.data[s + 2] as u16)
                                / 3) as u8;
                            if cov == 0 {
                                continue;
                            }
                            let idx = row_dst + px as usize;
                            glyph_alpha[idx] = blend_alpha_u8(glyph_alpha[idx], cov);
                        }
                    }
                }
                SwashContent::Color => {
                    let color_buf = color_rgba
                        .get_or_insert_with(|| vec![0u8; (tex_w as usize) * (tex_h as usize) * 4]);
                    for gy in 0..gh {
                        let py = dst_y0 + gy;
                        if py < 0 || py >= tex_h as i32 {
                            continue;
                        }
                        let row_dst = (py as usize) * (tex_w as usize);
                        let row_src = (gy as usize) * (gw as usize) * 4;
                        for gx in 0..gw {
                            let px = dst_x0 + gx;
                            if px < 0 || px >= tex_w as i32 {
                                continue;
                            }
                            let s = row_src + (gx as usize) * 4;
                            if s + 3 >= img.data.len() {
                                continue;
                            }
                            let sa = img.data[s + 3];
                            if sa == 0 {
                                continue;
                            }
                            let idx = row_dst + px as usize;
                            glyph_alpha[idx] = blend_alpha_u8(glyph_alpha[idx], sa);
                            let d = idx * 4;
                            color_buf[d] = img.data[s];
                            color_buf[d + 1] = img.data[s + 1];
                            color_buf[d + 2] = img.data[s + 2];
                            color_buf[d + 3] = sa;
                        }
                    }
                }
            }
        }

        // 2. Composite layers in painter's order onto a tiny-skia Pixmap (premultiplied RGBA).
        let mut pixmap = Pixmap::new(tex_w, tex_h)?;

        // 2a. Rounded background box (behind shadow, outline, and fill).
        if resolved.box_enabled && resolved.box_color[3] > 0.001 {
            let max_r = (core_w.min(core_h) * 0.5).max(0.0);
            let r = resolved.box_roundness.clamp(0.0, max_r);
            if let Some(path) = build_rounded_rect_path(out_l, out_t, core_w, core_h, r) {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(Color::from_rgba(
                    resolved.box_color[0],
                    resolved.box_color[1],
                    resolved.box_color[2],
                    resolved.box_color[3],
                )?);
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }

        // 2b. Optional outline dilation mask (reused by shadow if both are active).
        let outline_mask = if resolved.outline_enabled && resolved.outline_width > 0.01 {
            Some(dilate_mask(
                &glyph_alpha,
                tex_w as usize,
                tex_h as usize,
                resolved.outline_width,
            ))
        } else {
            None
        };

        // 2c. Blurred / spread drop shadow.
        if resolved.shadow_enabled {
            let base_mask = outline_mask.as_deref().unwrap_or(&glyph_alpha);
            let mut shadow_mask = if resolved.shadow_width > 0.01 {
                dilate_mask(base_mask, tex_w as usize, tex_h as usize, resolved.shadow_width)
            } else {
                base_mask.to_vec()
            };
            if resolved.shadow_blur > 0.01 {
                blur_mask_gaussian_approx(
                    &mut shadow_mask,
                    tex_w as usize,
                    tex_h as usize,
                    resolved.shadow_blur,
                );
            }
            let sdx = resolved.shadow_offset[0].round() as i32;
            let sdy = resolved.shadow_offset[1].round() as i32;
            composite_mask_over_pixmap(
                &mut pixmap,
                &shadow_mask,
                tex_w as usize,
                tex_h as usize,
                sdx,
                sdy,
                resolved.shadow_color,
            );
        }

        // 2d. Crisp radial outline stroke.
        if let Some(ref omask) = outline_mask {
            composite_mask_over_pixmap(
                &mut pixmap,
                omask,
                tex_w as usize,
                tex_h as usize,
                0,
                0,
                resolved.outline_color,
            );
        }

        // 2e. Foreground text fill (monochrome glyph mask + optional color glyphs).
        composite_mask_over_pixmap(
            &mut pixmap,
            &glyph_alpha,
            tex_w as usize,
            tex_h as usize,
            0,
            0,
            resolved.color,
        );
        if let Some(ref cbuf) = color_rgba {
            composite_straight_rgba_over_pixmap(
                &mut pixmap,
                cbuf,
                resolved.color[3].clamp(0.0, 1.0),
            );
        }

        let rgba = unpremultiply_pixmap(&pixmap);
        Some(RasterizedText {
            width: tex_w,
            height: tex_h,
            content_offset_xy: [out_l, out_t],
            content_size: [core_w, core_h],
            rgba,
        })
    }
}

/// Compute `[x, y, width, height]` in project stage coordinates for uploading
/// and compositing a [`RasterizedText`] layer with clip transform offset `offset_xy`.
///
/// Alignment is anchored to the core text/box bounds (`content_size`), subtracting
/// `content_offset_xy` so adding shadow or outline outset never shifts the text.
pub fn compute_text_stage_quad(
    resolved: &ResolvedText,
    raster: &RasterizedText,
    stage_w: f32,
    stage_h: f32,
    offset_xy: [f32; 2],
) -> [f32; 4] {
    let [core_x, core_y, _, _] =
        compute_text_core_bounds(resolved, raster.content_size, stage_w, stage_h, offset_xy);
    [
        core_x - raster.content_offset_xy[0],
        core_y - raster.content_offset_xy[1],
        raster.width as f32,
        raster.height as f32,
    ]
}

/// Compute `[core_x, core_y, core_w, core_h]` in project stage coordinates for
/// selection frames and inline canvas text editing.
pub fn compute_text_core_bounds(
    resolved: &ResolvedText,
    content_size: [f32; 2],
    stage_w: f32,
    stage_h: f32,
    offset_xy: [f32; 2],
) -> [f32; 4] {
    let cw = content_size[0].max(1.0);
    let ch = content_size[1].max(1.0);
    let core_x = match resolved.align {
        TextAlign::Left => stage_w * 0.08 + offset_xy[0],
        TextAlign::Center => (stage_w - cw) * 0.5 + offset_xy[0],
        TextAlign::Right => stage_w * 0.92 - cw + offset_xy[0],
    };
    let core_y = match resolved.valign {
        TextValign::Top => stage_h * 0.08 + offset_xy[1],
        TextValign::Middle => (stage_h - ch) * 0.5 + offset_xy[1],
        TextValign::Bottom => stage_h * 0.88 - ch + offset_xy[1],
    };
    [core_x, core_y, cw, ch]
}

// ---------------------------------------------------------------------------
// Internal Layout & Shaping Helpers
// ---------------------------------------------------------------------------

enum ResolvedFamily {
    Generic(Family<'static>),
    Named(String),
}

struct PositionedGlyph {
    cache_key: cosmic_text::CacheKey,
    x: f32,
    y: f32,
}

struct LaidOutGlyphs {
    glyphs: Vec<PositionedGlyph>,
    width: f32,
    height: f32,
}

fn collect_sorted_families(font_system: &FontSystem) -> Vec<String> {
    let mut fams: Vec<String> = font_system
        .db()
        .faces()
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect();
    fams.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()).then_with(|| a.cmp(b)));
    fams.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    fams
}

fn resolve_cosmic_family(available: &[String], requested: &[String]) -> ResolvedFamily {
    for raw in requested {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "sans-serif" | "sans" | "system-ui" => return ResolvedFamily::Generic(Family::SansSerif),
            "serif" => return ResolvedFamily::Generic(Family::Serif),
            "monospace" | "mono" => return ResolvedFamily::Generic(Family::Monospace),
            "cursive" => return ResolvedFamily::Generic(Family::Cursive),
            "fantasy" => return ResolvedFamily::Generic(Family::Fantasy),
            _ => {}
        }
        if let Some(found) = available.iter().find(|f| f.eq_ignore_ascii_case(trimmed)) {
            return ResolvedFamily::Named(found.clone());
        }
    }
    ResolvedFamily::Generic(Family::SansSerif)
}

#[allow(clippy::too_many_arguments)]
fn layout_horizontal(
    font_system: &mut FontSystem,
    content: &str,
    attrs: Attrs<'_>,
    font_size: f32,
    line_height_px: f32,
    tracking: f32,
    align: TextAlign,
    wrap_width: f32,
) -> LaidOutGlyphs {
    let metrics = Metrics::new(font_size, line_height_px);
    let mut buffer = Buffer::new(font_system, metrics);
    buffer.set_wrap(font_system, Wrap::WordOrGlyph);
    buffer.set_size(font_system, Some(wrap_width), None);
    buffer.set_text(font_system, content, attrs, Shaping::Advanced);
    buffer.shape_until_scroll(font_system, false);

    struct LineRun {
        line_y: f32,
        width: f32,
        glyphs: Vec<(cosmic_text::CacheKey, f32, f32)>,
    }

    let mut runs = Vec::new();
    let mut max_w = 0.0_f32;
    let mut max_h = 0.0_f32;

    for run in buffer.layout_runs() {
        let mut line_glyphs = Vec::with_capacity(run.glyphs.len());
        let mut tracked_w = run.line_w;
        if run.glyphs.len() > 1 && tracking.abs() > 1e-4 {
            tracked_w = (tracked_w + (run.glyphs.len() - 1) as f32 * tracking).max(0.0);
        }
        for (idx, glyph) in run.glyphs.iter().enumerate() {
            let phys = glyph.physical((0.0, 0.0), 1.0);
            let gx = phys.x as f32 + idx as f32 * tracking;
            let gy = run.line_y + phys.y as f32;
            line_glyphs.push((phys.cache_key, gx, gy));
        }
        max_w = max_w.max(tracked_w);
        max_h = max_h.max(run.line_top + run.line_height);
        runs.push(LineRun {
            line_y: run.line_y,
            width: tracked_w,
            glyphs: line_glyphs,
        });
    }

    let block_w = max_w.max(font_size * 0.35);
    let mut glyphs = Vec::new();
    for lr in runs {
        let _ = lr.line_y;
        let align_dx = match align {
            TextAlign::Left => 0.0,
            TextAlign::Center => ((block_w - lr.width) * 0.5).max(0.0),
            TextAlign::Right => (block_w - lr.width).max(0.0),
        };
        for (cache_key, gx, gy) in lr.glyphs {
            glyphs.push(PositionedGlyph {
                cache_key,
                x: gx + align_dx,
                y: gy,
            });
        }
    }

    LaidOutGlyphs {
        glyphs,
        width: block_w,
        height: max_h.max(line_height_px),
    }
}

/// Top-to-bottom stacked vertical text layout. Newlines create parallel columns.
#[allow(clippy::too_many_arguments)]
fn layout_vertical(
    font_system: &mut FontSystem,
    content: &str,
    attrs: Attrs<'_>,
    font_size: f32,
    line_height_px: f32,
    tracking: f32,
    align: TextAlign,
    valign: TextValign,
) -> LaidOutGlyphs {
    let col_advance = line_height_px.max(font_size * 0.9);
    let char_step = (font_size * 1.05 + tracking).max(font_size * 0.45);
    let lines: Vec<&str> = content.split('\n').collect();
    let num_cols = lines.len().max(1);

    struct ColData {
        height: f32,
        glyphs: Vec<(cosmic_text::CacheKey, f32, f32)>,
    }

    let mut cols = Vec::with_capacity(num_cols);
    let mut max_col_h = 0.0_f32;
    let metrics = Metrics::new(font_size, font_size * 1.2);

    for line in &lines {
        let mut col_glyphs = Vec::new();
        let mut cursor_y = 0.0_f32;
        for ch in line.chars() {
            if ch == '\r' {
                continue;
            }
            if ch.is_whitespace() {
                cursor_y += char_step * 0.72;
                continue;
            }
            let mut s = [0u8; 4];
            let ch_str = ch.encode_utf8(&mut s);
            let mut buf = Buffer::new(font_system, metrics);
            buf.set_wrap(font_system, Wrap::None);
            buf.set_size(font_system, Some(font_size * 4.0), None);
            buf.set_text(font_system, ch_str, attrs, Shaping::Advanced);
            buf.shape_until_scroll(font_system, false);

            for run in buf.layout_runs() {
                let lw = run.line_w.max(font_size * 0.25);
                let center_dx = (col_advance - lw) * 0.5;
                for glyph in run.glyphs {
                    let phys = glyph.physical((0.0, 0.0), 1.0);
                    let gx = center_dx + phys.x as f32;
                    let gy = cursor_y + run.line_y + phys.y as f32;
                    col_glyphs.push((phys.cache_key, gx, gy));
                }
            }
            cursor_y += char_step;
        }
        let col_h = cursor_y.max(font_size);
        max_col_h = max_col_h.max(col_h);
        cols.push(ColData {
            height: col_h,
            glyphs: col_glyphs,
        });
    }

    let total_w = (num_cols as f32 * col_advance).max(col_advance);
    let total_h = max_col_h.max(font_size);
    let rtl_cols = matches!(align, TextAlign::Right);

    let mut glyphs = Vec::new();
    for (col_idx, col) in cols.into_iter().enumerate() {
        let visual_col = if rtl_cols {
            num_cols - 1 - col_idx
        } else {
            col_idx
        };
        let col_x = visual_col as f32 * col_advance;
        let col_dy = match valign {
            TextValign::Top => 0.0,
            TextValign::Middle => ((total_h - col.height) * 0.5).max(0.0),
            TextValign::Bottom => (total_h - col.height).max(0.0),
        };
        for (cache_key, gx, gy) in col.glyphs {
            glyphs.push(PositionedGlyph {
                cache_key,
                x: col_x + gx,
                y: col_dy + gy,
            });
        }
    }

    LaidOutGlyphs {
        glyphs,
        width: total_w,
        height: total_h,
    }
}

// ---------------------------------------------------------------------------
// Internal Pixel Processing: Rounded Rect, Radial Dilation, Blur, Compositing
// ---------------------------------------------------------------------------

fn build_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.clamp(0.0, w.min(h) * 0.5);
    let mut pb = PathBuilder::new();
    if r <= 0.01 {
        pb.move_to(x, y);
        pb.line_to(x + w, y);
        pb.line_to(x + w, y + h);
        pb.line_to(x, y + h);
        pb.close();
        return pb.finish();
    }
    // Cubic Bezier approximation for circular 90-degree arcs: k = 4*(sqrt(2)-1)/3.
    let k = r * 0.552_284_8;
    let x0 = x;
    let y0 = y;
    let x1 = x + w;
    let y1 = y + h;

    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

/// Circular anti-aliased morphological dilation of a single-channel alpha mask.
/// Uses subpixel-weighted scatter for small radii (`<= 6px`) and an exact linear-time
/// 2-pass Euclidean Distance Transform (Felzenszwalb-Huttenlocher) for large radii.
fn dilate_mask(src: &[u8], w: usize, h: usize, radius: f32) -> Vec<u8> {
    let r = radius.clamp(0.0, 64.0);
    if r <= 0.01 || w == 0 || h == 0 {
        return src.to_vec();
    }

    if r <= 6.0 {
        let ir = r.ceil() as i32;
        let mut offsets: Vec<(i32, i32, f32)> = Vec::new();
        for dy in -ir..=ir {
            for dx in -ir..=ir {
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                let weight = (r + 0.5 - dist).clamp(0.0, 1.0);
                if weight > 0.0 {
                    offsets.push((dx, dy, weight));
                }
            }
        }
        let mut out = vec![0u8; w * h];
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let a = src[row + x];
                if a == 0 {
                    continue;
                }
                let af = a as f32;
                for &(dx, dy, weight) in &offsets {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let val = (af * weight).round() as u8;
                    let di = (ny as usize) * w + (nx as usize);
                    if val > out[di] {
                        out[di] = val;
                    }
                }
            }
        }
        return out;
    }

    // Exact O(W * H) squared Euclidean Distance Transform for larger radii.
    const INF: f32 = 1e12;
    let mut f = vec![INF; w * h];
    for i in 0..(w * h) {
        if src[i] >= 96 {
            f[i] = 0.0;
        }
    }

    let max_dim = w.max(h);
    let mut v = vec![0usize; max_dim];
    let mut z = vec![0.0_f32; max_dim + 1];
    let mut tmp = vec![0.0_f32; max_dim];

    // Pass 1: columns
    let mut col_out = vec![INF; w * h];
    for x in 0..w {
        for y in 0..h {
            tmp[y] = f[y * w + x];
        }
        edt_1d(&tmp[..h], &mut v, &mut z, |y, val| {
            col_out[y * w + x] = val;
        });
    }

    // Pass 2: rows
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let row = y * w;
        edt_1d(&col_out[row..row + w], &mut v, &mut z, |x, dist_sq| {
            let dist = dist_sq.sqrt();
            let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
            let a = (cov * 255.0).round() as u8;
            out[row + x] = a.max(src[row + x]);
        });
    }
    out
}

fn edt_1d<F: FnMut(usize, f32)>(f: &[f32], v: &mut [usize], z: &mut [f32], mut write: F) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;

    for q in 1..n {
        let fq = f[q];
        let qf = q as f32;
        loop {
            let vk = v[k];
            let vkf = vk as f32;
            let s = ((fq + qf * qf) - (f[vk] + vkf * vkf)) / (2.0 * (qf - vkf));
            if s <= z[k] {
                if k == 0 {
                    v[0] = q;
                    z[1] = f32::INFINITY;
                    break;
                }
                k -= 1;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
    }

    let mut idx = 0usize;
    for q in 0..n {
        let qf = q as f32;
        while z[idx + 1] < qf {
            idx += 1;
        }
        let d = qf - v[idx] as f32;
        write(q, d * d + f[v[idx]]);
    }
}

/// Fast separable 3-pass box blur approximating a Gaussian kernel of sigma = `radius`.
fn blur_mask_gaussian_approx(mask: &mut [u8], w: usize, h: usize, sigma: f32) {
    if w == 0 || h == 0 || sigma <= 0.1 {
        return;
    }
    // Derive 3 box widths for a close Gaussian approximation.
    let w_ideal = ((12.0 * sigma * sigma / 3.0) + 1.0).sqrt();
    let mut wl = w_ideal.floor() as usize;
    if wl.is_multiple_of(2) {
        wl = wl.saturating_sub(1);
    }
    let wl = wl.max(1);
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma
        - (3 * wl * wl + 4 * 3 * wl + 3 * 4) as f32)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round().clamp(0.0, 3.0) as usize;

    let mut scratch = vec![0u8; w * h];
    for pass in 0..3 {
        let box_w = if pass < m { wl } else { wu };
        let r = (box_w - 1) / 2;
        if r == 0 {
            continue;
        }
        box_blur_h(mask, &mut scratch, w, h, r);
        box_blur_v(&scratch, mask, w, h, r);
    }
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let win = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w;
        let first = src[row] as u32;
        let last = src[row + w - 1] as u32;
        let mut acc = first * (r as u32 + 1);
        for x in 0..r {
            acc += src[row + x.min(w - 1)] as u32;
        }
        for x in 0..w {
            let add_x = (x + r).min(w - 1);
            acc += src[row + add_x] as u32;
            let rem = if x > r { src[row + x - r - 1] as u32 } else { first };
            acc -= rem;
            let _ = last;
            dst[row + x] = ((acc + win / 2) / win).min(255) as u8;
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let win = (2 * r + 1) as u32;
    for x in 0..w {
        let first = src[x] as u32;
        let mut acc = first * (r as u32 + 1);
        for y in 0..r {
            acc += src[y.min(h - 1) * w + x] as u32;
        }
        for y in 0..h {
            let add_y = (y + r).min(h - 1);
            acc += src[add_y * w + x] as u32;
            let rem = if y > r {
                src[(y - r - 1) * w + x] as u32
            } else {
                first
            };
            acc -= rem;
            dst[y * w + x] = ((acc + win / 2) / win).min(255) as u8;
        }
    }
}

fn blend_alpha_u8(dst: u8, src: u8) -> u8 {
    let d = dst as u16;
    let s = src as u16;
    (s + ((d * (255 - s) + 127) / 255)).min(255) as u8
}

/// Porter-Duff SourceOver composite of a shifted single-channel coverage mask tinted
/// with straight-alpha `color` onto a premultiplied `tiny_skia::Pixmap`.
fn composite_mask_over_pixmap(
    pixmap: &mut Pixmap,
    mask: &[u8],
    w: usize,
    h: usize,
    offset_x: i32,
    offset_y: i32,
    color: [f32; 4],
) {
    let ca = color[3].clamp(0.0, 1.0);
    if ca <= 0.001 {
        return;
    }
    let cr = color[0].clamp(0.0, 1.0);
    let cg = color[1].clamp(0.0, 1.0);
    let cb = color[2].clamp(0.0, 1.0);
    let dst_data = pixmap.data_mut();

    for y in 0..h {
        let dy = y as i32 + offset_y;
        if dy < 0 || dy >= h as i32 {
            continue;
        }
        let src_row = y * w;
        let dst_row = (dy as usize) * w;
        for x in 0..w {
            let cov = mask[src_row + x];
            if cov == 0 {
                continue;
            }
            let dx = x as i32 + offset_x;
            if dx < 0 || dx >= w as i32 {
                continue;
            }
            let sa = (cov as f32 / 255.0) * ca;
            let sr = cr * sa;
            let sg = cg * sa;
            let sb = cb * sa;
            let inv = 1.0 - sa;

            let i = (dst_row + dx as usize) * 4;
            let dr = dst_data[i] as f32 / 255.0;
            let dg = dst_data[i + 1] as f32 / 255.0;
            let db = dst_data[i + 2] as f32 / 255.0;
            let da = dst_data[i + 3] as f32 / 255.0;

            dst_data[i] = ((sr + dr * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
            dst_data[i + 1] = ((sg + dg * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
            dst_data[i + 2] = ((sb + db * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
            dst_data[i + 3] = ((sa + da * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

fn composite_straight_rgba_over_pixmap(pixmap: &mut Pixmap, src: &[u8], opacity: f32) {
    let dst_data = pixmap.data_mut();
    for (dst_px, src_px) in dst_data
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        let sa = (src_px[3] as f32 / 255.0) * opacity;
        if sa <= 0.001 {
            continue;
        }
        let sr = (src_px[0] as f32 / 255.0) * sa;
        let sg = (src_px[1] as f32 / 255.0) * sa;
        let sb = (src_px[2] as f32 / 255.0) * sa;
        let inv = 1.0 - sa;

        let dr = dst_px[0] as f32 / 255.0;
        let dg = dst_px[1] as f32 / 255.0;
        let db = dst_px[2] as f32 / 255.0;
        let da = dst_px[3] as f32 / 255.0;

        dst_px[0] = ((sr + dr * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
        dst_px[1] = ((sg + dg * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
        dst_px[2] = ((sb + db * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
        dst_px[3] = ((sa + da * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}

fn unpremultiply_pixmap(pixmap: &Pixmap) -> Vec<u8> {
    let src = pixmap.data();
    let mut out = vec![0u8; src.len()];
    for (dst_px, src_px) in out
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        let a = src_px[3];
        if a == 0 {
            dst_px.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            dst_px.copy_from_slice(src_px);
        } else {
            let af = a as f32 / 255.0;
            dst_px[0] = ((src_px[0] as f32 / af).min(255.0)).round() as u8;
            dst_px[1] = ((src_px[1] as f32 / af).min(255.0)).round() as u8;
            dst_px[2] = ((src_px[2] as f32 / af).min(255.0)).round() as u8;
            dst_px[3] = a;
        }
    }
    out
}

fn cache_key(content_hash: u64, max_w: u32, max_h: u32) -> u64 {
    let mut k = content_hash;
    k ^= ((max_w as u64) << 32) | (max_h as u64);
    k = k.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    k ^ (k >> 30)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::{resolve_text_for_clip, Clip, TextOutline, TextShadow, TextStripData, TrackKind};

    fn sample_resolved(
        text: &str,
        dir: TextDirection,
        box_enabled: bool,
        outline_w: f32,
        shadow_blur: f32,
    ) -> ResolvedText {
        let mut clip = Clip::new("t1", "v1", TrackKind::Video, "Text", 0.0, 5.0);
        clip.text = Some(TextStripData {
            text: text.to_string(),
            size: 48.0,
            color: "#ffffff".to_string(),
            align: TextAlign::Center,
            valign: Some(TextValign::Middle),
            wrap_width: None,
            outline: if outline_w > 0.0 {
                Some(TextOutline {
                    width: outline_w as f64,
                    color: "#ff2244".to_string(),
                })
            } else {
                None
            },
            shadow: if shadow_blur > 0.0 {
                Some(TextShadow {
                    dx: 4.0,
                    dy: 4.0,
                    blur: shadow_blur as f64,
                    color: "#000000cc".to_string(),
                })
            } else {
                None
            },
            font_family: Some("Sans-Serif".to_string()),
            bold: None,
            italic: None,
            box_enabled: Some(box_enabled),
            box_color: Some("#224488cc".to_string()),
            box_margin: Some(12.0),
            font_families: None,
            font_style: Some(TextFontStyle::Normal),
            font_weight: Some(700),
            tracking: Some(2.0),
            line_height: Some(1.25),
            direction: Some(dir),
            background_roundness: Some(10.0),
            shadow_distance: if shadow_blur > 0.0 { Some(6.0) } else { None },
            shadow_direction_degrees: Some(45.0),
            shadow_width: Some(1.0),
        });
        resolve_text_for_clip(&clip, 0.0, None).unwrap()
    }

    #[test]
    fn horizontal_text_with_box_outline_and_shadow_rasterizes_non_empty() {
        let mut cache = TextRasterCache::new();
        let resolved = sample_resolved("ANAKOT STUDIO", TextDirection::Horizontal, true, 3.0, 4.0);
        let raster = cache
            .get_or_rasterize(&resolved, 1280, 720)
            .expect("should rasterize horizontal text");
        assert!(raster.width > 40 && raster.height > 30);
        assert_eq!(raster.rgba.len(), (raster.width * raster.height * 4) as usize);
        assert!(raster.content_offset_xy[0] > 4.0 && raster.content_offset_xy[1] > 4.0);
        let opaque_px = raster.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).count();
        assert!(opaque_px > 200, "expected visible rendered pixels, got {opaque_px}");
        // Verify cache hit on second call
        assert_eq!(cache.len(), 1);
        let _ = cache.get_or_rasterize(&resolved, 1280, 720).unwrap();
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn vertical_text_is_taller_than_wide_and_renders_pixels() {
        let mut cache = TextRasterCache::new();
        let resolved = sample_resolved("VERTICAL", TextDirection::Vertical, false, 0.0, 0.0);
        let raster = cache
            .get_or_rasterize(&resolved, 1280, 720)
            .expect("should rasterize vertical text");
        assert!(
            raster.height > raster.width * 2,
            "vertical stack should be taller than wide: {}x{}",
            raster.width,
            raster.height
        );
        let visible_px = raster.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 60).count();
        assert!(visible_px > 100, "expected visible vertical glyph pixels, got {visible_px}");
    }

    #[test]
    fn stage_quad_anchor_stays_stable_when_shadow_outset_changes() {
        let mut cache = TextRasterCache::new();
        let plain = sample_resolved("Stable", TextDirection::Horizontal, false, 0.0, 0.0);
        let shadowed = sample_resolved("Stable", TextDirection::Horizontal, false, 4.0, 8.0);
        let r_plain = cache.rasterize_uncached(&plain, 1920, 1080).unwrap();
        let r_shadow = cache.rasterize_uncached(&shadowed, 1920, 1080).unwrap();

        let core_plain = compute_text_core_bounds(&plain, r_plain.content_size, 1920.0, 1080.0, [0.0, 0.0]);
        let core_shadow = compute_text_core_bounds(&shadowed, r_shadow.content_size, 1920.0, 1080.0, [0.0, 0.0]);
        assert!((core_plain[0] - core_shadow[0]).abs() < 1.0);
        assert!((core_plain[1] - core_shadow[1]).abs() < 1.0);
        let quad_shadow = compute_text_stage_quad(&shadowed, &r_shadow, 1920.0, 1080.0, [0.0, 0.0]);
        assert!(quad_shadow[0] < core_shadow[0], "shadow outset should shift quad left");
        assert!(quad_shadow[1] < core_shadow[1], "shadow outset should shift quad up");
    }
}
