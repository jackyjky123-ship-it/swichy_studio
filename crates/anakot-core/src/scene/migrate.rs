//! Deterministic, idempotent v2 → v3 scene migration and unified keyframe
//! evaluation bridge (`evaluate_vector_clip_at`) supporting both legacy
//! (`shape.*`, `text.*`, `paint.*`) and structured (`node.<id>.*`) keyframes.

use crate::modifiers::{evaluate_clip_color_at, evaluate_clip_property_at, evaluate_clip_step_at};
use crate::paint::{PaintDrawing, PaintPaletteEntry, PaintStripData};
use crate::project::{Clip, ProjectManifest, TextAlign, TextValign, TrackKind};
use crate::scene::cel::{
    VectorCelEntry, VectorCelInterpolation, VectorCelTrack, VectorPaletteSwatch,
};
use crate::scene::layout_data::{
    AutoLayout, AxisSizing, CrossAlign, LayoutMode, LayoutPadding, MainAlign,
};
use crate::scene::node::{
    NodeKind, ParametricShapeKind, SceneStore, VectorNode, VectorNodeId,
};
use crate::scene::text_data::{
    ParagraphStyle, RunStyle, TextAutoResize, TextHorizontalAlign, TextVerticalAlign,
    VectorTextData, VectorTextDirection,
};
use crate::shape::{RoundingStrategy, ShapeKind, ShapeShadow, ShapeStripData};
use crate::text_style::{
    parse_text_color, resolve_text_data, shadow_polar_to_offset, TextDirection, TextFontStyle,
    DEFAULT_TEXT_COLOR,
};
use anakot_vector::{
    Color, CornerRadii, CornerStyle, Corners, Effect, EffectKind, FreehandStrokeOptions,
    FreehandTaperMode, ImageFilters, ImagePaint, ImageScaleMode, NodeTransform, Paint, PaintKind,
    StrokeAlign, StrokeCap, StrokeJoin, StrokeProps, VectorBlendMode, VectorNetwork, WindingRule,
};
use std::collections::BTreeMap;

/// Schema version written by [`prepare_v3_save`].
pub const MANIFEST_V3_VERSION: &str = "3.0.0";

fn rounding_strategy_to_corners(radius: f64, strategy: RoundingStrategy) -> Corners {
    match strategy {
        RoundingStrategy::Continuous => Corners::uniform(radius, CornerStyle::Round, 0.6),
        RoundingStrategy::Circular => Corners::uniform(radius, CornerStyle::Round, 0.0),
        RoundingStrategy::Chamfer => Corners::uniform(radius, CornerStyle::Chamfer, 0.0),
    }
}

fn round_px_4(v: f64) -> f64 {
    if v.is_finite() {
        (v * 10_000.0).round() / 10_000.0
    } else {
        0.0
    }
}

fn shape_shadow_to_effect(shadow: &ShapeShadow) -> Effect {
    let color = Color::from_rgba_array(parse_text_color(&shadow.color, [0.0, 0.0, 0.0, 0.65]));
    let [dx, dy] = shadow_polar_to_offset(shadow.distance, shadow.direction_degrees);
    Effect::new(
        "legacy-shape-shadow",
        EffectKind::DropShadow {
            color,
            offset_x: round_px_4(f64::from(dx)),
            offset_y: round_px_4(f64::from(dy)),
            blur: f64::from(shadow.blur),
            spread: f64::from(shadow.width),
            show_behind_transparent: false,
        },
    )
}

fn shape_kind_to_node_kind(data: &ShapeStripData) -> NodeKind {
    let corners = rounding_strategy_to_corners(f64::from(data.corner_radius), data.rounding_strategy);
    match data.kind {
        ShapeKind::Rect => NodeKind::Rect { corners },
        ShapeKind::Ellipse => NodeKind::Ellipse {
            arc_start_deg: -90.0,
            arc_sweep_deg: f64::from(data.ellipse_completion_degrees),
            inner_radius_ratio: f64::from(data.ellipse_inner_radius_percent) / 100.0,
        },
        ShapeKind::Triangle => NodeKind::Polygon { sides: 3, corners },
        ShapeKind::Pentagon => NodeKind::Polygon { sides: 5, corners },
        ShapeKind::Hexagon => NodeKind::Polygon { sides: 6, corners },
        ShapeKind::Octagon => NodeKind::Polygon { sides: 8, corners },
        ShapeKind::Star => NodeKind::Star {
            points: data.star_points,
            inner_radius_ratio: f64::from(data.star_inner_radius_percent) / 100.0,
            corners,
        },
        ShapeKind::Diamond => NodeKind::ParametricShape {
            kind: ParametricShapeKind::Diamond,
            corners,
        },
        ShapeKind::Heart => NodeKind::ParametricShape {
            kind: ParametricShapeKind::Heart,
            corners,
        },
        ShapeKind::Cross => NodeKind::ParametricShape {
            kind: ParametricShapeKind::Cross {
                arm_thickness_percent: f64::from(data.cross_arm_thickness_percent),
            },
            corners,
        },
        ShapeKind::Arrow => NodeKind::ParametricShape {
            kind: ParametricShapeKind::BlockArrow {
                shaft_width_percent: f64::from(data.arrow_shaft_width_percent),
                head_length_percent: f64::from(data.arrow_head_length_percent),
            },
            corners,
        },
    }
}

/// Convert a legacy `ShapeStripData` clip into a root `VectorNode` in `scene`.
pub fn migrate_shape_clip(clip: &Clip, scene: &mut SceneStore) -> Option<VectorNodeId> {
    let shape = clip.shape.as_ref()?;
    let id = scene.alloc_id();
    let kind = shape_kind_to_node_kind(shape);
    let mut node = VectorNode::new(id, clip.name.clone(), kind);
    node.blend = VectorBlendMode::Normal;
    node.transform = NodeTransform::new(0.0, 0.0, f64::from(shape.width), f64::from(shape.height));

    // Preserve explicit `fill: None` as an empty fills stack.
    if let Some(hex) = &shape.fill {
        let color = Color::from_hex(hex)
            .or_else(|| Color::parse_css(hex))
            .unwrap_or(Color::from_hex("#3584e4").unwrap_or(Color::WHITE));
        node.fills.push(Paint::solid(color));
    }

    if let Some(stroke) = &shape.stroke {
        let color = Color::from_hex(&stroke.color)
            .or_else(|| Color::parse_css(&stroke.color))
            .unwrap_or(Color::WHITE);
        node.strokes.push(Paint::solid(color));
        let join = if shape.kind.supports_corner_rounding()
            && shape.corner_radius <= 0.01
            && shape.rounding_strategy != RoundingStrategy::Chamfer
        {
            StrokeJoin::Miter
        } else if shape.rounding_strategy == RoundingStrategy::Chamfer
            && shape.corner_radius > 0.01
        {
            StrokeJoin::Bevel
        } else {
            StrokeJoin::Round
        };
        node.stroke = StrokeProps {
            weight: f64::from(stroke.width),
            align: StrokeAlign::Center,
            start_cap: StrokeCap::Round,
            end_cap: StrokeCap::Round,
            join,
            ..StrokeProps::default()
        };
    }

    if let Some(shadow) = &shape.shadow {
        if shadow.is_active() {
            node.effects.push(shape_shadow_to_effect(shadow));
        }
    }

    node.metadata
        .insert("legacyClipType".to_string(), "shape".to_string());
    node.metadata
        .insert("legacyClipId".to_string(), clip.id.clone());
    Some(scene.insert_root(node))
}

fn build_stroke_props(weight: f64, align: StrokeAlign, join: StrokeJoin) -> StrokeProps {
    StrokeProps {
        weight,
        align,
        join,
        ..StrokeProps::default()
    }
}

/// Convert a legacy `TextStripData` clip into a `VectorNode` (boxed text becomes
/// a hug `AutoLayout` `Frame` wrapping a child `Text` node).
pub fn migrate_text_clip(
    clip: &Clip,
    scene: &mut SceneStore,
    default_font_family: Option<&str>,
) -> Option<VectorNodeId> {
    let raw = clip.text.as_ref()?;
    let fallback_valign = if clip.kind == TrackKind::Caption {
        TextValign::Bottom
    } else {
        TextValign::Middle
    };
    // Resolve static base attributes without evaluating keyframes so keyframes stay live.
    let resolved = resolve_text_data(raw, None, 0.0, default_font_family, fallback_valign);

    let (font_family, fallback_families) = match resolved.font_families.split_first() {
        Some((first, rest)) => (first.clone(), rest.to_vec()),
        None => ("Sans-Serif".to_string(), Vec::new()),
    };

    let text_data = VectorTextData {
        characters: resolved.content.clone(),
        base_style: RunStyle {
            font_family,
            fallback_families,
            font_size: f64::from(resolved.font_size),
            font_weight: resolved.font_weight,
            font_style: resolved.font_style,
            tracking: f64::from(resolved.tracking),
            line_height: f64::from(resolved.line_height),
            fills: vec![Paint::solid(Color::from_rgba_array(resolved.color))],
            ..RunStyle::default()
        },
        runs: Vec::new(),
        paragraph: ParagraphStyle {
            align: match resolved.align {
                TextAlign::Left => TextHorizontalAlign::Left,
                TextAlign::Center => TextHorizontalAlign::Center,
                TextAlign::Right => TextHorizontalAlign::Right,
            },
            valign: match resolved.valign {
                TextValign::Top => TextVerticalAlign::Top,
                TextValign::Middle => TextVerticalAlign::Middle,
                TextValign::Bottom => TextVerticalAlign::Bottom,
            },
            direction: VectorTextDirection::from(resolved.direction),
            ..ParagraphStyle::default()
        },
        auto_resize: if resolved.wrap_width.is_some() {
            TextAutoResize::Height
        } else {
            TextAutoResize::WidthAndHeight
        },
    };

    let text_id = scene.alloc_id();
    let mut text_node = VectorNode::new(text_id, clip.name.clone(), NodeKind::Text { data: text_data });
    text_node.blend = VectorBlendMode::Normal;
    text_node.transform = NodeTransform::new(
        0.0,
        0.0,
        f64::from(resolved.wrap_width.unwrap_or(0.0)),
        0.0,
    );
    text_node
        .fills
        .push(Paint::solid(Color::from_rgba_array(resolved.color)));

    if resolved.outline_enabled {
        text_node
            .strokes
            .push(Paint::solid(Color::from_rgba_array(resolved.outline_color)));
        text_node.stroke = build_stroke_props(
            f64::from(resolved.outline_width),
            StrokeAlign::Outside,
            StrokeJoin::Round,
        );
    }

    if resolved.shadow_enabled {
        text_node.effects.push(Effect::new(
            "legacy-text-shadow",
            EffectKind::DropShadow {
                color: Color::from_rgba_array(resolved.shadow_color),
                offset_x: round_px_4(f64::from(resolved.shadow_offset[0])),
                offset_y: round_px_4(f64::from(resolved.shadow_offset[1])),
                blur: f64::from(resolved.shadow_blur),
                spread: f64::from(resolved.shadow_width),
                show_behind_transparent: false,
            },
        ));
    }

    text_node
        .metadata
        .insert("legacyClipType".to_string(), "text".to_string());
    text_node
        .metadata
        .insert("legacyClipId".to_string(), clip.id.clone());

    if resolved.box_enabled {
        let frame_id = scene.alloc_id();
        let mut frame = VectorNode::new(
            frame_id,
            format!("{} Box", clip.name),
            NodeKind::Frame {
                corners: Corners::uniform(
                    f64::from(resolved.box_roundness),
                    CornerStyle::Round,
                    0.0,
                ),
            },
        );
        frame.blend = VectorBlendMode::Normal;
        frame
            .fills
            .push(Paint::solid(Color::from_rgba_array(resolved.box_color)));
        frame.auto_layout = Some(AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            main_align: MainAlign::Center,
            cross_align: CrossAlign::Center,
            padding: LayoutPadding::uniform(f64::from(resolved.box_margin)),
            ..AutoLayout::default()
        });
        frame
            .metadata
            .insert("legacyClipType".to_string(), "text_box".to_string());
        frame
            .metadata
            .insert("legacyClipId".to_string(), clip.id.clone());
        let root_id = scene.insert_root(frame);
        let _ = scene.insert_child(root_id, text_node, None);
        Some(root_id)
    } else {
        Some(scene.insert_root(text_node))
    }
}

fn palette_paint(palette: &[PaintPaletteEntry], slot: usize) -> Paint {
    let entry = palette.get(slot);
    let color = entry
        .map(|e| Color::from_rgba_array(e.color))
        .unwrap_or(Color::BLACK);
    if let Some(tex) = entry.and_then(|e| e.texture.as_ref()) {
        if !tex.asset_path.trim().is_empty() {
            return Paint {
                visible: true,
                opacity: color.a,
                blend: VectorBlendMode::Normal,
                kind: PaintKind::Image(ImagePaint {
                    asset_path: tex.asset_path.clone(),
                    scale_mode: ImageScaleMode::Tile,
                    tile_scale: f64::from(tex.repeat_scale),
                    rotation_deg: f64::from(tex.rotation_degrees),
                    crop_rect: None,
                    filters: ImageFilters::default(),
                }),
                palette_slot: Some(slot),
            };
        }
    }
    Paint::solid_with_slot(color, slot)
}

fn populate_paint_cel(
    scene: &mut SceneStore,
    parent_id: VectorNodeId,
    label: String,
    drawing: &PaintDrawing,
    paint: &PaintStripData,
) -> VectorNodeId {
    let group_id = scene.alloc_id();
    let mut group = VectorNode::new(group_id, label, NodeKind::Group);
    group.metadata.insert("legacyCel".to_string(), "true".to_string());
    let group_id = scene.insert_child(parent_id, group, None).expect("parent exists");

    // Fills render beneath strokes.
    for fill in &drawing.fills {
        let loops: Vec<Vec<[f64; 2]>> = fill
            .loops
            .iter()
            .map(|lp| lp.iter().map(|p| [f64::from(p[0]), f64::from(p[1])]).collect())
            .collect();
        let swatch = palette_paint(&paint.palette, fill.color_index);
        let network = VectorNetwork::from_polygon_loops(&loops, WindingRule::EvenOdd, vec![swatch.clone()]);
        let fid = scene.alloc_id();
        let mut node = VectorNode::new(fid, fill.id.clone(), NodeKind::Vector { network });
        node.fills.push(swatch);
        node.metadata
            .insert("legacyPaintKind".to_string(), "fill".to_string());
        node.metadata
            .insert("legacyFillId".to_string(), fill.id.clone());
        node.metadata
            .insert("paletteSlot".to_string(), fill.color_index.to_string());
        let _ = scene.insert_child(group_id, node, None);
    }

    // Centerline freehand strokes preserve per-vertex pressure & FreehandStrokeOptions.
    let opts = &paint.stroke_options;
    for stroke in &drawing.strokes {
        let pts: Vec<(f64, f64, Option<f32>)> = stroke
            .points
            .iter()
            .map(|p| (f64::from(p.x), f64::from(p.y), p.pressure))
            .collect();
        let network = VectorNetwork::from_polyline(&pts, false);
        let sid = scene.alloc_id();
        let mut node = VectorNode::new(sid, stroke.id.clone(), NodeKind::Vector { network });
        node.strokes
            .push(palette_paint(&paint.palette, stroke.color_index));
        let taper_mode = match opts.taper_mode {
            crate::paint::PaintTaperMode::None => FreehandTaperMode::None,
            crate::paint::PaintTaperMode::Full => FreehandTaperMode::Full,
            crate::paint::PaintTaperMode::Distance => FreehandTaperMode::Distance,
        };
        node.stroke = StrokeProps {
            weight: f64::from(opts.width),
            align: StrokeAlign::Center,
            start_cap: StrokeCap::Round,
            end_cap: StrokeCap::Round,
            join: StrokeJoin::Round,
            freehand: Some(FreehandStrokeOptions {
                width_scale: f64::from(stroke.width_scale),
                thinning: f64::from(opts.thinning),
                smoothing: f64::from(opts.smoothing),
                streamline: f64::from(opts.streamline),
                simplification_tolerance: f64::from(opts.simplification_tolerance),
                max_subdivision_spacing: f64::from(opts.max_subdivision_spacing),
                start_cap: opts.start_cap,
                end_cap: opts.end_cap,
                taper_mode,
                taper_distance: f64::from(opts.taper_distance),
            }),
            ..StrokeProps::default()
        };
        if let Some(cid) = &stroke.correspondence_id {
            node.metadata
                .insert("correspondenceId".to_string(), cid.clone());
        }
        node.metadata
            .insert("legacyPaintKind".to_string(), "stroke".to_string());
        node.metadata
            .insert("legacyStrokeId".to_string(), stroke.id.clone());
        node.metadata
            .insert("paletteSlot".to_string(), stroke.color_index.to_string());
        let _ = scene.insert_child(group_id, node, None);
    }

    group_id
}

/// Convert a legacy `PaintStripData` clip losslessly into a root `Frame`, per-cel
/// `Group` subtrees, and a `VectorCelTrack`.
pub fn migrate_paint_clip(
    clip: &Clip,
    scene: &mut SceneStore,
    canvas_width: u32,
    canvas_height: u32,
) -> Option<(VectorNodeId, VectorCelTrack)> {
    let paint = clip.paint.as_ref()?;
    let root_id = scene.alloc_id();
    let mut root = VectorNode::new(
        root_id,
        clip.name.clone(),
        NodeKind::Frame {
            corners: Corners::default(),
        },
    );
    root.blend = VectorBlendMode::Normal;
    root.transform = NodeTransform::new(
        f64::from(paint.stroke_transform.x),
        f64::from(paint.stroke_transform.y),
        f64::from(canvas_width),
        f64::from(canvas_height),
    );
    root.transform.rotation_deg = f64::from(paint.stroke_transform.rotation_degrees);
    root.metadata
        .insert("legacyClipType".to_string(), "paint".to_string());
    root.metadata
        .insert("legacyClipId".to_string(), clip.id.clone());
    let root_id = scene.insert_root(root);

    let base_cel_id = populate_paint_cel(scene, root_id, "Base Cel".to_string(), &paint.drawing, paint);

    let mut cels = Vec::with_capacity(paint.drawing_keyframes.len());
    for (idx, kf) in paint.drawing_keyframes.iter().enumerate() {
        let cel_id = populate_paint_cel(scene, root_id, format!("Cel {}", idx + 1), &kf.drawing, paint);
        cels.push(VectorCelEntry {
            id: kf.id.clone(),
            time: kf.time,
            root_node_id: cel_id,
            interpolation: VectorCelInterpolation::from(kf.interpolation),
        });
    }

    let palette = paint
        .palette
        .iter()
        .map(|entry| VectorPaletteSwatch {
            color: Color::from_rgba_array(entry.color),
            texture: entry.texture.clone(),
        })
        .collect();

    let mut track = VectorCelTrack {
        base_cel_id,
        cels,
        palette,
        stroke_options: paint.stroke_options.clone(),
        fill_options: paint.fill_options.clone(),
        stroke_transform: paint.stroke_transform,
        revision: paint.revision,
    };
    track.sanitize();
    Some((root_id, track))
}

/// Non-destructively migrate any legacy v2 `shape`/`text`/`paint` clips whose
/// `clip.vector` is `None`. Keeps legacy fields intact (dual-safe Phases 1–8 bridge).
pub fn migrate_manifest_v2_to_v3(manifest: &mut ProjectManifest) {
    let default_font = manifest.default_font_family.clone();
    let canvas_w = manifest.width;
    let canvas_h = manifest.height;

    for clip in &mut manifest.clips {
        if clip.vector.is_some() {
            continue;
        }
        if clip.shape.is_some() {
            clip.vector = migrate_shape_clip(clip, &mut manifest.scene);
        } else if clip.text.is_some() {
            clip.vector = migrate_text_clip(clip, &mut manifest.scene, default_font.as_deref());
        } else if clip.paint.is_some() {
            if let Some((root_id, cels)) =
                migrate_paint_clip(clip, &mut manifest.scene, canvas_w, canvas_h)
            {
                clip.vector = Some(root_id);
                clip.vector_cels = Some(cels);
            }
        }
    }
}

/// Prepare a manifest for strict v3 persistence: migrate all legacy clips,
/// bump `version` to `"3.0.0"`, and strip legacy `shape`/`text`/`paint` fields
/// from every migrated clip. (Activated at Phase 9 cutover.)
pub fn prepare_v3_save(manifest: &mut ProjectManifest) {
    migrate_manifest_v2_to_v3(manifest);
    manifest.scene.sanitize();
    let has_vector = manifest.clips.iter().any(|c| c.vector.is_some()) || !manifest.scene.is_empty();
    if has_vector {
        manifest.version = MANIFEST_V3_VERSION.to_string();
    }
    for clip in &mut manifest.clips {
        if clip.vector.is_some() {
            clip.shape = None;
            clip.text = None;
            clip.paint = None;
        }
    }
}

/// Non-destructive keyframe-evaluated view over a clip's vector subtree at `local_t`.
#[derive(Debug, Clone)]
pub struct EvaluatedVectorClip {
    pub root_id: VectorNodeId,
    pub overrides: BTreeMap<VectorNodeId, VectorNode>,
    pub active_cel_id: Option<VectorNodeId>,
    pub prev_onion_cel_id: Option<VectorNodeId>,
    pub next_onion_cel_id: Option<VectorNodeId>,
    pub content_hash: u64,
}

impl EvaluatedVectorClip {
    /// Return the evaluated node (override if keyframed, otherwise immutable scene node).
    pub fn node<'a>(&'a self, scene: &'a SceneStore, id: VectorNodeId) -> Option<&'a VectorNode> {
        self.overrides.get(&id).or_else(|| scene.get(id))
    }
}

/// Evaluate both legacy clip keyframes (`shape.*`, `text.*`, `paint.*`) and
/// structured node keyframes (`node.<id>.*`) non-destructively at `local_t`.
pub fn evaluate_vector_clip_at(
    clip: &Clip,
    scene: &SceneStore,
    local_t: f64,
) -> Option<EvaluatedVectorClip> {
    let root_id = clip.vector?;
    let _root = scene.get(root_id)?;
    let t = if local_t.is_finite() {
        local_t.max(0.0)
    } else {
        0.0
    };

    let mut overrides: BTreeMap<VectorNodeId, VectorNode> = BTreeMap::new();
    let mut active_cel_id = None;
    let mut prev_onion_cel_id = None;
    let mut next_onion_cel_id = None;

    // 1. Legacy shape.* bridge.
    if let Some(root) = scene.get(root_id) {
        if root.metadata.get("legacyClipType").map(String::as_str) == Some("shape") {
            let mut changed = false;
            let mut node = root.clone();

            if let Some(kind_str) = evaluate_clip_step_at(clip, "shape.kind", t) {
                if let Some(sk) = ShapeKind::from_wire(kind_str) {
                    let temp = ShapeStripData {
                        kind: sk,
                        ..ShapeStripData::default()
                    };
                    node.kind = shape_kind_to_node_kind(&temp);
                    changed = true;
                }
            }
            if let Some(w) = evaluate_clip_property_at(clip, "shape.width", t) {
                node.transform.width = w.max(1.0);
                changed = true;
            }
            if let Some(h) = evaluate_clip_property_at(clip, "shape.height", t) {
                node.transform.height = h.max(1.0);
                changed = true;
            }
            if let Some(r) = evaluate_clip_property_at(clip, "shape.cornerRadius", t) {
                let rad = r.max(0.0);
                match &mut node.kind {
                    NodeKind::Rect { corners }
                    | NodeKind::Polygon { corners, .. }
                    | NodeKind::Star { corners, .. }
                    | NodeKind::ParametricShape { corners, .. } => {
                        corners.radii = CornerRadii::uniform(rad);
                        changed = true;
                    }
                    _ => {}
                }
            }
            if let Some(strat_str) = evaluate_clip_step_at(clip, "shape.roundingStrategy", t) {
                if let Some(strat) = RoundingStrategy::from_wire(strat_str) {
                    match &mut node.kind {
                        NodeKind::Rect { corners }
                        | NodeKind::Polygon { corners, .. }
                        | NodeKind::Star { corners, .. }
                        | NodeKind::ParametricShape { corners, .. } => {
                            *corners = rounding_strategy_to_corners(corners.radii.tl, strat);
                            changed = true;
                        }
                        _ => {}
                    }
                }
            }
            if let Some(col) = evaluate_clip_color_at(clip, "shape.fill", t) {
                let c = Color::from_rgba_array(col);
                if let Some(first) = node.fills.first_mut() {
                    first.kind = PaintKind::Solid { color: c };
                } else {
                    node.fills.push(Paint::solid(c));
                }
                changed = true;
            }
            if let Some(sw) = evaluate_clip_property_at(clip, "shape.strokeWidth", t) {
                node.stroke.weight = sw.max(0.0);
                changed = true;
            }
            if let Some(sc) = evaluate_clip_color_at(clip, "shape.strokeColor", t) {
                let c = Color::from_rgba_array(sc);
                if let Some(first) = node.strokes.first_mut() {
                    first.kind = PaintKind::Solid { color: c };
                } else {
                    node.strokes.push(Paint::solid(c));
                }
                changed = true;
            }
            if let Some(ir) = evaluate_clip_property_at(clip, "shape.ellipseInnerRadius", t) {
                if let NodeKind::Ellipse {
                    inner_radius_ratio, ..
                } = &mut node.kind
                {
                    *inner_radius_ratio = (ir / 100.0).clamp(0.0, 0.99);
                    changed = true;
                }
            }
            if let Some(comp) = evaluate_clip_property_at(clip, "shape.ellipseCompletion", t) {
                if let NodeKind::Ellipse { arc_sweep_deg, .. } = &mut node.kind {
                    *arc_sweep_deg = comp.clamp(0.0, 360.0);
                    changed = true;
                }
            }
            if let Some(pts) = evaluate_clip_property_at(clip, "shape.starPoints", t) {
                if let NodeKind::Star { points, .. } = &mut node.kind {
                    *points = pts.round().clamp(3.0, 128.0) as u32;
                    changed = true;
                }
            }
            if let Some(sir) = evaluate_clip_property_at(clip, "shape.starInnerRadius", t) {
                if let NodeKind::Star {
                    inner_radius_ratio, ..
                } = &mut node.kind
                {
                    *inner_radius_ratio = (sir / 100.0).clamp(0.01, 0.99);
                    changed = true;
                }
            }
            if let Some(blur) = evaluate_clip_property_at(clip, "shape.shadow.blur", t)
                .or_else(|| evaluate_clip_property_at(clip, "shape.shadowBlur", t))
            {
                if let Some(eff) = node.effects.first_mut() {
                    if let EffectKind::DropShadow { blur: b, .. } = &mut eff.kind {
                        *b = blur.max(0.0);
                        changed = true;
                    }
                }
            }
            if let Some(sc) = evaluate_clip_color_at(clip, "shape.shadow.color", t)
                .or_else(|| evaluate_clip_color_at(clip, "shape.shadowColor", t))
            {
                if let Some(eff) = node.effects.first_mut() {
                    if let EffectKind::DropShadow { color, .. } = &mut eff.kind {
                        *color = Color::from_rgba_array(sc);
                        changed = true;
                    }
                }
            }
            if changed {
                node.sanitize();
                overrides.insert(root_id, node);
            }
        }
    }

    // 2. Legacy text.* bridge (handles both bare Text and boxed Frame -> child Text).
    let text_target_id = scene.get(root_id).and_then(|root| match &root.kind {
        NodeKind::Text { .. } => Some(root_id),
        NodeKind::Frame { .. }
            if root.metadata.get("legacyClipType").map(String::as_str) == Some("text_box") =>
        {
            root.children.first().copied()
        }
        _ => None,
    });
    if let Some(tid) = text_target_id {
        if let Some(base_text) = scene.get(tid) {
            let mut node = base_text.clone();
            let mut changed = false;
            if let NodeKind::Text { data } = &mut node.kind {
                if let Some(content) = evaluate_clip_step_at(clip, "text.content", t) {
                    data.characters = content.to_string();
                    changed = true;
                }
                if let Some(size) = evaluate_clip_property_at(clip, "text.fontSize", t)
                    .or_else(|| evaluate_clip_property_at(clip, "text.size", t))
                {
                    data.base_style.font_size = size.clamp(1.0, 512.0);
                    changed = true;
                }
                if let Some(w) = evaluate_clip_property_at(clip, "text.fontWeight", t) {
                    data.base_style.font_weight = w.round().clamp(100.0, 900.0) as u16;
                    changed = true;
                }
                if let Some(fs) = evaluate_clip_step_at(clip, "text.fontStyle", t) {
                    if let Some(style) = TextFontStyle::from_wire(fs) {
                        data.base_style.font_style = style;
                        changed = true;
                    }
                }
                if let Some(dir) = evaluate_clip_step_at(clip, "text.direction", t) {
                    if let Some(d) = TextDirection::from_wire(dir) {
                        data.paragraph.direction = VectorTextDirection::from(d);
                        changed = true;
                    }
                }
                if let Some(tr) = evaluate_clip_property_at(clip, "text.tracking", t) {
                    data.base_style.tracking = tr;
                    changed = true;
                }
                if let Some(lh) = evaluate_clip_property_at(clip, "text.lineHeight", t) {
                    data.base_style.line_height = lh;
                    changed = true;
                }
                if let Some(col) = evaluate_clip_color_at(clip, "text.color", t) {
                    let c = Color::from_rgba_array(col);
                    if let Some(first) = data.base_style.fills.first_mut() {
                        first.kind = PaintKind::Solid { color: c };
                    } else {
                        data.base_style.fills.push(Paint::solid(c));
                    }
                    if let Some(nf) = node.fills.first_mut() {
                        nf.kind = PaintKind::Solid { color: c };
                    } else {
                        node.fills.push(Paint::solid(c));
                    }
                    changed = true;
                }
            }
            if let Some(ow) = evaluate_clip_property_at(clip, "text.outlineWidth", t) {
                node.stroke.weight = ow.max(0.0);
                changed = true;
            }
            if let Some(oc) = evaluate_clip_color_at(clip, "text.outlineColor", t) {
                let c = Color::from_rgba_array(oc);
                if let Some(first) = node.strokes.first_mut() {
                    first.kind = PaintKind::Solid { color: c };
                } else {
                    node.strokes.push(Paint::solid(c));
                }
                changed = true;
            }
            if let Some(blur) = evaluate_clip_property_at(clip, "text.shadowBlur", t) {
                if let Some(eff) = node.effects.first_mut() {
                    if let EffectKind::DropShadow { blur: b, .. } = &mut eff.kind {
                        *b = blur.max(0.0);
                        changed = true;
                    }
                }
            }
            if let Some(sc) = evaluate_clip_color_at(clip, "text.shadowColor", t) {
                if let Some(eff) = node.effects.first_mut() {
                    if let EffectKind::DropShadow { color, .. } = &mut eff.kind {
                        *color = Color::from_rgba_array(sc);
                        changed = true;
                    }
                }
            }
            if changed {
                node.sanitize();
                overrides.insert(tid, node);
            }
        }
        // Box fill / padding / roundness on parent frame if present.
        if tid != root_id {
            if let Some(frame_base) = scene.get(root_id) {
                let mut frame = frame_base.clone();
                let mut changed = false;
                if let Some(bc) = evaluate_clip_color_at(clip, "text.boxColor", t) {
                    let c = Color::from_rgba_array(bc);
                    if let Some(first) = frame.fills.first_mut() {
                        first.kind = PaintKind::Solid { color: c };
                    }
                    changed = true;
                }
                if let Some(bm) = evaluate_clip_property_at(clip, "text.boxMargin", t) {
                    if let Some(al) = &mut frame.auto_layout {
                        al.padding = LayoutPadding::uniform(bm.max(0.0));
                        changed = true;
                    }
                }
                if let Some(br) = evaluate_clip_property_at(clip, "text.boxRoundness", t) {
                    if let NodeKind::Frame { corners } = &mut frame.kind {
                        corners.radii = CornerRadii::uniform(br.max(0.0));
                        changed = true;
                    }
                }
                if changed {
                    frame.sanitize();
                    overrides.insert(root_id, frame);
                }
            }
        }
    }

    // 3. Legacy paint.* bridge + cel selection.
    if let Some(cel_track) = &clip.vector_cels {
        let resolved_cel = cel_track.resolve_at(t);
        active_cel_id = Some(resolved_cel.active_cel_id);
        prev_onion_cel_id = resolved_cel.prev_onion_cel_id;
        next_onion_cel_id = resolved_cel.next_onion_cel_id;

        if let Some(root) = scene.get(root_id) {
            let mut changed = false;
            let mut xf = root.transform;
            if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.x", t) {
                xf.x = v;
                changed = true;
            }
            if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.y", t) {
                xf.y = v;
                changed = true;
            }
            if let Some(v) = evaluate_clip_property_at(clip, "paint.transform.rotation", t) {
                xf.rotation_deg = v;
                changed = true;
            }
            if changed {
                if let Some(n) = get_mut_override(&mut overrides, scene, root_id) {
                    n.transform = xf;
                    n.sanitize();
                }
            }
        }

        // Propagate paint.stroke.* and paint.palette.<i>.color onto active cel children.
        let stroke_width = evaluate_clip_property_at(clip, "paint.stroke.width", t);
        let thinning = evaluate_clip_property_at(clip, "paint.stroke.thinning", t);
        let smoothing = evaluate_clip_property_at(clip, "paint.stroke.smoothing", t);
        let streamline = evaluate_clip_property_at(clip, "paint.stroke.streamline", t);
        let taper_dist = evaluate_clip_property_at(clip, "paint.stroke.taperDistance", t);

        if let Some(cel_group) = scene.get(resolved_cel.active_cel_id) {
            for &child_id in &cel_group.children {
                let Some(child) = scene.get(child_id) else {
                    continue;
                };
                let mut mutated = false;
                let mut next = child.clone();
                if let Some(slot) = child
                    .metadata
                    .get("paletteSlot")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    let key = format!("paint.palette.{slot}.color");
                    if let Some(c) = evaluate_clip_color_at(clip, &key, t) {
                        let color = Color::from_rgba_array(c);
                        for p in next.fills.iter_mut().chain(next.strokes.iter_mut()) {
                            if p.palette_slot == Some(slot) {
                                match &mut p.kind {
                                    PaintKind::Solid { color: sc } => *sc = color,
                                    _ => p.opacity = color.a,
                                }
                                mutated = true;
                            }
                        }
                    }
                }
                if let Some(fh) = &mut next.stroke.freehand {
                    if let Some(w) = stroke_width {
                        next.stroke.weight = w.max(0.5);
                        mutated = true;
                    }
                    if let Some(v) = thinning {
                        fh.thinning = v;
                        mutated = true;
                    }
                    if let Some(v) = smoothing {
                        fh.smoothing = v;
                        mutated = true;
                    }
                    if let Some(v) = streamline {
                        fh.streamline = v;
                        mutated = true;
                    }
                    if let Some(v) = taper_dist {
                        fh.taper_distance = v;
                        mutated = true;
                    }
                }
                if mutated {
                    next.sanitize();
                    overrides.insert(child_id, next);
                }
            }
        }
    }

    // 4. Structured `node.<id>.*` keyframe paths (higher precedence than legacy bridges).
    if let Some(kfs) = &clip.keyframes {
        for path in kfs.keys() {
            if let Some((node_id, prop)) = parse_node_kf_path(path) {
                let Some(val) = evaluate_clip_property_at(clip, path, t) else {
                    continue;
                };
                if let Some(node) = get_mut_override(&mut overrides, scene, node_id) {
                    apply_node_numeric_kf(node, prop, val);
                }
            }
        }
    }
    if let Some(ckfs) = &clip.color_keyframes {
        for path in ckfs.keys() {
            if let Some((node_id, prop)) = parse_node_kf_path(path) {
                let Some(rgba) = evaluate_clip_color_at(clip, path, t) else {
                    continue;
                };
                if let Some(node) = get_mut_override(&mut overrides, scene, node_id) {
                    apply_node_color_kf(node, prop, Color::from_rgba_array(rgba));
                }
            }
        }
    }

    // Deterministic FNV-1a content hash covering overrides & active cel.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&mut hash, &root_id.0.to_le_bytes());
    mix(&mut hash, &active_cel_id.map(|i| i.0).unwrap_or(0).to_le_bytes());
    for (id, node) in &overrides {
        mix(&mut hash, &id.0.to_le_bytes());
        if let Ok(bytes) = serde_json::to_vec(node) {
            mix(&mut hash, &bytes);
        }
    }
    let _ = DEFAULT_TEXT_COLOR;

    Some(EvaluatedVectorClip {
        root_id,
        overrides,
        active_cel_id,
        prev_onion_cel_id,
        next_onion_cel_id,
        content_hash: hash,
    })
}

fn get_mut_override<'a>(
    overrides: &'a mut BTreeMap<VectorNodeId, VectorNode>,
    scene: &SceneStore,
    id: VectorNodeId,
) -> Option<&'a mut VectorNode> {
    if let std::collections::btree_map::Entry::Vacant(e) = overrides.entry(id) {
        let base = scene.get(id)?.clone();
        e.insert(base);
    }
    overrides.get_mut(&id)
}

fn parse_node_kf_path(path: &str) -> Option<(VectorNodeId, &str)> {
    let rest = path.strip_prefix("node.")?;
    let (id_str, prop) = rest.split_once('.')?;
    let id = id_str.parse::<u64>().ok()?;
    Some((VectorNodeId(id), prop))
}

fn apply_node_numeric_kf(node: &mut VectorNode, prop: &str, val: f64) {
    match prop {
        "transform.x" => node.transform.x = val,
        "transform.y" => node.transform.y = val,
        "transform.rotation" => node.transform.rotation_deg = val,
        "size.width" => node.transform.width = val.max(0.0),
        "size.height" => node.transform.height = val.max(0.0),
        "opacity" => node.opacity = (val as f32).clamp(0.0, 1.0),
        "visible" => node.visible = val >= 0.5,
        "stroke.weight" => node.stroke.weight = val.max(0.0),
        "corners.tl" | "corners.tr" | "corners.br" | "corners.bl" | "corners.radius"
        | "corners.smoothing" => {
            if let NodeKind::Rect { corners }
            | NodeKind::Frame { corners }
            | NodeKind::Polygon { corners, .. }
            | NodeKind::Star { corners, .. }
            | NodeKind::ParametricShape { corners, .. } = &mut node.kind
            {
                match prop {
                    "corners.tl" => corners.radii.tl = val.max(0.0),
                    "corners.tr" => corners.radii.tr = val.max(0.0),
                    "corners.br" => corners.radii.br = val.max(0.0),
                    "corners.bl" => corners.radii.bl = val.max(0.0),
                    "corners.radius" => corners.radii = CornerRadii::uniform(val.max(0.0)),
                    "corners.smoothing" => corners.smoothing = val.clamp(0.0, 1.0),
                    _ => {}
                }
            }
        }
        _ => {
            let parts: Vec<&str> = prop.split('.').collect();
            if parts.len() == 3 {
                let Ok(idx) = parts[1].parse::<usize>() else {
                    return;
                };
                match parts[0] {
                    "fills" if parts[2] == "opacity" => {
                        if let Some(p) = node.fills.get_mut(idx) {
                            p.opacity = (val as f32).clamp(0.0, 1.0);
                        }
                    }
                    "strokes" if parts[2] == "opacity" => {
                        if let Some(p) = node.strokes.get_mut(idx) {
                            p.opacity = (val as f32).clamp(0.0, 1.0);
                        }
                    }
                    "effects" => {
                        if let Some(eff) = node.effects.get_mut(idx) {
                            match (&mut eff.kind, parts[2]) {
                                (EffectKind::DropShadow { blur, .. }, "blur")
                                | (EffectKind::InnerShadow { blur, .. }, "blur") => *blur = val,
                                (EffectKind::DropShadow { offset_x, .. }, "offsetX")
                                | (EffectKind::InnerShadow { offset_x, .. }, "offsetX") => {
                                    *offset_x = val
                                }
                                (EffectKind::DropShadow { offset_y, .. }, "offsetY")
                                | (EffectKind::InnerShadow { offset_y, .. }, "offsetY") => {
                                    *offset_y = val
                                }
                                (EffectKind::DropShadow { spread, .. }, "spread")
                                | (EffectKind::InnerShadow { spread, .. }, "spread") => {
                                    *spread = val
                                }
                                (EffectKind::LayerBlur { radius, .. }, "radius")
                                | (EffectKind::BackgroundBlur { radius, .. }, "radius") => {
                                    *radius = val
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    node.sanitize();
}

fn apply_node_color_kf(node: &mut VectorNode, prop: &str, color: Color) {
    let parts: Vec<&str> = prop.split('.').collect();
    if parts.len() != 3 || parts[2] != "color" {
        return;
    }
    let Ok(idx) = parts[1].parse::<usize>() else {
        return;
    };
    match parts[0] {
        "fills" => {
            if let Some(p) = node.fills.get_mut(idx) {
                p.kind = PaintKind::Solid { color };
            }
        }
        "strokes" => {
            if let Some(p) = node.strokes.get_mut(idx) {
                p.kind = PaintKind::Solid { color };
            }
        }
        "effects" => {
            if let Some(eff) = node.effects.get_mut(idx) {
                match &mut eff.kind {
                    EffectKind::DropShadow { color: c, .. }
                    | EffectKind::InnerShadow { color: c, .. } => *c = color,
                    _ => {}
                }
            }
        }
        _ => {}
    }
    node.sanitize();
}
