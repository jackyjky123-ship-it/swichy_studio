//! Glyph outline extraction to `kurbo::BezPath` (re-exported via `anakot_vector::BezPath`)
//! using `skrifa`, with variable font axis instantiation and color-emoji PNG strike
//! fallback via `cosmic_text::SwashCache`.

use crate::layout::{DecorationRect, PositionedGlyph, TextLayout};
use anakot_core::{RunStyle, VectorTextData};
use anakot_vector::{sanitize_f32, Affine, BezPath, Color, Point};
use cosmic_text::{fontdb, CacheKey, CacheKeyFlags, FontSystem, SwashCache, SwashContent};
use skrifa::{
    instance::{Location, Size},
    outline::{DrawSettings, OutlinePen},
    FontRef, GlyphId, MetadataProvider, Tag,
};

/// Horizontal skew tangent for synthesized 14-degree oblique/italic outlines.
const FAKE_ITALIC_SKEW_X: f64 = -0.249_328;

/// Extracted vector outline for a single shaped glyph in node-local y-down coordinates.
#[derive(Debug, Clone)]
pub struct GlyphOutline {
    pub byte_start: usize,
    pub byte_end: usize,
    pub font_id: fontdb::ID,
    pub glyph_id: u16,
    pub path: BezPath,
    pub color: Color,
    pub run_style_index: Option<usize>,
    pub font_size: f64,
    pub is_color_glyph: bool,
}

/// Extracted color-emoji / bitmap PNG strike fallback for glyphs without scalable outlines.
#[derive(Debug, Clone)]
pub struct ColorEmojiStrike {
    pub byte_start: usize,
    pub byte_end: usize,
    pub font_id: fontdb::ID,
    pub glyph_id: u16,
    /// Top-left destination X in node-local pixels.
    pub x: i32,
    /// Top-left destination Y in node-local pixels.
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Straight-alpha RGBA8 pixel buffer (`width * height * 4`).
    pub rgba: Vec<u8>,
}

/// Combined vector outlines, color-emoji strikes, and line decorations for a [`TextLayout`].
#[derive(Debug, Clone, Default)]
pub struct ExtractedTextOutlines {
    pub glyphs: Vec<GlyphOutline>,
    pub color_emojis: Vec<ColorEmojiStrike>,
    pub decorations: Vec<DecorationRect>,
}

impl ExtractedTextOutlines {
    /// Merges all scalable glyph outlines into one [`BezPath`] (suitable for `shape.flatten`).
    pub fn combined_path(&self) -> BezPath {
        let mut combined = BezPath::new();
        for glyph in &self.glyphs {
            for el in glyph.path.elements() {
                combined.push(*el);
            }
        }
        combined
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.color_emojis.is_empty()
    }
}

/// Adapter converting `skrifa` font-space (y-up) outline callbacks into a node-local
/// y-down [`BezPath`].
struct KurboOutlinePen {
    path: BezPath,
    origin_x: f64,
    origin_y: f64,
}

impl KurboOutlinePen {
    fn new(origin_x: f64, origin_y: f64) -> Self {
        Self {
            path: BezPath::new(),
            origin_x,
            origin_y,
        }
    }

    #[inline]
    fn map(&self, x: f32, y: f32) -> Point {
        Point::new(self.origin_x + f64::from(x), self.origin_y - f64::from(y))
    }
}

impl OutlinePen for KurboOutlinePen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.map(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.map(x, y));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.path.quad_to(self.map(cx0, cy0), self.map(x, y));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.path
            .curve_to(self.map(cx0, cy0), self.map(cx1, cy1), self.map(x, y));
    }

    fn close(&mut self) {
        self.path.close_path();
    }
}

/// Extracts vector glyph outlines (via `skrifa`) and color-emoji strikes (via `SwashCache`)
/// for every positioned glyph in `layout`.
pub fn extract_text_outlines(
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    data: &VectorTextData,
    layout: &TextLayout,
) -> ExtractedTextOutlines {
    let mut out = ExtractedTextOutlines {
        glyphs: Vec::new(),
        color_emojis: Vec::new(),
        decorations: layout.decorations.clone(),
    };

    for line in &layout.lines {
        if let Some(prefix) = &line.list_prefix {
            for pg in &prefix.glyphs {
                extract_glyph(font_system, swash_cache, pg, &data.base_style, &mut out);
            }
        }
        for pg in &line.glyphs {
            let style = pg
                .run_style_index
                .and_then(|idx| data.runs.get(idx))
                .map(|r| &r.style)
                .unwrap_or(&data.base_style);
            extract_glyph(font_system, swash_cache, pg, style, &mut out);
        }
    }

    out
}

/// Extracts a single glyph outline from `font_system` at `(origin_x, origin_y)` (baseline, y-down),
/// instantiating any requested OpenType variation axes through `skrifa`.
pub fn extract_single_glyph_outline(
    font_system: &FontSystem,
    font_id: fontdb::ID,
    glyph_id: u16,
    font_size: f32,
    variable_axes: &[(&str, f32)],
    origin: (f64, f64),
    fake_italic: bool,
) -> Option<BezPath> {
    let size = sanitize_f32(font_size, 16.0, 0.5, 1024.0);
    font_system
        .db()
        .with_face_data(font_id, |bytes, face_index| {
            let font = FontRef::from_index(bytes, face_index).ok()?;
            let gid = GlyphId::from(glyph_id);
            let outline = font.outline_glyphs().get(gid)?;
            let location = build_variation_location(&font, None, variable_axes);
            let mut pen = KurboOutlinePen::new(0.0, 0.0);
            outline
                .draw(DrawSettings::unhinted(Size::new(size), &location), &mut pen)
                .ok()?;
            if pen.path.elements().is_empty() {
                return None;
            }
            let mut path = pen.path;
            if fake_italic {
                let skew = Affine::new([1.0, 0.0, FAKE_ITALIC_SKEW_X, 1.0, 0.0, 0.0]);
                path.apply_affine(skew);
            }
            path.apply_affine(Affine::translate(origin));
            Some(path)
        })
        .flatten()
}

fn extract_glyph(
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    pg: &PositionedGlyph,
    style: &RunStyle,
    out: &mut ExtractedTextOutlines,
) {
    let origin_x = pg.x + pg.x_offset_px;
    let origin_y = pg.y - pg.y_offset_px;
    let font_size = sanitize_f32(pg.font_size as f32, 16.0, 0.5, 1024.0);
    let axes_owned: Vec<(&str, f32)> = style
        .variable_axes
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();

    let (is_color_table, outline_opt) = font_system
        .db()
        .with_face_data(pg.font_id, |bytes, face_index| {
            let Ok(font) = FontRef::from_index(bytes, face_index) else {
                return (false, None);
            };
            let gid = GlyphId::from(pg.glyph_id);
            let is_colr = font.color_glyphs().get(gid).is_some();
            if is_colr {
                return (true, None);
            }
            let Some(outline) = font.outline_glyphs().get(gid) else {
                return (false, None);
            };
            let location = build_variation_location(&font, Some(style.font_weight), &axes_owned);
            let mut pen = KurboOutlinePen::new(0.0, 0.0);
            if outline
                .draw(DrawSettings::unhinted(Size::new(font_size), &location), &mut pen)
                .is_err()
            {
                return (false, None);
            }
            if pen.path.elements().is_empty() {
                return (false, None);
            }
            let mut path = pen.path;
            if pg.fake_italic {
                path.apply_affine(Affine::new([1.0, 0.0, FAKE_ITALIC_SKEW_X, 1.0, 0.0, 0.0]));
            }
            path.apply_affine(Affine::translate((origin_x, origin_y)));
            (false, Some(path))
        })
        .unwrap_or((false, None));

    if let Some(path) = outline_opt {
        out.glyphs.push(GlyphOutline {
            byte_start: pg.byte_start,
            byte_end: pg.byte_end,
            font_id: pg.font_id,
            glyph_id: pg.glyph_id,
            path,
            color: pg.color,
            run_style_index: pg.run_style_index,
            font_size: pg.font_size,
            is_color_glyph: false,
        });
        return;
    }

    // Color-emoji / bitmap strike fallback via `SwashCache`.
    let flags = if pg.fake_italic {
        CacheKeyFlags::FAKE_ITALIC
    } else {
        CacheKeyFlags::empty()
    };
    let (cache_key, ix, iy) = CacheKey::new(
        pg.font_id,
        pg.glyph_id,
        font_size,
        (origin_x as f32, origin_y as f32),
        flags,
    );
    if let Some(img) = swash_cache.get_image(font_system, cache_key) {
        if matches!(img.content, SwashContent::Color)
            && img.placement.width > 0
            && img.placement.height > 0
            && img.data.len() >= (img.placement.width as usize) * (img.placement.height as usize) * 4
        {
            out.color_emojis.push(ColorEmojiStrike {
                byte_start: pg.byte_start,
                byte_end: pg.byte_end,
                font_id: pg.font_id,
                glyph_id: pg.glyph_id,
                x: ix + img.placement.left,
                y: iy - img.placement.top,
                width: img.placement.width,
                height: img.placement.height,
                rgba: img.data.clone(),
            });
            return;
        }
    }

    let _ = is_color_table;
}

fn build_variation_location(
    font: &FontRef<'_>,
    fallback_weight: Option<u16>,
    requested: &[(&str, f32)],
) -> Location {
    let axes = font.axes();
    if axes.is_empty() {
        return Location::default();
    }
    let mut settings: Vec<(Tag, f32)> = Vec::new();
    let mut has_wght = false;

    for &(tag_str, val) in requested {
        let bytes = tag_str.as_bytes();
        if bytes.len() != 4 || !val.is_finite() {
            continue;
        }
        let tag = Tag::new(&[bytes[0], bytes[1], bytes[2], bytes[3]]);
        if tag == Tag::new(b"wght") {
            has_wght = true;
        }
        if let Some(axis) = axes.iter().find(|a| a.tag() == tag) {
            let clamped = val.clamp(axis.min_value(), axis.max_value());
            settings.push((tag, clamped));
        }
    }

    if !has_wght {
        if let Some(w) = fallback_weight {
            let wght_tag = Tag::new(b"wght");
            if let Some(axis) = axes.iter().find(|a| a.tag() == wght_tag) {
                let clamped = f32::from(w.clamp(100, 900)).clamp(axis.min_value(), axis.max_value());
                settings.push((wght_tag, clamped));
            }
        }
    }

    if settings.is_empty() {
        Location::default()
    } else {
        axes.location(settings)
    }
}
