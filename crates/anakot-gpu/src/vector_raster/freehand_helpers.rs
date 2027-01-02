//! Pure-Rust freehand stroke outline generator and onion-skin tint flags
//! extracted from the retired legacy `paint_raster` module for shared use by
//! `anakot-gpu::vector_raster` and `anakot-editor::ui_paint`.

use anakot_core::paint::{PaintPoint, PaintStrokeOptions, PaintTaperMode};
use std::f32::consts::{PI, TAU};

/// Translucent warm red/peach tint used for previous onion-skin frame.
pub const ONION_PREV_TINT: [f32; 4] = [0.953, 0.545, 0.659, 0.34];
/// Translucent cool blue/cyan tint used for next onion-skin frame.
pub const ONION_NEXT_TINT: [f32; 4] = [0.455, 0.780, 0.925, 0.34];

/// Preview onion-skin visibility toggles passed into [`crate::VectorRasterCache`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct PaintOnionSkinFlags {
    pub show_prev: bool,
    pub show_next: bool,
}

impl PaintOnionSkinFlags {
    pub const NONE: Self = Self {
        show_prev: false,
        show_next: false,
    };

    pub const fn to_bits(self) -> u8 {
        (self.show_prev as u8) | ((self.show_next as u8) << 1)
    }
}

#[derive(Debug, Clone)]
struct StrokeSample {
    pt: [f32; 2],
    pressure: f32,
    vector: [f32; 2],
    running_length: f32,
}

// ============================================================================
// Perfect-Freehand Stroke Outline Generator
// ============================================================================

/// Generate a closed outline polygon for a freehand stroke using the
/// `perfect-freehand` algorithm (simplification, subdivision, streamline
/// smoothing, pressure/velocity thinning, corner smoothing, start/end caps,
/// and `PaintTaperMode` None/Full/Distance).
pub fn generate_stroke_outline(
    raw_points: &[PaintPoint],
    options: &PaintStrokeOptions,
    width_scale: f32,
) -> Vec<[f32; 2]> {
    if raw_points.is_empty() {
        return Vec::new();
    }

    let size = (options.width * width_scale.clamp(0.05, 16.0)).clamp(0.5, 1024.0);
    let thinning = options.thinning.clamp(-1.0, 1.0);
    let smoothing = options.smoothing.clamp(0.0, 1.0);
    let streamline = options.streamline.clamp(0.0, 1.0);

    // 1. Optional Ramer-Douglas-Peucker simplification.
    let mut pts: Vec<PaintPoint> = if options.simplification_tolerance > 0.01
        && raw_points.len() > 2
    {
        simplify_paint_points(raw_points, options.simplification_tolerance)
    } else {
        raw_points.to_vec()
    };

    // 2. Optional max-spacing subdivision.
    if options.max_subdivision_spacing >= 1.0 && pts.len() >= 2 {
        pts = subdivide_paint_points(&pts, options.max_subdivision_spacing);
    }

    if pts.is_empty() {
        return Vec::new();
    }

    // Single-point dot fallback.
    if pts.len() == 1 {
        let p = pts[0];
        let pressure = p.pressure.unwrap_or(0.5).clamp(0.0, 1.0);
        let r = compute_stroke_radius(size, thinning, pressure);
        return build_circle_polygon([p.x, p.y], r, 16);
    }

    // 3. Streamline smoothing + running length & pressure estimation.
    let t = 0.15 + (1.0 - streamline) * 0.85;
    let mut samples: Vec<StrokeSample> = Vec::with_capacity(pts.len() + 2);

    let first = pts[0];
    let mut prev_pos = [first.x, first.y];
    let mut prev_pressure = first.pressure.unwrap_or(0.5).clamp(0.0, 1.0);
    let mut running_length = 0.0f32;

    samples.push(StrokeSample {
        pt: prev_pos,
        pressure: prev_pressure,
        vector: [1.0, 0.0],
        running_length: 0.0,
    });

    for (idx, pt) in pts.iter().enumerate().skip(1) {
        let is_last = idx + 1 == pts.len();
        let next_pos = if is_last {
            [pt.x, pt.y]
        } else {
            [
                prev_pos[0] + (pt.x - prev_pos[0]) * t,
                prev_pos[1] + (pt.y - prev_pos[1]) * t,
            ]
        };

        let dx = next_pos[0] - prev_pos[0];
        let dy = next_pos[1] - prev_pos[1];
        let dist = dx.hypot(dy);
        if dist <= 1e-4 && !is_last {
            continue;
        }

        let vector = if dist > 1e-5 {
            [dx / dist, dy / dist]
        } else {
            samples.last().map(|s| s.vector).unwrap_or([1.0, 0.0])
        };

        let pressure = match pt.pressure {
            Some(p) => p.clamp(0.0, 1.0),
            None => {
                // Simulate pressure inversely proportional to pointer speed.
                let sp = (dist / size.max(1.0)).min(1.0);
                let rp = (1.0 - sp).min(1.0);
                (prev_pressure + (rp - prev_pressure) * (sp * 0.275)).clamp(0.0, 1.0)
            }
        };

        running_length += dist;
        samples.push(StrokeSample {
            pt: next_pos,
            pressure,
            vector,
            running_length,
        });
        prev_pos = next_pos;
        prev_pressure = pressure;
    }

    if samples.len() >= 2 {
        samples[0].vector = samples[1].vector;
    }

    let total_length = samples.last().map(|s| s.running_length).unwrap_or(0.0);
    if total_length <= 0.25 || samples.len() < 2 {
        let center = samples[0].pt;
        let r = compute_stroke_radius(size, thinning, samples[0].pressure);
        return build_circle_polygon(center, r, 16);
    }

    // 4. Compute taper spans.
    let (taper_start, taper_end) = match options.taper_mode {
        PaintTaperMode::None => (0.0f32, 0.0f32),
        PaintTaperMode::Full => (total_length * 0.5, total_length * 0.5),
        PaintTaperMode::Distance => {
            let d = options.taper_distance.max(0.0).min(total_length * 0.5);
            (d, d)
        }
    };

    // 5. Walk samples and generate left/right offset ribs.
    let min_dist_sq = (size * smoothing).powi(2);
    let mut left_pts: Vec<[f32; 2]> = Vec::with_capacity(samples.len());
    let mut right_pts: Vec<[f32; 2]> = Vec::with_capacity(samples.len());
    let mut prev_left = samples[0].pt;
    let mut prev_right = samples[0].pt;
    let mut prev_vec = samples[0].vector;
    let mut first_radius = compute_stroke_radius(size, thinning, samples[0].pressure);
    let mut last_radius = first_radius;

    let n = samples.len();
    for (i, s) in samples.iter().enumerate() {
        let is_first = i == 0;
        let is_last = i + 1 == n;

        let mut radius = compute_stroke_radius(size, thinning, s.pressure);

        // Apply start/end tapering smoothly.
        if taper_start > 1e-4 && s.running_length < taper_start {
            let u = (s.running_length / taper_start).clamp(0.0, 1.0);
            let ease = u * (2.0 - u);
            radius *= ease.max(0.04);
        }
        let dist_from_end = (total_length - s.running_length).max(0.0);
        if taper_end > 1e-4 && dist_from_end < taper_end {
            let u = (dist_from_end / taper_end).clamp(0.0, 1.0);
            let ease = u * (2.0 - u);
            radius *= ease.max(0.04);
        }
        radius = radius.max(0.15);

        if is_first {
            first_radius = radius;
        }
        if is_last {
            last_radius = radius;
        }

        // Smooth tangent slightly with next segment for cleaner corner joins.
        let vec = if !is_first && !is_last {
            let nv = samples[i + 1].vector;
            let bx = s.vector[0] + nv[0];
            let by = s.vector[1] + nv[1];
            let blen = bx.hypot(by);
            if blen > 1e-4 {
                [bx / blen, by / blen]
            } else {
                s.vector
            }
        } else {
            s.vector
        };

        let dot = prev_vec[0] * vec[0] + prev_vec[1] * vec[1];
        let perp = [-vec[1], vec[0]];
        let lx = s.pt[0] + perp[0] * radius;
        let ly = s.pt[1] + perp[1] * radius;
        let rx = s.pt[0] - perp[0] * radius;
        let ry = s.pt[1] - perp[1] * radius;

        // On sharp reversals, emit a rounded corner fan so outlines stay smooth.
        if !is_first && dot < -0.15 {
            let start_ang = (prev_right[1] - s.pt[1]).atan2(prev_right[0] - s.pt[0]);
            for step in 1..=6 {
                let ang = start_ang + PI * (step as f32 / 6.0);
                let cx = s.pt[0] + ang.cos() * radius;
                let cy = s.pt[1] + ang.sin() * radius;
                left_pts.push([cx, cy]);
                right_pts.push([
                    s.pt[0] - ang.cos() * radius,
                    s.pt[1] - ang.sin() * radius,
                ]);
            }
        }

        let d_left_sq = (lx - prev_left[0]).powi(2) + (ly - prev_left[1]).powi(2);
        let d_right_sq = (rx - prev_right[0]).powi(2) + (ry - prev_right[1]).powi(2);
        if is_first || is_last || d_left_sq >= min_dist_sq || d_right_sq >= min_dist_sq {
            left_pts.push([lx, ly]);
            right_pts.push([rx, ry]);
            prev_left = [lx, ly];
            prev_right = [rx, ry];
        }
        prev_vec = vec;
    }

    if left_pts.is_empty() || right_pts.is_empty() {
        return Vec::new();
    }

    // 6. Stitch closed polygon: left -> end cap -> reversed right -> start cap.
    let mut outline: Vec<[f32; 2]> =
        Vec::with_capacity(left_pts.len() + right_pts.len() + 24);
    outline.extend_from_slice(&left_pts);

    let last_pt = samples[n - 1].pt;
    if options.end_cap && taper_end <= 1e-4 && last_radius > 0.4 {
        let lp = *left_pts.last().unwrap();
        let rp = *right_pts.last().unwrap();
        append_semicircle_cap(&mut outline, last_pt, lp, rp, samples[n - 1].vector, 8);
    } else if taper_end > 1e-4 {
        outline.push(last_pt);
    }

    for &p in right_pts.iter().rev() {
        outline.push(p);
    }

    let first_pt = samples[0].pt;
    if options.start_cap && taper_start <= 1e-4 && first_radius > 0.4 {
        let rp = right_pts[0];
        let lp = left_pts[0];
        let back_dir = [-samples[0].vector[0], -samples[0].vector[1]];
        append_semicircle_cap(&mut outline, first_pt, rp, lp, back_dir, 8);
    } else if taper_start > 1e-4 {
        outline.push(first_pt);
    }

    outline
}

fn compute_stroke_radius(size: f32, thinning: f32, pressure: f32) -> f32 {
    let r = size * (0.5 - thinning * (0.5 - pressure));
    r.max(0.25)
}

fn build_circle_polygon(center: [f32; 2], radius: f32, steps: usize) -> Vec<[f32; 2]> {
    let r = radius.max(0.5);
    let n = steps.max(8);
    (0..n)
        .map(|i| {
            let a = TAU * (i as f32 / n as f32);
            [center[0] + a.cos() * r, center[1] + a.sin() * r]
        })
        .collect()
}

fn append_semicircle_cap(
    out: &mut Vec<[f32; 2]>,
    center: [f32; 2],
    from: [f32; 2],
    to: [f32; 2],
    outward_dir: [f32; 2],
    steps: usize,
) {
    let r = (from[0] - center[0]).hypot(from[1] - center[1]);
    if r <= 0.25 {
        return;
    }
    let a0 = (from[1] - center[1]).atan2(from[0] - center[0]);
    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);

    // Choose the half-circle sweep direction whose midpoint aligns with `outward_dir`.
    let mut delta = a1 - a0;
    while delta > PI {
        delta -= TAU;
    }
    while delta < -PI {
        delta += TAU;
    }
    let mid_a = a0 + delta * 0.5;
    let dot = mid_a.cos() * outward_dir[0] + mid_a.sin() * outward_dir[1];
    if dot < 0.0 {
        delta = if delta >= 0.0 { delta - TAU } else { delta + TAU };
    }

    for i in 1..steps {
        let a = a0 + delta * (i as f32 / steps as f32);
        out.push([center[0] + a.cos() * r, center[1] + a.sin() * r]);
    }
}

fn simplify_paint_points(pts: &[PaintPoint], epsilon: f32) -> Vec<PaintPoint> {
    if pts.len() <= 2 || epsilon <= 0.0 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len_sq = abx * abx + aby * aby;

    let mut max_d2 = 0.0f32;
    let mut max_idx = 0usize;
    for (i, p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d2 = if len_sq <= 1e-12 {
            (p.x - a.x).powi(2) + (p.y - a.y).powi(2)
        } else {
            let t = (((p.x - a.x) * abx + (p.y - a.y) * aby) / len_sq).clamp(0.0, 1.0);
            let qx = a.x + abx * t;
            let qy = a.y + aby * t;
            (p.x - qx).powi(2) + (p.y - qy).powi(2)
        };
        if d2 > max_d2 {
            max_d2 = d2;
            max_idx = i;
        }
    }

    if max_d2 > epsilon * epsilon {
        let mut left = simplify_paint_points(&pts[..=max_idx], epsilon);
        let right = simplify_paint_points(&pts[max_idx..], epsilon);
        left.pop();
        left.extend_from_slice(&right);
        left
    } else {
        vec![a, b]
    }
}

fn subdivide_paint_points(pts: &[PaintPoint], max_spacing: f32) -> Vec<PaintPoint> {
    if pts.len() < 2 || max_spacing < 1.0 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len());
    out.push(pts[0]);
    for pair in pts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let dist = (b.x - a.x).hypot(b.y - a.y);
        let segs = (dist / max_spacing).ceil() as usize;
        if segs > 1 {
            let clamped_segs = segs.min(64);
            for k in 1..clamped_segs {
                let u = k as f32 / clamped_segs as f32;
                let pressure = match (a.pressure, b.pressure) {
                    (Some(pa), Some(pb)) => Some((pa + (pb - pa) * u).clamp(0.0, 1.0)),
                    (Some(pa), None) => Some(pa),
                    (None, Some(pb)) => Some(pb),
                    (None, None) => None,
                };
                out.push(PaintPoint {
                    x: a.x + (b.x - a.x) * u,
                    y: a.y + (b.y - a.y) * u,
                    pressure,
                });
            }
        }
        out.push(b);
    }
    out
}

// ============================================================================
// Tiny-Skia Rasterization & Texture Pattern Cache
