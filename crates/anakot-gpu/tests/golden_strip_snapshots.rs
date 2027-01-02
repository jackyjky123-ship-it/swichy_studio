//! Deterministic golden PNG snapshot suite verified directly against the
//! unified tiled vector runtime (`anakot_gpu::vector_raster::VectorRasterCache`).
//!
//! Baselines live under `crates/anakot-gpu/tests/golden/`:
//!   cargo test -p anakot-gpu --test golden_strip_snapshots
//!
//! Regenerate baselines deliberately with:
//!   ANAKOT_UPDATE_GOLDENS=1 cargo test -p anakot-gpu --test golden_strip_snapshots

use anakot_core::paint::{
    PaintDrawing, PaintFill, PaintPoint, PaintStroke, PaintStripData, PaintTaperMode,
    PaintTransform,
};
use anakot_core::shape::{RoundingStrategy, ShapeKind, ShapeShadow, ShapeStripData, ShapeStroke};
use anakot_core::{
    evaluate_vector_clip_at, normalize_manifest, Clip, ProjectManifest, TextAlign, TextDirection,
    TextFontStyle, TextOutline, TextShadow, TextStripData, TextValign, Track, TrackKind,
};
use anakot_gpu::{PaintOnionSkinFlags, VectorRasterCache, VectorStagePlacement, ViewportRect};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::PathBuf;

const BACKDROP_RGBA: [u8; 4] = [0x11, 0x11, 0x1b, 0xff];

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
}

fn make_manifest(width: u32, height: u32, clips: Vec<Clip>) -> ProjectManifest {
    let mut m = ProjectManifest {
        version: "2.0.0".to_string(),
        id: "golden".to_string(),
        name: "Golden".to_string(),
        root_dir: "/tmp".to_string(),
        width,
        height,
        fps: 30.0,
        tracks: vec![Track {
            id: "v1".to_string(),
            kind: TrackKind::Video,
            name: "V1".to_string(),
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
        scene: Default::default(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    normalize_manifest(&mut m);
    m
}

fn new_backdrop(width: u32, height: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        buf.extend_from_slice(&BACKDROP_RGBA);
    }
    buf
}

#[allow(clippy::too_many_arguments)]
fn blit_straight_over(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_x: i32,
    dst_y: i32,
) {
    let dw = dst_w as i32;
    let dh = dst_h as i32;
    let sw = src_w as i32;
    let sh = src_h as i32;
    for sy in 0..sh {
        let dy = dst_y + sy;
        if dy < 0 || dy >= dh {
            continue;
        }
        for sx in 0..sw {
            let dx = dst_x + sx;
            if dx < 0 || dx >= dw {
                continue;
            }
            let si = ((sy * sw + sx) * 4) as usize;
            let sa = src[si + 3] as f32 / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let inv = 1.0 - sa;
            let di = ((dy * dw + dx) * 4) as usize;
            for c in 0..3 {
                let blended = src[si + c] as f32 * sa + dst[di + c] as f32 * inv;
                dst[di + c] = blended.round().clamp(0.0, 255.0) as u8;
            }
            dst[di + 3] = 255;
        }
    }
}

fn write_png(path: &PathBuf, width: u32, height: u32, rgba: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create golden directory");
    }
    let file = File::create(path).expect("create golden PNG file");
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().expect("write PNG header");
    png_writer.write_image_data(rgba).expect("write PNG data");
}

fn read_png(path: &PathBuf) -> (u32, u32, Vec<u8>) {
    let file = File::open(path).unwrap_or_else(|e| {
        panic!(
            "missing golden PNG `{}` ({e}); regenerate with ANAKOT_UPDATE_GOLDENS=1",
            path.display()
        )
    });
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder.read_info().expect("read PNG header");
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).expect("decode PNG frame");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

fn assert_golden_png(
    name: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    max_channel_delta: u8,
    max_mean_abs_err: f64,
    max_diff_pixels: Option<usize>,
) {
    assert_eq!(rgba.len(), (width * height * 4) as usize);
    let path = golden_dir().join(name);
    if std::env::var("ANAKOT_UPDATE_GOLDENS").as_deref() == Ok("1") {
        write_png(&path, width, height, rgba);
        return;
    }

    let (gw, gh, expected) = read_png(&path);
    assert_eq!((gw, gh), (width, height), "golden `{name}` dimension mismatch");

    let mut max_delta: u8 = 0;
    let mut sum_abs: u64 = 0;
    let mut diff_pixels = 0usize;
    for (p_a, p_b) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.as_chunks::<4>().0.iter())
    {
        let mut p_diff = false;
        for (&a, &b) in p_a.iter().zip(p_b.iter()) {
            let d = a.abs_diff(b);
            if d > 0 {
                p_diff = true;
            }
            if d > max_delta {
                max_delta = d;
            }
            sum_abs += d as u64;
        }
        if p_diff {
            diff_pixels += 1;
        }
    }
    let mean_err = sum_abs as f64 / rgba.len() as f64;
    let pixel_ok = max_diff_pixels.is_none_or(|lim| diff_pixels <= lim);
    assert!(
        max_delta <= max_channel_delta && mean_err <= max_mean_abs_err && pixel_ok,
        "golden `{name}` mismatch: max_delta={max_delta} (limit {max_channel_delta}), \
         mean_abs_err={mean_err:.4} (limit {max_mean_abs_err:.4}), diff_pixels={diff_pixels}"
    );
}

#[test]
fn golden_shape_all_11_grid() {
    let cw = 640u32;
    let ch = 480u32;
    let mut canvas = new_backdrop(cw, ch);
    let cols = 4u32;
    let cell_w = cw / cols;
    let cell_h = ch / 3;
    let mut cache = VectorRasterCache::new();

    for (idx, kind) in ShapeKind::ALL.iter().copied().enumerate() {
        let mut clip = Clip::new(format!("g-{idx}"), "v1", TrackKind::Video, "S", 0.0, 4.0);
        clip.shape = Some(ShapeStripData {
            kind,
            width: 120.0,
            height: 120.0,
            corner_radius: 12.0,
            fill: Some("#3584e4".to_string()),
            stroke: Some(ShapeStroke::new("#ffffff", 3.0)),
            ..ShapeStripData::default()
        });
        let m = make_manifest(cell_w, cell_h, vec![clip]);
        let c = &m.clips[0];
        let ev = evaluate_vector_clip_at(c, &m.scene, 0.0).expect("evaluated shape");
        let (_, _, fg) = cache.rasterize_clip_viewport_rgba8(
            c,
            &m.scene,
            &ev,
            cell_w,
            cell_h,
            ViewportRect::from_size(cell_w as f64, cell_h as f64),
            VectorStagePlacement::StageCentered,
            PaintOnionSkinFlags::NONE,
            None,
        );
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        blit_straight_over(
            &mut canvas,
            cw,
            ch,
            &fg,
            cell_w,
            cell_h,
            (col * cell_w) as i32,
            (row * cell_h) as i32,
        );
    }

    // Documented 5-pixel f32 AA diff on Ellipse 3px stroke (node-local cx=60.0 vs legacy baked origin cx=65.0).
    assert_golden_png("shape_all_11_grid.png", cw, ch, &canvas, 16, 0.001, Some(8));
}

#[test]
fn golden_shape_variants_shadow() {
    let cw = 512u32;
    let ch = 256u32;
    let cell = 128u32;
    let mut canvas = new_backdrop(cw, ch);
    let mut cache = VectorRasterCache::new();

    let variants: [(u32, u32, ShapeStripData); 8] = [
        (0, 0, ShapeStripData { kind: ShapeKind::Rect, width: 96.0, height: 96.0, corner_radius: 28.0, rounding_strategy: RoundingStrategy::Continuous, fill: Some("#f38ba8".to_string()), ..ShapeStripData::default() }),
        (1, 0, ShapeStripData { kind: ShapeKind::Rect, width: 96.0, height: 96.0, corner_radius: 28.0, rounding_strategy: RoundingStrategy::Circular, fill: Some("#fab387".to_string()), ..ShapeStripData::default() }),
        (2, 0, ShapeStripData { kind: ShapeKind::Rect, width: 96.0, height: 96.0, corner_radius: 28.0, rounding_strategy: RoundingStrategy::Chamfer, fill: Some("#f9e2af".to_string()), ..ShapeStripData::default() }),
        (3, 0, ShapeStripData { kind: ShapeKind::Ellipse, width: 96.0, height: 96.0, fill: Some("#a6e3a1".to_string()), ellipse_inner_radius_percent: 50.0, ellipse_completion_degrees: 360.0, ..ShapeStripData::default() }),
        (0, 1, ShapeStripData { kind: ShapeKind::Ellipse, width: 96.0, height: 96.0, fill: Some("#94e2d5".to_string()), ellipse_inner_radius_percent: 0.0, ellipse_completion_degrees: 210.0, ..ShapeStripData::default() }),
        (1, 1, ShapeStripData { kind: ShapeKind::Star, width: 96.0, height: 96.0, corner_radius: 4.0, fill: Some("#89b4fa".to_string()), star_points: 7, star_inner_radius_percent: 38.0, ..ShapeStripData::default() }),
        (2, 1, ShapeStripData { kind: ShapeKind::Arrow, width: 108.0, height: 68.0, fill: Some("#cba6f7".to_string()), arrow_shaft_width_percent: 34.0, arrow_head_length_percent: 48.0, ..ShapeStripData::default() }),
        (3, 1, ShapeStripData { kind: ShapeKind::Rect, width: 72.0, height: 72.0, corner_radius: 14.0, fill: Some("#3584e4".to_string()), stroke: Some(ShapeStroke::new("#ffffff", 2.0)), shadow: Some(ShapeShadow { color: "#000000cc".to_string(), distance: 14.0, direction_degrees: 45.0, width: 2.0, blur: 10.0 }), ..ShapeStripData::default() }),
    ];

    for (i, (col, row, data)) in variants.into_iter().enumerate() {
        let mut clip = Clip::new(format!("gv-{i}"), "v1", TrackKind::Video, "V", 0.0, 4.0);
        clip.shape = Some(data);
        let m = make_manifest(cell, cell, vec![clip]);
        let c = &m.clips[0];
        let ev = evaluate_vector_clip_at(c, &m.scene, 0.0).expect("evaluated variant");
        let (_, _, fg) = cache.rasterize_clip_viewport_rgba8(
            c,
            &m.scene,
            &ev,
            cell,
            cell,
            ViewportRect::from_size(cell as f64, cell as f64),
            VectorStagePlacement::StageCentered,
            PaintOnionSkinFlags::NONE,
            None,
        );
        blit_straight_over(
            &mut canvas,
            cw,
            ch,
            &fg,
            cell,
            cell,
            (col * cell) as i32,
            (row * cell) as i32,
        );
    }

    assert_golden_png("shape_variants_shadow.png", cw, ch, &canvas, 0, 0.0, None);
}

#[test]
fn golden_text_horizontal_styled() {
    let cw = 640u32;
    let ch = 240u32;
    let mut clip = Clip::new("g-txt-h", "v1", TrackKind::Video, "Styled Title", 0.0, 4.0);
    clip.text = Some(TextStripData {
        text: "ANAKOT STUDIO\nVector Baseline".to_string(),
        size: 42.0,
        color: "#f0f0f5".to_string(),
        align: TextAlign::Center,
        valign: Some(TextValign::Middle),
        wrap_width: Some(540.0),
        outline: Some(TextOutline { width: 3.0, color: "#ff3366".to_string() }),
        shadow: Some(TextShadow { dx: 6.0, dy: 6.0, blur: 8.0, color: "#000000cc".to_string() }),
        font_family: None,
        bold: None,
        italic: None,
        box_enabled: Some(true),
        box_color: Some("#1e293bd9".to_string()),
        box_margin: Some(16.0),
        font_families: Some(vec![
            "DejaVu Sans".to_string(),
            "Liberation Sans".to_string(),
            "Noto Sans".to_string(),
            "Sans-Serif".to_string(),
        ]),
        font_style: Some(TextFontStyle::Normal),
        font_weight: Some(700),
        tracking: Some(1.5),
        line_height: Some(1.25),
        direction: Some(TextDirection::Horizontal),
        background_roundness: Some(12.0),
        shadow_distance: Some(8.0),
        shadow_direction_degrees: Some(45.0),
        shadow_width: Some(1.0),
    });
    let m = make_manifest(cw, ch, vec![clip]);
    let c = &m.clips[0];
    let ev = evaluate_vector_clip_at(c, &m.scene, 0.0).expect("evaluated horizontal text");
    let placement = VectorStagePlacement::infer_for_clip(c, &m.scene);
    let mut cache = VectorRasterCache::new();
    let (_, _, fg) = cache.rasterize_clip_viewport_rgba8(
        c,
        &m.scene,
        &ev,
        cw,
        ch,
        ViewportRect::from_size(cw as f64, ch as f64),
        placement,
        PaintOnionSkinFlags::NONE,
        None,
    );
    let mut canvas = new_backdrop(cw, ch);
    blit_straight_over(&mut canvas, cw, ch, &fg, cw, ch, 0, 0);
    assert_golden_png("text_horizontal_styled.png", cw, ch, &canvas, 2, 0.5, None);
}

#[test]
fn golden_text_vertical() {
    let cw = 240u32;
    let ch = 480u32;
    let mut clip = Clip::new("g-txt-v", "v1", TrackKind::Video, "Vertical", 0.0, 4.0);
    clip.text = Some(TextStripData {
        text: "ANAKOT".to_string(),
        size: 40.0,
        color: "#cba6f7".to_string(),
        align: TextAlign::Center,
        valign: Some(TextValign::Middle),
        wrap_width: None,
        outline: None,
        shadow: None,
        font_family: None,
        bold: None,
        italic: None,
        box_enabled: Some(false),
        box_color: None,
        box_margin: None,
        font_families: Some(vec![
            "DejaVu Sans".to_string(),
            "Liberation Sans".to_string(),
            "Noto Sans".to_string(),
            "Sans-Serif".to_string(),
        ]),
        font_style: Some(TextFontStyle::Normal),
        font_weight: Some(700),
        tracking: Some(2.0),
        line_height: Some(1.15),
        direction: Some(TextDirection::Vertical),
        background_roundness: None,
        shadow_distance: None,
        shadow_direction_degrees: None,
        shadow_width: None,
    });
    let m = make_manifest(cw, ch, vec![clip]);
    let c = &m.clips[0];
    let ev = evaluate_vector_clip_at(c, &m.scene, 0.0).expect("evaluated vertical text");
    let placement = VectorStagePlacement::infer_for_clip(c, &m.scene);
    let mut cache = VectorRasterCache::new();
    let (_, _, fg) = cache.rasterize_clip_viewport_rgba8(
        c,
        &m.scene,
        &ev,
        cw,
        ch,
        ViewportRect::from_size(cw as f64, ch as f64),
        placement,
        PaintOnionSkinFlags::NONE,
        None,
    );
    let mut canvas = new_backdrop(cw, ch);
    blit_straight_over(&mut canvas, cw, ch, &fg, cw, ch, 0, 0);
    assert_golden_png("text_vertical.png", cw, ch, &canvas, 2, 0.5, None);
}

#[test]
fn golden_paint_strokes_fills_onion() {
    let cw = 512u32;
    let ch = 512u32;
    let mut data = PaintStripData::default();
    data.palette[0].color = [0.95, 0.34, 0.34, 1.0];
    data.palette[1].color = [0.96, 0.96, 0.98, 1.0];
    data.palette.push(anakot_core::paint::PaintPaletteEntry::solid([
        0.21, 0.52, 0.89, 1.0,
    ]));
    data.stroke_options.width = 18.0;
    data.stroke_options.thinning = 0.6;
    data.stroke_options.taper_mode = PaintTaperMode::Distance;
    data.stroke_options.taper_distance = 48.0;
    data.stroke_transform = PaintTransform {
        x: 10.0,
        y: -8.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotation_degrees: 6.0,
    };

    let prev_cel = PaintDrawing {
        strokes: vec![PaintStroke::new(
            1,
            1.0,
            vec![
                PaintPoint::new(80.0, 110.0, Some(0.35)),
                PaintPoint::new(220.0, 80.0, Some(0.75)),
                PaintPoint::new(400.0, 120.0, Some(0.45)),
            ],
        )],
        fills: Vec::new(),
    };
    let curr_cel = PaintDrawing {
        strokes: vec![
            PaintStroke::new(
                0,
                1.0,
                vec![
                    PaintPoint::new(70.0, 260.0, Some(0.25)),
                    PaintPoint::new(180.0, 190.0, Some(0.95)),
                    PaintPoint::new(320.0, 280.0, Some(0.65)),
                    PaintPoint::new(440.0, 210.0, Some(0.3)),
                ],
            ),
            PaintStroke::new(
                1,
                0.75,
                vec![
                    PaintPoint::new(110.0, 340.0, Some(0.4)),
                    PaintPoint::new(260.0, 310.0, Some(0.8)),
                    PaintPoint::new(400.0, 355.0, Some(0.45)),
                ],
            ),
        ],
        fills: vec![PaintFill::new(
            [180.0, 200.0],
            vec![
                vec![[150.0, 150.0], [360.0, 150.0], [360.0, 360.0], [150.0, 360.0]],
                vec![[215.0, 215.0], [295.0, 215.0], [295.0, 295.0], [215.0, 295.0]],
            ],
            2,
        )],
    };
    let next_cel = PaintDrawing {
        strokes: vec![PaintStroke::new(
            1,
            1.0,
            vec![
                PaintPoint::new(90.0, 410.0, Some(0.35)),
                PaintPoint::new(250.0, 385.0, Some(0.8)),
                PaintPoint::new(420.0, 420.0, Some(0.4)),
            ],
        )],
        fills: Vec::new(),
    };
    data.upsert_drawing_keyframe(0.0, prev_cel);
    data.upsert_drawing_keyframe(1.0, curr_cel);
    data.upsert_drawing_keyframe(2.0, next_cel);

    let mut clip = Clip::new("g-paint", "v1", TrackKind::Video, "Paint", 0.0, 4.0);
    clip.paint = Some(data);
    let m = make_manifest(cw, ch, vec![clip]);
    let c = &m.clips[0];
    let ev = evaluate_vector_clip_at(c, &m.scene, 1.0).expect("evaluated paint");
    let onion = PaintOnionSkinFlags { show_prev: true, show_next: true };
    let mut cache = VectorRasterCache::new();
    let (_, _, fg) = cache.rasterize_clip_viewport_rgba8(
        c,
        &m.scene,
        &ev,
        cw,
        ch,
        ViewportRect::from_size(cw as f64, ch as f64),
        VectorStagePlacement::TopLeft,
        onion,
        None,
    );
    let mut canvas = new_backdrop(cw, ch);
    blit_straight_over(&mut canvas, cw, ch, &fg, cw, ch, 0, 0);
    assert_golden_png("paint_strokes_fills_onion.png", cw, ch, &canvas, 0, 0.0, None);
}
