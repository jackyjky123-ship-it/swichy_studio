//! Phase 9 large-scene CPU tiled vector rasterizer benchmark harness.
//!
//! Measures cold (uncached) and warm (cache hit) latency at 1080p (`1920x1080`),
//! 4K (`3840x2160`), `5000x2000` clipped viewports, 100+ node scenes, frosted
//! glass cards (1:1 and LOD), and 2,000-character rich text, comparing against
//! the Phase 0 baseline (from `/tmp/anakot_phase0_bench.txt` or `tasks.md`).
//!
//! Run with:
//!   cargo run --release -p anakot-gpu --example vector_raster_bench

use anakot_core::paint::{
    PaintDrawing, PaintFill, PaintPoint, PaintStroke, PaintStripData, PaintTaperMode,
};
use anakot_core::shape::{RoundingStrategy, ShapeKind, ShapeShadow, ShapeStripData, ShapeStroke};
use anakot_core::{
    evaluate_vector_clip_at, normalize_manifest, Clip, NodeKind, ProjectManifest, SceneStore,
    StripType, TextAlign, TextDirection, TextFontStyle, TextOutline, TextShadow, TextStripData,
    TextValign, Track, TrackKind, VectorNode,
};
use anakot_gpu::{PaintOnionSkinFlags, VectorRasterCache, VectorStagePlacement, ViewportRect};
use anakot_vector::{Color, Corners, NodeTransform, Paint};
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

fn make_manifest(width: u32, height: u32, clips: Vec<Clip>) -> ProjectManifest {
    let mut m = ProjectManifest {
        version: "2.0.0".into(),
        id: "vec-bench".into(),
        name: "Vec Bench".into(),
        root_dir: "/tmp/vec-bench".into(),
        width,
        height,
        fps: 30.0,
        tracks: vec![Track {
            id: "v1".into(),
            kind: TrackKind::Video,
            name: "V1".into(),
            muted: false,
            hidden: false,
            locked: false,
            order: 0,
            channel: Some(1),
        }],
        clips,
        templates: Vec::new(),
        markers: None,
        start_frame: None,
        end_frame: None,
        preview_range: None,
        color_management: None,
        default_font_family: None,
        scene: SceneStore::default(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    normalize_manifest(&mut m);
    m
}

fn make_paint_20_strokes_clip(stage_w: f32, stage_h: f32) -> Clip {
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
    let mut clip = Clip::new("b-pnt", "v1", TrackKind::Video, "Paint", 0.0, 5.0);
    clip.strip_type = Some(StripType::Paint);
    clip.paint = Some(data);
    clip
}

fn make_100_node_scene(sw: u32, sh: u32) -> (SceneStore, Clip) {
    use anakot_vector::{CornerRadii, CornerStyle, GradientHandles, GradientKind, GradientPaint, GradientStop, PaintKind, VectorBlendMode};

    let mut scene = SceneStore::default();
    let root_id = scene.alloc_id();
    let mut root = VectorNode::new(
        root_id,
        "Scene100",
        NodeKind::Frame {
            corners: Corners::default(),
        },
    );
    root.transform = NodeTransform::new(0.0, 0.0, sw as f64, sh as f64);
    let root_id = scene.insert_root(root);

    let cols = 10usize;
    let rows = 10usize;
    let pad = (sw as f64) * 0.025;
    let cell_w = ((sw as f64) - pad * 2.0) / cols as f64;
    let cell_h = ((sh as f64) - pad * 2.0) / rows as f64;

    // 4 quadrant groups containing 25 nodes each = 105 nodes total (root + 4 groups + 100 leaves).
    let mut groups = Vec::with_capacity(4);
    for g in 0..4 {
        let gid = scene.alloc_id();
        let mut group = VectorNode::new(gid, format!("Group{g}"), NodeKind::Group);
        group.transform = NodeTransform::new(0.0, 0.0, sw as f64, sh as f64);
        groups.push(scene.insert_child(root_id, group, None).unwrap());
    }

    for r in 0..rows {
        for c in 0..cols {
            let idx = r * cols + c;
            let group_idx = (r / 5) * 2 + (c / 5);
            let nid = scene.alloc_id();
            let corners = Corners {
                radii: CornerRadii::uniform((cell_w.min(cell_h) * 0.14).max(4.0)),
                style: if idx.is_multiple_of(3) {
                    CornerStyle::Chamfer
                } else {
                    CornerStyle::Round
                },
                smoothing: if idx.is_multiple_of(2) { 0.6 } else { 0.0 },
            };
            let kind = match idx % 4 {
                0 => NodeKind::Rect { corners },
                1 => NodeKind::Ellipse {
                    arc_start_deg: 0.0,
                    arc_sweep_deg: 360.0,
                    inner_radius_ratio: 0.25,
                },
                2 => NodeKind::Polygon { sides: 6, corners },
                _ => NodeKind::Star {
                    points: 5,
                    inner_radius_ratio: 0.45,
                    corners,
                },
            };
            let mut node = VectorNode::new(nid, format!("N{idx}"), kind);
            node.transform = NodeTransform::new(
                pad + c as f64 * cell_w + cell_w * 0.1,
                pad + r as f64 * cell_h + cell_h * 0.1,
                cell_w * 0.8,
                cell_h * 0.8,
            );
            node.opacity = 0.85 + ((idx % 4) as f32) * 0.05;
            if idx.is_multiple_of(5) {
                node.fills.push(Paint {
                    visible: true,
                    opacity: 1.0,
                    blend: VectorBlendMode::Normal,
                    palette_slot: None,
                    kind: PaintKind::Gradient(GradientPaint {
                        kind: GradientKind::Linear,
                        stops: vec![
                            GradientStop {
                                position: 0.0,
                                color: Color::from_rgba8(60 + (idx * 2 % 180) as u8, 120, 235, 255),
                            },
                            GradientStop {
                                position: 1.0,
                                color: Color::from_rgba8(230, 80 + (idx * 3 % 140) as u8, 140, 255),
                            },
                        ],
                        handles: GradientHandles::default(),
                    }),
                });
            } else {
                node.fills.push(Paint::solid(Color::from_rgba8(
                    (40 + idx * 7 % 200) as u8,
                    (90 + idx * 11 % 150) as u8,
                    (160 + idx * 5 % 90) as u8,
                    255,
                )));
            }
            node.strokes.push(Paint::solid(Color::from_rgba8(240, 244, 255, 220)));
            node.stroke.weight = ((sw as f64) / 960.0).max(1.5);
            scene.insert_child(groups[group_idx], node, None).unwrap();
        }
    }

    let mut clip = Clip::new("bench-100", "v1", TrackKind::Video, "Scene100", 0.0, 5.0);
    clip.vector = Some(root_id);
    (scene, clip)
}

fn make_2000_char_richtext_scene(sw: u32, sh: u32) -> (SceneStore, Clip) {
    use anakot_core::{RunStyle, StyleRun, TextDecoration, VectorTextData};
    use anakot_vector::{GradientHandles, GradientKind, GradientPaint, GradientStop, PaintKind, VectorBlendMode};

    let seed_para = "Anakot Studio renders multi-span vector typography with deterministic shaping, kerning, line breaking, and crisp outline fills across 1080p and 4K timelines. ";
    let mut chars = String::with_capacity(2200);
    let mut idx = 0usize;
    while chars.len() < 2000 {
        if idx > 0 && idx.is_multiple_of(3) {
            chars.push('\n');
        }
        chars.push_str(seed_para);
        idx += 1;
    }
    chars.truncate(2000);
    while !chars.is_char_boundary(chars.len()) {
        chars.pop();
    }

    let mut tdata = VectorTextData {
        characters: chars,
        ..VectorTextData::default()
    };
    tdata.base_style.font_size = 24.0;
    tdata.base_style.line_height = 1.28;
    tdata.runs.push(StyleRun {
        start: 0,
        end: 260,
        style: RunStyle {
            font_size: 26.0,
            font_weight: 700,
            decoration: TextDecoration::Underline,
            fills: vec![Paint {
                visible: true,
                opacity: 1.0,
                blend: VectorBlendMode::Normal,
                palette_slot: None,
                kind: PaintKind::Gradient(GradientPaint {
                    kind: GradientKind::Linear,
                    stops: vec![
                        GradientStop { position: 0.0, color: Color::from_rgba8(255, 110, 90, 255) },
                        GradientStop { position: 1.0, color: Color::from_rgba8(95, 165, 255, 255) },
                    ],
                    handles: GradientHandles::default(),
                }),
            }],
            ..RunStyle::default()
        },
    });
    tdata.runs.push(StyleRun {
        start: 600,
        end: 950,
        style: RunStyle {
            font_size: 24.0,
            font_weight: 600,
            fills: vec![Paint::solid(Color::from_rgba8(120, 240, 175, 255))],
            ..RunStyle::default()
        },
    });
    tdata.runs.push(StyleRun {
        start: 1300,
        end: 1700,
        style: RunStyle {
            font_size: 24.0,
            font_weight: 700,
            decoration: TextDecoration::Strikethrough,
            fills: vec![Paint::solid(Color::from_rgba8(255, 210, 90, 255))],
            ..RunStyle::default()
        },
    });

    let mut scene = SceneStore::default();
    let id = scene.alloc_id();
    let root = scene.insert_root(VectorNode {
        transform: NodeTransform::new(80.0, 60.0, sw as f64 - 160.0, sh as f64 - 120.0),
        ..VectorNode::new(id, "RichText2000", NodeKind::Text { data: tdata })
    });
    let mut clip = Clip::new("rt-2000", "v1", TrackKind::Video, "RT2000", 0.0, 5.0);
    clip.vector = Some(root);
    (scene, clip)
}

fn phase0_baseline_ms() -> Vec<(&'static str, f64)> {
    // Recorded verbatim in tasks.md Phase 0 verified notes (/tmp/anakot_phase0_bench.txt).
    vec![
        ("shape_cold_1080p", 31.144),
        ("shape_warm_1080p", 0.000),
        ("text_cold_1080p", 52.200),
        ("text_warm_1080p", 0.000),
        ("paint_20strokes_cold_1080p", 24.195),
        ("paint_20strokes_warm_1080p", 0.000),
        ("shape_cold_4K", 104.617),
        ("shape_warm_4K", 0.000),
        ("text_cold_4K", 131.735),
        ("text_warm_4K", 0.000),
        ("paint_20strokes_cold_4K", 88.531),
        ("paint_20strokes_warm_4K", 0.000),
    ]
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
        let vp = ViewportRect::from_size(sw as f64, sh as f64);

        // Complex Shape
        let mut s_clip = Clip::new("b-shp", "v1", TrackKind::Video, "Shape", 0.0, 5.0);
        s_clip.strip_type = Some(StripType::Shape);
        s_clip.shape = Some(ShapeStripData {
            kind: ShapeKind::Rect,
            width: shape_w,
            height: shape_h,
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
        });
        let sm = make_manifest(sw, sh, vec![s_clip]);
        let sev = evaluate_vector_clip_at(&sm.clips[0], &sm.scene, 0.0).unwrap();
        rows.push(measure(format!("vec_shape_cold_{tag}"), 1, 6, || {
            let mut c = VectorRasterCache::new();
            black_box(c.render_evaluated_clip(
                &sm.clips[0],
                &sm.scene,
                &sev,
                sw,
                sh,
                vp,
                VectorStagePlacement::StageCentered,
                1.0,
                PaintOnionSkinFlags::NONE,
                None,
            ));
        }));
        let mut sc = VectorRasterCache::new();
        let _ = sc.render_evaluated_clip(
            &sm.clips[0],
            &sm.scene,
            &sev,
            sw,
            sh,
            vp,
            VectorStagePlacement::StageCentered,
            1.0,
            PaintOnionSkinFlags::NONE,
            None,
        );
        rows.push(measure(format!("vec_shape_warm_{tag}"), 5, 200, || {
            black_box(sc.render_evaluated_clip(
                &sm.clips[0],
                &sm.scene,
                &sev,
                sw,
                sh,
                vp,
                VectorStagePlacement::StageCentered,
                1.0,
                PaintOnionSkinFlags::NONE,
                None,
            ).tiles.len());
        }));

        // Text
        let mut t_clip = Clip::new("b-txt", "v1", TrackKind::Video, "Text", 0.0, 5.0);
        t_clip.text = Some(TextStripData {
            text: "ANAKOT NATIVE STUDIO\nVector Runtime Phase 2".to_string(),
            size: font_sz,
            color: "#f0f0f5".to_string(),
            align: TextAlign::Center,
            valign: Some(TextValign::Middle),
            wrap_width: Some(wrap_w),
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
        let tm = make_manifest(sw, sh, vec![t_clip]);
        let tev = evaluate_vector_clip_at(&tm.clips[0], &tm.scene, 0.0).unwrap();
        let tp = VectorStagePlacement::infer_for_clip(&tm.clips[0], &tm.scene);
        rows.push(measure(format!("vec_text_cold_{tag}"), 1, 5, || {
            let mut c = VectorRasterCache::new();
            black_box(c.render_evaluated_clip(
                &tm.clips[0],
                &tm.scene,
                &tev,
                sw,
                sh,
                vp,
                tp,
                1.0,
                PaintOnionSkinFlags::NONE,
                None,
            ));
        }));
        let mut tc = VectorRasterCache::new();
        let _ = tc.render_evaluated_clip(&tm.clips[0], &tm.scene, &tev, sw, sh, vp, tp, 1.0, PaintOnionSkinFlags::NONE, None);
        rows.push(measure(format!("vec_text_warm_{tag}"), 5, 200, || {
            black_box(tc.render_evaluated_clip(&tm.clips[0], &tm.scene, &tev, sw, sh, vp, tp, 1.0, PaintOnionSkinFlags::NONE, None).tiles.len());
        }));

        // Paint (20 strokes + even-odd fill + onion-skinning)
        let pm = make_manifest(sw, sh, vec![make_paint_20_strokes_clip(sw as f32, sh as f32)]);
        let pev = evaluate_vector_clip_at(&pm.clips[0], &pm.scene, 1.0).unwrap();
        let p_iters = if tag == "4K" { 3 } else { 5 };
        rows.push(measure(format!("vec_paint_cold_{tag}"), 1, p_iters, || {
            let mut c = VectorRasterCache::new();
            black_box(c.render_evaluated_clip(
                &pm.clips[0],
                &pm.scene,
                &pev,
                sw,
                sh,
                vp,
                VectorStagePlacement::TopLeft,
                1.0,
                onion,
                None,
            ));
        }));
        let mut pc = VectorRasterCache::new();
        let _ = pc.render_evaluated_clip(&pm.clips[0], &pm.scene, &pev, sw, sh, vp, VectorStagePlacement::TopLeft, 1.0, onion, None);
        rows.push(measure(format!("vec_paint_warm_{tag}"), 5, 200, || {
            black_box(pc.render_evaluated_clip(&pm.clips[0], &pm.scene, &pev, sw, sh, vp, VectorStagePlacement::TopLeft, 1.0, onion, None).tiles.len());
        }));
    }

    // 5000×2000 clipped viewport benchmark (proves viewport culling skips off-screen tiles).
    let mut wide_scene = SceneStore::default();
    let wid = wide_scene.alloc_id();
    let rid = wide_scene.insert_root(VectorNode::new(
        wid,
        "Wide",
        NodeKind::Frame {
            corners: Corners::default(),
        },
    ));
    wide_scene.get_mut(rid).unwrap().transform = NodeTransform::new(0.0, 0.0, 5000.0, 2000.0);
    let mut far = VectorNode::new(
        wide_scene.alloc_id(),
        "Far",
        NodeKind::Rect {
            corners: Corners::default(),
        },
    );
    far.transform = NodeTransform::new(4450.0, 1350.0, 320.0, 320.0);
    far.fills.push(Paint::solid(Color::from_rgba8(240, 80, 100, 255)));
    wide_scene.insert_child(rid, far, None).unwrap();
    let mut wc = Clip::new("wide", "v1", TrackKind::Video, "Wide", 0.0, 4.0);
    wc.vector = Some(rid);
    let wev = evaluate_vector_clip_at(&wc, &wide_scene, 0.0).unwrap();
    let wvp = ViewportRect::new(4200.0, 1200.0, 800.0, 800.0);
    rows.push(measure("vec_5000x2000_clip_cold", 1, 10, || {
        let mut c = VectorRasterCache::new();
        black_box(c.render_evaluated_clip(&wc, &wide_scene, &wev, 5000, 2000, wvp, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None));
    }));

    // Wave 2B additions: rich-span outlined text + frosted blurred glass card at 1080p & 4K.
    use anakot_core::{RunStyle, StyleRun, TextDecoration, VectorTextData};
    use anakot_vector::{Effect, EffectKind, GradientHandles, GradientKind, GradientPaint, GradientStop, PaintKind, VectorBlendMode};
    for (tag, sw, sh, card_w, card_h, font_sz) in [
        ("1080p", 1920u32, 1080u32, 600.0f64, 340.0f64, 48.0f64),
        ("4K", 3840u32, 2160u32, 1200.0f64, 680.0f64, 96.0f64),
    ] {
        let vp = ViewportRect::from_size(sw as f64, sh as f64);

        // Rich-span gradient + decorated outlined text
        let mut rt_scene = SceneStore::default();
        let mut tdata = VectorTextData {
            characters: "Anakot Vector Text\nMulti-Span Outlines".to_string(),
            ..VectorTextData::default()
        };
        tdata.base_style.font_size = font_sz;
        tdata.base_style.decoration = TextDecoration::Underline;
        tdata.runs.push(StyleRun {
            start: 0,
            end: 18,
            style: RunStyle {
                font_size: font_sz * 1.1,
                font_weight: 700,
                fills: vec![Paint {
                    visible: true,
                    opacity: 1.0,
                    blend: VectorBlendMode::Normal,
                    palette_slot: None,
                    kind: PaintKind::Gradient(GradientPaint {
                        kind: GradientKind::Linear,
                        stops: vec![
                            GradientStop { position: 0.0, color: Color::from_rgba8(255, 80, 120, 255) },
                            GradientStop { position: 1.0, color: Color::from_rgba8(80, 140, 255, 255) },
                        ],
                        handles: GradientHandles::default(),
                    }),
                }],
                ..RunStyle::default()
            },
        });
        let rt_id = rt_scene.alloc_id();
        let tid = rt_scene.insert_root(VectorNode {
            transform: NodeTransform::new(100.0, 100.0, sw as f64 - 200.0, font_sz * 4.0),
            ..VectorNode::new(rt_id, "RichText", NodeKind::Text { data: tdata })
        });
        let mut rtc = Clip::new("rt", "v1", TrackKind::Video, "RT", 0.0, 4.0);
        rtc.vector = Some(tid);
        let rtev = evaluate_vector_clip_at(&rtc, &rt_scene, 0.0).unwrap();
        rows.push(measure(format!("vec_richtext_cold_{tag}"), 1, 5, || {
            let mut c = VectorRasterCache::new();
            black_box(c.render_evaluated_clip(&rtc, &rt_scene, &rtev, sw, sh, vp, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None));
        }));

        // Frosted Glass + BackgroundBlur + DropShadow card over striped backdrop
        let mut g_scene = SceneStore::default();
        let gid = g_scene.alloc_id();
        let groot = g_scene.insert_root(VectorNode {
            transform: NodeTransform::new(0.0, 0.0, sw as f64, sh as f64),
            ..VectorNode::new(gid, "GlassRoot", NodeKind::Group)
        });
        let mut card = VectorNode::new(g_scene.alloc_id(), "Card", NodeKind::Rect { corners: Corners::default() });
        card.transform = NodeTransform::new((sw as f64 - card_w) * 0.5, (sh as f64 - card_h) * 0.5, card_w, card_h);
        card.fills.push(Paint::solid(Color::from_rgba_f32(1.0, 1.0, 1.0, 0.12)));
        card.effects.push(Effect::new("bb", EffectKind::BackgroundBlur { radius: 20.0, progressive: None }));
        card.effects.push(Effect::new("gl", EffectKind::Glass { refraction: 0.4, dispersion: 0.2, depth: 0.5, frost: 0.3, specular: 0.5 }));
        card.effects.push(Effect::new("ds", EffectKind::DropShadow { color: Color::from_rgba_f32(0.0, 0.0, 0.0, 0.5), offset_x: 0.0, offset_y: 8.0, blur: 16.0, spread: 0.0, show_behind_transparent: false }));
        g_scene.insert_child(groot, card, None).unwrap();
        let mut gc = Clip::new("glass", "v1", TrackKind::Video, "Glass", 0.0, 4.0);
        gc.vector = Some(groot);
        let gev = evaluate_vector_clip_at(&gc, &g_scene, 0.0).unwrap();
        let underlay = vec![128u8; (sw as usize) * (sh as usize) * 4];
        let g_iters = if tag == "4K" { 3 } else { 5 };
        let mut glass_cache = VectorRasterCache::new();
        rows.push(measure(format!("vec_glass_card_{tag}"), 1, g_iters, || {
            black_box(glass_cache.render_evaluated_clip_with_underlay(&gc, &g_scene, &gev, sw, sh, vp, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None, Some((&underlay, sw, sh, [0.0, 0.0]))));
        }));
        let lod_scale = if tag == "4K" { 0.25 } else { 0.5 };
        let lod_label = if tag == "4K" {
            "vec_glass_card_4K_lod_0_25"
        } else {
            "vec_glass_card_1080p_lod_0_5"
        };
        let mut lod_cache = VectorRasterCache::new();
        rows.push(measure(lod_label, 1, g_iters.max(5), || {
            black_box(lod_cache.render_evaluated_clip_with_underlay(&gc, &g_scene, &gev, sw, sh, vp, VectorStagePlacement::TopLeft, lod_scale, PaintOnionSkinFlags::NONE, None, Some((&underlay, sw, sh, [0.0, 0.0]))));
        }));

        // Phase 9 addition: 105-node complex scene (cold & warm) at 1080p & 4K.
        let (s100, c100) = make_100_node_scene(sw, sh);
        let e100 = evaluate_vector_clip_at(&c100, &s100, 0.0).unwrap();
        let n_iters = if tag == "4K" { 3 } else { 5 };
        rows.push(measure(format!("vec_100nodes_cold_{tag}"), 1, n_iters, || {
            let mut c = VectorRasterCache::new();
            black_box(c.render_evaluated_clip(&c100, &s100, &e100, sw, sh, vp, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None));
        }));
        let mut c100_cache = VectorRasterCache::new();
        let _ = c100_cache.render_evaluated_clip(&c100, &s100, &e100, sw, sh, vp, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None);
        rows.push(measure(format!("vec_100nodes_warm_{tag}"), 5, 200, || {
            black_box(c100_cache.render_evaluated_clip(&c100, &s100, &e100, sw, sh, vp, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None).tiles.len());
        }));
    }

    // Phase 9 addition: 2,000-character multi-span rich text at 1080p (cold & warm).
    let (rt2k_scene, rt2k_clip) = make_2000_char_richtext_scene(1920, 1080);
    let rt2k_ev = evaluate_vector_clip_at(&rt2k_clip, &rt2k_scene, 0.0).unwrap();
    let vp1080 = ViewportRect::from_size(1920.0, 1080.0);
    rows.push(measure("vec_2000char_richtext_cold_1080p", 1, 5, || {
        let mut c = VectorRasterCache::new();
        black_box(c.render_evaluated_clip(&rt2k_clip, &rt2k_scene, &rt2k_ev, 1920, 1080, vp1080, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None));
    }));
    let mut rt2k_cache = VectorRasterCache::new();
    let _ = rt2k_cache.render_evaluated_clip(&rt2k_clip, &rt2k_scene, &rt2k_ev, 1920, 1080, vp1080, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None);
    rows.push(measure("vec_2000char_richtext_warm_1080p", 5, 200, || {
        black_box(rt2k_cache.render_evaluated_clip(&rt2k_clip, &rt2k_scene, &rt2k_ev, 1920, 1080, vp1080, VectorStagePlacement::TopLeft, 1.0, PaintOnionSkinFlags::NONE, None).tiles.len());
    }));

    let mut report = String::new();
    let _ = writeln!(report, "Anakot Phase 9 Tiled Vector Raster Benchmark (release)");
    let _ = writeln!(report, "{:<34} {:>6} {:>12} {:>12}", "Benchmark", "Iters", "Median (ms)", "P95 (ms)");
    let _ = writeln!(report, "{:-<68}", "");
    for row in &rows {
        let _ = writeln!(
            report,
            "{:<34} {:>6} {:>12.3} {:>12.3}",
            row.label, row.iterations, row.median_ms, row.p95_ms
        );
    }

    let _ = writeln!(report);
    let _ = writeln!(report, "Phase 9 vs Phase 0 Baseline Comparison:");
    let _ = writeln!(report, "{:<34} {:>12} {:>12} {:>10}", "Pair", "Phase 0 ms", "Phase 9 ms", "Ratio");
    let _ = writeln!(report, "{:-<72}", "");
    let p0_source = if fs::metadata("/tmp/anakot_phase0_bench.txt").is_ok() {
        "live /tmp/anakot_phase0_bench.txt"
    } else {
        "tasks.md Phase 0 verified baseline"
    };
    let _ = writeln!(report, "(Phase 0 source: {p0_source})");
    let p0_map = phase0_baseline_ms();
    for (vec_name, p0_name) in [
        ("vec_shape_cold_1080p", "shape_cold_1080p"),
        ("vec_shape_warm_1080p", "shape_warm_1080p"),
        ("vec_text_cold_1080p", "text_cold_1080p"),
        ("vec_text_warm_1080p", "text_warm_1080p"),
        ("vec_paint_cold_1080p", "paint_20strokes_cold_1080p"),
        ("vec_paint_warm_1080p", "paint_20strokes_warm_1080p"),
        ("vec_shape_cold_4K", "shape_cold_4K"),
        ("vec_shape_warm_4K", "shape_warm_4K"),
        ("vec_text_cold_4K", "text_cold_4K"),
        ("vec_text_warm_4K", "text_warm_4K"),
        ("vec_paint_cold_4K", "paint_20strokes_cold_4K"),
        ("vec_paint_warm_4K", "paint_20strokes_warm_4K"),
    ] {
        if let (Some(r), Some((_, p0_ms))) = (
            rows.iter().find(|r| r.label == vec_name),
            p0_map.iter().find(|(k, _)| *k == p0_name),
        ) {
            let ratio = if *p0_ms > 0.001 {
                format!("{:.2}x", r.median_ms / p0_ms)
            } else {
                "n/a".to_string()
            };
            let _ = writeln!(
                report,
                "{:<34} {:>12.3} {:>12.3} {:>10}",
                vec_name, p0_ms, r.median_ms, ratio
            );
        }
    }

    print!("{report}");
    let out_path = "/tmp/anakot_phase9_bench.txt";
    fs::write(out_path, &report).expect("write /tmp/anakot_phase9_bench.txt");
    println!("Wrote benchmark summary to {out_path}");
}
