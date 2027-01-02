//! Phase 4 multi-fill and multi-stroke paint stack rasterizer for
//! `anakot-gpu::vector_raster`.
//!
//! Covers:
//! - Ordered fill and stroke stacks with per-paint `visible`, `opacity`, and
//!   all 17 `VectorBlendMode`s.
//! - `Solid` and all 4 `GradientKind`s (`Linear`, `Radial`, `Angular`,
//!   `Diamond`) evaluated from the 3 normalized handles (`start`, `end`, `width`),
//!   with deterministic CPU pixel evaluators for `Angular` and `Diamond`.
//! - `Image` paints (`Fill`, `Fit`, `Crop`, `Tile`) with all 7 `ImageFilters`
//!   (`exposure`, `contrast`, `saturation`, `temperature`, `tint`, `highlights`,
//!   `shadows`).
//! - `Pattern` paints (`Grid`, `BrickHorizontal`, `BrickVertical`, scale,
//!   spacing, rotation) with a source-node pixmap hook.
//! - Full `StrokeProps` rendering via `anakot_vector::pathops::outline_stroke`
//!   (per-side weights, `Inside`/`Center`/`Outside`, dashes + offset, joins &
//!   miter limit, arrowheads/caps, variable `WidthProfile`, `DynamicStroke`
//!   wobble, and gradient/multi-paint strokes).

use anakot_vector::{
    pathops::outline_stroke, sanitize_f32, sanitize_f64, BezPath, GradientHandles, GradientKind,
    GradientPaint, GradientStop, ImageFilters, ImagePaint, ImageScaleMode, Paint as VecPaint,
    PaintKind, PathEl, PatternPaint, PatternTileType, StrokeAlign, StrokeCap, StrokeJoin,
    StrokeProps, VectorBlendMode,
};
use std::f64::consts::TAU;
use std::path::Path as FsPath;
use std::sync::Arc;
use tiny_skia::{
    BlendMode as SkiaBlend, Color as SkiaColor, FillRule, FilterQuality,
    GradientStop as SkiaStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path, PathBuilder,
    Pattern, Pixmap, PixmapPaint, Point as SkiaPoint, PremultipliedColorU8, RadialGradient, Rect,
    SpreadMode, Stroke, StrokeDash, Transform,
};

const MAX_PROCEDURAL_GRAD_DIM: u32 = 2048;
const MAX_PATTERN_TILE_DIM: u32 = 2048;

/// Callback resolving an image asset path into a premultiplied `Pixmap`.
pub type ImageLoader<'a> = dyn FnMut(&str, Option<&FsPath>) -> Option<Arc<Pixmap>> + 'a;
/// Callback rendering a referenced pattern source node ID into a premultiplied `Pixmap`.
pub type SourceNodeRenderer<'a> = dyn FnMut(u64) -> Option<Arc<Pixmap>> + 'a;

/// Optional external resource loaders passed when rendering paint stacks.
pub struct PaintContext<'a> {
    pub project_root: Option<&'a FsPath>,
    pub load_image: Option<&'a mut ImageLoader<'a>>,
    pub render_source_node: Option<&'a mut SourceNodeRenderer<'a>>,
}

impl<'a> PaintContext<'a> {
    /// Context with no image or source-node loaders (solid/gradient paints only).
    pub fn empty() -> Self {
        Self {
            project_root: None,
            load_image: None,
            render_source_node: None,
        }
    }

    pub fn with_image_loader(
        project_root: Option<&'a FsPath>,
        load_image: &'a mut ImageLoader<'a>,
    ) -> Self {
        Self {
            project_root,
            load_image: Some(load_image),
            render_source_node: None,
        }
    }
}

/// Convert a `kurbo::BezPath` (via `anakot-vector`) into a `tiny_skia::Path`,
/// dropping any non-finite elements.
pub fn bezpath_to_skia(path: &BezPath) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let mut any = false;
    for el in path.iter() {
        match el {
            PathEl::MoveTo(p) if p.x.is_finite() && p.y.is_finite() => {
                pb.move_to(p.x as f32, p.y as f32);
            }
            PathEl::LineTo(p) if p.x.is_finite() && p.y.is_finite() => {
                pb.line_to(p.x as f32, p.y as f32);
                any = true;
            }
            PathEl::QuadTo(p1, p2)
                if p1.x.is_finite() && p1.y.is_finite() && p2.x.is_finite() && p2.y.is_finite() =>
            {
                pb.quad_to(p1.x as f32, p1.y as f32, p2.x as f32, p2.y as f32);
                any = true;
            }
            PathEl::CurveTo(p1, p2, p3)
                if p1.x.is_finite()
                    && p1.y.is_finite()
                    && p2.x.is_finite()
                    && p2.y.is_finite()
                    && p3.x.is_finite()
                    && p3.y.is_finite() =>
            {
                pb.cubic_to(
                    p1.x as f32,
                    p1.y as f32,
                    p2.x as f32,
                    p2.y as f32,
                    p3.x as f32,
                    p3.y as f32,
                );
                any = true;
            }
            PathEl::ClosePath => pb.close(),
            _ => {}
        }
    }
    if any {
        pb.finish()
    } else {
        None
    }
}

/// Map all 17 [`VectorBlendMode`] variants to `tiny_skia::BlendMode`.
pub fn vector_blend_to_skia(blend: VectorBlendMode) -> SkiaBlend {
    match blend {
        VectorBlendMode::PassThrough | VectorBlendMode::Normal => SkiaBlend::SourceOver,
        VectorBlendMode::Darken => SkiaBlend::Darken,
        VectorBlendMode::Multiply => SkiaBlend::Multiply,
        VectorBlendMode::ColorBurn => SkiaBlend::ColorBurn,
        VectorBlendMode::Lighten => SkiaBlend::Lighten,
        VectorBlendMode::Screen => SkiaBlend::Screen,
        VectorBlendMode::ColorDodge => SkiaBlend::ColorDodge,
        VectorBlendMode::Overlay => SkiaBlend::Overlay,
        VectorBlendMode::SoftLight => SkiaBlend::SoftLight,
        VectorBlendMode::HardLight => SkiaBlend::HardLight,
        VectorBlendMode::Difference => SkiaBlend::Difference,
        VectorBlendMode::Exclusion => SkiaBlend::Exclusion,
        VectorBlendMode::Hue => SkiaBlend::Hue,
        VectorBlendMode::Saturation => SkiaBlend::Saturation,
        VectorBlendMode::Color => SkiaBlend::Color,
        VectorBlendMode::Luminosity => SkiaBlend::Luminosity,
    }
}

fn resolve_effective_blend(node_blend: VectorBlendMode, paint_blend: VectorBlendMode) -> VectorBlendMode {
    if node_blend != VectorBlendMode::PassThrough
        && node_blend != VectorBlendMode::Normal
        && paint_blend == VectorBlendMode::Normal
    {
        node_blend
    } else {
        paint_blend
    }
}

/// Render an ordered multi-fill paint stack (bottom to top) into `target`.
#[allow(clippy::too_many_arguments)]
pub fn apply_fill_stack(
    target: &mut Pixmap,
    fills: &[VecPaint],
    path: &Path,
    fill_rule: FillRule,
    node_opacity: f32,
    node_blend: VectorBlendMode,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    let base_op = sanitize_f32(node_opacity, 1.0, 0.0, 1.0);
    if base_op <= 1e-4 {
        return;
    }
    for fp in fills {
        if !fp.visible {
            continue;
        }
        let op = (sanitize_f32(fp.opacity, 1.0, 0.0, 1.0) * base_op).clamp(0.0, 1.0);
        if op <= 1e-4 {
            continue;
        }
        let blend = resolve_effective_blend(node_blend, fp.blend);
        apply_fill_paint(target, fp, path, fill_rule, op, blend, transform, mask, ctx);
    }
}

/// Render a single [`VecPaint`] filling `path` under `fill_rule`, `opacity`, and `blend`.
#[allow(clippy::too_many_arguments)]
pub fn apply_fill_paint(
    target: &mut Pixmap,
    vp: &VecPaint,
    path: &Path,
    fill_rule: FillRule,
    opacity: f32,
    blend: VectorBlendMode,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    let op = sanitize_f32(opacity, 1.0, 0.0, 1.0);
    if !vp.visible || op <= 1e-4 {
        return;
    }
    if needs_safe_blend(blend) {
        let Some(mut scratch) = Pixmap::new(target.width(), target.height()) else {
            return;
        };
        apply_fill_paint(
            &mut scratch,
            vp,
            path,
            fill_rule,
            op,
            VectorBlendMode::Normal,
            transform,
            mask,
            ctx,
        );
        composite_safe_blend(target, &scratch, blend);
        return;
    }
    let skia_blend = vector_blend_to_skia(blend);

    match &vp.kind {
        PaintKind::Solid { color } => {
            let mut rgba = color.to_rgba_f32();
            rgba[3] *= op;
            if rgba[3] <= 1e-4 {
                return;
            }
            let mut paint = Paint {
                anti_alias: true,
                blend_mode: skia_blend,
                ..Default::default()
            };
            paint.set_color(rgba_to_skia(rgba));
            target.fill_path(path, &paint, fill_rule, transform, mask);
        }
        PaintKind::Gradient(grad) => {
            render_gradient_fill(
                target, grad, path, fill_rule, op, skia_blend, transform, mask,
            );
        }
        PaintKind::Image(img) => {
            render_image_fill(
                target, img, path, fill_rule, op, skia_blend, transform, mask, ctx,
            );
        }
        PaintKind::Pattern(pat) => {
            render_pattern_fill(
                target, pat, path, fill_rule, op, skia_blend, transform, mask, ctx,
            );
        }
    }
}

/// Render an ordered multi-stroke paint stack (bottom to top) over `bez_path`.
///
/// Uses `tiny_skia::Stroke` directly for simple uniform `Center` strokes without
/// marker arrowheads/wobble/profiles, and expands all other configurations via
/// `anakot_vector::pathops::outline_stroke`.
#[allow(clippy::too_many_arguments)]
pub fn apply_stroke_stack(
    target: &mut Pixmap,
    strokes: &[VecPaint],
    stroke_props: &StrokeProps,
    bez_path: &BezPath,
    closed: bool,
    node_opacity: f32,
    node_blend: VectorBlendMode,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    let base_op = sanitize_f32(node_opacity, 1.0, 0.0, 1.0);
    if base_op <= 1e-4 || strokes.is_empty() {
        return;
    }
    let mut props = stroke_props.clone();
    props.sanitize();
    let has_per_side = props
        .per_side
        .is_some_and(|ps| ps.top > 1e-6 || ps.right > 1e-6 || ps.bottom > 1e-6 || ps.left > 1e-6);
    if !has_per_side && props.weight <= 1e-6 {
        return;
    }

    let visible_any = strokes
        .iter()
        .any(|s| s.visible && sanitize_f32(s.opacity, 1.0, 0.0, 1.0) > 1e-4);
    if !visible_any {
        return;
    }

    if can_use_native_center_stroke(&props) {
        let Some(skia_path) = bezpath_to_skia(bez_path) else {
            return;
        };
        let skia_stroke = build_native_skia_stroke(&props);
        for sp in strokes {
            if !sp.visible {
                continue;
            }
            let op = (sanitize_f32(sp.opacity, 1.0, 0.0, 1.0) * base_op).clamp(0.0, 1.0);
            if op <= 1e-4 {
                continue;
            }
            let blend = resolve_effective_blend(node_blend, sp.blend);
            apply_native_stroke_paint(
                target,
                sp,
                &skia_path,
                &skia_stroke,
                op,
                blend,
                transform,
                mask,
                ctx,
            );
        }
        return;
    }

    let expanded = outline_stroke(bez_path, &props, closed);
    if expanded.is_empty() {
        return;
    }
    let needs_subpath_union = !has_per_side && !(closed && props.align != StrokeAlign::Center);
    if needs_subpath_union {
        // Center outlines emit quads + joins + caps whose internal overlap would
        // cancel under EvenOdd or mismatched Winding; build a unioned coverage mask.
        let subpaths = split_skia_subpaths(&expanded);
        let Some(outline_path) = bezpath_to_skia(&expanded) else {
            return;
        };
        let Some(mut union_mask) = Mask::new(target.width(), target.height()) else {
            return;
        };
        let Some(mut cov_pm) = Pixmap::new(target.width(), target.height()) else {
            return;
        };
        let mut white = Paint {
            anti_alias: true,
            ..Default::default()
        };
        white.set_color(SkiaColor::WHITE);
        for sp in &subpaths {
            cov_pm.fill_path(sp, &white, FillRule::Winding, transform, None);
        }
        for (dst, src) in union_mask.data_mut().iter_mut().zip(cov_pm.pixels()) {
            *dst = src.alpha();
        }
        let combined = combine_masks(mask, &union_mask, target.width(), target.height());
        let bounds_rect = outline_path.bounds();
        let Some(cover_path) = build_rect_path(bounds_rect) else {
            return;
        };
        for sp in strokes {
            if !sp.visible {
                continue;
            }
            let op = (sanitize_f32(sp.opacity, 1.0, 0.0, 1.0) * base_op).clamp(0.0, 1.0);
            if op <= 1e-4 {
                continue;
            }
            let blend = resolve_effective_blend(node_blend, sp.blend);
            apply_fill_paint_with_paint_bounds(
                target,
                sp,
                &cover_path,
                bounds_rect,
                FillRule::Winding,
                op,
                blend,
                transform,
                combined.as_ref().or(Some(&union_mask)),
                ctx,
            );
        }
    } else {
        let Some(outline_path) = bezpath_to_skia(&expanded) else {
            return;
        };
        // `outline_rect_per_side` and `linesweeper` boolean outputs wind outer CW / inner CCW.
        apply_fill_stack(
            target,
            strokes,
            &outline_path,
            FillRule::Winding,
            base_op,
            node_blend,
            transform,
            mask,
            ctx,
        );
    }
}

/// Render a single stroke [`VecPaint`] over an already-expanded outline path.
#[allow(clippy::too_many_arguments)]
pub fn apply_stroke_paint(
    target: &mut Pixmap,
    vp: &VecPaint,
    expanded_outline: &Path,
    opacity: f32,
    blend: VectorBlendMode,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    apply_fill_paint(
        target,
        vp,
        expanded_outline,
        FillRule::Winding,
        opacity,
        blend,
        transform,
        mask,
        ctx,
    );
}

fn can_use_native_center_stroke(props: &StrokeProps) -> bool {
    if props.align != StrokeAlign::Center
        || props.per_side.is_some()
        || props.width_profile.is_some()
        || props.dynamic_stroke.is_some()
    {
        return false;
    }
    let is_basic_cap = |c: StrokeCap| matches!(c, StrokeCap::None | StrokeCap::Round | StrokeCap::Square);
    is_basic_cap(props.start_cap) && is_basic_cap(props.end_cap) && props.start_cap == props.end_cap
}

fn build_native_skia_stroke(props: &StrokeProps) -> Stroke {
    let line_cap = match props.start_cap {
        StrokeCap::Round => LineCap::Round,
        StrokeCap::Square => LineCap::Square,
        _ => LineCap::Butt,
    };
    let line_join = match props.join {
        StrokeJoin::Miter => LineJoin::Miter,
        StrokeJoin::Bevel => LineJoin::Bevel,
        StrokeJoin::Round => LineJoin::Round,
    };
    let dash = if props.dashes.iter().any(|&d| d > 1e-6) {
        let mut pat: Vec<f32> = props.dashes.iter().map(|&v| v.max(0.0) as f32).collect();
        if pat.len() % 2 == 1 {
            let dup = pat.clone();
            pat.extend(dup);
        }
        StrokeDash::new(pat, props.dash_offset as f32)
    } else {
        None
    };
    Stroke {
        width: props.weight.max(0.0) as f32,
        miter_limit: props.miter_limit.clamp(1.0, 100.0) as f32,
        line_cap,
        line_join,
        dash,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_native_stroke_paint(
    target: &mut Pixmap,
    vp: &VecPaint,
    path: &Path,
    stroke: &Stroke,
    op: f32,
    blend: VectorBlendMode,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    if needs_safe_blend(blend) {
        let Some(mut scratch) = Pixmap::new(target.width(), target.height()) else {
            return;
        };
        apply_native_stroke_paint(
            &mut scratch,
            vp,
            path,
            stroke,
            op,
            VectorBlendMode::Normal,
            transform,
            mask,
            ctx,
        );
        composite_safe_blend(target, &scratch, blend);
        return;
    }
    let skia_blend = vector_blend_to_skia(blend);
    match &vp.kind {
        PaintKind::Solid { color } => {
            let mut rgba = color.to_rgba_f32();
            rgba[3] *= op;
            if rgba[3] <= 1e-4 {
                return;
            }
            let mut paint = Paint {
                anti_alias: true,
                blend_mode: skia_blend,
                ..Default::default()
            };
            paint.set_color(rgba_to_skia(rgba));
            target.stroke_path(path, &paint, stroke, transform, mask);
        }
        PaintKind::Gradient(grad) => {
            let bounds = path.bounds().inset(-stroke.width * 0.5, -stroke.width * 0.5);
            let bounds = bounds.unwrap_or_else(|| path.bounds());
            match grad.kind {
                GradientKind::Linear => {
                    if let Some(shader) = build_linear_shader(grad, bounds, op) {
                        let paint = Paint {
                            anti_alias: true,
                            blend_mode: skia_blend,
                            shader,
                            ..Default::default()
                        };
                        target.stroke_path(path, &paint, stroke, transform, mask);
                    }
                }
                GradientKind::Radial => {
                    if let Some(shader) = build_radial_shader(grad, bounds, op) {
                        let paint = Paint {
                            anti_alias: true,
                            blend_mode: skia_blend,
                            shader,
                            ..Default::default()
                        };
                        target.stroke_path(path, &paint, stroke, transform, mask);
                    }
                }
                GradientKind::Angular | GradientKind::Diamond => {
                    if let Some(grad_pm) = render_procedural_gradient_pixmap(grad, bounds, op) {
                        let pat_ts = procedural_grad_transform(bounds, &grad_pm);
                        let paint = Paint {
                            anti_alias: true,
                            blend_mode: skia_blend,
                            shader: Pattern::new(
                                grad_pm.as_ref(),
                                SpreadMode::Pad,
                                FilterQuality::Bilinear,
                                1.0,
                                pat_ts,
                            ),
                            ..Default::default()
                        };
                        target.stroke_path(path, &paint, stroke, transform, mask);
                    }
                }
            }
        }
        PaintKind::Image(img) => {
            if let Some(raw_pm) = load_image_from_ctx(ctx, &img.asset_path) {
                let filtered = apply_image_filters(&raw_pm, &img.filters);
                let bounds = path.bounds();
                let (pat_ts, spread) = compute_image_pattern_transform(img, bounds, &filtered);
                let paint = Paint {
                    anti_alias: true,
                    blend_mode: skia_blend,
                    shader: Pattern::new(
                        filtered.as_ref(),
                        spread,
                        FilterQuality::Bilinear,
                        op,
                        pat_ts,
                    ),
                    ..Default::default()
                };
                target.stroke_path(path, &paint, stroke, transform, mask);
            }
        }
        PaintKind::Pattern(pat) => {
            if let Some(src) = load_pattern_source(ctx, pat) {
                if let Some(tile) = build_pattern_tile(&src, pat) {
                    let pat_ts = pattern_transform(pat, &tile, &src);
                    let paint = Paint {
                        anti_alias: true,
                        blend_mode: skia_blend,
                        shader: Pattern::new(
                            tile.as_ref(),
                            SpreadMode::Repeat,
                            FilterQuality::Bilinear,
                            op,
                            pat_ts,
                        ),
                        ..Default::default()
                    };
                    target.stroke_path(path, &paint, stroke, transform, mask);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_fill_paint_with_paint_bounds(
    target: &mut Pixmap,
    vp: &VecPaint,
    cover_path: &Path,
    grad_bounds: Rect,
    fill_rule: FillRule,
    op: f32,
    blend: VectorBlendMode,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    match &vp.kind {
        PaintKind::Gradient(grad) => {
            if needs_safe_blend(blend) {
                let Some(mut scratch) = Pixmap::new(target.width(), target.height()) else {
                    return;
                };
                render_gradient_in_bounds(
                    &mut scratch,
                    grad,
                    cover_path,
                    grad_bounds,
                    fill_rule,
                    op,
                    SkiaBlend::SourceOver,
                    transform,
                    mask,
                );
                composite_safe_blend(target, &scratch, blend);
            } else {
                render_gradient_in_bounds(
                    target,
                    grad,
                    cover_path,
                    grad_bounds,
                    fill_rule,
                    op,
                    vector_blend_to_skia(blend),
                    transform,
                    mask,
                );
            }
        }
        _ => apply_fill_paint(
            target, vp, cover_path, fill_rule, op, blend, transform, mask, ctx,
        ),
    }
}

/// Returns `true` for blend modes where `tiny-skia 0.11.4`'s lowp SIMD pipeline
/// can underflow `u16` in debug builds (`Overlay` and `HardLight`).
#[inline]
pub fn needs_safe_blend(blend: VectorBlendMode) -> bool {
    matches!(blend, VectorBlendMode::Overlay | VectorBlendMode::HardLight)
}

/// Composite a premultiplied `src` pixmap over `dst` using exact `f32` W3C
/// `Overlay` / `HardLight` math (avoids `tiny-skia 0.11.4`'s debug `u16` underflow).
pub fn composite_safe_blend(dst: &mut Pixmap, src: &Pixmap, blend: VectorBlendMode) {
    if !needs_safe_blend(blend) {
        let pp = PixmapPaint {
            opacity: 1.0,
            blend_mode: vector_blend_to_skia(blend),
            quality: FilterQuality::Nearest,
        };
        dst.draw_pixmap(0, 0, src.as_ref(), &pp, Transform::identity(), None);
        return;
    }
    let is_overlay = blend == VectorBlendMode::Overlay;
    for (dp, sp) in dst.pixels_mut().iter_mut().zip(src.pixels()) {
        let sa_u8 = sp.alpha();
        if sa_u8 == 0 {
            continue;
        }
        let sa = f32::from(sa_u8) / 255.0;
        let da = f32::from(dp.alpha()) / 255.0;
        let sr = f32::from(sp.red()) / 255.0;
        let sg = f32::from(sp.green()) / 255.0;
        let sb = f32::from(sp.blue()) / 255.0;
        let dr = f32::from(dp.red()) / 255.0;
        let dg = f32::from(dp.green()) / 255.0;
        let db = f32::from(dp.blue()) / 255.0;

        let blend_ch = |s: f32, d: f32| -> f32 {
            let base = s * (1.0 - da) + d * (1.0 - sa);
            let mixed = if is_overlay {
                if 2.0 * d <= da {
                    2.0 * s * d
                } else {
                    sa * da - 2.0 * (sa - s) * (da - d)
                }
            } else if 2.0 * s <= sa {
                2.0 * s * d
            } else {
                sa * da - 2.0 * (sa - s) * (da - d)
            };
            (base + mixed).clamp(0.0, 1.0)
        };
        let oa = (sa + da - sa * da).clamp(0.0, 1.0);
        let oa_u8 = (oa * 255.0).round() as u8;
        let r = (blend_ch(sr, dr) * 255.0).round().clamp(0.0, f32::from(oa_u8)) as u8;
        let g = (blend_ch(sg, dg) * 255.0).round().clamp(0.0, f32::from(oa_u8)) as u8;
        let b = (blend_ch(sb, db) * 255.0).round().clamp(0.0, f32::from(oa_u8)) as u8;
        *dp = PremultipliedColorU8::from_rgba(r, g, b, oa_u8)
            .unwrap_or(PremultipliedColorU8::TRANSPARENT);
    }
}

// ============================================================================
// Gradients (Linear, Radial, Angular, Diamond with 3 Normalized Handles)
// ============================================================================

/// Sample a sorted slice of [`GradientStop`]s at `t` in `0.0..=1.0`, returning
/// straight-alpha `[r, g, b, a]` in `0.0..=1.0`.
pub fn sample_gradient_stops(stops: &[GradientStop], t: f32) -> [f32; 4] {
    if stops.is_empty() {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let u = sanitize_f32(t, 0.0, 0.0, 1.0);
    if stops.len() == 1 {
        return stops[0].color.to_rgba_f32();
    }
    let mut sorted: Vec<GradientStop> = stops.to_vec();
    for s in &mut sorted {
        s.sanitize();
    }
    sorted.sort_by(|a, b| a.position.total_cmp(&b.position));

    if u <= sorted[0].position {
        return sorted[0].color.to_rgba_f32();
    }
    for pair in sorted.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if u <= b.position {
            let span = b.position - a.position;
            let f = if span <= 1e-6 {
                1.0
            } else {
                ((u - a.position) / span).clamp(0.0, 1.0)
            };
            let ca = a.color.to_rgba_f32();
            let cb = b.color.to_rgba_f32();
            return [
                ca[0] + (cb[0] - ca[0]) * f,
                ca[1] + (cb[1] - ca[1]) * f,
                ca[2] + (cb[2] - ca[2]) * f,
                ca[3] + (cb[3] - ca[3]) * f,
            ];
        }
    }
    sorted.last().unwrap().color.to_rgba_f32()
}

/// Evaluate the normalized ramp parameter `t` in `0.0..=1.0` for any
/// [`GradientKind`] at local point `(px, py)` relative to `bounds`.
pub fn eval_gradient_t(
    kind: GradientKind,
    handles: &GradientHandles,
    bounds: Rect,
    px: f64,
    py: f64,
) -> f32 {
    let mut h = *handles;
    h.sanitize();
    let bw = f64::from(bounds.width()).max(1e-6);
    let bh = f64::from(bounds.height()).max(1e-6);
    let left = f64::from(bounds.left());
    let top = f64::from(bounds.top());

    let p0x = left + bw * h.start[0];
    let p0y = top + bh * h.start[1];
    let p1x = left + bw * h.end[0];
    let p1y = top + bh * h.end[1];
    let p2x = left + bw * h.width[0];
    let p2y = top + bh * h.width[1];

    let ux = p1x - p0x;
    let uy = p1y - p0y;
    let u_len = ux.hypot(uy);
    if u_len <= 1e-6 || !u_len.is_finite() {
        return 0.0;
    }
    let e1x = ux / u_len;
    let e1y = uy / u_len;
    let e2x = -e1y;
    let e2y = e1x;

    let wx = p2x - p0x;
    let wy = p2y - p0y;
    let v_len = (wx * e2x + wy * e2y).abs();
    let r2 = if v_len > 1e-4 { v_len } else { u_len };

    let dx = sanitize_f64(px - p0x, 0.0, -1e9, 1e9);
    let dy = sanitize_f64(py - p0y, 0.0, -1e9, 1e9);
    let gx = (dx * e1x + dy * e1y) / u_len;
    let gy = (dx * e2x + dy * e2y) / r2;

    match kind {
        GradientKind::Linear => gx.clamp(0.0, 1.0) as f32,
        GradientKind::Radial => gx.hypot(gy).clamp(0.0, 1.0) as f32,
        GradientKind::Angular => (gy.atan2(gx) / TAU).rem_euclid(1.0) as f32,
        GradientKind::Diamond => (gx.abs() + gy.abs()).clamp(0.0, 1.0) as f32,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_gradient_fill(
    target: &mut Pixmap,
    grad: &GradientPaint,
    path: &Path,
    fill_rule: FillRule,
    op: f32,
    skia_blend: SkiaBlend,
    transform: Transform,
    mask: Option<&Mask>,
) {
    render_gradient_in_bounds(
        target,
        grad,
        path,
        path.bounds(),
        fill_rule,
        op,
        skia_blend,
        transform,
        mask,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_gradient_in_bounds(
    target: &mut Pixmap,
    grad: &GradientPaint,
    path: &Path,
    bounds: Rect,
    fill_rule: FillRule,
    op: f32,
    skia_blend: SkiaBlend,
    transform: Transform,
    mask: Option<&Mask>,
) {
    if grad.stops.is_empty() {
        return;
    }
    match grad.kind {
        GradientKind::Linear => {
            if let Some(shader) = build_linear_shader(grad, bounds, op) {
                let paint = Paint {
                    anti_alias: true,
                    blend_mode: skia_blend,
                    shader,
                    ..Default::default()
                };
                target.fill_path(path, &paint, fill_rule, transform, mask);
            }
        }
        GradientKind::Radial => {
            if let Some(shader) = build_radial_shader(grad, bounds, op) {
                let paint = Paint {
                    anti_alias: true,
                    blend_mode: skia_blend,
                    shader,
                    ..Default::default()
                };
                target.fill_path(path, &paint, fill_rule, transform, mask);
            }
        }
        GradientKind::Angular | GradientKind::Diamond => {
            if let Some(grad_pm) = render_procedural_gradient_pixmap(grad, bounds, op) {
                let pat_ts = procedural_grad_transform(bounds, &grad_pm);
                let paint = Paint {
                    anti_alias: true,
                    blend_mode: skia_blend,
                    shader: Pattern::new(
                        grad_pm.as_ref(),
                        SpreadMode::Pad,
                        FilterQuality::Bilinear,
                        1.0,
                        pat_ts,
                    ),
                    ..Default::default()
                };
                target.fill_path(path, &paint, fill_rule, transform, mask);
            }
        }
    }
}

fn normalized_skia_stops(grad: &GradientPaint, op: f32) -> Option<(Vec<SkiaStop>, SkiaColor)> {
    let mut stops = grad.stops.clone();
    for s in &mut stops {
        s.sanitize();
    }
    stops.sort_by(|a, b| a.position.total_cmp(&b.position));
    let mut last_color = SkiaColor::TRANSPARENT;
    let out: Vec<SkiaStop> = stops
        .into_iter()
        .map(|s| {
            let mut c = s.color.to_rgba_f32();
            c[3] *= op;
            let sc = rgba_to_skia(c);
            last_color = sc;
            SkiaStop::new(s.position.clamp(0.0, 1.0), sc)
        })
        .collect();
    (!out.is_empty()).then_some((out, last_color))
}

fn build_linear_shader(grad: &GradientPaint, bounds: Rect, op: f32) -> Option<tiny_skia::Shader<'static>> {
    let (stops, last_color) = normalized_skia_stops(grad, op)?;
    let mut h = grad.handles;
    h.sanitize();
    let p0 = SkiaPoint::from_xy(
        bounds.left() + bounds.width() * h.start[0] as f32,
        bounds.top() + bounds.height() * h.start[1] as f32,
    );
    let p1 = SkiaPoint::from_xy(
        bounds.left() + bounds.width() * h.end[0] as f32,
        bounds.top() + bounds.height() * h.end[1] as f32,
    );
    if (p1.x - p0.x).hypot(p1.y - p0.y) <= 1e-4 {
        return Some(tiny_skia::Shader::SolidColor(last_color));
    }
    LinearGradient::new(p0, p1, stops, SpreadMode::Pad, Transform::identity())
}

fn build_radial_shader(grad: &GradientPaint, bounds: Rect, op: f32) -> Option<tiny_skia::Shader<'static>> {
    let (stops, last_color) = normalized_skia_stops(grad, op)?;
    let mut h = grad.handles;
    h.sanitize();
    let bw = f64::from(bounds.width()).max(1e-6);
    let bh = f64::from(bounds.height()).max(1e-6);
    let p0x = f64::from(bounds.left()) + bw * h.start[0];
    let p0y = f64::from(bounds.top()) + bh * h.start[1];
    let p1x = f64::from(bounds.left()) + bw * h.end[0];
    let p1y = f64::from(bounds.top()) + bh * h.end[1];
    let p2x = f64::from(bounds.left()) + bw * h.width[0];
    let p2y = f64::from(bounds.top()) + bh * h.width[1];

    let ux = p1x - p0x;
    let uy = p1y - p0y;
    let u_len = ux.hypot(uy);
    if u_len <= 1e-4 || !u_len.is_finite() {
        return Some(tiny_skia::Shader::SolidColor(last_color));
    }
    let e2x = -uy / u_len;
    let e2y = ux / u_len;
    let proj = ((p2x - p0x) * e2x + (p2y - p0y) * e2y).abs();
    let r2 = if proj > 1e-4 { proj } else { u_len };

    let basis = Transform::from_row(
        ux as f32,
        uy as f32,
        (e2x * r2) as f32,
        (e2y * r2) as f32,
        p0x as f32,
        p0y as f32,
    );
    RadialGradient::new(
        SkiaPoint::from_xy(0.0, 0.0),
        SkiaPoint::from_xy(0.0, 0.0),
        1.0,
        stops,
        SpreadMode::Pad,
        basis,
    )
}

/// Deterministic CPU evaluator producing a premultiplied `Pixmap` for `Angular`
/// and `Diamond` gradients over `bounds`.
pub fn render_procedural_gradient_pixmap(
    grad: &GradientPaint,
    bounds: Rect,
    opacity: f32,
) -> Option<Pixmap> {
    if grad.stops.is_empty() {
        return None;
    }
    let bw = f64::from(bounds.width()).max(1.0);
    let bh = f64::from(bounds.height()).max(1.0);
    let scale = (f64::from(MAX_PROCEDURAL_GRAD_DIM) / bw.max(bh)).min(1.0);
    let pw = (bw * scale).ceil().clamp(1.0, f64::from(MAX_PROCEDURAL_GRAD_DIM)) as u32;
    let ph = (bh * scale).ceil().clamp(1.0, f64::from(MAX_PROCEDURAL_GRAD_DIM)) as u32;
    let mut pm = Pixmap::new(pw, ph)?;

    let mut stops = grad.stops.clone();
    for s in &mut stops {
        s.sanitize();
    }
    stops.sort_by(|a, b| a.position.total_cmp(&b.position));
    let op = sanitize_f32(opacity, 1.0, 0.0, 1.0);
    let left = f64::from(bounds.left());
    let top = f64::from(bounds.top());

    let pixels = pm.pixels_mut();
    for y in 0..ph {
        let ly = top + ((f64::from(y) + 0.5) / f64::from(ph)) * bh;
        let row_off = (y * pw) as usize;
        for x in 0..pw {
            let lx = left + ((f64::from(x) + 0.5) / f64::from(pw)) * bw;
            let t = eval_gradient_t(grad.kind, &grad.handles, bounds, lx, ly);
            let rgba = sample_gradient_stops(&stops, t);
            let a = (rgba[3] * op).clamp(0.0, 1.0);
            let au8 = (a * 255.0).round() as u8;
            let ru8 = (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            let gu8 = (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            let bu8 = (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[row_off + x as usize] = PremultipliedColorU8::from_rgba(
                premul_u8(ru8, au8),
                premul_u8(gu8, au8),
                premul_u8(bu8, au8),
                au8,
            )
            .unwrap_or(PremultipliedColorU8::TRANSPARENT);
        }
    }
    Some(pm)
}

fn procedural_grad_transform(bounds: Rect, pm: &Pixmap) -> Transform {
    let sx = bounds.width().max(1.0) / pm.width().max(1) as f32;
    let sy = bounds.height().max(1.0) / pm.height().max(1) as f32;
    Transform::from_scale(sx, sy).post_translate(bounds.left(), bounds.top())
}

// ============================================================================
// Image Paint (Fill, Fit, Crop, Tile + All 7 Tonal Filters)
// ============================================================================

/// Apply all 7 [`ImageFilters`] adjustments non-destructively to a premultiplied
/// `tiny_skia::Pixmap`, preserving alpha.
pub fn apply_image_filters(src: &Pixmap, filters: &ImageFilters) -> Pixmap {
    let mut f = *filters;
    f.sanitize();
    let is_identity = f.exposure.abs() <= 1e-4
        && f.contrast.abs() <= 1e-4
        && f.saturation.abs() <= 1e-4
        && f.temperature.abs() <= 1e-4
        && f.tint.abs() <= 1e-4
        && f.highlights.abs() <= 1e-4
        && f.shadows.abs() <= 1e-4;
    if is_identity {
        return src.clone();
    }

    let mut out = src.clone();
    let exp_mult = 2.0_f32.powf(f.exposure * 2.0);
    let contrast_mult = 1.0 + f.contrast;
    let sat_mult = 1.0 + f.saturation;

    for px in out.pixels_mut() {
        let a = px.alpha();
        if a == 0 {
            continue;
        }
        let inv_a = 1.0 / (a as f32);
        let mut r = (px.red() as f32 * inv_a).clamp(0.0, 1.0);
        let mut g = (px.green() as f32 * inv_a).clamp(0.0, 1.0);
        let mut b = (px.blue() as f32 * inv_a).clamp(0.0, 1.0);

        // 1. Exposure
        r *= exp_mult;
        g *= exp_mult;
        b *= exp_mult;

        // 2. Contrast
        r = (r - 0.5) * contrast_mult + 0.5;
        g = (g - 0.5) * contrast_mult + 0.5;
        b = (b - 0.5) * contrast_mult + 0.5;

        // 3. Shadows & Highlights
        let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
        let shadow_w = (1.0 - lum) * (1.0 - lum);
        let highlight_w = lum * lum;
        let tonal_shift = f.shadows * 0.35 * shadow_w + f.highlights * 0.35 * highlight_w;
        r += tonal_shift;
        g += tonal_shift;
        b += tonal_shift;

        // 4. Temperature (warm red / cool blue) & Tint (green / magenta)
        r += f.temperature * 0.20 + f.tint * 0.10;
        g -= f.tint * 0.20;
        b += -f.temperature * 0.20 + f.tint * 0.10;

        // 5. Saturation
        let l2 = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        r = (l2 + (r - l2) * sat_mult).clamp(0.0, 1.0);
        g = (l2 + (g - l2) * sat_mult).clamp(0.0, 1.0);
        b = (l2 + (b - l2) * sat_mult).clamp(0.0, 1.0);

        let ru8 = (r * 255.0).round() as u8;
        let gu8 = (g * 255.0).round() as u8;
        let bu8 = (b * 255.0).round() as u8;
        *px = PremultipliedColorU8::from_rgba(
            premul_u8(ru8, a),
            premul_u8(gu8, a),
            premul_u8(bu8, a),
            a,
        )
        .unwrap_or(PremultipliedColorU8::TRANSPARENT);
    }
    out
}

fn load_image_from_ctx(ctx: &mut PaintContext<'_>, asset_path: &str) -> Option<Arc<Pixmap>> {
    let loader = ctx.load_image.as_mut()?;
    loader(asset_path, ctx.project_root)
}

#[allow(clippy::too_many_arguments)]
fn render_image_fill(
    target: &mut Pixmap,
    img: &ImagePaint,
    path: &Path,
    fill_rule: FillRule,
    op: f32,
    skia_blend: SkiaBlend,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    let Some(raw_pm) = load_image_from_ctx(ctx, &img.asset_path) else {
        return;
    };
    let filtered = apply_image_filters(&raw_pm, &img.filters);
    let bounds = path.bounds();

    if img.scale_mode == ImageScaleMode::Fit {
        // Clip strictly to the fitted rectangle so transparent letterbox margins do not smear.
        let iw = filtered.width().max(1) as f32;
        let ih = filtered.height().max(1) as f32;
        let bw = bounds.width().max(1.0);
        let bh = bounds.height().max(1.0);
        let scale = (bw / iw).min(bh / ih);
        let dw = iw * scale;
        let dh = ih * scale;
        let dx = bounds.left() + (bw - dw) * 0.5;
        let dy = bounds.top() + (bh - dh) * 0.5;
        let Some(fit_rect) = Rect::from_xywh(dx, dy, dw, dh) else {
            return;
        };
        let Some(fit_path) = build_rect_path(fit_rect) else {
            return;
        };
        let Some(mut node_mask) = Mask::new(target.width(), target.height()) else {
            return;
        };
        node_mask.fill_path(path, fill_rule, true, transform);
        let combined = combine_masks(mask, &node_mask, target.width(), target.height());

        let pat_ts = Transform::from_scale(scale, scale).post_translate(dx, dy);
        let paint = Paint {
            anti_alias: true,
            blend_mode: skia_blend,
            shader: Pattern::new(
                filtered.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                op,
                pat_ts,
            ),
            ..Default::default()
        };
        target.fill_path(
            &fit_path,
            &paint,
            FillRule::Winding,
            transform,
            combined.as_ref().or(Some(&node_mask)),
        );
        return;
    }

    let (pat_ts, spread) = compute_image_pattern_transform(img, bounds, &filtered);
    let paint = Paint {
        anti_alias: true,
        blend_mode: skia_blend,
        shader: Pattern::new(
            filtered.as_ref(),
            spread,
            FilterQuality::Bilinear,
            op,
            pat_ts,
        ),
        ..Default::default()
    };
    target.fill_path(path, &paint, fill_rule, transform, mask);
}

fn compute_image_pattern_transform(
    img: &ImagePaint,
    bounds: Rect,
    pm: &Pixmap,
) -> (Transform, SpreadMode) {
    let mut cfg = img.clone();
    cfg.sanitize();
    let iw = pm.width().max(1) as f32;
    let ih = pm.height().max(1) as f32;
    let bw = bounds.width().max(1.0);
    let bh = bounds.height().max(1.0);

    match cfg.scale_mode {
        ImageScaleMode::Tile => {
            let s = (cfg.tile_scale as f32).clamp(0.01, 64.0);
            let ts = Transform::from_scale(s, s)
                .post_rotate(cfg.rotation_deg as f32)
                .post_translate(bounds.left(), bounds.top());
            (ts, SpreadMode::Repeat)
        }
        ImageScaleMode::Fill => {
            let scale = (bw / iw).max(bh / ih);
            let dw = iw * scale;
            let dh = ih * scale;
            let dx = bounds.left() + (bw - dw) * 0.5;
            let dy = bounds.top() + (bh - dh) * 0.5;
            (
                Transform::from_scale(scale, scale).post_translate(dx, dy),
                SpreadMode::Pad,
            )
        }
        ImageScaleMode::Fit => {
            let scale = (bw / iw).min(bh / ih);
            let dw = iw * scale;
            let dh = ih * scale;
            let dx = bounds.left() + (bw - dw) * 0.5;
            let dy = bounds.top() + (bh - dh) * 0.5;
            (
                Transform::from_scale(scale, scale).post_translate(dx, dy),
                SpreadMode::Pad,
            )
        }
        ImageScaleMode::Crop => {
            let crop = cfg.crop_rect.unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let u0 = crop[0].clamp(0.0, 0.999) as f32;
            let v0 = crop[1].clamp(0.0, 0.999) as f32;
            let uw = (crop[2] - crop[0]).max(0.001) as f32;
            let vh = (crop[3] - crop[1]).max(0.001) as f32;
            let sx = bw / (iw * uw);
            let sy = bh / (ih * vh);
            let tx = bounds.left() - u0 * iw * sx;
            let ty = bounds.top() - v0 * ih * sy;
            (
                Transform::from_scale(sx, sy).post_translate(tx, ty),
                SpreadMode::Pad,
            )
        }
    }
}

// ============================================================================
// Pattern Paint (Grid, BrickHorizontal, BrickVertical + Source-Node Hook)
// ============================================================================

fn load_pattern_source(ctx: &mut PaintContext<'_>, pat: &PatternPaint) -> Option<Arc<Pixmap>> {
    if let Some(node_id) = pat.source_node_id {
        if let Some(cb) = ctx.render_source_node.as_mut() {
            if let Some(pm) = cb(node_id) {
                return Some(pm);
            }
        }
    }
    if let Some(asset) = &pat.asset_path {
        return load_image_from_ctx(ctx, asset);
    }
    None
}

/// Compose a seamless repeating super-tile incorporating `tile_type` and `spacing`.
pub fn build_pattern_tile(src: &Pixmap, pat: &PatternPaint) -> Option<Pixmap> {
    let mut cfg = pat.clone();
    cfg.sanitize();
    let sw = src.width().max(1);
    let sh = src.height().max(1);
    let sp_x = cfg.spacing[0].clamp(0.0, 1024.0);
    let sp_y = cfg.spacing[1].clamp(0.0, 1024.0);
    let cell_w = (f64::from(sw) + sp_x).round().max(1.0) as u32;
    let cell_h = (f64::from(sh) + sp_y).round().max(1.0) as u32;

    let (raw_w, raw_h) = match cfg.tile_type {
        PatternTileType::Grid => (cell_w, cell_h),
        PatternTileType::BrickHorizontal => (cell_w, cell_h.saturating_mul(2)),
        PatternTileType::BrickVertical => (cell_w.saturating_mul(2), cell_h),
    };
    let downscale = (f64::from(MAX_PATTERN_TILE_DIM) / f64::from(raw_w.max(raw_h))).min(1.0);
    let tile_w = (f64::from(raw_w) * downscale)
        .round()
        .clamp(1.0, f64::from(MAX_PATTERN_TILE_DIM)) as u32;
    let tile_h = (f64::from(raw_h) * downscale)
        .round()
        .clamp(1.0, f64::from(MAX_PATTERN_TILE_DIM)) as u32;

    let mut tile = Pixmap::new(tile_w, tile_h)?;
    let s = downscale as f32;
    let pp = PixmapPaint {
        opacity: 1.0,
        blend_mode: SkiaBlend::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    let cw_f = cell_w as f32 * s;
    let ch_f = cell_h as f32 * s;

    let draw_at = |dst: &mut Pixmap, tx: f32, ty: f32| {
        let xf = Transform::from_scale(s, s).post_translate(tx, ty);
        dst.draw_pixmap(0, 0, src.as_ref(), &pp, xf, None);
    };

    match cfg.tile_type {
        PatternTileType::Grid => {
            draw_at(&mut tile, 0.0, 0.0);
        }
        PatternTileType::BrickHorizontal => {
            draw_at(&mut tile, 0.0, 0.0);
            draw_at(&mut tile, -cw_f * 0.5, ch_f);
            draw_at(&mut tile, cw_f * 0.5, ch_f);
        }
        PatternTileType::BrickVertical => {
            draw_at(&mut tile, 0.0, 0.0);
            draw_at(&mut tile, cw_f, -ch_f * 0.5);
            draw_at(&mut tile, cw_f, ch_f * 0.5);
        }
    }
    Some(tile)
}

fn pattern_transform(pat: &PatternPaint, tile: &Pixmap, src: &Pixmap) -> Transform {
    let mut cfg = pat.clone();
    cfg.sanitize();
    let sp_x = cfg.spacing[0].clamp(0.0, 1024.0);
    let sp_y = cfg.spacing[1].clamp(0.0, 1024.0);
    let raw_w = match cfg.tile_type {
        PatternTileType::BrickVertical => (f64::from(src.width()) + sp_x) * 2.0,
        _ => f64::from(src.width()) + sp_x,
    };
    let raw_h = match cfg.tile_type {
        PatternTileType::BrickHorizontal => (f64::from(src.height()) + sp_y) * 2.0,
        _ => f64::from(src.height()) + sp_y,
    };
    let comp_x = (raw_w / f64::from(tile.width().max(1))) as f32;
    let comp_y = (raw_h / f64::from(tile.height().max(1))) as f32;
    let scale = (cfg.scale as f32).clamp(0.01, 64.0);
    Transform::from_scale(scale * comp_x, scale * comp_y).post_rotate(cfg.rotation_deg as f32)
}

#[allow(clippy::too_many_arguments)]
fn render_pattern_fill(
    target: &mut Pixmap,
    pat: &PatternPaint,
    path: &Path,
    fill_rule: FillRule,
    op: f32,
    skia_blend: SkiaBlend,
    transform: Transform,
    mask: Option<&Mask>,
    ctx: &mut PaintContext<'_>,
) {
    let Some(src) = load_pattern_source(ctx, pat) else {
        return;
    };
    let Some(tile) = build_pattern_tile(&src, pat) else {
        return;
    };
    let pat_ts = pattern_transform(pat, &tile, &src);
    let paint = Paint {
        anti_alias: true,
        blend_mode: skia_blend,
        shader: Pattern::new(
            tile.as_ref(),
            SpreadMode::Repeat,
            FilterQuality::Bilinear,
            op,
            pat_ts,
        ),
        ..Default::default()
    };
    target.fill_path(path, &paint, fill_rule, transform, mask);
}

// ============================================================================
// Small Internal Helpers
// ============================================================================

fn split_skia_subpaths(path: &BezPath) -> Vec<Path> {
    let mut out = Vec::new();
    let mut pb = PathBuilder::new();
    let mut has_draw = false;
    for el in path.iter() {
        match el {
            PathEl::MoveTo(p) => {
                if has_draw {
                    if let Some(sp) = pb.finish() {
                        out.push(sp);
                    }
                    pb = PathBuilder::new();
                    has_draw = false;
                }
                if p.x.is_finite() && p.y.is_finite() {
                    pb.move_to(p.x as f32, p.y as f32);
                }
            }
            PathEl::LineTo(p) if p.x.is_finite() && p.y.is_finite() => {
                pb.line_to(p.x as f32, p.y as f32);
                has_draw = true;
            }
            PathEl::QuadTo(p1, p2)
                if p1.x.is_finite() && p1.y.is_finite() && p2.x.is_finite() && p2.y.is_finite() =>
            {
                pb.quad_to(p1.x as f32, p1.y as f32, p2.x as f32, p2.y as f32);
                has_draw = true;
            }
            PathEl::CurveTo(p1, p2, p3)
                if p1.x.is_finite()
                    && p1.y.is_finite()
                    && p2.x.is_finite()
                    && p2.y.is_finite()
                    && p3.x.is_finite()
                    && p3.y.is_finite() =>
            {
                pb.cubic_to(
                    p1.x as f32,
                    p1.y as f32,
                    p2.x as f32,
                    p2.y as f32,
                    p3.x as f32,
                    p3.y as f32,
                );
                has_draw = true;
            }
            PathEl::ClosePath if has_draw => {
                pb.close();
                if let Some(sp) = pb.finish() {
                    out.push(sp);
                }
                pb = PathBuilder::new();
                has_draw = false;
            }
            _ => {}
        }
    }
    if has_draw {
        if let Some(sp) = pb.finish() {
            out.push(sp);
        }
    }
    out
}

fn build_rect_path(rect: Rect) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.push_rect(rect);
    pb.finish()
}

fn combine_masks(outer: Option<&Mask>, inner: &Mask, w: u32, h: u32) -> Option<Mask> {
    let o = outer?;
    let mut out = Mask::new(w, h)?;
    for ((d, &a), &b) in out.data_mut().iter_mut().zip(o.data()).zip(inner.data()) {
        *d = ((u16::from(a) * u16::from(b) + 127) / 255) as u8;
    }
    Some(out)
}

fn rgba_to_skia(c: [f32; 4]) -> SkiaColor {
    SkiaColor::from_rgba(
        c[0].clamp(0.0, 1.0),
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
        c[3].clamp(0.0, 1.0),
    )
    .unwrap_or(SkiaColor::TRANSPARENT)
}

#[inline]
fn premul_u8(c: u8, a: u8) -> u8 {
    ((u16::from(c) * u16::from(a) + 127) / 255) as u8
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_vector::{
        line_path, rect_path, Color, Corners, DynamicStroke, PerSideWeight, WidthProfile,
        WidthStop,
    };

    fn solid_rect_pixmap(w: u32, h: u32, rgba: [u8; 4]) -> Pixmap {
        let mut pm = Pixmap::new(w, h).unwrap();
        let p = PremultipliedColorU8::from_rgba(
            premul_u8(rgba[0], rgba[3]),
            premul_u8(rgba[1], rgba[3]),
            premul_u8(rgba[2], rgba[3]),
            rgba[3],
        )
        .unwrap();
        pm.pixels_mut().fill(p);
        pm
    }

    fn checker_pixmap(w: u32, h: u32) -> Pixmap {
        let mut pm = Pixmap::new(w, h).unwrap();
        for y in 0..h {
            for x in 0..w {
                let c = if ((x / 4) + (y / 4)) % 2 == 0 {
                    PremultipliedColorU8::from_rgba(240, 80, 60, 255).unwrap()
                } else {
                    PremultipliedColorU8::from_rgba(40, 140, 240, 255).unwrap()
                };
                pm.pixels_mut()[(y * w + x) as usize] = c;
            }
        }
        pm
    }

    fn pixel_rgba(pm: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let p = pm.pixel(x, y).unwrap();
        [p.red(), p.green(), p.blue(), p.alpha()]
    }

    fn non_transparent_count(pm: &Pixmap) -> usize {
        pm.pixels().iter().filter(|p| p.alpha() > 0).count()
    }

    #[test]
    fn bezpath_to_skia_and_17_blend_modes_render() {
        let mut bp = rect_path(60.0, 40.0, &Corners::default());
        bp.line_to((f64::NAN, 10.0)); // dropped cleanly
        let skia_path = bezpath_to_skia(&bp).expect("valid path");

        let mut base = solid_rect_pixmap(64, 48, [120, 140, 180, 255]);
        let mut fills = Vec::new();
        for &mode in &VectorBlendMode::ALL {
            let mut p = VecPaint::solid(Color::from_rgba8(200, 90, 50, 255));
            p.blend = mode;
            p.opacity = 0.25;
            fills.push(p);
        }
        let mut ctx = PaintContext::empty();
        apply_fill_stack(
            &mut base,
            &fills,
            &skia_path,
            FillRule::EvenOdd,
            1.0,
            VectorBlendMode::PassThrough,
            Transform::from_translate(2.0, 4.0),
            None,
            &mut ctx,
        );
        let px = pixel_rgba(&base, 20, 20);
        assert_eq!(px[3], 255);
        assert_ne!(px, [120, 140, 180, 255]);
    }

    #[test]
    fn all_four_gradient_kinds_and_handles_render_deterministically() {
        let rect_bp = rect_path(80.0, 80.0, &Corners::default());
        let skia_path = bezpath_to_skia(&rect_bp).unwrap();
        let stops = vec![
            GradientStop {
                position: 0.0,
                color: Color::from_rgba8(255, 0, 0, 255),
            },
            GradientStop {
                position: 1.0,
                color: Color::from_rgba8(0, 0, 255, 255),
            },
        ];

        for kind in [
            GradientKind::Linear,
            GradientKind::Radial,
            GradientKind::Angular,
            GradientKind::Diamond,
        ] {
            let handles = match kind {
                GradientKind::Linear => GradientHandles {
                    start: [0.0, 0.5],
                    end: [1.0, 0.5],
                    width: [0.0, 1.0],
                },
                GradientKind::Radial | GradientKind::Angular | GradientKind::Diamond => {
                    GradientHandles {
                        start: [0.5, 0.5],
                        end: [1.0, 0.5],
                        width: [0.5, 1.0],
                    }
                }
            };
            let paint = VecPaint {
                visible: true,
                opacity: 1.0,
                blend: VectorBlendMode::Normal,
                kind: PaintKind::Gradient(GradientPaint {
                    kind,
                    stops: stops.clone(),
                    handles,
                }),
                palette_slot: None,
            };
            let mut pm = Pixmap::new(80, 80).unwrap();
            let mut ctx = PaintContext::empty();
            apply_fill_paint(
                &mut pm,
                &paint,
                &skia_path,
                FillRule::EvenOdd,
                1.0,
                VectorBlendMode::Normal,
                Transform::identity(),
                None,
                &mut ctx,
            );
            assert!(non_transparent_count(&pm) > 6000, "{kind:?} mostly empty");

            match kind {
                GradientKind::Linear => {
                    assert!(pixel_rgba(&pm, 4, 40)[0] > pixel_rgba(&pm, 75, 40)[0]);
                    assert!(pixel_rgba(&pm, 75, 40)[2] > pixel_rgba(&pm, 4, 40)[2]);
                }
                GradientKind::Radial | GradientKind::Diamond => {
                    assert!(pixel_rgba(&pm, 40, 40)[0] > pixel_rgba(&pm, 4, 4)[0]);
                    assert!(pixel_rgba(&pm, 4, 4)[2] > pixel_rgba(&pm, 40, 40)[2]);
                }
                GradientKind::Angular => {
                    // Angle varies around center so top and bottom differ cleanly.
                    assert_ne!(pixel_rgba(&pm, 40, 10), pixel_rgba(&pm, 40, 70));
                }
            }
        }
    }

    #[test]
    fn image_scale_modes_and_all_seven_filters_work() {
        let wide_src = Arc::new(checker_pixmap(32, 16));
        let bp = rect_path(64.0, 64.0, &Corners::default());
        let skia_path = bezpath_to_skia(&bp).unwrap();

        for mode in [
            ImageScaleMode::Fill,
            ImageScaleMode::Fit,
            ImageScaleMode::Crop,
            ImageScaleMode::Tile,
        ] {
            let src_clone = Arc::clone(&wide_src);
            let mut loader = move |_p: &str, _r: Option<&FsPath>| Some(Arc::clone(&src_clone));
            let mut ctx = PaintContext::with_image_loader(None, &mut loader);
            let paint = VecPaint {
                visible: true,
                opacity: 1.0,
                blend: VectorBlendMode::Normal,
                kind: PaintKind::Image(ImagePaint {
                    asset_path: "mem://checker".into(),
                    scale_mode: mode,
                    tile_scale: 1.0,
                    rotation_deg: 0.0,
                    crop_rect: Some([0.25, 0.0, 0.75, 1.0]),
                    filters: ImageFilters::default(),
                }),
                palette_slot: None,
            };
            let mut pm = Pixmap::new(64, 64).unwrap();
            apply_fill_paint(
                &mut pm,
                &paint,
                &skia_path,
                FillRule::EvenOdd,
                1.0,
                VectorBlendMode::Normal,
                Transform::identity(),
                None,
                &mut ctx,
            );
            assert!(non_transparent_count(&pm) > 1500, "{mode:?} empty");
            if mode == ImageScaleMode::Fit {
                // Top margin above letterboxed 2:1 image must stay transparent.
                assert_eq!(pixel_rgba(&pm, 32, 2)[3], 0);
                assert_eq!(pixel_rgba(&pm, 32, 32)[3], 255);
            } else {
                assert_eq!(pixel_rgba(&pm, 32, 2)[3], 255);
            }
        }

        // All 7 filters modify pixel output deterministically without panicking.
        let src = solid_rect_pixmap(8, 8, [120, 120, 120, 255]);
        let filters = ImageFilters {
            exposure: 0.4,
            contrast: 0.3,
            saturation: -0.5,
            temperature: 0.5,
            tint: 0.3,
            highlights: 0.2,
            shadows: -0.2,
        };
        let adj = apply_image_filters(&src, &filters);
        assert_ne!(pixel_rgba(&adj, 4, 4), pixel_rgba(&src, 4, 4));
        assert_eq!(pixel_rgba(&adj, 4, 4)[3], 255);

        let sanitized = apply_image_filters(
            &src,
            &ImageFilters {
                exposure: f32::NAN,
                contrast: f32::INFINITY,
                ..ImageFilters::default()
            },
        );
        assert_eq!(pixel_rgba(&sanitized, 4, 4)[3], 255);
    }

    #[test]
    fn pattern_tile_types_and_source_node_hook_work() {
        let src = Arc::new(solid_rect_pixmap(8, 8, [220, 120, 40, 255]));
        let bp = rect_path(64.0, 64.0, &Corners::default());
        let skia_path = bezpath_to_skia(&bp).unwrap();

        for tile_type in [
            PatternTileType::Grid,
            PatternTileType::BrickHorizontal,
            PatternTileType::BrickVertical,
        ] {
            let src_clone = Arc::clone(&src);
            let mut node_hook = move |id: u64| (id == 42).then(|| Arc::clone(&src_clone));
            let mut ctx = PaintContext {
                project_root: None,
                load_image: None,
                render_source_node: Some(&mut node_hook),
            };
            let paint = VecPaint {
                visible: true,
                opacity: 1.0,
                blend: VectorBlendMode::Normal,
                kind: PaintKind::Pattern(PatternPaint {
                    source_node_id: Some(42),
                    asset_path: None,
                    tile_type,
                    scale: 1.0,
                    spacing: [4.0, 4.0],
                    rotation_deg: 0.0,
                }),
                palette_slot: None,
            };
            let mut pm = Pixmap::new(64, 64).unwrap();
            apply_fill_paint(
                &mut pm,
                &paint,
                &skia_path,
                FillRule::EvenOdd,
                1.0,
                VectorBlendMode::Normal,
                Transform::identity(),
                None,
                &mut ctx,
            );
            let count = non_transparent_count(&pm);
            assert!(count > 500 && count < 4096, "{tile_type:?} count={count}");

            // Brick offsets differ from regular Grid placement.
            let tile = build_pattern_tile(&src, &PatternPaint {
                source_node_id: Some(42),
                asset_path: None,
                tile_type,
                scale: 1.0,
                spacing: [4.0, 4.0],
                rotation_deg: 0.0,
            })
            .unwrap();
            match tile_type {
                PatternTileType::Grid => assert_eq!((tile.width(), tile.height()), (12, 12)),
                PatternTileType::BrickHorizontal => {
                    assert_eq!((tile.width(), tile.height()), (12, 24));
                    assert!(pixel_rgba(&tile, 0, 14)[3] > 0);
                }
                PatternTileType::BrickVertical => {
                    assert_eq!((tile.width(), tile.height()), (24, 12));
                    assert!(pixel_rgba(&tile, 14, 0)[3] > 0);
                }
            }
        }
    }

    #[test]
    fn stroke_stack_supports_align_perside_dashes_arrows_width_wobble_and_gradient() {
        let sq = rect_path(60.0, 60.0, &Corners::default());
        let grad_stroke = VecPaint {
            visible: true,
            opacity: 1.0,
            blend: VectorBlendMode::Normal,
            kind: PaintKind::Gradient(GradientPaint {
                kind: GradientKind::Linear,
                stops: vec![
                    GradientStop {
                        position: 0.0,
                        color: Color::from_rgba8(0, 255, 120, 255),
                    },
                    GradientStop {
                        position: 1.0,
                        color: Color::from_rgba8(255, 80, 0, 255),
                    },
                ],
                handles: GradientHandles::default(),
            }),
            palette_slot: None,
        };
        let mut ctx = PaintContext::empty();

        // Inside vs Outside alignment on translated square.
        let mut inside_pm = Pixmap::new(100, 100).unwrap();
        apply_stroke_stack(
            &mut inside_pm,
            std::slice::from_ref(&grad_stroke),
            &StrokeProps {
                weight: 8.0,
                align: StrokeAlign::Inside,
                ..StrokeProps::default()
            },
            &sq,
            true,
            1.0,
            VectorBlendMode::Normal,
            Transform::from_translate(20.0, 20.0),
            None,
            &mut ctx,
        );
        assert_eq!(pixel_rgba(&inside_pm, 17, 50)[3], 0);
        assert!(pixel_rgba(&inside_pm, 23, 50)[3] > 0);

        let mut outside_pm = Pixmap::new(100, 100).unwrap();
        apply_stroke_stack(
            &mut outside_pm,
            std::slice::from_ref(&grad_stroke),
            &StrokeProps {
                weight: 8.0,
                align: StrokeAlign::Outside,
                ..StrokeProps::default()
            },
            &sq,
            true,
            1.0,
            VectorBlendMode::Normal,
            Transform::from_translate(20.0, 20.0),
            None,
            &mut ctx,
        );
        assert!(pixel_rgba(&outside_pm, 17, 50)[3] > 0);
        assert_eq!(pixel_rgba(&outside_pm, 23, 50)[3], 0);

        // Per-side rectangle border weights.
        let mut perside_pm = Pixmap::new(80, 80).unwrap();
        apply_stroke_stack(
            &mut perside_pm,
            &[VecPaint::solid(Color::WHITE)],
            &StrokeProps {
                weight: 1.0,
                align: StrokeAlign::Inside,
                per_side: Some(PerSideWeight {
                    top: 12.0,
                    right: 4.0,
                    bottom: 0.0,
                    left: 8.0,
                }),
                ..StrokeProps::default()
            },
            &sq,
            true,
            1.0,
            VectorBlendMode::Normal,
            Transform::identity(),
            None,
            &mut ctx,
        );
        assert_eq!(pixel_rgba(&perside_pm, 30, 8)[3], 255);
        assert_eq!(pixel_rgba(&perside_pm, 30, 58)[3], 0);

        // Open dashed line with arrowheads, variable WidthProfile, and DynamicStroke wobble.
        let line = line_path(80.0, 40.0);
        let mut line_pm = Pixmap::new(120, 60).unwrap();
        apply_stroke_stack(
            &mut line_pm,
            &[grad_stroke],
            &StrokeProps {
                weight: 5.0,
                start_cap: StrokeCap::Circle,
                end_cap: StrokeCap::ArrowTriangle,
                dashes: vec![12.0, 6.0],
                dash_offset: 2.0,
                width_profile: Some(WidthProfile {
                    stops: vec![
                        WidthStop { t: 0.0, width_ratio: 0.5 },
                        WidthStop { t: 0.5, width_ratio: 1.8 },
                        WidthStop { t: 1.0, width_ratio: 0.6 },
                    ],
                }),
                dynamic_stroke: Some(DynamicStroke {
                    frequency: 3.0,
                    amplitude: 2.5,
                    seed: 7,
                }),
                ..StrokeProps::default()
            },
            &line,
            false,
            1.0,
            VectorBlendMode::Normal,
            Transform::from_translate(16.0, 10.0),
            None,
            &mut ctx,
        );
        assert!(non_transparent_count(&line_pm) > 200);
    }
}
