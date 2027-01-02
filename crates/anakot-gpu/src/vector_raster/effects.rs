//! Ordered CPU effect stack executor for `anakot-gpu::vector_raster`.
//!
//! Supports all 8 [`EffectKind`] variants deterministically on premultiplied
//! RGBA8 [`Pixmap`] buffers with zero external shader dependencies:
//! 1. `DropShadow` (spread, offset, blur, blend, `show_behind_transparent` knockout)
//! 2. `InnerShadow` (inverted alpha mask, spread, offset, blur, blend, clipped to silhouette)
//! 3. `LayerBlur` (3-pass separable box/Gaussian + progressive [`BlurGradient`])
//! 4. `BackgroundBlur` (within-scene/stage underlay blur + progressive [`BlurGradient`])
//! 5. `Noise` (seeded deterministic monochrome/RGB grain)
//! 6. `Texture` (seeded rotated procedural bump/paper grain)
//! 7. `Glass` (bevel normal, frost blur, refraction, chromatic dispersion, specular rim)
//! 8. `Shader` (deterministic procedural pattern generator)

use crate::vector_raster::paint::composite_safe_blend;
use anakot_core::{EvaluatedVectorClip, SceneStore, VectorNode, VectorNodeId};
use anakot_vector::{sanitize_f32, sanitize_f64, BlurGradient, Effect, EffectKind, VectorBlendMode};
use std::collections::{BTreeMap, HashSet, VecDeque};
use tiny_skia::{BlendMode as SkiaBlend, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};

/// Maximum blur radius (in pixels) processed directly to keep CPU work bounded.
const MAX_BLUR_RADIUS: f32 = 250.0;
/// Maximum pixel shift/offset magnitude applied inside a raster buffer.
const MAX_OFFSET_PX: f32 = 2000.0;
/// Maximum morphological spread radius in pixels.
const MAX_SPREAD_PX: usize = 64;
/// Number of pre-blurred levels blended smoothly for progressive blur ramps.
const PROGRESSIVE_LEVELS: usize = 5;
/// Maximum traversal depth when checking subtrees for underlay effects.
const MAX_TREE_DEPTH: usize = 64;

/// Inputs supplied to [`apply_effects_stack`] for one rendered node buffer.
#[derive(Debug, Clone, Copy)]
pub struct EffectContext<'a> {
    /// Node bounding box `[x, y, width, height]` in pixmap pixel coordinates.
    pub node_bounds: [f32; 4],
    /// Optional pre-composited scene or stage underlay pixels matching `foreground` size.
    pub underlay: Option<&'a Pixmap>,
    /// Optional unblurred silhouette coverage alpha (len == `width * height`).
    /// When `None`, the alpha channel of `foreground` is used.
    pub coverage_alpha: Option<&'a [u8]>,
    /// Additional opacity multiplier in `0.0..=1.0`.
    pub opacity: f32,
}

impl<'a> EffectContext<'a> {
    /// Construct a default context covering the entire pixmap with no underlay.
    pub fn for_pixmap(width: u32, height: u32) -> Self {
        Self {
            node_bounds: [0.0, 0.0, width as f32, height as f32],
            underlay: None,
            coverage_alpha: None,
            opacity: 1.0,
        }
    }

    /// Attach a CPU underlay pixmap for `BackgroundBlur` and `Glass`.
    pub fn with_underlay(mut self, underlay: Option<&'a Pixmap>) -> Self {
        self.underlay = underlay;
        self
    }

    /// Attach an explicit silhouette alpha mask.
    pub fn with_coverage(mut self, coverage: Option<&'a [u8]>) -> Self {
        self.coverage_alpha = coverage;
        self
    }

    /// Set the overall node opacity multiplier (clamped to `0.0..=1.0`).
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = sanitize_f32(opacity, 1.0, 0.0, 1.0);
        self
    }

    /// Set the node bounds `[x, y, width, height]` in pixmap coordinates.
    pub fn with_bounds(mut self, bounds: [f32; 4]) -> Self {
        self.node_bounds = bounds;
        self
    }
}

/// True when `effects` contains at least one visible effect.
pub fn has_visible_effects(effects: &[Effect]) -> bool {
    effects.iter().any(|e| e.visible)
}

/// True when `node` directly carries a visible effect that samples behind the node.
pub fn node_needs_stage_underlay(node: &VectorNode) -> bool {
    node.visible && (node.needs_stage_underlay || node.effects.iter().any(Effect::requires_underlay))
}

/// True when `root_id` or any visible descendant in `scene` needs stage underlay pixels.
pub fn subtree_needs_stage_underlay(scene: &SceneStore, root_id: VectorNodeId) -> bool {
    let mut visited = HashSet::new();
    let mut stack = vec![(root_id, 0usize)];
    while let Some((id, depth)) = stack.pop() {
        if depth > MAX_TREE_DEPTH || !visited.insert(id) {
            continue;
        }
        let Some(node) = scene.get(id) else {
            continue;
        };
        if !node.visible {
            continue;
        }
        if node.effects.iter().any(Effect::requires_underlay) {
            return true;
        }
        for &cid in &node.children {
            stack.push((cid, depth + 1));
        }
    }
    false
}

/// True when any visible node in an [`EvaluatedVectorClip`] subtree needs stage underlay pixels.
pub fn evaluated_needs_stage_underlay(scene: &SceneStore, evaluated: &EvaluatedVectorClip) -> bool {
    let mut visited = HashSet::new();
    let mut stack = vec![(evaluated.root_id, 0usize)];
    while let Some((id, depth)) = stack.pop() {
        if depth > MAX_TREE_DEPTH || !visited.insert(id) {
            continue;
        }
        let Some(node) = evaluated.node(scene, id) else {
            continue;
        };
        if !node.visible {
            continue;
        }
        if node.effects.iter().any(Effect::requires_underlay) {
            return true;
        }
        for &cid in &node.children {
            stack.push((cid, depth + 1));
        }
    }
    false
}

/// Execute an ordered `effects` stack on `foreground`, returning the composited buffer.
///
/// Effects execute strictly in slice order (`0..effects.len()`), so `[DropShadow, LayerBlur]`
/// blurs the shadow together with the layer whereas `[LayerBlur, DropShadow]` casts a fresh
/// shadow from the already-blurred layer.
pub fn apply_effects_stack(
    foreground: &Pixmap,
    effects: &[Effect],
    ctx: &EffectContext<'_>,
) -> Option<Pixmap> {
    let width = foreground.width();
    let height = foreground.height();
    if width == 0 || height == 0 {
        return None;
    }

    let mut working = foreground.clone();
    if !has_visible_effects(effects) {
        return Some(working);
    }

    let w = width as usize;
    let h = height as usize;
    let pixel_count = w * h;
    let eff_opacity = sanitize_f32(ctx.opacity, 1.0, 0.0, 1.0);
    let bounds = sanitize_bounds(ctx.node_bounds, width, height);

    let underlay_match = ctx
        .underlay
        .filter(|u| u.width() == width && u.height() == height);

    // Precompute explicit coverage alpha only when supplied and sized cleanly.
    let explicit_coverage = ctx.coverage_alpha.filter(|a| a.len() == pixel_count);

    for effect in effects {
        if !effect.visible {
            continue;
        }
        let blend = effect.blend;
        match &effect.kind {
            EffectKind::DropShadow {
                color,
                offset_x,
                offset_y,
                blur,
                spread,
                show_behind_transparent,
            } => {
                let c = color.to_rgba_f32();
                let shadow = build_drop_shadow(
                    &working,
                    explicit_coverage,
                    c,
                    *offset_x,
                    *offset_y,
                    *blur,
                    *spread,
                    *show_behind_transparent,
                    eff_opacity,
                );
                if let Some(sh) = shadow {
                    composite_behind(&mut working, &sh);
                }
            }
            EffectKind::InnerShadow {
                color,
                offset_x,
                offset_y,
                blur,
                spread,
            } => {
                let c = color.to_rgba_f32();
                let coverage_owned;
                let cov = if let Some(ec) = explicit_coverage {
                    ec
                } else {
                    coverage_owned = extract_alpha(working.data(), pixel_count);
                    &coverage_owned
                };
                if let Some(inner) =
                    build_inner_shadow(w, h, cov, c, *offset_x, *offset_y, *blur, *spread, eff_opacity)
                {
                    composite_safe_blend(&mut working, &inner, blend);
                }
            }
            EffectKind::LayerBlur {
                radius,
                progressive,
            } => {
                let r = sanitize_f32(*radius as f32, 0.0, 0.0, MAX_BLUR_RADIUS);
                if let Some(pg) = progressive {
                    blur_premultiplied_progressive(
                        working.data_mut(),
                        w,
                        h,
                        bounds,
                        *pg,
                        false,
                    );
                } else if r > 0.25 {
                    blur_premultiplied_rgba8_fast(working.data_mut(), w, h, r, false);
                }
            }
            EffectKind::BackgroundBlur {
                radius,
                progressive,
            } => {
                let Some(under) = underlay_match else {
                    continue;
                };
                let coverage_owned;
                let cov = if let Some(ec) = explicit_coverage {
                    ec
                } else {
                    coverage_owned = extract_alpha(working.data(), pixel_count);
                    &coverage_owned
                };
                let mut blurred = under.clone();
                let r = sanitize_f32(*radius as f32, 0.0, 0.0, MAX_BLUR_RADIUS);
                if let Some(pg) = progressive {
                    blur_premultiplied_progressive(
                        blurred.data_mut(),
                        w,
                        h,
                        bounds,
                        *pg,
                        true,
                    );
                } else if r > 0.25 {
                    blur_premultiplied_rgba8_clamped(blurred.data_mut(), w, h, r);
                }
                let behind = blend_backdrop_over_underlay(under, blurred, cov, blend);
                composite_behind(&mut working, &behind);
            }
            EffectKind::Noise {
                intensity,
                scale,
                monochrome,
                seed,
            } => {
                let coverage_owned;
                let cov = if let Some(ec) = explicit_coverage {
                    ec
                } else {
                    coverage_owned = extract_alpha(working.data(), pixel_count);
                    &coverage_owned
                };
                if let Some(noise_pm) =
                    build_noise_layer(w, h, cov, *intensity, *scale, *monochrome, *seed, eff_opacity)
                {
                    composite_safe_blend(&mut working, &noise_pm, blend);
                }
            }
            EffectKind::Texture {
                strength,
                scale,
                angle_deg,
                seed,
            } => {
                let coverage_owned;
                let cov = if let Some(ec) = explicit_coverage {
                    ec
                } else {
                    coverage_owned = extract_alpha(working.data(), pixel_count);
                    &coverage_owned
                };
                if let Some(tex_pm) = build_texture_layer(
                    w,
                    h,
                    cov,
                    *strength,
                    *scale,
                    *angle_deg,
                    *seed,
                    eff_opacity,
                ) {
                    composite_safe_blend(&mut working, &tex_pm, blend);
                }
            }
            EffectKind::Glass {
                refraction,
                dispersion,
                depth,
                frost,
                specular,
            } => {
                let coverage_owned;
                let cov = if let Some(ec) = explicit_coverage {
                    ec
                } else {
                    coverage_owned = extract_alpha(working.data(), pixel_count);
                    &coverage_owned
                };
                if let Some(glass_pm) = build_glass_layer(
                    w,
                    h,
                    cov,
                    underlay_match,
                    *refraction,
                    *dispersion,
                    *depth,
                    *frost,
                    *specular,
                    eff_opacity,
                ) {
                    let behind = match underlay_match {
                        Some(under) if !matches!(blend, VectorBlendMode::PassThrough | VectorBlendMode::Normal) => {
                            blend_backdrop_over_underlay(under, glass_pm, cov, blend)
                        }
                        _ => glass_pm,
                    };
                    composite_behind(&mut working, &behind);
                }
            }
            EffectKind::Shader { shader_id, params } => {
                let coverage_owned;
                let cov = if let Some(ec) = explicit_coverage {
                    ec
                } else {
                    coverage_owned = extract_alpha(working.data(), pixel_count);
                    &coverage_owned
                };
                if let Some(shader_pm) =
                    build_shader_layer(w, h, bounds, cov, shader_id, params, eff_opacity)
                {
                    composite_safe_blend(&mut working, &shader_pm, blend);
                }
            }
        }
    }

    Some(working)
}

/// Fast 3-pass separable zero-padded box blur approximating a Gaussian kernel.
/// Matches `shape_raster.rs` zero-edge behavior for shadow parity.
pub fn blur_premultiplied_rgba8(buf: &mut [u8], width: usize, height: usize, blur_radius: f32) {
    blur_premultiplied_rgba8_impl(buf, width, height, blur_radius, false);
}

/// Fast 3-pass separable edge-clamped box blur approximating a Gaussian kernel.
/// Uses 2× (`radius >= 8`) or 4× (`radius >= 20`) box-downsample -> blur -> bilinear-upsample
/// for large radii. Prevents dark transparent borders when blurring opaque underlays.
pub fn blur_premultiplied_rgba8_clamped(
    buf: &mut [u8],
    width: usize,
    height: usize,
    blur_radius: f32,
) {
    blur_premultiplied_rgba8_fast(buf, width, height, blur_radius, true);
}

/// Large-radius accelerated blur (`2×` at `radius >= 8`, `4×` at `radius >= 20`).
pub fn blur_premultiplied_rgba8_fast(
    buf: &mut [u8],
    width: usize,
    height: usize,
    blur_radius: f32,
    clamp_edges: bool,
) {
    if width == 0 || height == 0 || buf.len() != width * height * 4 || blur_radius <= 0.25 {
        return;
    }
    let factor = if blur_radius >= 20.0 && width >= 16 && height >= 16 {
        4usize
    } else if blur_radius >= 8.0 && width >= 8 && height >= 8 {
        2usize
    } else {
        1usize
    };
    if factor == 1 {
        blur_premultiplied_rgba8_impl(buf, width, height, blur_radius, clamp_edges);
        return;
    }
    let dw = width.div_ceil(factor);
    let dh = height.div_ceil(factor);
    let mut small = downsample_premul_box(buf, width, height, dw, dh, factor);
    blur_premultiplied_rgba8_impl(&mut small, dw, dh, blur_radius / (factor as f32), clamp_edges);
    upsample_premul_bilinear(&small, dw, dh, buf, width, height);
}

fn downsample_premul_box(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    factor: usize,
) -> Vec<u8> {
    let mut dst = vec![0u8; dw * dh * 4];
    for dy in 0..dh {
        let y0 = dy * factor;
        let y1 = (y0 + factor).min(sh);
        for dx in 0..dw {
            let x0 = dx * factor;
            let x1 = (x0 + factor).min(sw);
            let mut acc = [0u32; 4];
            let mut count = 0u32;
            for sy in y0..y1 {
                let row = sy * sw;
                for sx in x0..x1 {
                    let i = (row + sx) * 4;
                    acc[0] += src[i] as u32;
                    acc[1] += src[i + 1] as u32;
                    acc[2] += src[i + 2] as u32;
                    acc[3] += src[i + 3] as u32;
                    count += 1;
                }
            }
            let di = (dy * dw + dx) * 4;
            let half = count / 2;
            for ch in 0..4 {
                dst[di + ch] = ((acc[ch] + half) / count) as u8;
            }
        }
    }
    dst
}

fn upsample_premul_bilinear(
    src: &[u8],
    sw: usize,
    sh: usize,
    dst: &mut [u8],
    dw: usize,
    dh: usize,
) {
    let max_x = (sw - 1) as f32;
    let max_y = (sh - 1) as f32;
    let scale_x = sw as f32 / dw as f32;
    let scale_y = sh as f32 / dh as f32;
    for dy in 0..dh {
        let sy = (((dy as f32 + 0.5) * scale_y) - 0.5).clamp(0.0, max_y);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        let wy0 = 1.0 - fy;
        for dx in 0..dw {
            let sx = (((dx as f32 + 0.5) * scale_x) - 0.5).clamp(0.0, max_x);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let wx0 = 1.0 - fx;

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let di = (dy * dw + dx) * 4;
            for ch in 0..4 {
                let top = src[i00 + ch] as f32 * wx0 + src[i10 + ch] as f32 * fx;
                let bot = src[i01 + ch] as f32 * wx0 + src[i11 + ch] as f32 * fx;
                dst[di + ch] = (top * wy0 + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Progressive blur interpolating smoothly across a discrete bank of 3-pass separable blurs.
pub fn blur_premultiplied_progressive(
    buf: &mut [u8],
    width: usize,
    height: usize,
    node_bounds: [f32; 4],
    gradient: BlurGradient,
    clamp_edges: bool,
) {
    if width == 0 || height == 0 || buf.len() != width * height * 4 {
        return;
    }
    let mut grad = gradient;
    grad.sanitize();
    let r0 = sanitize_f32(grad.start_radius as f32, 0.0, 0.0, MAX_BLUR_RADIUS);
    let r1 = sanitize_f32(grad.end_radius as f32, 0.0, 0.0, MAX_BLUR_RADIUS);
    let r_min = r0.min(r1);
    let r_max = r0.max(r1);
    if r_max <= 0.25 {
        return;
    }
    if (r_max - r_min).abs() <= 0.25 {
        blur_premultiplied_rgba8_impl(buf, width, height, r_max, clamp_edges);
        return;
    }

    let mut levels: Vec<Vec<u8>> = Vec::with_capacity(PROGRESSIVE_LEVELS);
    for i in 0..PROGRESSIVE_LEVELS {
        let frac = i as f32 / (PROGRESSIVE_LEVELS - 1) as f32;
        let radius = r_min + (r_max - r_min) * frac;
        let mut copy = buf.to_vec();
        if radius > 0.25 {
            blur_premultiplied_rgba8_fast(&mut copy, width, height, radius, clamp_edges);
        }
        levels.push(copy);
    }

    let [bx, by, bw, bh] = sanitize_bounds(node_bounds, width as u32, height as u32);
    let sx = bx + grad.start[0] as f32 * bw;
    let sy = by + grad.start[1] as f32 * bh;
    let ex = bx + grad.end[0] as f32 * bw;
    let ey = by + grad.end[1] as f32 * bh;
    let dx = ex - sx;
    let dy = ey - sy;
    let len_sq = dx * dx + dy * dy;
    let max_idx = (PROGRESSIVE_LEVELS - 1) as f32;

    for y in 0..height {
        let py = y as f32 + 0.5;
        for x in 0..width {
            let px = x as f32 + 0.5;
            let raw_t = if len_sq > 1e-6 {
                ((px - sx) * dx + (py - sy) * dy) / len_sq
            } else {
                0.0
            };
            let t = raw_t.clamp(0.0, 1.0);
            let target_r = r0 + (r1 - r0) * t;
            let pos = ((target_r - r_min) / (r_max - r_min)).clamp(0.0, 1.0) * max_idx;
            let i0 = pos.floor() as usize;
            let i1 = (i0 + 1).min(PROGRESSIVE_LEVELS - 1);
            let frac = pos - i0 as f32;
            let inv = 1.0 - frac;

            let pi = (y * width + x) * 4;
            for ch in 0..4 {
                let v = levels[i0][pi + ch] as f32 * inv + levels[i1][pi + ch] as f32 * frac;
                buf[pi + ch] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn blur_premultiplied_rgba8_impl(
    buf: &mut [u8],
    width: usize,
    height: usize,
    blur_radius: f32,
    clamp_edges: bool,
) {
    if width == 0 || height == 0 || buf.len() != width * height * 4 {
        return;
    }
    let radius = sanitize_f32(blur_radius, 0.0, 0.0, MAX_BLUR_RADIUS);
    if radius <= 0.25 {
        return;
    }
    let sigma = (radius * 0.5).clamp(0.5, MAX_BLUR_RADIUS * 0.5);
    let radii = boxes_for_gauss_3(sigma);
    let mut tmp = vec![0u8; buf.len()];
    for r in radii {
        if r == 0 {
            continue;
        }
        box_blur_h(buf, &mut tmp, width, height, r, clamp_edges);
        box_blur_v(&tmp, buf, width, height, r, clamp_edges);
    }
}

fn boxes_for_gauss_3(sigma: f32) -> [usize; 3] {
    let w_ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    wl = wl.max(1);
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma - 3.0 * (wl * wl) as f32 - 12.0 * wl as f32 - 9.0)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round().clamp(0.0, 3.0) as usize;
    let mut out = [0usize; 3];
    for (i, slot) in out.iter_mut().enumerate() {
        let w = if i < m { wl } else { wu };
        *slot = ((w - 1) / 2).max(0) as usize;
    }
    out
}

fn box_blur_h(src: &[u8], dst: &mut [u8], width: usize, height: usize, r: usize, clamp_edges: bool) {
    let diam = (2 * r + 1) as u32;
    let half = diam / 2;
    let max_x = width - 1;
    for y in 0..height {
        let row = y * width;
        let mut acc = [0u32; 4];
        if clamp_edges {
            let left_i = row * 4;
            for (ch, acc_ch) in acc.iter_mut().enumerate() {
                *acc_ch += src[left_i + ch] as u32 * (r as u32);
            }
            for x in 0..=r {
                let i = (row + x.min(max_x)) * 4;
                for ch in 0..4 {
                    acc[ch] += src[i + ch] as u32;
                }
            }
        } else {
            let init_end = r.min(max_x);
            for x in 0..=init_end {
                let i = (row + x) * 4;
                for ch in 0..4 {
                    acc[ch] += src[i + ch] as u32;
                }
            }
        }
        for x in 0..width {
            let oi = (row + x) * 4;
            for ch in 0..4 {
                dst[oi + ch] = ((acc[ch] + half) / diam) as u8;
            }
            let add_x = x + r + 1;
            if clamp_edges {
                let ai = (row + add_x.min(max_x)) * 4;
                let si = (row + x.saturating_sub(r)) * 4;
                for ch in 0..4 {
                    acc[ch] = acc[ch] + src[ai + ch] as u32 - src[si + ch] as u32;
                }
            } else {
                if add_x < width {
                    let ai = (row + add_x) * 4;
                    for ch in 0..4 {
                        acc[ch] += src[ai + ch] as u32;
                    }
                }
                if x >= r {
                    let si = (row + (x - r)) * 4;
                    for ch in 0..4 {
                        acc[ch] -= src[si + ch] as u32;
                    }
                }
            }
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], width: usize, height: usize, r: usize, clamp_edges: bool) {
    let diam = (2 * r + 1) as u32;
    let half = diam / 2;
    let max_y = height - 1;
    for x in 0..width {
        let mut acc = [0u32; 4];
        if clamp_edges {
            let top_i = x * 4;
            for ch in 0..4 {
                acc[ch] += src[top_i + ch] as u32 * (r as u32);
            }
            for y in 0..=r {
                let i = (y.min(max_y) * width + x) * 4;
                for ch in 0..4 {
                    acc[ch] += src[i + ch] as u32;
                }
            }
        } else {
            let init_end = r.min(max_y);
            for y in 0..=init_end {
                let i = (y * width + x) * 4;
                for ch in 0..4 {
                    acc[ch] += src[i + ch] as u32;
                }
            }
        }
        for y in 0..height {
            let oi = (y * width + x) * 4;
            for ch in 0..4 {
                dst[oi + ch] = ((acc[ch] + half) / diam) as u8;
            }
            let add_y = y + r + 1;
            if clamp_edges {
                let ai = (add_y.min(max_y) * width + x) * 4;
                let si = (y.saturating_sub(r) * width + x) * 4;
                for ch in 0..4 {
                    acc[ch] = acc[ch] + src[ai + ch] as u32 - src[si + ch] as u32;
                }
            } else {
                if add_y < height {
                    let ai = (add_y * width + x) * 4;
                    for ch in 0..4 {
                        acc[ch] += src[ai + ch] as u32;
                    }
                }
                if y >= r {
                    let si = ((y - r) * width + x) * 4;
                    for ch in 0..4 {
                        acc[ch] -= src[si + ch] as u32;
                    }
                }
            }
        }
    }
}

fn blur_alpha_plane_fast(alpha: &mut [u8], width: usize, height: usize, radius: f32, outside_val: u8) {
    if width == 0 || height == 0 || alpha.len() != width * height || radius <= 0.25 {
        return;
    }
    let factor = if radius >= 20.0 && width >= 16 && height >= 16 {
        4usize
    } else if radius >= 8.0 && width >= 8 && height >= 8 {
        2usize
    } else {
        1usize
    };
    if factor == 1 {
        blur_alpha_plane(alpha, width, height, radius, outside_val);
        return;
    }
    let dw = width.div_ceil(factor);
    let dh = height.div_ceil(factor);
    let mut small = vec![0u8; dw * dh];
    for dy in 0..dh {
        let y0 = dy * factor;
        let y1 = (y0 + factor).min(height);
        for dx in 0..dw {
            let x0 = dx * factor;
            let x1 = (x0 + factor).min(width);
            let mut sum = 0u32;
            let mut count = 0u32;
            for sy in y0..y1 {
                let row = sy * width;
                for sx in x0..x1 {
                    sum += alpha[row + sx] as u32;
                    count += 1;
                }
            }
            small[dy * dw + dx] = ((sum + count / 2) / count) as u8;
        }
    }
    blur_alpha_plane(&mut small, dw, dh, radius / (factor as f32), outside_val);
    let max_x = (dw - 1) as f32;
    let max_y = (dh - 1) as f32;
    let scale_x = dw as f32 / width as f32;
    let scale_y = dh as f32 / height as f32;
    for y in 0..height {
        let sy = (((y as f32 + 0.5) * scale_y) - 0.5).clamp(0.0, max_y);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(dh - 1);
        let fy = sy - y0 as f32;
        let wy0 = 1.0 - fy;
        for x in 0..width {
            let sx = (((x as f32 + 0.5) * scale_x) - 0.5).clamp(0.0, max_x);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(dw - 1);
            let fx = sx - x0 as f32;
            let wx0 = 1.0 - fx;
            let top = small[y0 * dw + x0] as f32 * wx0 + small[y0 * dw + x1] as f32 * fx;
            let bot = small[y1 * dw + x0] as f32 * wx0 + small[y1 * dw + x1] as f32 * fx;
            alpha[y * width + x] = (top * wy0 + bot * fy).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn blur_alpha_plane(alpha: &mut [u8], width: usize, height: usize, radius: f32, outside_val: u8) {
    if width == 0 || height == 0 || alpha.len() != width * height || radius <= 0.25 {
        return;
    }
    let sigma = (sanitize_f32(radius, 0.0, 0.0, MAX_BLUR_RADIUS) * 0.5).clamp(0.5, MAX_BLUR_RADIUS * 0.5);
    let radii = boxes_for_gauss_3(sigma);
    let mut tmp = vec![0u8; alpha.len()];
    let fill = outside_val as u32;
    for r in radii {
        if r == 0 {
            continue;
        }
        let diam = (2 * r + 1) as u32;
        let half = diam / 2;
        for y in 0..height {
            let row = y * width;
            let mut acc = fill * (r as u32);
            for x in 0..=r {
                acc += if x < width { alpha[row + x] as u32 } else { fill };
            }
            for x in 0..width {
                tmp[row + x] = ((acc + half) / diam) as u8;
                let add_x = x + r + 1;
                let add_v = if add_x < width { alpha[row + add_x] as u32 } else { fill };
                let sub_v = if x >= r { alpha[row + x - r] as u32 } else { fill };
                acc = acc + add_v - sub_v;
            }
        }
        for x in 0..width {
            let mut acc = fill * (r as u32);
            for y in 0..=r {
                acc += if y < height { tmp[y * width + x] as u32 } else { fill };
            }
            for y in 0..height {
                alpha[y * width + x] = ((acc + half) / diam) as u8;
                let add_y = y + r + 1;
                let add_v = if add_y < height { tmp[add_y * width + x] as u32 } else { fill };
                let sub_v = if y >= r { tmp[(y - r) * width + x] as u32 } else { fill };
                acc = acc + add_v - sub_v;
            }
        }
    }
}

/// O(W*H) separable morphological dilate (`is_dilate = true`) or erode (`is_dilate = false`).
fn morph_alpha(alpha: &mut [u8], width: usize, height: usize, radius: usize, is_dilate: bool) {
    let r = radius.min(MAX_SPREAD_PX);
    if r == 0 || width == 0 || height == 0 || alpha.len() != width * height {
        return;
    }
    let mut tmp = vec![0u8; alpha.len()];
    let mut dq: VecDeque<usize> = VecDeque::with_capacity(r * 2 + 2);

    // Horizontal pass.
    for y in 0..height {
        let row = y * width;
        dq.clear();
        let init = r.min(width - 1);
        for x in 0..=init {
            let v = alpha[row + x];
            while dq.back().is_some_and(|&i| if is_dilate { alpha[row + i] <= v } else { alpha[row + i] >= v }) {
                dq.pop_back();
            }
            dq.push_back(x);
        }
        for x in 0..width {
            let min_i = x.saturating_sub(r);
            while dq.front().is_some_and(|&i| i < min_i) {
                dq.pop_front();
            }
            tmp[row + x] = alpha[row + *dq.front().unwrap()];
            let nx = x + r + 1;
            if nx < width {
                let v = alpha[row + nx];
                while dq.back().is_some_and(|&i| if is_dilate { alpha[row + i] <= v } else { alpha[row + i] >= v }) {
                    dq.pop_back();
                }
                dq.push_back(nx);
            }
        }
    }

    // Vertical pass.
    for x in 0..width {
        dq.clear();
        let init = r.min(height - 1);
        for y in 0..=init {
            let v = tmp[y * width + x];
            while dq.back().is_some_and(|&i| if is_dilate { tmp[i * width + x] <= v } else { tmp[i * width + x] >= v }) {
                dq.pop_back();
            }
            dq.push_back(y);
        }
        for y in 0..height {
            let min_i = y.saturating_sub(r);
            while dq.front().is_some_and(|&i| i < min_i) {
                dq.pop_front();
            }
            alpha[y * width + x] = tmp[*dq.front().unwrap() * width + x];
            let ny = y + r + 1;
            if ny < height {
                let v = tmp[ny * width + x];
                while dq.back().is_some_and(|&i| if is_dilate { tmp[i * width + x] <= v } else { tmp[i * width + x] >= v }) {
                    dq.pop_back();
                }
                dq.push_back(ny);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_drop_shadow(
    source: &Pixmap,
    coverage_override: Option<&[u8]>,
    color: [f32; 4],
    offset_x: f64,
    offset_y: f64,
    blur: f64,
    spread: f64,
    show_behind_transparent: bool,
    eff_opacity: f32,
) -> Option<Pixmap> {
    let alpha_scale = color[3] * eff_opacity;
    if alpha_scale <= 0.001 {
        return None;
    }
    let w = source.width() as usize;
    let h = source.height() as usize;
    let pixel_count = w * h;
    let orig_alpha_owned;
    let orig_alpha: &[u8] = if let Some(cov) = coverage_override.filter(|c| c.len() == pixel_count) {
        cov
    } else {
        orig_alpha_owned = extract_alpha(source.data(), pixel_count);
        &orig_alpha_owned
    };
    let mut sh_alpha = orig_alpha.to_vec();

    let sp = sanitize_f64(spread, 0.0, -(MAX_SPREAD_PX as f64), MAX_SPREAD_PX as f64);
    if sp > 0.25 {
        morph_alpha(&mut sh_alpha, w, h, sp.round() as usize, true);
    } else if sp < -0.25 {
        morph_alpha(&mut sh_alpha, w, h, (-sp).round() as usize, false);
    }

    let ox = sanitize_f32(offset_x as f32, 0.0, -MAX_OFFSET_PX, MAX_OFFSET_PX).round() as i32;
    let oy = sanitize_f32(offset_y as f32, 0.0, -MAX_OFFSET_PX, MAX_OFFSET_PX).round() as i32;
    let mut shifted = shift_alpha(&sh_alpha, w, h, ox, oy, 0);

    let blur_r = sanitize_f32(blur as f32, 0.0, 0.0, MAX_BLUR_RADIUS);
    if blur_r > 0.25 {
        blur_alpha_plane(&mut shifted, w, h, blur_r, 0);
    }

    let mut out = Pixmap::new(source.width(), source.height())?;
    let pixels = out.pixels_mut();
    for i in 0..pixel_count {
        let mut a_f = (shifted[i] as f32 / 255.0) * alpha_scale;
        if !show_behind_transparent {
            let knockout = 1.0 - (orig_alpha[i] as f32 / 255.0);
            a_f *= knockout;
        }
        pixels[i] = premul_rgba_f32(color[0], color[1], color[2], a_f);
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn build_inner_shadow(
    w: usize,
    h: usize,
    coverage: &[u8],
    color: [f32; 4],
    offset_x: f64,
    offset_y: f64,
    blur: f64,
    spread: f64,
    eff_opacity: f32,
) -> Option<Pixmap> {
    let alpha_scale = color[3] * eff_opacity;
    if alpha_scale <= 0.001 || coverage.len() != w * h {
        return None;
    }

    let mut base = coverage.to_vec();
    let sp = sanitize_f64(spread, 0.0, -(MAX_SPREAD_PX as f64), MAX_SPREAD_PX as f64);
    // Positive inner-shadow spread shrinks the interior mask so shadow creeps further inward.
    if sp > 0.25 {
        morph_alpha(&mut base, w, h, sp.round() as usize, false);
    } else if sp < -0.25 {
        morph_alpha(&mut base, w, h, (-sp).round() as usize, true);
    }

    // Invert interior mask: 255 outside shape, 0 inside shape.
    for v in &mut base {
        *v = 255 - *v;
    }

    let ox = sanitize_f32(offset_x as f32, 0.0, -MAX_OFFSET_PX, MAX_OFFSET_PX).round() as i32;
    let oy = sanitize_f32(offset_y as f32, 0.0, -MAX_OFFSET_PX, MAX_OFFSET_PX).round() as i32;
    let mut shifted = shift_alpha(&base, w, h, ox, oy, 255);

    let blur_r = sanitize_f32(blur as f32, 0.0, 0.0, MAX_BLUR_RADIUS);
    if blur_r > 0.25 {
        blur_alpha_plane(&mut shifted, w, h, blur_r, 255);
    }

    let mut out = Pixmap::new(w as u32, h as u32)?;
    let pixels = out.pixels_mut();
    for i in 0..(w * h) {
        let clip_a = coverage[i] as f32 / 255.0;
        let sh_a = shifted[i] as f32 / 255.0;
        let a = sh_a * clip_a * alpha_scale;
        pixels[i] = premul_rgba_f32(color[0], color[1], color[2], a);
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn build_noise_layer(
    w: usize,
    h: usize,
    coverage: &[u8],
    intensity: f32,
    scale: f32,
    monochrome: bool,
    seed: u64,
    eff_opacity: f32,
) -> Option<Pixmap> {
    let strength = sanitize_f32(intensity, 0.0, 0.0, 1.0) * eff_opacity;
    if strength <= 0.001 || coverage.len() != w * h {
        return None;
    }
    let sc = sanitize_f32(scale, 1.0, 0.05, 100.0);
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let pixels = out.pixels_mut();
    for y in 0..h {
        let sy = y as f64 / sc as f64;
        for x in 0..w {
            let i = y * w + x;
            let cov = coverage[i];
            if cov == 0 {
                continue;
            }
            let sx = x as f64 / sc as f64;
            let a = (cov as f32 / 255.0) * strength;
            let (r, g, b) = if monochrome {
                let n = value_noise_2d(sx, sy, seed);
                (n, n, n)
            } else {
                (
                    value_noise_2d(sx, sy, seed ^ 0x9e37_79b9_7f4a_7c15),
                    value_noise_2d(sx, sy, seed ^ 0xbf58_476d_1ce4_e5b9),
                    value_noise_2d(sx, sy, seed ^ 0x94d0_49bb_1331_11eb),
                )
            };
            pixels[i] = premul_rgba_f32(r, g, b, a);
        }
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn build_texture_layer(
    w: usize,
    h: usize,
    coverage: &[u8],
    strength: f32,
    scale: f32,
    angle_deg: f64,
    seed: u64,
    eff_opacity: f32,
) -> Option<Pixmap> {
    let amp = sanitize_f32(strength, 0.0, 0.0, 1.0) * eff_opacity;
    if amp <= 0.001 || coverage.len() != w * h {
        return None;
    }
    let sc = sanitize_f32(scale, 1.0, 0.05, 100.0) as f64;
    let rad = sanitize_f64(angle_deg, 0.0, -36_000.0, 36_000.0).to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let eps = 0.75;

    let sample_height = |px: f64, py: f64| -> f64 {
        let rx = (px * cos_a - py * sin_a) / sc.max(0.25);
        let ry = (px * sin_a + py * cos_a) / sc.max(0.25);
        let n1 = value_noise_2d(rx * 0.65, ry * 0.65, seed) as f64;
        let n2 = value_noise_2d(rx * 1.9 + 13.7, ry * 1.9 + 7.3, seed ^ 0x517c_c1b7_2722_0a95) as f64;
        let fiber = (ry * 0.9).sin() * 0.5 + 0.5;
        n1 * 0.55 + n2 * 0.30 + fiber * 0.15
    };

    let mut out = Pixmap::new(w as u32, h as u32)?;
    let pixels = out.pixels_mut();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let cov = coverage[i];
            if cov == 0 {
                continue;
            }
            let px = x as f64;
            let py = y as f64;
            let hx = sample_height(px + eps, py) - sample_height(px - eps, py);
            let hy = sample_height(px, py + eps) - sample_height(px, py - eps);
            // Directional bump shade around neutral gray.
            let shade = (0.5 + (-hx * 0.65 - hy * 0.75) * 1.6).clamp(0.0, 1.0) as f32;
            let a = (cov as f32 / 255.0) * amp;
            pixels[i] = premul_rgba_f32(shade, shade, shade, a);
        }
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn build_glass_layer(
    w: usize,
    h: usize,
    coverage: &[u8],
    underlay: Option<&Pixmap>,
    refraction: f32,
    dispersion: f32,
    depth: f32,
    frost: f32,
    specular: f32,
    eff_opacity: f32,
) -> Option<Pixmap> {
    if coverage.len() != w * h || eff_opacity <= 0.001 {
        return None;
    }
    let refr = sanitize_f32(refraction, 0.0, 0.0, 1.0);
    let disp = sanitize_f32(dispersion, 0.0, 0.0, 1.0);
    let dep = sanitize_f32(depth, 0.0, 0.0, 1.0);
    let fr = sanitize_f32(frost, 0.0, 0.0, 1.0);
    let spec = sanitize_f32(specular, 0.0, 0.0, 1.0);

    // Smooth coverage to estimate signed rim normal inward from node boundary.
    let mut dist = coverage.to_vec();
    let bevel_radius = 4.0 + dep * 20.0;
    blur_alpha_plane_fast(&mut dist, w, h, bevel_radius, 0);

    // Optionally frost-blur the underlay once with clamped edges.
    let frosted_buf = underlay.map(|u| {
        let mut buf = u.data().to_vec();
        let frost_r = fr * 28.0;
        if frost_r > 0.25 {
            blur_premultiplied_rgba8_clamped(&mut buf, w, h, frost_r);
        }
        buf
    });

    let max_shift = refr * (4.0 + dep * 20.0);
    let max_x = (w - 1) as f32;
    let max_y = (h - 1) as f32;
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let pixels = out.pixels_mut();

    for y in 0..h {
        let ym = y.saturating_sub(1);
        let yp = (y + 1).min(h - 1);
        for x in 0..w {
            let i = y * w + x;
            let cov = coverage[i];
            if cov == 0 {
                continue;
            }
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(w - 1);
            let gx = (dist[y * w + xp] as f32 - dist[y * w + xm] as f32) / 255.0;
            let gy = (dist[yp * w + x] as f32 - dist[ym * w + x] as f32) / 255.0;
            let mag = (gx * gx + gy * gy).sqrt();
            let (nx, ny) = if mag > 1e-4 {
                (gx / mag, gy / mag)
            } else {
                (0.0, 0.0)
            };
            let rim = (mag * 3.2).clamp(0.0, 1.0);
            let shift_x = -nx * rim * max_shift;
            let shift_y = -ny * rim * max_shift;

            let (mut r, mut g, mut b, base_a) = if let Some(ref fbuf) = frosted_buf {
                let d_scale = disp * 0.45;
                let sr = sample_bilinear_premul(
                    fbuf,
                    w,
                    h,
                    (x as f32 + shift_x * (1.0 - d_scale)).clamp(0.0, max_x),
                    (y as f32 + shift_y * (1.0 - d_scale)).clamp(0.0, max_y),
                );
                let sg = sample_bilinear_premul(
                    fbuf,
                    w,
                    h,
                    (x as f32 + shift_x).clamp(0.0, max_x),
                    (y as f32 + shift_y).clamp(0.0, max_y),
                );
                let sb = sample_bilinear_premul(
                    fbuf,
                    w,
                    h,
                    (x as f32 + shift_x * (1.0 + d_scale)).clamp(0.0, max_x),
                    (y as f32 + shift_y * (1.0 + d_scale)).clamp(0.0, max_y),
                );
                let unp = |val: f32, a: f32| if a > 1e-4 { (val / a).clamp(0.0, 1.0) } else { 0.0 };
                (
                    unp(sr[0], sr[3]),
                    unp(sg[1], sg[3]),
                    unp(sb[2], sb[3]),
                    sg[3],
                )
            } else {
                (0.92, 0.96, 1.0, 0.0)
            };

            // Directional specular rim highlight (upper-left key light).
            let light = (-nx * 0.707 - ny * 0.707).max(0.0);
            let highlight = (light.powf(2.0) * rim * spec * 1.15).clamp(0.0, 1.0);
            r = (r + highlight).clamp(0.0, 1.0);
            g = (g + highlight).clamp(0.0, 1.0);
            b = (b + highlight).clamp(0.0, 1.0);

            let cov_f = (cov as f32 / 255.0) * eff_opacity;
            let out_a = if frosted_buf.is_some() {
                (base_a.max(highlight * 0.85) * cov_f).clamp(0.0, 1.0)
            } else {
                (highlight * cov_f).clamp(0.0, 1.0)
            };
            pixels[i] = premul_rgba_f32(r, g, b, out_a);
        }
    }
    Some(out)
}

fn build_shader_layer(
    w: usize,
    h: usize,
    bounds: [f32; 4],
    coverage: &[u8],
    shader_id: &str,
    params: &BTreeMap<String, f64>,
    eff_opacity: f32,
) -> Option<Pixmap> {
    if coverage.len() != w * h || eff_opacity <= 0.001 {
        return None;
    }
    let get_p = |key: &str, default: f64, min: f64, max: f64| -> f64 {
        params
            .get(key)
            .copied()
            .map(|v| sanitize_f64(v, default, min, max))
            .unwrap_or(default)
    };

    let id = shader_id.trim().to_ascii_lowercase();
    let [bx, by, bw, bh] = bounds;
    let inv_w = 1.0 / bw.max(1.0) as f64;
    let inv_h = 1.0 / bh.max(1.0) as f64;
    let intensity = get_p("intensity", 0.65, 0.0, 1.0) as f32 * eff_opacity;
    if intensity <= 0.001 {
        return None;
    }

    let mut out = Pixmap::new(w as u32, h as u32)?;
    let pixels = out.pixels_mut();
    let tau = std::f64::consts::TAU;

    for y in 0..h {
        let v = ((y as f32 + 0.5 - by) as f64 * inv_h).clamp(0.0, 1.0);
        for x in 0..w {
            let i = y * w + x;
            let cov = coverage[i];
            if cov == 0 {
                continue;
            }
            let u = ((x as f32 + 0.5 - bx) as f64 * inv_w).clamp(0.0, 1.0);
            let (r, g, b, local_a) = match id.as_str() {
                "stripes" | "scanlines" => {
                    let freq = get_p("frequency", 12.0, 1.0, 256.0);
                    let angle = get_p("angleDeg", 0.0, -360.0, 360.0).to_radians();
                    let phase = get_p("phase", 0.0, -100.0, 100.0);
                    let p = (u * angle.cos() + v * angle.sin()) * freq + phase;
                    let s = ((p * tau).sin() * 0.5 + 0.5) as f32;
                    let l = if s > 0.5 { 1.0 } else { 0.08 };
                    (l, l, l, 1.0)
                }
                "checker" | "grid" => {
                    let scale = get_p("scale", 8.0, 1.0, 128.0);
                    let cx = (u * scale).floor() as i64;
                    let cy = (v * scale).floor() as i64;
                    let on = (cx + cy).rem_euclid(2) == 0;
                    if id == "grid" {
                        let thickness = get_p("thickness", 0.1, 0.01, 0.5);
                        let fx = (u * scale).fract();
                        let fy = (v * scale).fract();
                        let line = fx < thickness || fy < thickness;
                        let l = if line { 1.0 } else { 0.0 };
                        (l, l, l, if line { 1.0 } else { 0.0 })
                    } else {
                        let l = if on { 0.92 } else { 0.12 };
                        (l, l, l, 1.0)
                    }
                }
                "dots" | "halftone" => {
                    let scale = get_p("scale", 10.0, 1.0, 128.0);
                    let rad = get_p("radius", 0.3, 0.05, 0.6);
                    let fx = (u * scale).fract() - 0.5;
                    let fy = (v * scale).fract() - 0.5;
                    let d = (fx * fx + fy * fy).sqrt();
                    let m = if d <= rad { 1.0 } else { 0.0 };
                    (m, m, m, m)
                }
                "waves" | "plasma" | "ripple" => {
                    let freq = get_p("frequency", 6.0, 0.5, 64.0);
                    let phase = get_p("phase", 0.0, -100.0, 100.0);
                    let w1 = ((u * freq + phase) * tau).sin();
                    let w2 = ((v * freq * 0.8 - phase) * tau).cos();
                    let w3 = ((((u - 0.5).hypot(v - 0.5)) * freq * 1.5 + phase) * tau).sin();
                    let m = ((w1 + w2 + w3) / 3.0 * 0.5 + 0.5) as f32;
                    (m, (1.0 - m * 0.4).clamp(0.0, 1.0), (0.3 + m * 0.7).clamp(0.0, 1.0), 1.0)
                }
                "vignette" => {
                    let strength = get_p("strength", 0.8, 0.0, 1.0);
                    let dist = ((u - 0.5).hypot(v - 0.5) * 2.0).clamp(0.0, 1.4);
                    let a = ((dist - 0.35).clamp(0.0, 1.0) * strength) as f32;
                    (0.0, 0.0, 0.0, a)
                }
                _ => {
                    let hseed = fnv1a_str(&id);
                    let phase = (hseed & 0xff) as f64 / 255.0;
                    let r = ((u + phase).fract()) as f32;
                    let g = ((v + phase * 0.5).fract()) as f32;
                    let b = (0.5 + 0.5 * ((u - v + phase) * tau).sin()) as f32;
                    (r, g, b, 1.0)
                }
            };
            let a = (cov as f32 / 255.0) * intensity * local_a;
            pixels[i] = premul_rgba_f32(r, g, b, a);
        }
    }
    Some(out)
}

fn blend_backdrop_over_underlay(
    underlay: &Pixmap,
    mut backdrop: Pixmap,
    coverage: &[u8],
    blend: VectorBlendMode,
) -> Pixmap {
    if !matches!(blend, VectorBlendMode::PassThrough | VectorBlendMode::Normal) {
        let mut combined = underlay.clone();
        composite_safe_blend(&mut combined, &backdrop, blend);
        backdrop = combined;
    }
    mask_pixmap_alpha(backdrop.data_mut(), coverage);
    backdrop
}

fn composite_behind(working: &mut Pixmap, behind: &Pixmap) {
    let mut dst = behind.clone();
    dst.draw_pixmap(
        0,
        0,
        working.as_ref(),
        &PixmapPaint {
            opacity: 1.0,
            blend_mode: SkiaBlend::SourceOver,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
    *working = dst;
}

fn extract_alpha(premul_rgba: &[u8], pixel_count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixel_count);
    for i in 0..pixel_count {
        out.push(premul_rgba[i * 4 + 3]);
    }
    out
}

fn mask_pixmap_alpha(premul_rgba: &mut [u8], coverage: &[u8]) {
    let count = coverage.len().min(premul_rgba.len() / 4);
    for (i, &cov) in coverage.iter().enumerate().take(count) {
        let base = i * 4;
        let c = cov as u16;
        premul_rgba[base] = ((premul_rgba[base] as u16 * c + 127) / 255) as u8;
        premul_rgba[base + 1] = ((premul_rgba[base + 1] as u16 * c + 127) / 255) as u8;
        premul_rgba[base + 2] = ((premul_rgba[base + 2] as u16 * c + 127) / 255) as u8;
        premul_rgba[base + 3] = ((premul_rgba[base + 3] as u16 * c + 127) / 255) as u8;
    }
}

fn shift_alpha(src: &[u8], width: usize, height: usize, ox: i32, oy: i32, outside: u8) -> Vec<u8> {
    let mut out = vec![outside; width * height];
    for y in 0..height {
        let sy = y as i32 - oy;
        if sy < 0 || sy >= height as i32 {
            continue;
        }
        let srow = sy as usize * width;
        let drow = y * width;
        for x in 0..width {
            let sx = x as i32 - ox;
            if sx < 0 || sx >= width as i32 {
                continue;
            }
            out[drow + x] = src[srow + sx as usize];
        }
    }
    out
}

fn sample_bilinear_premul(buf: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;

    let p00 = (y0 * w + x0) * 4;
    let p10 = (y0 * w + x1) * 4;
    let p01 = (y1 * w + x0) * 4;
    let p11 = (y1 * w + x1) * 4;

    let mut out = [0.0_f32; 4];
    for ch in 0..4 {
        let top = buf[p00 + ch] as f32 * (1.0 - fx) + buf[p10 + ch] as f32 * fx;
        let bot = buf[p01 + ch] as f32 * (1.0 - fx) + buf[p11 + ch] as f32 * fx;
        out[ch] = (top * (1.0 - fy) + bot * fy) / 255.0;
    }
    out
}

fn sanitize_bounds(bounds: [f32; 4], width: u32, height: u32) -> [f32; 4] {
    let w = sanitize_f32(bounds[2], width as f32, 1.0, 1e6);
    let h = sanitize_f32(bounds[3], height as f32, 1.0, 1e6);
    let x = sanitize_f32(bounds[0], 0.0, -1e6, 1e6);
    let y = sanitize_f32(bounds[1], 0.0, -1e6, 1e6);
    [x, y, w, h]
}

fn premul_rgba_f32(r: f32, g: f32, b: f32, a: f32) -> PremultipliedColorU8 {
    let af = a.clamp(0.0, 1.0);
    let au = (af * 255.0).round() as u8;
    let ru = (r.clamp(0.0, 1.0) * af * 255.0).round().min(au as f32) as u8;
    let gu = (g.clamp(0.0, 1.0) * af * 255.0).round().min(au as f32) as u8;
    let bu = (b.clamp(0.0, 1.0) * af * 255.0).round().min(au as f32) as u8;
    PremultipliedColorU8::from_rgba(ru, gu, bu, au).unwrap_or(PremultipliedColorU8::TRANSPARENT)
}

fn hash_u64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn hash_2d(ix: i64, iy: i64, seed: u64) -> f32 {
    let h = hash_u64((ix as u64).wrapping_mul(0x517c_c1b7_2722_0a95) ^ (iy as u64).rotate_left(17) ^ seed);
    (h >> 40) as f32 / ((1u64 << 24) as f32)
}

fn value_noise_2d(x: f64, y: f64, seed: u64) -> f32 {
    let x0 = x.floor() as i64;
    let y0 = y.floor() as i64;
    let fx = (x - x0 as f64) as f32;
    let fy = (y - y0 as f64) as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let n00 = hash_2d(x0, y0, seed);
    let n10 = hash_2d(x0 + 1, y0, seed);
    let n01 = hash_2d(x0, y0 + 1, seed);
    let n11 = hash_2d(x0 + 1, y0 + 1, seed);
    let top = n00 + (n10 - n00) * ux;
    let bot = n01 + (n11 - n01) * ux;
    top + (bot - top) * uy
}

fn fnv1a_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::{NodeKind, VectorNode};
    use anakot_vector::{Color, VectorBlendMode};

    fn solid_rect_pixmap(w: u32, h: u32, rx: u32, ry: u32, rw: u32, rh: u32, rgba: [u8; 4]) -> Pixmap {
        let mut pm = Pixmap::new(w, h).unwrap();
        let a = rgba[3] as f32 / 255.0;
        let px = premul_rgba_f32(
            rgba[0] as f32 / 255.0,
            rgba[1] as f32 / 255.0,
            rgba[2] as f32 / 255.0,
            a,
        );
        for y in ry..(ry + rh).min(h) {
            for x in rx..(rx + rw).min(w) {
                pm.pixels_mut()[(y * w + x) as usize] = px;
            }
        }
        pm
    }

    fn checker_underlay(w: u32, h: u32) -> Pixmap {
        let mut pm = Pixmap::new(w, h).unwrap();
        for y in 0..h {
            for x in 0..w {
                let dark = ((x / 8) + (y / 8)) % 2 == 0;
                let px = if dark {
                    premul_rgba_f32(0.08, 0.25, 0.85, 1.0)
                } else {
                    premul_rgba_f32(0.95, 0.45, 0.1, 1.0)
                };
                pm.pixels_mut()[(y * w + x) as usize] = px;
            }
        }
        pm
    }

    #[test]
    fn drop_shadow_respects_show_behind_transparent_and_spread() {
        // Translucent white square centered on 64x64 canvas with explicit full-coverage silhouette.
        let fg = solid_rect_pixmap(64, 64, 20, 20, 24, 24, [255, 255, 255, 128]);
        let mut coverage = vec![0u8; 64 * 64];
        for y in 20..44 {
            for x in 20..44 {
                coverage[y * 64 + x] = 255;
            }
        }
        let ctx_cov = EffectContext::for_pixmap(64, 64).with_coverage(Some(&coverage));

        let knockout = vec![Effect::new(
            "ds-ko",
            EffectKind::DropShadow {
                color: Color::from_rgba8(0, 0, 0, 255),
                offset_x: 6.0,
                offset_y: 6.0,
                blur: 0.0,
                spread: 2.0,
                show_behind_transparent: false,
            },
        )];
        let show_behind = vec![Effect::new(
            "ds-show",
            EffectKind::DropShadow {
                color: Color::from_rgba8(0, 0, 0, 255),
                offset_x: 6.0,
                offset_y: 6.0,
                blur: 0.0,
                spread: 2.0,
                show_behind_transparent: true,
            },
        )];

        let out_ko = apply_effects_stack(&fg, &knockout, &ctx_cov).unwrap();
        let out_show = apply_effects_stack(&fg, &show_behind, &ctx_cov).unwrap();

        // Shadow extends outside bottom-right (spread=2, offset=6) in both modes.
        let outside_idx = (48 * 64 + 48) as usize;
        assert_eq!(out_ko.pixels()[outside_idx].alpha(), 255);
        assert_eq!(out_show.pixels()[outside_idx].alpha(), 255);

        // Inside translucent square overlap (30,30), knockout leaves alpha=128 while show_behind fills 255.
        let inside_idx = (30 * 64 + 30) as usize;
        assert_eq!(out_ko.pixels()[inside_idx].alpha(), 128);
        assert_eq!(out_show.pixels()[inside_idx].alpha(), 255);

        // Without explicit coverage, shadow uses foreground alpha (128) and knockout stays lighter than show_behind.
        let ctx_fg = EffectContext::for_pixmap(64, 64);
        let fg_ko = apply_effects_stack(&fg, &knockout, &ctx_fg).unwrap();
        let fg_show = apply_effects_stack(&fg, &show_behind, &ctx_fg).unwrap();
        assert_eq!(fg_ko.pixels()[outside_idx].alpha(), 128);
        assert!(fg_show.pixels()[inside_idx].alpha() > fg_ko.pixels()[inside_idx].alpha());
    }

    #[test]
    fn inner_shadow_draws_inside_leading_edge_only() {
        let fg = solid_rect_pixmap(64, 64, 16, 16, 32, 32, [255, 255, 255, 255]);
        let ctx = EffectContext::for_pixmap(64, 64);
        let eff = vec![Effect::new(
            "is",
            EffectKind::InnerShadow {
                color: Color::from_rgba8(255, 0, 0, 255),
                offset_x: 6.0,
                offset_y: 0.0,
                blur: 0.0,
                spread: 0.0,
            },
        )];
        let out = apply_effects_stack(&fg, &eff, &ctx).unwrap();

        // Inside left edge (18,32) tinted red.
        let left_in = out.pixels()[(32 * 64 + 18) as usize];
        assert!(left_in.red() > 200 && left_in.blue() < 20);
        // Center (32,32) untouched white.
        let center = out.pixels()[(32 * 64 + 32) as usize];
        assert_eq!((center.red(), center.green(), center.blue()), (255, 255, 255));
        // Outside left edge (14,32) remains transparent.
        assert_eq!(out.pixels()[(32 * 64 + 14) as usize].alpha(), 0);
    }

    #[test]
    fn effect_ordering_changes_output_shadow_then_blur_vs_blur_then_shadow() {
        let fg = solid_rect_pixmap(64, 64, 20, 20, 24, 24, [240, 240, 240, 255]);
        let ctx = EffectContext::for_pixmap(64, 64);
        let shadow = Effect::new(
            "ds",
            EffectKind::DropShadow {
                color: Color::from_rgba8(0, 0, 0, 255),
                offset_x: 8.0,
                offset_y: 8.0,
                blur: 0.0,
                spread: 0.0,
                show_behind_transparent: false,
            },
        );
        let blur = Effect::new(
            "lb",
            EffectKind::LayerBlur {
                radius: 8.0,
                progressive: None,
            },
        );

        let a = apply_effects_stack(&fg, &[shadow.clone(), blur.clone()], &ctx).unwrap();
        let b = apply_effects_stack(&fg, &[blur, shadow], &ctx).unwrap();
        assert_ne!(a.data(), b.data(), "effect order must affect composited output");
    }

    #[test]
    fn progressive_layer_blur_sharp_top_soft_bottom() {
        let fg = solid_rect_pixmap(64, 64, 16, 4, 32, 56, [255, 255, 255, 255]);
        let ctx = EffectContext::for_pixmap(64, 64).with_bounds([16.0, 4.0, 32.0, 56.0]);
        let eff = vec![Effect::new(
            "plb",
            EffectKind::LayerBlur {
                radius: 0.0,
                progressive: Some(BlurGradient {
                    start: [0.5, 0.0],
                    end: [0.5, 1.0],
                    start_radius: 0.0,
                    end_radius: 16.0,
                }),
            },
        )];
        let out = apply_effects_stack(&fg, &eff, &ctx).unwrap();
        // Outside left edge near top (x=12, y=6) stays nearly sharp/empty; near bottom (x=12, y=54) blurs out.
        let top_bleed = out.pixels()[(6 * 64 + 12) as usize].alpha();
        let bot_bleed = out.pixels()[(54 * 64 + 12) as usize].alpha();
        assert!(bot_bleed > top_bleed + 20, "top={top_bleed}, bot={bot_bleed}");
    }

    #[test]
    fn background_blur_and_glass_sample_non_uniform_underlay() {
        let underlay = checker_underlay(64, 64);
        // Semi-transparent card over checkerboard.
        let fg = solid_rect_pixmap(64, 64, 12, 12, 40, 40, [255, 255, 255, 32]);
        let ctx = EffectContext::for_pixmap(64, 64).with_underlay(Some(&underlay));

        let bg_blur = vec![Effect::new(
            "bb",
            EffectKind::BackgroundBlur {
                radius: 14.0,
                progressive: None,
            },
        )];
        let blurred = apply_effects_stack(&fg, &bg_blur, &ctx).unwrap();
        // Underlay pixel (16,16) is dark blue; blurred should mix orange neighbors so red rises significantly.
        let u_px = underlay.pixels()[(16 * 64 + 16) as usize];
        let b_px = blurred.pixels()[(16 * 64 + 16) as usize];
        assert!(b_px.red() > u_px.red() + 20, "u={u_px:?} b={b_px:?}");

        let glass = vec![Effect::new(
            "gl",
            EffectKind::Glass {
                refraction: 0.7,
                dispersion: 0.6,
                depth: 0.8,
                frost: 0.4,
                specular: 0.9,
            },
        )];
        let glass_out = apply_effects_stack(&fg, &glass, &ctx).unwrap();
        assert_ne!(glass_out.data(), fg.data());
        assert_ne!(glass_out.data(), blurred.data());
        // Corner outside card (2,2) stays transparent.
        assert_eq!(glass_out.pixels()[(2 * 64 + 2) as usize].alpha(), 0);
        // Rim specular raises luminance on upper-left edge inside card.
        assert!(glass_out.pixels()[(13 * 64 + 13) as usize].alpha() > 40);
    }

    #[test]
    fn noise_is_deterministic_per_seed_and_respects_monochrome() {
        let fg = solid_rect_pixmap(48, 48, 8, 8, 32, 32, [128, 128, 128, 255]);
        let ctx = EffectContext::for_pixmap(48, 48);
        let mk = |mono, seed| {
            let mut e = Effect::new(
                "n",
                EffectKind::Noise {
                    intensity: 0.8,
                    scale: 1.5,
                    monochrome: mono,
                    seed,
                },
            );
            e.blend = VectorBlendMode::Overlay;
            vec![e]
        };

        let run1 = apply_effects_stack(&fg, &mk(true, 42), &ctx).unwrap();
        let run2 = apply_effects_stack(&fg, &mk(true, 42), &ctx).unwrap();
        let other_seed = apply_effects_stack(&fg, &mk(true, 99), &ctx).unwrap();
        let color_noise = apply_effects_stack(&fg, &mk(false, 42), &ctx).unwrap();

        assert_eq!(run1.data(), run2.data(), "same seed must be bit-identical");
        assert_ne!(run1.data(), other_seed.data(), "different seeds must differ");
        let p_mono = run1.pixels()[(20 * 48 + 20) as usize];
        assert_eq!(p_mono.red(), p_mono.green());
        assert_eq!(p_mono.green(), p_mono.blue());
        assert_ne!(run1.data(), color_noise.data(), "color noise differs from mono");
    }

    #[test]
    fn texture_and_shader_effects_render_alpha_masked() {
        let fg = solid_rect_pixmap(48, 48, 8, 8, 32, 32, [180, 180, 200, 255]);
        let ctx = EffectContext::for_pixmap(48, 48);

        let tex = vec![Effect::new(
            "tx",
            EffectKind::Texture {
                strength: 0.6,
                scale: 2.0,
                angle_deg: 30.0,
                seed: 7,
            },
        )];
        let tex_out = apply_effects_stack(&fg, &tex, &ctx).unwrap();
        assert_ne!(tex_out.data(), fg.data());
        assert_eq!(tex_out.pixels()[(2 * 48 + 2) as usize].alpha(), 0);

        let mut params = BTreeMap::new();
        params.insert("frequency".to_string(), 8.0);
        params.insert("intensity".to_string(), 0.75);
        for shader_id in ["stripes", "checker", "grid", "dots", "waves", "vignette", "custom_fx"] {
            let eff = vec![Effect::new(
                "sh",
                EffectKind::Shader {
                    shader_id: shader_id.to_string(),
                    params: params.clone(),
                },
            )];
            let out = apply_effects_stack(&fg, &eff, &ctx).unwrap();
            assert_ne!(out.data(), fg.data(), "shader {shader_id} should modify foreground");
            assert_eq!(out.pixels()[(2 * 48 + 2) as usize].alpha(), 0, "shader {shader_id} alpha mask");
        }
    }

    #[test]
    fn underlay_detection_helpers_walk_visible_subtree() {
        let mut scene = SceneStore::default();
        let root_id = scene.alloc_id();
        let root = VectorNode::new(root_id, "Root", NodeKind::Group);
        let root_id = scene.insert_root(root);

        let child_id = scene.alloc_id();
        let mut child = VectorNode::new(child_id, "GlassCard", NodeKind::Rect { corners: Default::default() });
        child.effects.push(Effect::new(
            "gl",
            EffectKind::Glass {
                refraction: 0.5,
                dispersion: 0.2,
                depth: 0.4,
                frost: 0.3,
                specular: 0.5,
            },
        ));
        let child_id = scene.insert_child(root_id, child, None).unwrap();

        assert!(!node_needs_stage_underlay(scene.get(root_id).unwrap()));
        assert!(node_needs_stage_underlay(scene.get(child_id).unwrap()));
        assert!(subtree_needs_stage_underlay(&scene, root_id));

        scene.get_mut(child_id).unwrap().effects[0].visible = false;
        assert!(!subtree_needs_stage_underlay(&scene, root_id));
    }

    #[test]
    fn drop_shadow_multiply_does_not_tint_opaque_foreground() {
        let fg = solid_rect_pixmap(48, 48, 14, 14, 20, 20, [255, 255, 255, 255]);
        let ctx = EffectContext::for_pixmap(48, 48);
        let mut ds = Effect::new(
            "ds-mul",
            EffectKind::DropShadow {
                color: Color::from_rgba8(255, 0, 0, 255),
                offset_x: 0.0,
                offset_y: 0.0,
                blur: 0.0,
                spread: 4.0,
                show_behind_transparent: false,
            },
        );
        ds.blend = VectorBlendMode::Multiply;

        let out = apply_effects_stack(&fg, &[ds], &ctx).unwrap();
        let center = out.pixels()[(24 * 48 + 24) as usize];
        assert_eq!(
            (center.red(), center.green(), center.blue(), center.alpha()),
            (255, 255, 255, 255),
            "DropShadow with Multiply must not tint opaque foreground"
        );
        let halo = out.pixels()[(12 * 48 + 24) as usize];
        assert_eq!((halo.red(), halo.green(), halo.blue(), halo.alpha()), (255, 0, 0, 255));
    }

    #[test]
    fn overlay_and_hard_light_safe_on_saturated_translucent_pixels() {
        let underlay = checker_underlay(48, 48);
        let fg = solid_rect_pixmap(48, 48, 8, 8, 32, 32, [255, 0, 255, 128]);
        let ctx = EffectContext::for_pixmap(48, 48).with_underlay(Some(&underlay));

        for blend in [VectorBlendMode::Overlay, VectorBlendMode::HardLight] {
            let mut inner = Effect::new(
                "is",
                EffectKind::InnerShadow {
                    color: Color::from_rgba8(0, 255, 255, 200),
                    offset_x: 3.0,
                    offset_y: 3.0,
                    blur: 2.0,
                    spread: 0.0,
                },
            );
            inner.blend = blend;
            let mut noise = Effect::new(
                "n",
                EffectKind::Noise {
                    intensity: 0.7,
                    scale: 1.0,
                    monochrome: false,
                    seed: 11,
                },
            );
            noise.blend = blend;
            let mut bg = Effect::new(
                "bg",
                EffectKind::BackgroundBlur {
                    radius: 6.0,
                    progressive: None,
                },
            );
            bg.blend = blend;

            let out = apply_effects_stack(&fg, &[bg, inner, noise], &ctx).unwrap();
            assert_ne!(out.data(), fg.data(), "safe blend {blend:?} must modify output");
        }
    }
}
