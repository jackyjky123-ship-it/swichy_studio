//! Phase 0 legacy v2 manifest fixture tests.
//!
//! Ensures hand-crafted `"version": "2.0.0"` project manifests covering all
//! legacy Shape, Text, Paint, and mixed-timeline features deserialize cleanly,
//! normalize idempotently, round-trip through JSON losslessly, and resolve
//! keyframed strip snapshots deterministically.

use anakot_core::{
    infer_strip_type, normalize_manifest, normalized_manifest, resolve_paint_at,
    resolve_shape_for_clip, resolve_text_for_clip, ProjectManifest, RoundingStrategy, ShapeKind,
    StripType, TextDirection, TextFontStyle,
};

const SHAPES_JSON: &str = include_str!("fixtures/legacy_v2_shapes.json");
const TEXT_JSON: &str = include_str!("fixtures/legacy_v2_text.json");
const PAINT_JSON: &str = include_str!("fixtures/legacy_v2_paint.json");
const MIXED_JSON: &str = include_str!("fixtures/legacy_v2_mixed_timeline.json");

fn load_and_verify_round_trip(raw: &str) -> ProjectManifest {
    let mut manifest: ProjectManifest =
        serde_json::from_str(raw).expect("legacy v2 fixture must deserialize");
    assert_eq!(manifest.version, "2.0.0");
    normalize_manifest(&mut manifest);

    // Idempotent normalization.
    let re_normalized = normalized_manifest(manifest.clone());
    assert_eq!(manifest, re_normalized, "normalize_manifest must be idempotent");

    // Full JSON round-trip.
    let encoded = serde_json::to_string_pretty(&manifest).expect("manifest must serialize");
    let mut decoded: ProjectManifest =
        serde_json::from_str(&encoded).expect("round-tripped manifest must deserialize");
    normalize_manifest(&mut decoded);
    assert_eq!(manifest, decoded, "manifest JSON round-trip must be lossless");

    manifest
}

#[test]
fn legacy_v2_shapes_fixture_covers_all_primitives_and_keyframes() {
    let manifest = load_and_verify_round_trip(SHAPES_JSON);
    assert_eq!(manifest.tracks.len(), 2);
    assert_eq!(manifest.clips.len(), 13);

    // All 11 ShapeKind variants must appear.
    for kind in ShapeKind::ALL {
        assert!(
            manifest
                .clips
                .iter()
                .filter_map(|c| c.shape.as_ref())
                .any(|s| s.kind == kind),
            "missing ShapeKind::{kind:?} in fixture"
        );
    }

    // All 3 RoundingStrategy variants must appear.
    for strategy in RoundingStrategy::ALL {
        assert!(
            manifest
                .clips
                .iter()
                .filter_map(|c| c.shape.as_ref())
                .any(|s| s.rounding_strategy == strategy),
            "missing RoundingStrategy::{strategy:?} in fixture"
        );
    }

    // Explicit no-fill rect must remain fill: None after normalization and round-trip.
    let stroke_only = manifest
        .clips
        .iter()
        .find(|c| c.id == "shp-rect-circular-stroke-only")
        .expect("stroke-only clip");
    assert!(stroke_only.shape.as_ref().expect("shape").fill.is_none());
    let resolved_stroke_only = resolve_shape_for_clip(stroke_only, 0.0).expect("resolved");
    assert!(resolved_stroke_only.fill.is_none());
    assert!(resolved_stroke_only.stroke_width > 0.0);

    // Keyframed rect changes width, corner radius, fill color, and hash across time.
    let anim = manifest
        .clips
        .iter()
        .find(|c| c.id == "shp-rect-continuous")
        .expect("animated rect clip");
    let r0 = resolve_shape_for_clip(anim, 0.0).expect("t=0.0");
    let r1 = resolve_shape_for_clip(anim, 1.0).expect("t=1.0");
    let r2 = resolve_shape_for_clip(anim, 2.5).expect("t=2.5");
    assert!((r0.width - 200.0).abs() < 1e-3);
    assert!(r1.width > r0.width && r1.width < r2.width);
    assert!((r2.width - 360.0).abs() < 1e-3);
    assert!(r1.corner_radius > r0.corner_radius);
    assert_ne!(r0.fill, r2.fill);
    assert_ne!(r0.cache_hash, r1.cache_hash);
    assert_ne!(r1.cache_hash, r2.cache_hash);
    assert_eq!(r1.cache_hash, resolve_shape_for_clip(anim, 1.0).expect("det").cache_hash);
}

#[test]
fn legacy_v2_text_fixture_resolves_modern_vertical_and_legacy_captions() {
    let manifest = load_and_verify_round_trip(TEXT_JSON);
    assert_eq!(manifest.clips.len(), 3);

    let styled = manifest
        .clips
        .iter()
        .find(|c| c.id == "txt-horizontal-styled")
        .expect("styled horizontal text");
    let rs = resolve_text_for_clip(styled, 0.0, manifest.default_font_family.as_deref())
        .expect("resolved styled text");
    assert_eq!(rs.direction, TextDirection::Horizontal);
    assert!(rs.box_enabled && rs.outline_enabled && rs.shadow_enabled);
    assert_eq!(rs.font_weight, 700);
    assert_eq!(rs.font_families[0], "DejaVu Sans");
    assert_eq!(rs.content_hash, resolve_text_for_clip(styled, 0.0, manifest.default_font_family.as_deref()).expect("det").content_hash);

    let vert = manifest
        .clips
        .iter()
        .find(|c| c.id == "txt-vertical")
        .expect("vertical text");
    let rv = resolve_text_for_clip(vert, 0.0, manifest.default_font_family.as_deref())
        .expect("resolved vertical text");
    assert_eq!(rv.direction, TextDirection::Vertical);

    // Legacy caption bridges deprecated bold/italic flags + Cartesian shadow + step/num/color keyframes.
    let cap = manifest
        .clips
        .iter()
        .find(|c| c.id == "txt-legacy-caption")
        .expect("legacy caption");
    assert_eq!(infer_strip_type(cap), StripType::Text);
    let c0 = resolve_text_for_clip(cap, 0.0, manifest.default_font_family.as_deref()).expect("t=0");
    let c1 = resolve_text_for_clip(cap, 1.0, manifest.default_font_family.as_deref()).expect("t=1");
    let c2 = resolve_text_for_clip(cap, 2.5, manifest.default_font_family.as_deref()).expect("t=2.5");
    assert_eq!(c0.font_weight, 700);
    assert_eq!(c0.font_style, TextFontStyle::Italic);
    assert!(c0.shadow_enabled);
    assert_eq!(c0.content, "Initial Subtitle");
    assert_eq!(c2.content, "Updated Subtitle");
    assert!(c1.font_size > c0.font_size && c2.font_size > c1.font_size);
    assert_ne!(c0.color, c2.color);
    assert_ne!(c0.content_hash, c2.content_hash);
}

#[test]
fn legacy_v2_paint_fixture_resolves_cels_onion_skin_and_keyframes() {
    let manifest = load_and_verify_round_trip(PAINT_JSON);
    assert_eq!(manifest.clips.len(), 1);

    let paint_clip = &manifest.clips[0];
    assert_eq!(infer_strip_type(paint_clip), StripType::Paint);

    let f0 = resolve_paint_at(paint_clip, 0.0).expect("t=0.0");
    let f1 = resolve_paint_at(paint_clip, 1.0).expect("t=1.0");
    let f2 = resolve_paint_at(paint_clip, 2.5).expect("t=2.5");

    // Jump cel indices advance cleanly: base (None), pkf-1 (Some(0)), pkf-3 (Some(2)).
    assert_eq!(f0.active_keyframe_index, None);
    assert_eq!(f1.active_keyframe_index, Some(0));
    assert!(f1.prev_onion_drawing.is_some());
    assert!(f1.next_onion_drawing.is_some());
    assert_eq!(f2.active_keyframe_index, Some(2));

    // Even-odd fill with inner hole exists on pkf-2 (t=1.6).
    let f_hole = resolve_paint_at(paint_clip, 1.6).expect("t=1.6");
    assert_eq!(f_hole.active_keyframe_index, Some(1));
    assert_eq!(f_hole.drawing.fills.len(), 1);
    assert_eq!(f_hole.drawing.fills[0].loops.len(), 2);

    // Keyframed stroke width & palette color interpolate across time.
    assert!((f0.stroke_options.width - 12.0).abs() < 1e-3);
    assert!(f1.stroke_options.width > f0.stroke_options.width);
    assert!((f2.stroke_options.width - 28.0).abs() < 1e-3);
    assert_ne!(f0.palette[0].color, f2.palette[0].color);
    assert!(f0.palette[2].texture.is_some());
    assert_ne!(f0.params_hash(), f2.params_hash());
}

#[test]
fn legacy_v2_mixed_timeline_preserves_all_strip_types_and_metadata() {
    let manifest = load_and_verify_round_trip(MIXED_JSON);
    assert_eq!(manifest.tracks.len(), 5);
    assert_eq!(manifest.clips.len(), 7);

    let strip_types: Vec<StripType> = manifest.clips.iter().map(infer_strip_type).collect();
    for expected in [
        StripType::Background,
        StripType::Movie,
        StripType::Image,
        StripType::Shape,
        StripType::Paint,
        StripType::Text,
        StripType::Sound,
    ] {
        assert!(
            strip_types.contains(&expected),
            "expected StripType::{expected:?} in mixed timeline fixture"
        );
    }

    // Markers must be sorted chronologically by normalize_manifest.
    let markers = manifest.markers.as_ref().expect("markers");
    assert_eq!(markers.len(), 2);
    assert_eq!(markers[0].id, "m-start");
    assert_eq!(markers[1].id, "m-end");
    assert!(manifest.preview_range.as_ref().expect("preview_range").enabled);
    assert!(manifest.color_management.is_some());

    let movie = manifest.clips.iter().find(|c| c.id == "mov-1").expect("movie clip");
    assert_eq!(movie.visual_modifiers.len(), 2);
    assert!(movie.transitions.as_ref().expect("transitions").linked);
}
