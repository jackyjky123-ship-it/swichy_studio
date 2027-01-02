//! Phase 0 CPU strip rasterization micro-benchmark harness.
//!
//! Measures cold (uncached) and warm (cache hit) latency at 1080p (`1920x1080`)
//! and 4K (`3840x2160`) for `shape_raster`, `text_raster`, and `paint_raster`,
//! writing a baseline summary to `/tmp/anakot_phase0_bench.txt` for comparison
//! against `vector_raster` in Phases 2, 6, and 9.
//!
//! Run with:
//!   cargo run --release -p anakot-gpu --example strip_raster_bench

use anakot_core::paint::{
    resolve_paint_data_at, PaintDrawing, PaintFill, PaintPoint, PaintStroke, PaintStripData,
    PaintTaperMode,
};
use anakot_core::shape::{
    ResolvedShape, RoundingStrategy, ShapeKind, ShapeShadow, ShapeStripData, ShapeStroke,
};
use anakot_core::{
    resolve_text_for_clip, Clip, TextAlign, TextDirection, TextFontStyle, TextOutline,
    TextShadow, TextStripData, TextValign, TrackKind,
};
use anakot_gpu::{
    rasterize_paint_frame, rasterize_shape, PaintOnionSkinFlags, PaintRasterCache,
    ShapeRasterCache, TextRasterCache,
};
use std::fmt::Write as _;
use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant};

struct BenchRow {
    label: String,
    iterations: usize,
    median_ms: f64,
    p95_ms: f64,
}

fn measure<F: FnMut()>(label: impl Into<String>, warmup: usize, iterations: usize, mut f: F) -> BenchRow {
    for _ in 0..warmup {
        f();
    }
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let t0 = Instant::now();
        f();
        samples.push(t0.elapsed());
    }
    samples.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let median_ms = ms(samples[samples.len() / 2]);
    let p95_idx = ((samples.len() as f64) * 0.95).ceil() as usize;
    let p95_ms = ms(samples[p95_idx.saturating_sub(1).min(samples.len() - 1)]);
    BenchRow {
        label: label.into(),
        iterations,
        median_ms,
        p95_ms,
    }
}

fn make_complex_shape(width: f32, height: f32) -> ResolvedShape {
    ResolvedShape::from_strip_data(&ShapeStripData {
        kind: ShapeKind::Rect,
        width,
        height,
        corner_radius: 40.0,
        rounding_strategy: RoundingStrategy::Continuous,
        fill: Some("#3584e4".to_string()),
        stroke: Some(ShapeStroke::new("#ffffff", 6.0)),
        shadow: Some(ShapeShadow {
            color: "#000000b8".to_string(),
            distance: 18.0,
            direction_degrees: 45.0,
            width: 3.0,
            blur: 14.0,
        }),
        ..ShapeStripData::default()
    })
}

fn make_styled_text(font_size: f64, wrap_width: f64) -> anakot_core::ResolvedText {
    let mut clip = Clip::new("b-txt", "v1", TrackKind::Video, "Bench Title", 0.0, 5.0);
    clip.text = Some(TextStripData {
        text: "ANAKOT NATIVE STUDIO\nVector Runtime Phase 0 Baseline".to_string(),
        size: font_size,
        color: "#f0f0f5".to_string(),
        align: TextAlign::Center,
        valign: Some(TextValign::Middle),
        wrap_width: Some(wrap_width),
        outline: Some(TextOutline {
            width: 4.0,
            color: "#ff3366".to_string(),
        }),
        shadow: Some(TextShadow {
            dx: 6.0,
            dy: 6.0,
            blur: 10.0,
            color: "#000000cc".to_string(),
        }),
        font_family: None,
        bold: None,
        italic: None,
        box_enabled: Some(true),
        box_color: Some("#1e293bd9".to_string()),
        box_margin: Some(24.0),
        font_families: Some(vec![
            "DejaVu Sans".to_string(),
            "Liberation Sans".to_string(),
            "Sans-Serif".to_string(),
        ]),
        font_style: Some(TextFontStyle::Normal),
        font_weight: Some(700),
        tracking: Some(1.5),
        line_height: Some(1.25),
        direction: Some(TextDirection::Horizontal),
        background_roundness: Some(16.0),
        shadow_distance: Some(10.0),
        shadow_direction_degrees: Some(45.0),
        shadow_width: Some(1.5),
    });
    resolve_text_for_clip(&clip, 0.0, None).expect("resolved benchmark text")
}

fn make_paint_20_strokes(stage_w: f32, stage_h: f32) -> anakot_core::paint::ResolvedPaintFrame {
    let mut data = PaintStripData::default();
    data.palette[0].color = [0.95, 0.34, 0.34, 1.0];
    data.palette[1].color = [0.96, 0.96, 0.98, 1.0];
    data.palette
        .push(anakot_core::paint::PaintPaletteEntry::solid([0.21, 0.52, 0.89, 1.0]));
    data.stroke_options.width = (stage_w * 0.012).clamp(8.0, 48.0);
    data.stroke_options.taper_mode = PaintTaperMode::Distance;
    data.stroke_options.taper_distance = stage_w * 0.03;

    let build_cel = |y_shift: f32, stroke_count: usize| -> PaintDrawing {
        let mut strokes = Vec::with_capacity(stroke_count);
        for i in 0..stroke_count {
            let fi = i as f32;
            let y0 = stage_h * (0.1 + 0.8 * (fi / stroke_count.max(1) as f32)) + y_shift;
            let points = (0..12)
                .map(|j| {
                    let t = j as f32 / 11.0;
                    let x = stage_w * (0.1 + 0.8 * t);
                    let wave = (t * std::f32::consts::TAU * 1.5 + fi * 0.4).sin() * (stage_h * 0.03);
                    let pressure = 0.25 + 0.7 * (t * std::f32::consts::PI).sin();
                    PaintPoint::new(x, y0 + wave, Some(pressure))
                })
                .collect();
            strokes.push(PaintStroke::new(i % 2, 0.8 + (i % 3) as f32 * 0.2, points));
        }
        let fills = vec![PaintFill::new(
            [stage_w * 0.5, stage_h * 0.5],
            vec![
                vec![
                    [stage_w * 0.25, stage_h * 0.25],
                    [stage_w * 0.75, stage_h * 0.25],
                    [stage_w * 0.75, stage_h * 0.75],
                    [stage_w * 0.25, stage_h * 0.75],
                ],
                vec![
                    [stage_w * 0.38, stage_h * 0.38],
                    [stage_w * 0.62, stage_h * 0.38],
                    [stage_w * 0.62, stage_h * 0.62],
                    [stage_w * 0.38, stage_h * 0.62],
                ],
            ],
            2,
        )];
        PaintDrawing { strokes, fills }
    };

    data.upsert_drawing_keyframe(0.0, build_cel(-16.0, 4));
    data.upsert_drawing_keyframe(1.0, build_cel(0.0, 20));
    data.upsert_drawing_keyframe(2.0, build_cel(16.0, 4));
    resolve_paint_data_at(&data, None, 1.0)
}

fn main() {
    let mut rows = Vec::new();
    let onion = PaintOnionSkinFlags {
        show_prev: true,
        show_next: true,
    };

    for (tag, sw, sh, shape_w, shape_h, font_sz, wrap_w) in [
        ("1080p", 1920u32, 1080u32, 600.0f32, 400.0f32, 72.0f64, 1400.0f64),
        ("4K", 3840u32, 2160u32, 1200.0f32, 800.0f32, 128.0f64, 2800.0f64),
    ] {
        // Shape benchmarks
        let complex_shape = make_complex_shape(shape_w, shape_h);
        rows.push(measure(format!("shape_cold_{tag}"), 1, 10, || {
            black_box(rasterize_shape(&complex_shape));
        }));
        let mut shape_cache = ShapeRasterCache::new();
        let _ = shape_cache.get_or_rasterize(&complex_shape);
        rows.push(measure(format!("shape_warm_{tag}"), 5, 200, || {
            black_box(shape_cache.get_or_rasterize(&complex_shape).cache_hash);
        }));

        let all_11: Vec<ResolvedShape> = ShapeKind::ALL
            .iter()
            .copied()
            .map(|kind| {
                ResolvedShape::from_strip_data(&ShapeStripData {
                    kind,
                    width: shape_w * 0.4,
                    height: shape_w * 0.4,
                    corner_radius: 16.0,
                    fill: Some("#3584e4".to_string()),
                    stroke: Some(ShapeStroke::new("#ffffff", 4.0)),
                    ..ShapeStripData::default()
                })
            })
            .collect();
        rows.push(measure(format!("shape_11_batch_cold_{tag}"), 1, 6, || {
            for s in &all_11 {
                black_box(rasterize_shape(s));
            }
        }));

        // Text benchmarks
        let styled_text = make_styled_text(font_sz, wrap_w);
        let mut text_cache = TextRasterCache::new();
        rows.push(measure(format!("text_cold_{tag}"), 1, 6, || {
            black_box(text_cache.rasterize_uncached(&styled_text, sw, sh));
        }));
        let _ = text_cache.get_or_rasterize(&styled_text, sw, sh);
        rows.push(measure(format!("text_warm_{tag}"), 5, 200, || {
            black_box(
                text_cache
                    .get_or_rasterize(&styled_text, sw, sh)
                    .map(|r| r.width),
            );
        }));

        // Paint benchmarks (20 strokes + even-odd fill + onion-skinning)
        let paint_frame = make_paint_20_strokes(sw as f32, sh as f32);
        let paint_iters = if tag == "4K" { 3 } else { 6 };
        rows.push(measure(format!("paint_20strokes_cold_{tag}"), 1, paint_iters, || {
            black_box(rasterize_paint_frame(&paint_frame, sw, sh, onion, None));
        }));
        let mut paint_cache = PaintRasterCache::new();
        let _ = paint_cache.render_or_cached(&paint_frame, sw, sh, onion, None);
        rows.push(measure(format!("paint_20strokes_warm_{tag}"), 5, 200, || {
            black_box(
                paint_cache
                    .render_or_cached(&paint_frame, sw, sh, onion, None)
                    .len(),
            );
        }));
    }

    let mut report = String::new();
    let _ = writeln!(report, "Anakot Phase 0 Strip Raster Baseline (release)");
    let _ = writeln!(report, "{:<28} {:>6} {:>12} {:>12}", "Benchmark", "Iters", "Median (ms)", "P95 (ms)");
    let _ = writeln!(report, "{:-<62}", "");
    for row in &rows {
        let _ = writeln!(
            report,
            "{:<28} {:>6} {:>12.3} {:>12.3}",
            row.label, row.iterations, row.median_ms, row.p95_ms
        );
    }

    print!("{report}");
    let out_path = "/tmp/anakot_phase0_bench.txt";
    fs::write(out_path, &report).expect("write /tmp/anakot_phase0_bench.txt");
    println!("Wrote benchmark summary to {out_path}");
}
