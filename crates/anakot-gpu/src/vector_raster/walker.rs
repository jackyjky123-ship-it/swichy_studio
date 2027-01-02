//! Ordered `tiny-skia` scene walker for `anakot-gpu::vector_raster`.
//!
//! Integrates Phases 3-6:
//! - Primitive path builders (parity-matched to legacy `shape_raster.rs`) plus
//!   `BooleanOp` nodes via `anakot_vector::pathops::boolean_op_many` and aligned /
//!   per-side / arrowhead / variable-width / wobble strokes via `paint::apply_stroke_stack`.
//! - Full multi-fill / multi-stroke paint stacks (`Solid`, 4 gradients, `Image` +
//!   7 filters, `Pattern` + source-node tiling) and safe 17-mode blending via `paint.rs`.
//! - Legacy simple text parity via `TextRasterCache`, plus rich-span / vector-filled /
//!   stroked / decorated / effected `Text` nodes via `anakot-text` + `skrifa` outlines
//!   and color-emoji PNG strike fallback.
//! - Ordered 8-effect stack execution and within-scene / stage underlay compositing
//!   for `BackgroundBlur` and `Glass` via `effects.rs`.

use crate::vector_raster::freehand_helpers::{
    generate_stroke_outline, PaintOnionSkinFlags, ONION_NEXT_TINT, ONION_PREV_TINT,
};
use crate::vector_raster::effects::{self, EffectContext};
use crate::vector_raster::paint::{self, PaintContext};
use crate::vector_raster::{
    premul_u8, NodeCacheKey, VectorRasterCache, VectorStagePlacement,
};
use anakot_core::paint::{PaintPoint, PaintStrokeOptions, PaintTaperMode, PaintTransform};
use anakot_core::{
    BoolOpKind, Clip, EvaluatedVectorClip, MaskType, NodeKind, ParametricShapeKind, ResolvedText,
    SceneStore, TextAlign, TextCase, TextDecoration, TextDirection, TextHorizontalAlign,
    TextListStyle, TextValign, TextVerticalAlign, TextWrapStyle, VectorNode, VectorNodeId,
    VectorTextDirection,
};
use anakot_vector::pathops::{boolean_op_many, BoolOp};
use anakot_vector::{
    Affine, BezPath, CornerStyle, Corners, EffectKind, FreehandTaperMode, Paint as VecPaint,
    PaintKind, VectorBlendMode, VectorNetwork, WindingRule,
};
use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::path::Path as FsPath;
use std::sync::Arc;
use tiny_skia::{
    BlendMode as SkiaBlend, Color as SkiaColor, FillRule, FilterQuality, Mask, Paint, Path,
    PathBuilder, PathSegment, Pixmap, PixmapPaint, Point, PremultipliedColorU8, Transform,
};

const MAX_PATTERN_DEPTH: usize = 4;

/// Render the clip's evaluated vector subtree into a tile-sized premultiplied `Pixmap`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_clip_into_tile(
    cache: &mut VectorRasterCache,
    clip: &Clip,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    tile: &mut Pixmap,
    stage_width: u32,
    stage_height: u32,
    tile_stage_x: f64,
    tile_stage_y: f64,
    placement: VectorStagePlacement,
    render_scale: f64,
    scale_bucket: u16,
    layout_generation: u64,
    onion: PaintOnionSkinFlags,
    project_root: Option<&FsPath>,
    stage_underlay: Option<&Pixmap>,
) {
    let Some(root) = evaluated.node(scene, evaluated.root_id).cloned() else {
        return;
    };
    let rs = if render_scale.is_finite() {
        render_scale.clamp(0.125, 4.0) as f32
    } else {
        1.0
    };

    // Cel-animated Paint clip path (lossless parity with paint_raster.rs).
    if let (Some(cel_track), Some(active_cel_id)) = (&clip.vector_cels, evaluated.active_cel_id) {
        let mut st = cel_track.stroke_transform;
        if let Some(root_ov) = evaluated.overrides.get(&root.id) {
            // Reflect node.<root>.transform.* keyframes if present.
            if (root_ov.transform.x - scene.get(root.id).map(|n| n.transform.x).unwrap_or(0.0)).abs() > 1e-6 {
                st.x = root_ov.transform.x as f32;
            }
            if (root_ov.transform.y - scene.get(root.id).map(|n| n.transform.y).unwrap_or(0.0)).abs() > 1e-6 {
                st.y = root_ov.transform.y as f32;
            }
            if (root_ov.transform.rotation_deg - scene.get(root.id).map(|n| n.transform.rotation_deg).unwrap_or(0.0)).abs() > 1e-6 {
                st.rotation_degrees = root_ov.transform.rotation_deg as f32;
            }
        }
        let cw = root.transform.width.max(1.0) as f32;
        let ch = root.transform.height.max(1.0) as f32;
        let base_ts = paint_transform_to_skia(&st, cw, ch)
            .post_translate(-(tile_stage_x as f32), -(tile_stage_y as f32))
            .post_scale(rs, rs);

        let stroke_opts = effective_paint_stroke_opts(cel_track, scene, evaluated, active_cel_id);

        if onion.show_prev {
            if let Some(prev_id) = evaluated.prev_onion_cel_id {
                draw_cel_tinted(cache, scene, evaluated, prev_id, &stroke_opts, base_ts, tile, ONION_PREV_TINT);
            }
        }
        if onion.show_next {
            if let Some(next_id) = evaluated.next_onion_cel_id {
                draw_cel_tinted(cache, scene, evaluated, next_id, &stroke_opts, base_ts, tile, ONION_NEXT_TINT);
            }
        }
        draw_cel_styled(cache, scene, evaluated, active_cel_id, base_ts, tile, project_root);
        return;
    }

    let sw = stage_width.max(1) as f64;
    let sh = stage_height.max(1) as f64;
    let (origin_x, origin_y) = match placement {
        VectorStagePlacement::StageCentered => (
            (sw - root.transform.width) * 0.5 - root.transform.x,
            (sh - root.transform.height) * 0.5 - root.transform.y,
        ),
        VectorStagePlacement::TopLeft | VectorStagePlacement::TextAligned { .. } => (0.0, 0.0),
    };

    let root_to_tile = Transform::from_translate(
        (origin_x - tile_stage_x) as f32,
        (origin_y - tile_stage_y) as f32,
    )
    .post_scale(rs, rs);

    render_node(
        cache,
        scene,
        evaluated,
        evaluated.root_id,
        root_to_tile,
        None,
        tile,
        stage_underlay,
        scale_bucket,
        layout_generation,
        project_root,
        0,
    );
}

fn effective_paint_stroke_opts(
    cel_track: &anakot_core::VectorCelTrack,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    active_cel_id: VectorNodeId,
) -> PaintStrokeOptions {
    let mut opts = cel_track.stroke_options.clone();
    if let Some(group) = evaluated.node(scene, active_cel_id) {
        for &cid in &group.children {
            if let Some(child) = evaluated.node(scene, cid) {
                if let Some(fh) = &child.stroke.freehand {
                    opts.width = child.stroke.weight as f32;
                    opts.thinning = fh.thinning as f32;
                    opts.smoothing = fh.smoothing as f32;
                    opts.streamline = fh.streamline as f32;
                    opts.simplification_tolerance = fh.simplification_tolerance as f32;
                    opts.max_subdivision_spacing = fh.max_subdivision_spacing as f32;
                    opts.start_cap = fh.start_cap;
                    opts.end_cap = fh.end_cap;
                    opts.taper_mode = match fh.taper_mode {
                        FreehandTaperMode::None => PaintTaperMode::None,
                        FreehandTaperMode::Full => PaintTaperMode::Full,
                        FreehandTaperMode::Distance => PaintTaperMode::Distance,
                    };
                    opts.taper_distance = fh.taper_distance as f32;
                    opts.sanitize();
                    break;
                }
            }
        }
    }
    opts
}

fn paint_transform_to_skia(tr: &PaintTransform, width: f32, height: f32) -> Transform {
    let cx = width * 0.5;
    let cy = height * 0.5;
    Transform::from_translate(-cx, -cy)
        .post_scale(tr.scale_x, tr.scale_y)
        .post_rotate(tr.rotation_degrees)
        .post_translate(cx + tr.x, cy + tr.y)
}

#[allow(clippy::too_many_arguments)]
fn draw_cel_tinted(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    cel_id: VectorNodeId,
    stroke_opts: &PaintStrokeOptions,
    ts: Transform,
    tile: &mut Pixmap,
    tint: [f32; 4],
) {
    let _ = cache;
    let Some(group) = evaluated.node(scene, cel_id) else {
        return;
    };
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };
    paint.set_color(rgba_to_skia(tint));
    let children = group.children.clone();
    for cid in children {
        let Some(node) = evaluated.node(scene, cid) else {
            continue;
        };
        if !node.visible {
            continue;
        }
        let NodeKind::Vector { network } = &node.kind else {
            continue;
        };
        if let Some(fh) = &node.stroke.freehand {
            let pts: Vec<PaintPoint> = network
                .vertices
                .iter()
                .map(|v| PaintPoint::new(v.x as f32, v.y as f32, v.pressure))
                .collect();
            let outline = generate_stroke_outline(&pts, stroke_opts, fh.width_scale as f32);
            if let Some(path) = build_polygon_path_f32(&outline) {
                tile.fill_path(&path, &paint, FillRule::Winding, ts, None);
            }
        } else {
            for region in &network.regions {
                if let Some(path) = build_region_path(network, region) {
                    let rule = map_winding(region.winding_rule);
                    tile.fill_path(&path, &paint, rule, ts, None);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cel_styled(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    cel_id: VectorNodeId,
    ts: Transform,
    tile: &mut Pixmap,
    project_root: Option<&FsPath>,
) {
    let Some(group) = evaluated.node(scene, cel_id) else {
        return;
    };
    let children = group.children.clone();
    for cid in children {
        let Some(node) = evaluated.node(scene, cid).cloned() else {
            continue;
        };
        if !node.visible {
            continue;
        }
        let NodeKind::Vector { network } = &node.kind else {
            continue;
        };
        if let Some(fh) = &node.stroke.freehand {
            let stroke_opts = freehand_to_paint_opts(node.stroke.weight, fh);
            let pts: Vec<PaintPoint> = network
                .vertices
                .iter()
                .map(|v| PaintPoint::new(v.x as f32, v.y as f32, v.pressure))
                .collect();
            let outline = generate_stroke_outline(&pts, &stroke_opts, fh.width_scale as f32);
            if let Some(path) = build_polygon_path_f32(&outline) {
                let images = preload_images(cache, &node.strokes, project_root);
                let mut load_img = |p: &str, _root: Option<&FsPath>| images.get(p).cloned();
                let mut pctx = PaintContext::with_image_loader(project_root, &mut load_img);
                for sp in &node.strokes {
                    if !sp.visible {
                        continue;
                    }
                    paint::apply_fill_paint(
                        tile,
                        sp,
                        &path,
                        FillRule::Winding,
                        (sp.opacity * node.opacity).clamp(0.0, 1.0),
                        sp.blend,
                        ts,
                        None,
                        &mut pctx,
                    );
                }
            }
        } else {
            for region in &network.regions {
                let Some(path) = build_region_path(network, region) else {
                    continue;
                };
                let rule = map_winding(region.winding_rule);
                let paints = if !node.fills.is_empty() {
                    &node.fills
                } else {
                    &region.fills
                };
                let images = preload_images(cache, paints, project_root);
                let mut load_img = |p: &str, _root: Option<&FsPath>| images.get(p).cloned();
                let mut pctx = PaintContext::with_image_loader(project_root, &mut load_img);
                for fp in paints {
                    if !fp.visible {
                        continue;
                    }
                    paint::apply_fill_paint(
                        tile,
                        fp,
                        &path,
                        rule,
                        (fp.opacity * node.opacity).clamp(0.0, 1.0),
                        fp.blend,
                        ts,
                        None,
                        &mut pctx,
                    );
                }
            }
        }
    }
}

fn freehand_to_paint_opts(weight: f64, fh: &anakot_vector::FreehandStrokeOptions) -> PaintStrokeOptions {
    let mut opts = PaintStrokeOptions {
        width: weight as f32,
        thinning: fh.thinning as f32,
        smoothing: fh.smoothing as f32,
        streamline: fh.streamline as f32,
        simplification_tolerance: fh.simplification_tolerance as f32,
        max_subdivision_spacing: fh.max_subdivision_spacing as f32,
        start_cap: fh.start_cap,
        end_cap: fh.end_cap,
        taper_mode: match fh.taper_mode {
            FreehandTaperMode::None => PaintTaperMode::None,
            FreehandTaperMode::Full => PaintTaperMode::Full,
            FreehandTaperMode::Distance => PaintTaperMode::Distance,
        },
        taper_distance: fh.taper_distance as f32,
    };
    opts.sanitize();
    opts
}

/// True when a migrated text clip uses only features covered by legacy `TextRasterCache`
/// (preserving exact Phase 0 golden PNG parity). Rich spans, non-solid fills, decorations,
/// case transforms, lists, justification, balanced wrapping, truncation, and non-shadow
/// effects route through `anakot-text` + `skrifa` outlines + `paint` + `effects`.
pub(crate) fn is_simple_legacy_text_clip(
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
) -> bool {
    let Some(root) = evaluated.node(scene, evaluated.root_id) else {
        return false;
    };
    let (box_node, text_node) = match &root.kind {
        NodeKind::Text { .. } => (None, root),
        NodeKind::Frame { .. } if root.children.len() == 1 => {
            let Some(child) = evaluated.node(scene, root.children[0]) else {
                return false;
            };
            (Some(root), child)
        }
        _ => return false,
    };
    if let Some(bn) = box_node {
        if effects::has_visible_effects(&bn.effects)
            || bn.fills.iter().any(|p| p.visible && !matches!(p.kind, PaintKind::Solid { .. }))
            || bn.strokes.iter().any(|p| p.visible)
        {
            return false;
        }
    }
    is_simple_legacy_text_node(text_node)
}

fn is_simple_legacy_text_node(node: &VectorNode) -> bool {
    let NodeKind::Text { data } = &node.kind else {
        return false;
    };
    if !data.runs.is_empty()
        || data.paragraph.wrap_style != TextWrapStyle::Normal
        || data.paragraph.list_style != TextListStyle::None
        || data.paragraph.align == TextHorizontalAlign::Justified
        || data.paragraph.max_lines.is_some()
        || data.paragraph.ellipsis
        || data.base_style.decoration != TextDecoration::None
        || data.base_style.text_case != TextCase::Original
    {
        return false;
    }
    if node
        .fills
        .iter()
        .chain(data.base_style.fills.iter())
        .any(|p| p.visible && !matches!(p.kind, PaintKind::Solid { .. }))
    {
        return false;
    }
    if node
        .strokes
        .iter()
        .any(|p| p.visible && !matches!(p.kind, PaintKind::Solid { .. }))
    {
        return false;
    }
    if node
        .effects
        .iter()
        .any(|e| e.visible && !matches!(e.kind, EffectKind::DropShadow { .. }))
    {
        return false;
    }
    true
}

/// Build a [`ResolvedText`] from a migrated `text` or `text_box` root node.
pub(crate) fn build_resolved_text_from_node(
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
) -> Option<ResolvedText> {
    let root = evaluated.node(scene, evaluated.root_id)?;
    let (box_node, text_node) = match &root.kind {
        NodeKind::Text { .. } => (None, root),
        NodeKind::Frame { .. } => {
            let cid = root.children.first().copied()?;
            (Some(root), evaluated.node(scene, cid)?)
        }
        _ => return None,
    };
    build_resolved_text_pair(box_node, text_node)
}

fn build_resolved_text_pair(box_node: Option<&VectorNode>, text_node: &VectorNode) -> Option<ResolvedText> {
    let NodeKind::Text { data } = &text_node.kind else {
        return None;
    };
    if data.characters.is_empty() {
        return None;
    }

    let mut font_families = Vec::with_capacity(1 + data.base_style.fallback_families.len());
    font_families.push(data.base_style.font_family.clone());
    font_families.extend(data.base_style.fallback_families.iter().cloned());

    let color = text_node
        .fills
        .first()
        .or_else(|| data.base_style.fills.first())
        .and_then(|p| match p.kind {
            PaintKind::Solid { color } => Some(color.to_rgba_f32()),
            _ => None,
        })
        .unwrap_or([1.0, 1.0, 1.0, 1.0]);

    let (box_enabled, box_color, box_margin, box_roundness) = if let Some(bn) = box_node {
        let bc = bn
            .fills
            .first()
            .and_then(|p| match p.kind {
                PaintKind::Solid { color } => Some(color.to_rgba_f32()),
                _ => None,
            })
            .unwrap_or([0.094, 0.094, 0.145, 0.85]);
        let margin = bn
            .auto_layout
            .as_ref()
            .map(|al| al.padding.top as f32)
            .unwrap_or(0.0);
        let round = match &bn.kind {
            NodeKind::Frame { corners } => corners.radii.tl as f32,
            _ => 0.0,
        };
        (true, bc, margin, round)
    } else {
        (false, [0.094, 0.094, 0.145, 0.85], 0.0, 0.0)
    };

    let (outline_enabled, outline_color, outline_width) =
        if let Some(sp) = text_node.strokes.first().filter(|s| s.visible) {
            let oc = match sp.kind {
                PaintKind::Solid { color } => color.to_rgba_f32(),
                _ => [0.067, 0.067, 0.106, 1.0],
            };
            let ow = text_node.stroke.weight as f32;
            (ow > 0.01 && oc[3] > 0.001, oc, ow)
        } else {
            (false, [0.067, 0.067, 0.106, 1.0], 0.0)
        };

    let (shadow_enabled, shadow_color, shadow_offset, shadow_distance, shadow_direction_degrees, shadow_width, shadow_blur) =
        if let Some(eff) = text_node.effects.iter().find(|e| e.visible) {
            if let EffectKind::DropShadow {
                color,
                offset_x,
                offset_y,
                blur,
                spread,
                ..
            } = eff.kind
            {
                let (dist, deg) = anakot_core::shadow_offset_to_polar(offset_x as f32, offset_y as f32);
                (
                    true,
                    color.to_rgba_f32(),
                    [offset_x as f32, offset_y as f32],
                    dist,
                    deg,
                    spread as f32,
                    blur as f32,
                )
            } else {
                (false, [0.0, 0.0, 0.0, 0.72], [0.0, 0.0], 0.0, 45.0, 0.0, 0.0)
            }
        } else {
            (false, [0.0, 0.0, 0.0, 0.72], [0.0, 0.0], 0.0, 45.0, 0.0, 0.0)
        };

    let wrap_width = if text_node.transform.width >= 20.0 {
        Some(text_node.transform.width as f32)
    } else {
        None
    };

    let mut resolved = ResolvedText {
        content: data.characters.clone(),
        font_families,
        font_size: data.base_style.font_size as f32,
        font_weight: data.base_style.font_weight,
        font_style: data.base_style.font_style,
        tracking: data.base_style.tracking as f32,
        line_height: data.base_style.line_height as f32,
        align: match data.paragraph.align {
            TextHorizontalAlign::Left | TextHorizontalAlign::Justified => TextAlign::Left,
            TextHorizontalAlign::Center => TextAlign::Center,
            TextHorizontalAlign::Right => TextAlign::Right,
        },
        valign: match data.paragraph.valign {
            TextVerticalAlign::Top => TextValign::Top,
            TextVerticalAlign::Middle => TextValign::Middle,
            TextVerticalAlign::Bottom => TextValign::Bottom,
        },
        direction: match data.paragraph.direction {
            VectorTextDirection::Horizontal => TextDirection::Horizontal,
            VectorTextDirection::Vertical => TextDirection::Vertical,
        },
        wrap_width,
        color,
        box_enabled,
        box_color,
        box_margin,
        box_roundness,
        outline_enabled,
        outline_color,
        outline_width,
        shadow_enabled,
        shadow_color,
        shadow_offset,
        shadow_distance,
        shadow_direction_degrees,
        shadow_width,
        shadow_blur,
        content_hash: 0,
    };
    resolved.content_hash = resolved.compute_content_hash();
    Some(resolved)
}

#[allow(clippy::too_many_arguments)]
fn render_node(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node_id: VectorNodeId,
    parent_to_tile: Transform,
    active_mask: Option<&Mask>,
    target: &mut Pixmap,
    stage_underlay: Option<&Pixmap>,
    scale_bucket: u16,
    layout_generation: u64,
    project_root: Option<&FsPath>,
    pattern_depth: usize,
) {
    let Some(node) = evaluated.node(scene, node_id).cloned() else {
        return;
    };
    if !node.visible || node.opacity <= 1e-4 {
        return;
    }

    let local_ts = node_local_transform(&node);
    let node_to_tile = parent_to_tile.pre_concat(local_ts);
    let is_boolean = matches!(node.kind, NodeKind::BooleanOp { .. });
    let is_container = !is_boolean && (!node.children.is_empty() || node.kind.is_container());

    // Isolated scratch surface if container needs group opacity, non-PassThrough blend,
    // or group-level LayerBlur across its children.
    let container_has_layer_blur = is_container
        && !node.children.is_empty()
        && node
            .effects
            .iter()
            .any(|e| e.visible && matches!(e.kind, EffectKind::LayerBlur { .. }));
    let needs_group_isolation = is_container
        && !node.children.is_empty()
        && (node.opacity < 0.9999
            || node.blend != VectorBlendMode::PassThrough
            || container_has_layer_blur);

    if needs_group_isolation {
        let Some(mut group_pm) = Pixmap::new(target.width(), target.height()) else {
            return;
        };
        let child_underlay = if container_has_layer_blur {
            build_combined_underlay(target, stage_underlay)
        } else {
            None
        };
        render_node_contents(
            cache,
            scene,
            evaluated,
            &node,
            node_to_tile,
            None,
            &mut group_pm,
            child_underlay.as_ref().or(stage_underlay),
            scale_bucket,
            layout_generation,
            project_root,
            true,
            container_has_layer_blur,
            pattern_depth,
        );
        let final_group = if container_has_layer_blur {
            let group_effects: Vec<anakot_vector::Effect> = node
                .effects
                .iter()
                .filter(|e| e.visible && matches!(e.kind, EffectKind::LayerBlur { .. }))
                .cloned()
                .collect();
            let bounds = compute_node_pixmap_bounds(&node, node_to_tile, group_pm.width(), group_pm.height());
            let ctx = EffectContext::for_pixmap(group_pm.width(), group_pm.height())
                .with_bounds(bounds);
            effects::apply_effects_stack(&group_pm, &group_effects, &ctx).unwrap_or(group_pm)
        } else {
            group_pm
        };
        composite_pixmap_with_blend(
            target,
            &final_group,
            node.opacity.clamp(0.0, 1.0),
            node.blend,
            active_mask,
        );
    } else {
        render_node_contents(
            cache,
            scene,
            evaluated,
            &node,
            node_to_tile,
            active_mask,
            target,
            stage_underlay,
            scale_bucket,
            layout_generation,
            project_root,
            false,
            false,
            pattern_depth,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_node_contents(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node: &VectorNode,
    node_to_tile: Transform,
    active_mask: Option<&Mask>,
    target: &mut Pixmap,
    stage_underlay: Option<&Pixmap>,
    scale_bucket: u16,
    layout_generation: u64,
    project_root: Option<&FsPath>,
    isolated_opacity: bool,
    skip_layer_blur: bool,
    pattern_depth: usize,
) {
    let eff_opacity = if isolated_opacity {
        1.0
    } else {
        node.opacity.clamp(0.0, 1.0)
    };

    // Embedded / rich / effected Text node.
    if let NodeKind::Text { .. } = &node.kind {
        if is_simple_legacy_text_node(node) && !effects::has_visible_effects(&node.effects) {
            if let Some(resolved) = build_resolved_text_pair(None, node) {
                if let Some(rast) = cache.text_cache.get_or_rasterize(&resolved, 4096, 4096) {
                    let dst_x = (node_to_tile.tx - rast.content_offset_xy[0]).round() as i32;
                    let dst_y = (node_to_tile.ty - rast.content_offset_xy[1]).round() as i32;
                    blit_straight_rgba_over_pixmap(
                        target,
                        &rast.rgba,
                        rast.width,
                        rast.height,
                        dst_x,
                        dst_y,
                        eff_opacity,
                    );
                }
            }
            return;
        }
        render_text_node_vector(
            cache,
            scene,
            evaluated,
            node,
            node_to_tile,
            active_mask,
            target,
            stage_underlay,
            scale_bucket,
            layout_generation,
            eff_opacity,
            project_root,
            pattern_depth,
        );
        return;
    }

    // Quick bounding-box reject against the current tile pixmap.
    if node_is_disjoint_from_pixmap(node, node_to_tile, target.width(), target.height()) {
        return;
    }

    // BooleanOp node consumes its operand children directly into a single boolean path.
    if matches!(node.kind, NodeKind::BooleanOp { .. }) {
        if let Some(path) = build_node_path_with_scene(scene, evaluated, node) {
            draw_node_self(
                cache,
                scene,
                evaluated,
                node,
                &path,
                node_to_tile,
                active_mask,
                target,
                stage_underlay,
                scale_bucket,
                layout_generation,
                eff_opacity,
                project_root,
                skip_layer_blur,
                pattern_depth,
            );
        }
        return;
    }

    // Render self (using cached local pixmap when node has pure translation and non-underlay effects).
    let self_effects = collect_self_effects(node, skip_layer_blur);
    let has_underlay_fx = self_effects.iter().any(|e| e.requires_underlay());
    let has_any_fx = !self_effects.is_empty();
    let is_pure_translation = (node_to_tile.sx - 1.0).abs() < 1e-4
        && (node_to_tile.sy - 1.0).abs() < 1e-4
        && node_to_tile.kx.abs() < 1e-4
        && node_to_tile.ky.abs() < 1e-4;

    if has_any_fx && !has_underlay_fx && is_pure_translation && node.children.is_empty() {
        draw_cached_leaf_node(
            cache,
            scene,
            evaluated,
            node,
            node_to_tile,
            active_mask,
            target,
            scale_bucket,
            layout_generation,
            eff_opacity,
            project_root,
            skip_layer_blur,
            pattern_depth,
        );
    } else if let Some(path) = build_node_path(node) {
        draw_node_self(
            cache,
            scene,
            evaluated,
            node,
            &path,
            node_to_tile,
            active_mask,
            target,
            stage_underlay,
            scale_bucket,
            layout_generation,
            eff_opacity,
            project_root,
            skip_layer_blur,
            pattern_depth,
        );
    }

    // Recurse into children with optional `clip_content` mask and sibling `is_mask` scoping.
    if node.children.is_empty() {
        return;
    }

    let clip_mask = if node.clip_content {
        build_node_path(node)
            .and_then(|p| build_outline_mask(target.width(), target.height(), &p, node_to_tile))
    } else {
        None
    };

    if let Some(cm) = clip_mask {
        let Some(mut clipped_pm) = Pixmap::new(target.width(), target.height()) else {
            return;
        };
        let child_underlay = build_combined_underlay(target, stage_underlay);
        render_children_with_masks(
            cache,
            scene,
            evaluated,
            &node.children,
            node_to_tile,
            &mut clipped_pm,
            child_underlay.as_ref().or(stage_underlay),
            scale_bucket,
            layout_generation,
            project_root,
            pattern_depth,
        );
        // Apply container clip mask, then composite onto target respecting any outer mask.
        if let Some(outer_mask) = active_mask {
            let mut combined = Mask::new(target.width(), target.height()).unwrap();
            let cd = cm.data();
            let od = outer_mask.data();
            let dd = combined.data_mut();
            for i in 0..dd.len() {
                dd[i] = ((cd[i] as u16 * od[i] as u16 + 127) / 255) as u8;
            }
            target.draw_pixmap(
                0,
                0,
                clipped_pm.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                Some(&combined),
            );
        } else {
            target.draw_pixmap(
                0,
                0,
                clipped_pm.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                Some(&cm),
            );
        }
    } else if active_mask.is_some() {
        let Some(mut child_pm) = Pixmap::new(target.width(), target.height()) else {
            return;
        };
        let child_underlay = build_combined_underlay(target, stage_underlay);
        render_children_with_masks(
            cache,
            scene,
            evaluated,
            &node.children,
            node_to_tile,
            &mut child_pm,
            child_underlay.as_ref().or(stage_underlay),
            scale_bucket,
            layout_generation,
            project_root,
            pattern_depth,
        );
        target.draw_pixmap(
            0,
            0,
            child_pm.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            active_mask,
        );
    } else {
        render_children_with_masks(
            cache,
            scene,
            evaluated,
            &node.children,
            node_to_tile,
            target,
            stage_underlay,
            scale_bucket,
            layout_generation,
            project_root,
            pattern_depth,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_children_with_masks(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    children: &[VectorNodeId],
    parent_to_tile: Transform,
    target: &mut Pixmap,
    stage_underlay: Option<&Pixmap>,
    scale_bucket: u16,
    layout_generation: u64,
    project_root: Option<&FsPath>,
    pattern_depth: usize,
) {
    let mut current_mask: Option<Mask> = None;
    let mut mask_group_pm: Option<Pixmap> = None;

    let flush_mask_group = |target: &mut Pixmap, mask: &mut Option<Mask>, pm: &mut Option<Pixmap>| {
        if let (Some(m), Some(buf)) = (mask.take(), pm.take()) {
            target.draw_pixmap(
                0,
                0,
                buf.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                Some(&m),
            );
        }
    };

    for &cid in children {
        let Some(child) = evaluated.node(scene, cid).cloned() else {
            continue;
        };
        if !child.visible {
            continue;
        }
        if child.is_mask {
            flush_mask_group(target, &mut current_mask, &mut mask_group_pm);
            if child.show_mask {
                render_node(
                    cache,
                    scene,
                    evaluated,
                    cid,
                    parent_to_tile,
                    None,
                    target,
                    stage_underlay,
                    scale_bucket,
                    layout_generation,
                    project_root,
                    pattern_depth,
                );
            }
            if let Some(mask) = build_sibling_mask(
                cache,
                scene,
                evaluated,
                &child,
                parent_to_tile,
                target.width(),
                target.height(),
                scale_bucket,
                layout_generation,
                project_root,
                pattern_depth,
            ) {
                current_mask = Some(mask);
                mask_group_pm = Pixmap::new(target.width(), target.height());
            }
        } else if let Some(ref mut pm) = mask_group_pm {
            let child_underlay = build_combined_underlay(target, stage_underlay);
            render_node(
                cache,
                scene,
                evaluated,
                cid,
                parent_to_tile,
                None,
                pm,
                child_underlay.as_ref().or(stage_underlay),
                scale_bucket,
                layout_generation,
                project_root,
                pattern_depth,
            );
        } else {
            render_node(
                cache,
                scene,
                evaluated,
                cid,
                parent_to_tile,
                None,
                target,
                stage_underlay,
                scale_bucket,
                layout_generation,
                project_root,
                pattern_depth,
            );
        }
    }

    flush_mask_group(target, &mut current_mask, &mut mask_group_pm);
}

#[allow(clippy::too_many_arguments)]
fn build_sibling_mask(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    mask_node: &VectorNode,
    parent_to_tile: Transform,
    w: u32,
    h: u32,
    scale_bucket: u16,
    layout_generation: u64,
    project_root: Option<&FsPath>,
    pattern_depth: usize,
) -> Option<Mask> {
    let mut mask = Mask::new(w, h)?;
    match mask_node.mask_type {
        MaskType::Outline => {
            let local_ts = parent_to_tile.pre_concat(node_local_transform(mask_node));
            let path = build_node_path_with_scene(scene, evaluated, mask_node)?;
            return build_outline_mask(w, h, &path, local_ts);
        }
        MaskType::Alpha | MaskType::Luminance => {
            let mut scratch = Pixmap::new(w, h)?;
            render_node(
                cache,
                scene,
                evaluated,
                mask_node.id,
                parent_to_tile,
                None,
                &mut scratch,
                None,
                scale_bucket,
                layout_generation,
                project_root,
                pattern_depth,
            );
            let dst = mask.data_mut();
            let src = scratch.pixels();
            if mask_node.mask_type == MaskType::Alpha {
                for (d, s) in dst.iter_mut().zip(src.iter()) {
                    *d = s.alpha();
                }
            } else {
                for (d, s) in dst.iter_mut().zip(src.iter()) {
                    let a = s.alpha();
                    if a == 0 {
                        *d = 0;
                    } else {
                        let inv = 255.0 / a as f32;
                        let r = (s.red() as f32 * inv).clamp(0.0, 255.0);
                        let g = (s.green() as f32 * inv).clamp(0.0, 255.0);
                        let b = (s.blue() as f32 * inv).clamp(0.0, 255.0);
                        let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) * (a as f32 / 255.0);
                        *d = lum.round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    Some(mask)
}

fn build_outline_mask(w: u32, h: u32, path: &Path, ts: Transform) -> Option<Mask> {
    let mut mask = Mask::new(w, h)?;
    mask.fill_path(path, FillRule::EvenOdd, true, ts);
    Some(mask)
}

#[allow(clippy::too_many_arguments)]
fn draw_cached_leaf_node(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node: &VectorNode,
    node_to_tile: Transform,
    active_mask: Option<&Mask>,
    target: &mut Pixmap,
    scale_bucket: u16,
    layout_generation: u64,
    eff_opacity: f32,
    project_root: Option<&FsPath>,
    skip_layer_blur: bool,
    pattern_depth: usize,
) {
    let node_hash = compute_node_hash(node);
    let key = NodeCacheKey {
        node_content_hash: node_hash,
        scale_bucket,
        layout_generation,
    };

    let (pm, origin_offset) = if let Some(hit) = cache.get_node_pixmap(&key) {
        hit
    } else {
        let [ol, ot, or, ob] = crate::vector_raster::node_decoration_outset(node);
        let lw = (node.transform.width + ol + or).ceil().max(1.0) as u32;
        let lh = (node.transform.height + ot + ob).ceil().max(1.0) as u32;
        let Some(mut local_pm) = Pixmap::new(lw, lh) else {
            return;
        };
        let Some(path) = build_node_path_with_scene(scene, evaluated, node) else {
            return;
        };
        // Exact integer outset matching shape_raster.rs symmetry.
        let ox = ((lw as f64) - node.transform.width) * 0.5;
        let oy = ((lh as f64) - node.transform.height) * 0.5;
        draw_node_self(
            cache,
            scene,
            evaluated,
            node,
            &path,
            Transform::from_translate(ox as f32, oy as f32),
            None,
            &mut local_pm,
            None,
            scale_bucket,
            layout_generation,
            1.0,
            project_root,
            skip_layer_blur,
            pattern_depth,
        );
        let arc = Arc::new(local_pm);
        let offset = [ox as f32, oy as f32];
        cache.insert_node_pixmap(key, Arc::clone(&arc), offset);
        (arc, offset)
    };

    let draw_x = (node_to_tile.tx - origin_offset[0]).round() as i32;
    let draw_y = (node_to_tile.ty - origin_offset[1]).round() as i32;
    composite_pixmap_at(
        target,
        pm.as_ref(),
        draw_x,
        draw_y,
        eff_opacity,
        node.blend,
        active_mask,
    );
}

fn is_legacy_shape_shadow_only(node: &VectorNode, effects: &[anakot_vector::Effect]) -> bool {
    if node.metadata.get("legacyClipType").map(String::as_str) != Some("shape") {
        return false;
    }
    effects.iter().all(|e| {
        e.blend == VectorBlendMode::Normal
            && matches!(
                e.kind,
                EffectKind::DropShadow {
                    show_behind_transparent: false,
                    spread,
                    ..
                } if spread >= 0.0
            )
    })
}

fn draw_legacy_shape_shadows(
    node: &VectorNode,
    path: &Path,
    node_to_tile: Transform,
    active_mask: Option<&Mask>,
    target: &mut Pixmap,
    eff_opacity: f32,
) {
    for eff in &node.effects {
        if !eff.visible {
            continue;
        }
        let EffectKind::DropShadow {
            color,
            offset_x,
            offset_y,
            blur,
            spread,
            ..
        } = eff.kind
        else {
            continue;
        };
        if color.a <= 0.001 {
            continue;
        }
        let Some(mut shadow_pm) = Pixmap::new(target.width(), target.height()) else {
            continue;
        };
        let xf = node_to_tile.pre_translate(offset_x as f32, offset_y as f32);
        let mut spaint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        let mut c = color.to_rgba_f32();
        c[3] *= eff_opacity;
        spaint.set_color(rgba_to_skia(c));

        let has_fill = node.fills.iter().any(|f| {
            f.visible
                && f.opacity > 0.001
                && match &f.kind {
                    PaintKind::Solid { color } => color.a > 0.001,
                    _ => true,
                }
        });
        if has_fill {
            shadow_pm.fill_path(path, &spaint, FillRule::EvenOdd, xf, None);
        }
        let spread_w = spread.max(0.0) as f32;
        let has_stroke = !node.strokes.is_empty() && node.stroke.weight > 0.0;
        let spread_stroke_w = if has_stroke {
            node.stroke.weight as f32 + spread_w * 2.0
        } else if has_fill && spread_w > 0.0 {
            spread_w * 2.0
        } else {
            0.0
        };
        if spread_stroke_w > 0.0 {
            let sstroke = tiny_skia::Stroke {
                width: spread_stroke_w,
                miter_limit: 4.0,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                dash: None,
            };
            shadow_pm.stroke_path(path, &spaint, &sstroke, xf, None);
        }
        let blur_f = blur as f32;
        if blur_f > 0.25 {
            let tw = target.width() as usize;
            let th = target.height() as usize;
            effects::blur_premultiplied_rgba8(shadow_pm.data_mut(), tw, th, blur_f);
        }
        target.draw_pixmap(
            0,
            0,
            shadow_pm.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            active_mask,
        );
    }
}

fn collect_self_effects(node: &VectorNode, skip_layer_blur: bool) -> Vec<anakot_vector::Effect> {
    node.effects
        .iter()
        .filter(|e| {
            e.visible && !(skip_layer_blur && matches!(e.kind, EffectKind::LayerBlur { .. }))
        })
        .cloned()
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_node_geometry(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node: &VectorNode,
    path: &Path,
    node_to_tile: Transform,
    active_mask: Option<&Mask>,
    target: &mut Pixmap,
    eff_opacity: f32,
    node_blend: VectorBlendMode,
    scale_bucket: u16,
    layout_generation: u64,
    project_root: Option<&FsPath>,
    pattern_depth: usize,
) {
    let mut all_paints: Vec<VecPaint> = Vec::with_capacity(node.fills.len() + node.strokes.len());
    all_paints.extend(node.fills.iter().cloned());
    all_paints.extend(node.strokes.iter().cloned());
    if let NodeKind::Vector { network } = &node.kind {
        for r in &network.regions {
            all_paints.extend(r.fills.iter().cloned());
        }
    }
    let images = preload_images(cache, &all_paints, project_root);
    let source_nodes = preload_pattern_sources(
        cache,
        scene,
        evaluated,
        &all_paints,
        scale_bucket,
        layout_generation,
        project_root,
        pattern_depth,
    );
    let mut load_img = |p: &str, _root: Option<&FsPath>| images.get(p).cloned();
    let mut render_src = |id: u64| source_nodes.get(&id).cloned();
    let mut pctx = PaintContext {
        project_root,
        load_image: Some(&mut load_img),
        render_source_node: Some(&mut render_src),
    };

    let fill_rule = match &node.kind {
        NodeKind::Vector { network } => network
            .regions
            .first()
            .map(|r| map_winding(r.winding_rule))
            .unwrap_or(FillRule::EvenOdd),
        _ => FillRule::EvenOdd,
    };

    if matches!(node.kind, NodeKind::Vector { .. }) && node.fills.is_empty() {
        if let NodeKind::Vector { network } = &node.kind {
            for region in &network.regions {
                if let Some(rp) = build_region_path(network, region) {
                    paint::apply_fill_stack(
                        target,
                        &region.fills,
                        &rp,
                        map_winding(region.winding_rule),
                        eff_opacity,
                        node_blend,
                        node_to_tile,
                        active_mask,
                        &mut pctx,
                    );
                }
            }
        }
    } else {
        paint::apply_fill_stack(
            target,
            &node.fills,
            path,
            fill_rule,
            eff_opacity,
            node_blend,
            node_to_tile,
            active_mask,
            &mut pctx,
        );
    }

    let has_per_side = node.stroke.per_side.is_some_and(|ps| {
        ps.top > 1e-6 || ps.right > 1e-6 || ps.bottom > 1e-6 || ps.left > 1e-6
    });
    if !node.strokes.is_empty() && (node.stroke.weight > 0.0 || has_per_side) {
        let (bez, closed) = skia_path_to_bezpath(path);
        let is_closed = closed && !matches!(node.kind, NodeKind::Line | NodeKind::Arrow);
        paint::apply_stroke_stack(
            target,
            &node.strokes,
            &node.stroke,
            &bez,
            is_closed,
            eff_opacity,
            node_blend,
            node_to_tile,
            active_mask,
            &mut pctx,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_node_self(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node: &VectorNode,
    path: &Path,
    node_to_tile: Transform,
    active_mask: Option<&Mask>,
    target: &mut Pixmap,
    stage_underlay: Option<&Pixmap>,
    scale_bucket: u16,
    layout_generation: u64,
    eff_opacity: f32,
    project_root: Option<&FsPath>,
    skip_layer_blur: bool,
    pattern_depth: usize,
) {
    let self_effects = collect_self_effects(node, skip_layer_blur);
    if self_effects.is_empty() {
        draw_node_geometry(
            cache,
            scene,
            evaluated,
            node,
            path,
            node_to_tile,
            active_mask,
            target,
            eff_opacity,
            node.blend,
            scale_bucket,
            layout_generation,
            project_root,
            pattern_depth,
        );
        return;
    }

    if is_legacy_shape_shadow_only(node, &self_effects) {
        draw_legacy_shape_shadows(node, path, node_to_tile, active_mask, target, eff_opacity);
        draw_node_geometry(
            cache,
            scene,
            evaluated,
            node,
            path,
            node_to_tile,
            active_mask,
            target,
            eff_opacity,
            node.blend,
            scale_bucket,
            layout_generation,
            project_root,
            pattern_depth,
        );
        return;
    }

    let has_underlay_fx = self_effects.iter().any(|e| e.requires_underlay());
    let eff_scale = ((node_to_tile.sx.hypot(node_to_tile.ky) + node_to_tile.sy.hypot(node_to_tile.kx)) * 0.5)
        .clamp(0.125, 4.0) as f64;
    let scaled_effects = scale_effects_for_lod(&self_effects, eff_scale);
    let sub_rect = compute_effect_subrect(node, &scaled_effects, node_to_tile, target.width(), target.height());
    let [rx0, ry0, rw, rh] = sub_rect;
    let local_ts = node_to_tile.post_translate(-(rx0 as f32), -(ry0 as f32));
    let Some(mut fg_pm) = Pixmap::new(rw, rh) else {
        return;
    };
    draw_node_geometry(
        cache,
        scene,
        evaluated,
        node,
        path,
        local_ts,
        None,
        &mut fg_pm,
        1.0,
        VectorBlendMode::Normal,
        scale_bucket,
        layout_generation,
        project_root,
        pattern_depth,
    );

    let bounds = compute_node_pixmap_bounds(node, local_ts, rw, rh);
    let underlay_pm = if has_underlay_fx {
        build_combined_underlay_subrect(target, stage_underlay, rx0, ry0, rw, rh)
    } else {
        None
    };

    // Build silhouette coverage for underlay effects so low-alpha frosted glass cards
    // still blur/refract across their full geometry.
    let silhouette_cov = if has_underlay_fx {
        build_outline_mask(rw, rh, path, local_ts).map(|m| {
            let fg_px = fg_pm.pixels();
            m.data()
                .iter()
                .zip(fg_px.iter())
                .map(|(&ma, px)| ma.max(px.alpha()))
                .collect::<Vec<u8>>()
        })
    } else {
        None
    };

    let eff_ctx = EffectContext::for_pixmap(rw, rh)
        .with_bounds(bounds)
        .with_underlay(underlay_pm.as_ref())
        .with_coverage(silhouette_cov.as_deref())
        .with_opacity(1.0);

    let final_pm = effects::apply_effects_stack(&fg_pm, &scaled_effects, &eff_ctx).unwrap_or(fg_pm);
    composite_pixmap_at(target, &final_pm, rx0 as i32, ry0 as i32, eff_opacity, node.blend, active_mask);
}

#[allow(clippy::too_many_arguments)]
fn render_text_node_vector(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node: &VectorNode,
    node_to_tile: Transform,
    active_mask: Option<&Mask>,
    target: &mut Pixmap,
    stage_underlay: Option<&Pixmap>,
    scale_bucket: u16,
    layout_generation: u64,
    eff_opacity: f32,
    project_root: Option<&FsPath>,
    pattern_depth: usize,
) {
    let NodeKind::Text { data } = &node.kind else {
        return;
    };
    let max_w = (node.transform.width > 0.5).then_some(node.transform.width);
    let max_h = (node.transform.height > 0.5).then_some(node.transform.height);
    let layout = cache.text_engine().layout(data, max_w, max_h);
    let extracted = cache.text_engine().extract_outlines_for_layout(data, &layout);
    if extracted.is_empty() && extracted.decorations.is_empty() {
        return;
    }

    let tw = target.width();
    let th = target.height();
    let Some(mut text_pm) = Pixmap::new(tw, th) else {
        return;
    };

    let mut all_paints: Vec<VecPaint> = Vec::new();
    all_paints.extend(node.fills.iter().cloned());
    all_paints.extend(node.strokes.iter().cloned());
    all_paints.extend(data.base_style.fills.iter().cloned());
    for run in &data.runs {
        all_paints.extend(run.style.fills.iter().cloned());
    }
    let images = preload_images(cache, &all_paints, project_root);
    let source_nodes = preload_pattern_sources(
        cache,
        scene,
        evaluated,
        &all_paints,
        scale_bucket,
        layout_generation,
        project_root,
        pattern_depth,
    );
    let mut load_img = |p: &str, _root: Option<&FsPath>| images.get(p).cloned();
    let mut render_src = |id: u64| source_nodes.get(&id).cloned();
    let mut pctx = PaintContext {
        project_root,
        load_image: Some(&mut load_img),
        render_source_node: Some(&mut render_src),
    };

    let node_has_non_solid = node
        .fills
        .iter()
        .any(|p| p.visible && !matches!(p.kind, PaintKind::Solid { .. }));
    let has_stroke = !node.strokes.is_empty() && node.stroke.weight > 0.0;

    // 1. Scalable `skrifa` glyph outlines with per-run or node-level paint stacks.
    for glyph in &extracted.glyphs {
        let Some(skia_path) = paint::bezpath_to_skia(&glyph.path) else {
            continue;
        };
        let run_fills = glyph
            .run_style_index
            .and_then(|idx| data.runs.get(idx))
            .map(|r| r.style.fills.as_slice())
            .filter(|f| !f.is_empty());
        let fills_to_use: &[VecPaint] = if let Some(rf) = run_fills {
            rf
        } else if node_has_non_solid || (!node.fills.is_empty() && data.runs.is_empty()) {
            &node.fills
        } else if !data.base_style.fills.is_empty() {
            &data.base_style.fills
        } else {
            &node.fills
        };
        if fills_to_use.is_empty() {
            let fallback = [VecPaint::solid(glyph.color)];
            paint::apply_fill_stack(
                &mut text_pm,
                &fallback,
                &skia_path,
                FillRule::Winding,
                1.0,
                VectorBlendMode::Normal,
                node_to_tile,
                None,
                &mut pctx,
            );
        } else {
            paint::apply_fill_stack(
                &mut text_pm,
                fills_to_use,
                &skia_path,
                FillRule::Winding,
                1.0,
                VectorBlendMode::Normal,
                node_to_tile,
                None,
                &mut pctx,
            );
        }
        if has_stroke {
            paint::apply_stroke_stack(
                &mut text_pm,
                &node.strokes,
                &node.stroke,
                &glyph.path,
                true,
                1.0,
                VectorBlendMode::Normal,
                node_to_tile,
                None,
                &mut pctx,
            );
        }
    }

    // 2. Decorations (underline, strikethrough, IME preedit underline).
    for dec in &extracted.decorations {
        let mut pb = PathBuilder::new();
        pb.push_rect(tiny_skia::Rect::from_xywh(
            dec.x as f32,
            dec.y as f32,
            dec.width.max(0.0) as f32,
            dec.height.max(0.5) as f32,
        ).unwrap_or(tiny_skia::Rect::from_ltrb(0.0, 0.0, 1.0, 1.0).unwrap()));
        if let Some(dpath) = pb.finish() {
            let mut dpaint = Paint {
                anti_alias: true,
                ..Default::default()
            };
            dpaint.set_color(rgba_to_skia(dec.color.to_rgba_f32()));
            text_pm.fill_path(&dpath, &dpaint, FillRule::Winding, node_to_tile, None);
        }
    }

    // 3. Color-emoji PNG strike fallback from `SwashCache`.
    for strike in &extracted.color_emojis {
        let dst_x = (node_to_tile.tx + strike.x as f32).round() as i32;
        let dst_y = (node_to_tile.ty + strike.y as f32).round() as i32;
        blit_straight_rgba_over_pixmap(
            &mut text_pm,
            &strike.rgba,
            strike.width,
            strike.height,
            dst_x,
            dst_y,
            1.0,
        );
    }

    // 4. Ordered effect stack (DropShadow, InnerShadow, LayerBlur, BackgroundBlur, Noise, Texture, Glass, Shader).
    let final_pm = if effects::has_visible_effects(&node.effects) {
        let has_underlay_fx = node.effects.iter().any(|e| e.requires_underlay());
        let underlay = if has_underlay_fx {
            build_combined_underlay(target, stage_underlay)
        } else {
            None
        };
        let bounds = compute_node_pixmap_bounds(node, node_to_tile, tw, th);
        let eff_ctx = EffectContext::for_pixmap(tw, th)
            .with_bounds(bounds)
            .with_underlay(underlay.as_ref())
            .with_opacity(1.0);
        effects::apply_effects_stack(&text_pm, &node.effects, &eff_ctx).unwrap_or(text_pm)
    } else {
        text_pm
    };

    composite_pixmap_with_blend(target, &final_pm, eff_opacity, node.blend, active_mask);
}

fn preload_images(
    cache: &mut VectorRasterCache,
    paints: &[VecPaint],
    project_root: Option<&FsPath>,
) -> HashMap<String, Arc<Pixmap>> {
    let mut map = HashMap::new();
    for p in paints {
        if !p.visible {
            continue;
        }
        match &p.kind {
            PaintKind::Image(img) if !img.asset_path.is_empty() => {
                if !map.contains_key(&img.asset_path) {
                    if let Some(pm) = cache.load_image_pixmap(&img.asset_path, project_root) {
                        map.insert(img.asset_path.clone(), pm);
                    }
                }
            }
            PaintKind::Pattern(pat) => {
                if let Some(asset) = pat.asset_path.as_deref() {
                    if !asset.is_empty() && !map.contains_key(asset) {
                        if let Some(pm) = cache.load_image_pixmap(asset, project_root) {
                            map.insert(asset.to_string(), pm);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    map
}

#[allow(clippy::too_many_arguments)]
fn preload_pattern_sources(
    cache: &mut VectorRasterCache,
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    paints: &[VecPaint],
    scale_bucket: u16,
    layout_generation: u64,
    project_root: Option<&FsPath>,
    pattern_depth: usize,
) -> HashMap<u64, Arc<Pixmap>> {
    let mut map = HashMap::new();
    if pattern_depth >= MAX_PATTERN_DEPTH {
        return map;
    }
    for p in paints {
        if !p.visible {
            continue;
        }
        if let PaintKind::Pattern(pat) = &p.kind {
            if let Some(raw_id) = pat.source_node_id {
                if map.contains_key(&raw_id) {
                    continue;
                }
                let sid = VectorNodeId(raw_id);
                let Some(src_node) = evaluated.node(scene, sid) else {
                    continue;
                };
                let sw = src_node.transform.width.ceil().clamp(1.0, 1024.0) as u32;
                let sh = src_node.transform.height.ceil().clamp(1.0, 1024.0) as u32;
                if let Some(mut spm) = Pixmap::new(sw, sh) {
                    let tx = -src_node.transform.x as f32;
                    let ty = -src_node.transform.y as f32;
                    render_node(
                        cache,
                        scene,
                        evaluated,
                        sid,
                        Transform::from_translate(tx, ty),
                        None,
                        &mut spm,
                        None,
                        scale_bucket,
                        layout_generation,
                        project_root,
                        pattern_depth + 1,
                    );
                    map.insert(raw_id, Arc::new(spm));
                }
            }
        }
    }
    map
}

fn build_combined_underlay(target: &Pixmap, stage_underlay: Option<&Pixmap>) -> Option<Pixmap> {
    if let Some(stage) = stage_underlay {
        if stage.width() == target.width() && stage.height() == target.height() {
            let mut combined = stage.clone();
            combined.draw_pixmap(
                0,
                0,
                target.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            return Some(combined);
        }
    }
    Some(target.clone())
}

fn build_combined_underlay_subrect(
    target: &Pixmap,
    stage_underlay: Option<&Pixmap>,
    rx0: u32,
    ry0: u32,
    rw: u32,
    rh: u32,
) -> Option<Pixmap> {
    if rx0 == 0 && ry0 == 0 && rw == target.width() && rh == target.height() {
        return build_combined_underlay(target, stage_underlay);
    }
    let mut sub = Pixmap::new(rw, rh)?;
    let copy_rect = |dst: &mut Pixmap, src: &Pixmap| {
        let sw = src.width() as usize;
        let dw = rw as usize;
        let row_bytes = dw * 4;
        let sdata = src.data();
        let ddata = dst.data_mut();
        for y in 0..rh as usize {
            let sy = ry0 as usize + y;
            let s_off = (sy * sw + rx0 as usize) * 4;
            let d_off = y * row_bytes;
            ddata[d_off..d_off + row_bytes].copy_from_slice(&sdata[s_off..s_off + row_bytes]);
        }
    };
    if let Some(stage) = stage_underlay {
        if stage.width() == target.width() && stage.height() == target.height() {
            copy_rect(&mut sub, stage);
            let mut tgt_sub = Pixmap::new(rw, rh)?;
            copy_rect(&mut tgt_sub, target);
            sub.draw_pixmap(
                0,
                0,
                tgt_sub.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            return Some(sub);
        }
    }
    copy_rect(&mut sub, target);
    Some(sub)
}

fn scale_effects_for_lod(
    effects: &[anakot_vector::Effect],
    scale: f64,
) -> Vec<anakot_vector::Effect> {
    if (scale - 1.0).abs() < 1e-3 {
        return effects.to_vec();
    }
    effects
        .iter()
        .cloned()
        .map(|mut eff| {
            match &mut eff.kind {
                EffectKind::DropShadow {
                    offset_x,
                    offset_y,
                    blur,
                    spread,
                    ..
                }
                | EffectKind::InnerShadow {
                    offset_x,
                    offset_y,
                    blur,
                    spread,
                    ..
                } => {
                    *offset_x *= scale;
                    *offset_y *= scale;
                    *blur *= scale;
                    *spread *= scale;
                }
                EffectKind::LayerBlur {
                    radius,
                    progressive,
                }
                | EffectKind::BackgroundBlur {
                    radius,
                    progressive,
                } => {
                    *radius *= scale;
                    if let Some(pg) = progressive {
                        pg.start_radius *= scale;
                        pg.end_radius *= scale;
                    }
                }
                EffectKind::Glass { depth, .. } => {
                    *depth = (*depth * scale as f32).clamp(0.0, 4.0);
                }
                EffectKind::Noise { .. } | EffectKind::Texture { .. } | EffectKind::Shader { .. } => {}
            }
            eff
        })
        .collect()
}

fn compute_effect_subrect(
    node: &VectorNode,
    scaled_effects: &[anakot_vector::Effect],
    ts: Transform,
    pw: u32,
    ph: u32,
) -> [u32; 4] {
    let mut pad = 4.0_f64;
    if !node.strokes.is_empty() && node.stroke.weight > 0.0 {
        let s = (ts.sx.hypot(ts.ky) + ts.sy.hypot(ts.kx)) * 0.5;
        pad = pad.max(node.stroke.weight * f64::from(s) + 4.0);
    }
    for eff in scaled_effects {
        match eff.kind {
            EffectKind::DropShadow {
                offset_x,
                offset_y,
                blur,
                spread,
                ..
            } => {
                pad = pad.max(offset_x.abs().max(offset_y.abs()) + spread.max(0.0) + blur * 2.5 + 4.0);
            }
            EffectKind::LayerBlur { radius, progressive } => {
                let r = progressive
                    .map(|p| radius.max(p.start_radius).max(p.end_radius))
                    .unwrap_or(radius);
                pad = pad.max(r * 2.5 + 4.0);
            }
            EffectKind::BackgroundBlur { radius, progressive } => {
                let r = progressive
                    .map(|p| radius.max(p.start_radius).max(p.end_radius))
                    .unwrap_or(radius);
                pad = pad.max(r.min(48.0) + 4.0);
            }
            EffectKind::Glass { depth, frost, .. } => {
                pad = pad.max(f64::from(depth * 24.0 + frost * 16.0) + 4.0);
            }
            _ => {}
        }
    }
    let w = node.transform.width.max(1.0) as f32;
    let h = node.transform.height.max(1.0) as f32;
    let mut corners = [
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, 0.0),
        Point::from_xy(w, h),
        Point::from_xy(0.0, h),
    ];
    ts.map_points(&mut corners);
    let min_x = (corners.iter().map(|p| p.x).fold(f32::INFINITY, f32::min) as f64 - pad)
        .floor()
        .clamp(0.0, (pw.saturating_sub(1)) as f64) as u32;
    let min_y = (corners.iter().map(|p| p.y).fold(f32::INFINITY, f32::min) as f64 - pad)
        .floor()
        .clamp(0.0, (ph.saturating_sub(1)) as f64) as u32;
    let max_x = (corners.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max) as f64 + pad)
        .ceil()
        .clamp((min_x + 1) as f64, pw as f64) as u32;
    let max_y = (corners.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max) as f64 + pad)
        .ceil()
        .clamp((min_y + 1) as f64, ph as f64) as u32;
    [min_x, min_y, (max_x - min_x).max(1), (max_y - min_y).max(1)]
}

fn composite_pixmap_with_blend(
    target: &mut Pixmap,
    src: &Pixmap,
    opacity: f32,
    blend: VectorBlendMode,
    active_mask: Option<&Mask>,
) {
    composite_pixmap_at(target, src, 0, 0, opacity, blend, active_mask);
}

fn composite_pixmap_at(
    target: &mut Pixmap,
    src: &Pixmap,
    dst_x: i32,
    dst_y: i32,
    opacity: f32,
    blend: VectorBlendMode,
    active_mask: Option<&Mask>,
) {
    let op = opacity.clamp(0.0, 1.0);
    if op <= 1e-4 {
        return;
    }
    if paint::needs_safe_blend(blend) {
        if op >= 0.9999 && dst_x == 0 && dst_y == 0 && active_mask.is_none() {
            paint::composite_safe_blend(target, src, blend);
            return;
        }
        if let Some(mut scratch) = Pixmap::new(target.width(), target.height()) {
            let p = PixmapPaint {
                opacity: op,
                blend_mode: SkiaBlend::SourceOver,
                quality: FilterQuality::Nearest,
            };
            scratch.draw_pixmap(dst_x, dst_y, src.as_ref(), &p, Transform::identity(), active_mask);
            paint::composite_safe_blend(target, &scratch, blend);
        }
        return;
    }
    let p = PixmapPaint {
        opacity: op,
        blend_mode: paint::vector_blend_to_skia(blend),
        quality: FilterQuality::Nearest,
    };
    target.draw_pixmap(dst_x, dst_y, src.as_ref(), &p, Transform::identity(), active_mask);
}

fn compute_node_pixmap_bounds(node: &VectorNode, ts: Transform, pw: u32, ph: u32) -> [f32; 4] {
    let w = node.transform.width.max(1.0) as f32;
    let h = node.transform.height.max(1.0) as f32;
    let mut corners = [
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, 0.0),
        Point::from_xy(w, h),
        Point::from_xy(0.0, h),
    ];
    ts.map_points(&mut corners);
    let min_x = corners.iter().map(|p| p.x).fold(f32::INFINITY, f32::min).clamp(0.0, pw as f32);
    let min_y = corners.iter().map(|p| p.y).fold(f32::INFINITY, f32::min).clamp(0.0, ph as f32);
    let max_x = corners.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max).clamp(0.0, pw as f32);
    let max_y = corners.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max).clamp(0.0, ph as f32);
    [min_x, min_y, (max_x - min_x).max(1.0), (max_y - min_y).max(1.0)]
}

fn node_local_transform(node: &VectorNode) -> Transform {
    let aff = node.transform.to_affine().as_coeffs();
    Transform::from_row(
        aff[0] as f32,
        aff[1] as f32,
        aff[2] as f32,
        aff[3] as f32,
        aff[4] as f32,
        aff[5] as f32,
    )
}

fn node_is_disjoint_from_pixmap(node: &VectorNode, ts: Transform, pw: u32, ph: u32) -> bool {
    if !node.children.is_empty() && !node.clip_content {
        return false;
    }
    let [ol, ot, or, ob] = crate::vector_raster::node_decoration_outset(node);
    let x0 = (-ol) as f32;
    let y0 = (-ot) as f32;
    let x1 = (node.transform.width + or) as f32;
    let y1 = (node.transform.height + ob) as f32;
    let mut corners = [
        Point::from_xy(x0, y0),
        Point::from_xy(x1, y0),
        Point::from_xy(x1, y1),
        Point::from_xy(x0, y1),
    ];
    ts.map_points(&mut corners);
    let min_x = corners.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let max_x = corners.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
    let min_y = corners.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let max_y = corners.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    max_x < 0.0 || max_y < 0.0 || min_x >= pw as f32 || min_y >= ph as f32
}

// ---------------------------------------------------------------------------
// Path Builders (exact parity with legacy shape_raster.rs)
// ---------------------------------------------------------------------------

fn map_bool_op(op: BoolOpKind) -> BoolOp {
    match op {
        BoolOpKind::Union => BoolOp::Union,
        BoolOpKind::Subtract => BoolOp::Subtract,
        BoolOpKind::Intersect => BoolOp::Intersect,
        BoolOpKind::Exclude => BoolOp::Exclude,
    }
}

fn skia_path_to_bezpath(path: &Path) -> (BezPath, bool) {
    let mut bez = BezPath::new();
    let mut closed = false;
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => bez.move_to((f64::from(p.x), f64::from(p.y))),
            PathSegment::LineTo(p) => bez.line_to((f64::from(p.x), f64::from(p.y))),
            PathSegment::QuadTo(p1, p2) => bez.quad_to(
                (f64::from(p1.x), f64::from(p1.y)),
                (f64::from(p2.x), f64::from(p2.y)),
            ),
            PathSegment::CubicTo(p1, p2, p3) => bez.curve_to(
                (f64::from(p1.x), f64::from(p1.y)),
                (f64::from(p2.x), f64::from(p2.y)),
                (f64::from(p3.x), f64::from(p3.y)),
            ),
            PathSegment::Close => {
                bez.close_path();
                closed = true;
            }
        }
    }
    (bez, closed)
}

fn build_node_path_with_scene(
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node: &VectorNode,
) -> Option<Path> {
    if let NodeKind::BooleanOp { op } = node.kind {
        let mut visited = HashSet::new();
        visited.insert(node.id);
        let bez = build_boolean_op_bezpath(scene, evaluated, node, op, &mut visited, 0)?;
        return paint::bezpath_to_skia(&bez);
    }
    build_node_path(node)
}

fn build_boolean_op_bezpath(
    scene: &SceneStore,
    evaluated: &EvaluatedVectorClip,
    node: &VectorNode,
    op: BoolOpKind,
    visited: &mut HashSet<VectorNodeId>,
    depth: usize,
) -> Option<BezPath> {
    if depth > 16 {
        return None;
    }
    let mut operands = Vec::new();
    for &cid in &node.children {
        if !visited.insert(cid) {
            continue;
        }
        let Some(child) = evaluated.node(scene, cid) else {
            continue;
        };
        if !child.visible {
            continue;
        }
        let mut child_bez = match child.kind {
            NodeKind::BooleanOp { op: cop } => {
                build_boolean_op_bezpath(scene, evaluated, child, cop, visited, depth + 1)
            }
            _ => build_node_path(child).map(|p| skia_path_to_bezpath(&p).0),
        };
        if let Some(ref mut bez) = child_bez {
            let aff: Affine = child.transform.to_affine();
            bez.apply_affine(aff);
            operands.push(bez.clone());
        }
        visited.remove(&cid);
    }
    if operands.is_empty() {
        return None;
    }
    boolean_op_many(&operands, map_bool_op(op)).ok()
}

fn build_node_path(node: &VectorNode) -> Option<Path> {
    let w = node.transform.width.max(0.0) as f32;
    let h = node.transform.height.max(0.0) as f32;
    if w <= 0.0 && h <= 0.0 {
        return None;
    }
    let cx = w * 0.5;
    let cy = h * 0.5;
    let rx = w * 0.5;
    let ry = h * 0.5;

    match &node.kind {
        NodeKind::Frame { corners } | NodeKind::Rect { corners } => {
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            build_rect_path(w, h, corners)
        }
        NodeKind::Ellipse {
            arc_start_deg,
            arc_sweep_deg,
            inner_radius_ratio,
        } => {
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            build_ellipse_path(
                cx,
                cy,
                rx,
                ry,
                (*arc_start_deg as f32).to_radians(),
                *arc_sweep_deg as f32,
                *inner_radius_ratio as f32,
            )
        }
        NodeKind::Polygon { sides, corners } => {
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            let pts = match *sides {
                3 => vec![[cx, 0.0], [w, h], [0.0, h]],
                8 => regular_polygon_vertices(cx, cy, rx, ry, 8, -FRAC_PI_2 + PI / 8.0),
                s => regular_polygon_vertices(cx, cy, rx, ry, s.clamp(3, 128) as usize, -FRAC_PI_2),
            };
            build_rounded_polygon_path(&pts, corners)
        }
        NodeKind::Star {
            points,
            inner_radius_ratio,
            corners,
        } => {
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            let pts = star_vertices(cx, cy, rx, ry, *points, *inner_radius_ratio as f32);
            build_rounded_polygon_path(&pts, corners)
        }
        NodeKind::ParametricShape { kind, corners } => {
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            match *kind {
                ParametricShapeKind::Heart => build_heart_path(0.0, 0.0, w, h),
                ParametricShapeKind::Diamond => {
                    let pts = vec![[cx, 0.0], [w, cy], [cx, h], [0.0, cy]];
                    build_rounded_polygon_path(&pts, corners)
                }
                ParametricShapeKind::Cross {
                    arm_thickness_percent,
                } => {
                    let pts = cross_vertices(0.0, 0.0, w, h, arm_thickness_percent as f32);
                    build_rounded_polygon_path(&pts, corners)
                }
                ParametricShapeKind::BlockArrow {
                    shaft_width_percent,
                    head_length_percent,
                } => {
                    let pts = arrow_vertices(
                        0.0,
                        0.0,
                        w,
                        h,
                        shaft_width_percent as f32,
                        head_length_percent as f32,
                    );
                    build_rounded_polygon_path(&pts, corners)
                }
            }
        }
        NodeKind::Line | NodeKind::Arrow => {
            let mut pb = PathBuilder::new();
            let mid_y = h * 0.5;
            pb.move_to(0.0, mid_y);
            pb.line_to(w, mid_y);
            pb.finish()
        }
        NodeKind::Vector { network } => build_network_path(network),
        NodeKind::Group | NodeKind::Section | NodeKind::Text { .. } | NodeKind::BooleanOp { .. } | NodeKind::Slice => None,
    }
}

fn build_rect_path(w: f32, h: f32, corners: &Corners) -> Option<Path> {
    let r = corners.radii.clamped_to_box(f64::from(w), f64::from(h));
    let uniform = (r.tl - r.tr).abs() < 1e-4
        && (r.tr - r.br).abs() < 1e-4
        && (r.br - r.bl).abs() < 1e-4;
    if uniform {
        let pts = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        return build_rounded_polygon_path(&pts, corners);
    }

    // Independent 4-corner path supporting Round (with smoothing), Chamfer, Concave, and Notch.
    let mut pb = PathBuilder::new();
    let tl = r.tl as f32;
    let tr = r.tr as f32;
    let br = r.br as f32;
    let bl = r.bl as f32;
    let k = 0.552_284_8 + (0.72 - 0.552_284_8) * (corners.smoothing as f32).clamp(0.0, 1.0);

    pb.move_to(tl, 0.0);
    pb.line_to(w - tr, 0.0);
    emit_rect_corner(&mut pb, corners.style, k, [w, 0.0], [w - tr, 0.0], [w, tr]);
    pb.line_to(w, h - br);
    emit_rect_corner(&mut pb, corners.style, k, [w, h], [w, h - br], [w - br, h]);
    pb.line_to(bl, h);
    emit_rect_corner(&mut pb, corners.style, k, [0.0, h], [bl, h], [0.0, h - bl]);
    pb.line_to(0.0, tl);
    emit_rect_corner(&mut pb, corners.style, k, [0.0, 0.0], [0.0, tl], [tl, 0.0]);
    pb.close();
    pb.finish()
}

fn emit_rect_corner(
    pb: &mut PathBuilder,
    style: CornerStyle,
    k: f32,
    corner: [f32; 2],
    start: [f32; 2],
    end: [f32; 2],
) {
    if (start[0] - end[0]).abs() <= 1e-4 && (start[1] - end[1]).abs() <= 1e-4 {
        return;
    }
    match style {
        CornerStyle::Chamfer => pb.line_to(end[0], end[1]),
        CornerStyle::Round => {
            pb.cubic_to(
                start[0] + (corner[0] - start[0]) * k,
                start[1] + (corner[1] - start[1]) * k,
                end[0] + (corner[0] - end[0]) * k,
                end[1] + (corner[1] - end[1]) * k,
                end[0],
                end[1],
            );
        }
        CornerStyle::Concave => {
            let opp = [start[0] + end[0] - corner[0], start[1] + end[1] - corner[1]];
            pb.cubic_to(
                start[0] + (opp[0] - start[0]) * k,
                start[1] + (opp[1] - start[1]) * k,
                end[0] + (opp[0] - end[0]) * k,
                end[1] + (opp[1] - end[1]) * k,
                end[0],
                end[1],
            );
        }
        CornerStyle::Notch => {
            let opp = [start[0] + end[0] - corner[0], start[1] + end[1] - corner[1]];
            pb.line_to(opp[0], opp[1]);
            pb.line_to(end[0], end[1]);
        }
    }
}

fn regular_polygon_vertices(cx: f32, cy: f32, rx: f32, ry: f32, sides: usize, start_angle: f32) -> Vec<[f32; 2]> {
    (0..sides)
        .map(|i| {
            let a = start_angle + TAU * (i as f32) / (sides as f32);
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect()
}

fn star_vertices(cx: f32, cy: f32, rx: f32, ry: f32, points: u32, inner_ratio: f32) -> Vec<[f32; 2]> {
    let n = points.clamp(3, 64) as usize;
    let inner = inner_ratio.clamp(0.05, 0.99);
    let total = n * 2;
    (0..total)
        .map(|i| {
            let a = -FRAC_PI_2 + PI * (i as f32) / (n as f32);
            let scale = if i % 2 == 0 { 1.0 } else { inner };
            [cx + rx * scale * a.cos(), cy + ry * scale * a.sin()]
        })
        .collect()
}

fn arrow_vertices(ox: f32, oy: f32, w: f32, h: f32, shaft_width_pct: f32, head_length_pct: f32) -> Vec<[f32; 2]> {
    let cy = oy + h * 0.5;
    let head_len = (w * (head_length_pct / 100.0)).clamp(1.0, (w - 1.0).max(1.0));
    let shaft_h = (h * (shaft_width_pct / 100.0)).clamp(1.0, (h - 1.0).max(1.0));
    let neck_x = ox + w - head_len;
    let top_y = cy - shaft_h * 0.5;
    let bot_y = cy + shaft_h * 0.5;
    vec![
        [ox, top_y],
        [neck_x, top_y],
        [neck_x, oy],
        [ox + w, cy],
        [neck_x, oy + h],
        [neck_x, bot_y],
        [ox, bot_y],
    ]
}

fn cross_vertices(ox: f32, oy: f32, w: f32, h: f32, arm_thickness_pct: f32) -> Vec<[f32; 2]> {
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let arm_w = (w * (arm_thickness_pct / 100.0)).clamp(1.0, (w - 1.0).max(1.0));
    let arm_h = (h * (arm_thickness_pct / 100.0)).clamp(1.0, (h - 1.0).max(1.0));
    let x1 = cx - arm_w * 0.5;
    let x2 = cx + arm_w * 0.5;
    let y1 = cy - arm_h * 0.5;
    let y2 = cy + arm_h * 0.5;
    vec![
        [x1, oy],
        [x2, oy],
        [x2, y1],
        [ox + w, y1],
        [ox + w, y2],
        [x2, y2],
        [x2, oy + h],
        [x1, oy + h],
        [x1, y2],
        [ox, y2],
        [ox, y1],
        [x1, y1],
    ]
}

fn build_rounded_polygon_path(pts: &[[f32; 2]], corners: &Corners) -> Option<Path> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let corner_radius = corners.radii.tl as f32;
    let mut pb = PathBuilder::new();
    if corner_radius <= 0.01 {
        pb.move_to(pts[0][0], pts[0][1]);
        for p in &pts[1..] {
            pb.line_to(p[0], p[1]);
        }
        pb.close();
        return pb.finish();
    }

    let is_continuous = corners.style == CornerStyle::Round && corners.smoothing > 0.01;
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];

        let vin = [prev[0] - curr[0], prev[1] - curr[1]];
        let vout = [next[0] - curr[0], next[1] - curr[1]];
        let len_in = (vin[0] * vin[0] + vin[1] * vin[1]).sqrt();
        let len_out = (vout[0] * vout[0] + vout[1] * vout[1]).sqrt();
        if len_in < 1e-4 || len_out < 1e-4 {
            if i == 0 {
                pb.move_to(curr[0], curr[1]);
            } else {
                pb.line_to(curr[0], curr[1]);
            }
            continue;
        }

        let uin = [vin[0] / len_in, vin[1] / len_in];
        let uout = [vout[0] / len_out, vout[1] / len_out];
        let cos_theta = (uin[0] * uout[0] + uin[1] * uout[1]).clamp(-1.0, 1.0);
        let theta = cos_theta.acos();
        let tan_half = (theta * 0.5).tan();
        if !tan_half.is_finite() || tan_half.abs() < 1e-4 || (PI - theta).abs() < 1e-3 {
            if i == 0 {
                pb.move_to(curr[0], curr[1]);
            } else {
                pb.line_to(curr[0], curr[1]);
            }
            continue;
        }

        let max_d = 0.495 * len_in.min(len_out);
        let base_d = corner_radius / tan_half;
        let d = if is_continuous {
            (base_d * 1.28).min(max_d)
        } else {
            base_d.min(max_d)
        };
        let a = [curr[0] + uin[0] * d, curr[1] + uin[1] * d];
        let b = [curr[0] + uout[0] * d, curr[1] + uout[1] * d];
        if i == 0 {
            pb.move_to(a[0], a[1]);
        } else {
            pb.line_to(a[0], a[1]);
        }

        match corners.style {
            CornerStyle::Chamfer => pb.line_to(b[0], b[1]),
            CornerStyle::Round if is_continuous => {
                let handle = d * 0.72;
                pb.cubic_to(
                    a[0] - uin[0] * handle,
                    a[1] - uin[1] * handle,
                    b[0] - uout[0] * handle,
                    b[1] - uout[1] * handle,
                    b[0],
                    b[1],
                );
            }
            CornerStyle::Round => {
                let r_eff = d * tan_half;
                let sweep = PI - theta;
                let handle = (r_eff * (4.0 / 3.0) * (sweep * 0.25).tan()).min(d * 0.99);
                pb.cubic_to(
                    a[0] - uin[0] * handle,
                    a[1] - uin[1] * handle,
                    b[0] - uout[0] * handle,
                    b[1] - uout[1] * handle,
                    b[0],
                    b[1],
                );
            }
            CornerStyle::Concave => {
                let opp = [a[0] + b[0] - curr[0], a[1] + b[1] - curr[1]];
                let k = 0.552_284_8;
                pb.cubic_to(
                    a[0] + (opp[0] - a[0]) * k,
                    a[1] + (opp[1] - a[1]) * k,
                    b[0] + (opp[0] - b[0]) * k,
                    b[1] + (opp[1] - b[1]) * k,
                    b[0],
                    b[1],
                );
            }
            CornerStyle::Notch => {
                let opp = [a[0] + b[0] - curr[0], a[1] + b[1] - curr[1]];
                pb.line_to(opp[0], opp[1]);
                pb.line_to(b[0], b[1]);
            }
        }
    }
    pb.close();
    pb.finish()
}

fn build_heart_path(ox: f32, oy: f32, w: f32, h: f32) -> Option<Path> {
    let cx = ox + w * 0.5;
    let mut pb = PathBuilder::new();
    let cleft_y = oy + h * 0.28;
    let side_y = oy + h * 0.34;
    pb.move_to(cx, cleft_y);
    pb.cubic_to(cx + w * 0.12, oy - h * 0.04, ox + w, oy + h * 0.02, ox + w, side_y);
    pb.cubic_to(ox + w, oy + h * 0.64, cx + w * 0.30, oy + h * 0.82, cx, oy + h);
    pb.cubic_to(cx - w * 0.30, oy + h * 0.82, ox, oy + h * 0.64, ox, side_y);
    pb.cubic_to(ox, oy + h * 0.02, cx - w * 0.12, oy - h * 0.04, cx, cleft_y);
    pb.close();
    pb.finish()
}

fn build_ellipse_path(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    start_rad: f32,
    completion_deg: f32,
    inner_ratio: f32,
) -> Option<Path> {
    let sweep_deg = completion_deg.clamp(0.0, 360.0);
    if sweep_deg <= 0.01 {
        return None;
    }
    let ir = inner_ratio.clamp(0.0, 0.99);
    let has_hole = ir > 0.001;
    let irx = rx * ir;
    let iry = ry * ir;
    let mut pb = PathBuilder::new();

    if sweep_deg >= 359.99 {
        append_elliptical_arc(&mut pb, cx, cy, rx, ry, start_rad, TAU, true);
        pb.close();
        if has_hole {
            append_elliptical_arc(&mut pb, cx, cy, irx, iry, start_rad, -TAU, true);
            pb.close();
        }
    } else {
        let sweep = sweep_deg.to_radians();
        if has_hole {
            append_elliptical_arc(&mut pb, cx, cy, rx, ry, start_rad, sweep, true);
            let end_a = start_rad + sweep;
            pb.line_to(cx + irx * end_a.cos(), cy + iry * end_a.sin());
            append_elliptical_arc(&mut pb, cx, cy, irx, iry, end_a, -sweep, false);
            pb.close();
        } else {
            pb.move_to(cx, cy);
            pb.line_to(cx + rx * start_rad.cos(), cy + ry * start_rad.sin());
            append_elliptical_arc(&mut pb, cx, cy, rx, ry, start_rad, sweep, false);
            pb.close();
        }
    }
    pb.finish()
}

#[allow(clippy::too_many_arguments)]
fn append_elliptical_arc(
    pb: &mut PathBuilder,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    start_rad: f32,
    sweep_rad: f32,
    move_first: bool,
) {
    let segs = (sweep_rad.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let step = sweep_rad / (segs as f32);
    let alpha = (4.0 / 3.0) * (step * 0.25).tan();
    if move_first {
        pb.move_to(cx + rx * start_rad.cos(), cy + ry * start_rad.sin());
    }
    for i in 0..segs {
        let a0 = start_rad + step * (i as f32);
        let a1 = a0 + step;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p0x = cx + rx * c0;
        let p0y = cy + ry * s0;
        let p1x = cx + rx * c1;
        let p1y = cy + ry * s1;
        pb.cubic_to(
            p0x - alpha * rx * s0,
            p0y + alpha * ry * c0,
            p1x + alpha * rx * s1,
            p1y - alpha * ry * c1,
            p1x,
            p1y,
        );
    }
}

fn build_network_path(net: &VectorNetwork) -> Option<Path> {
    if !net.regions.is_empty() {
        let mut pb = PathBuilder::new();
        let mut any = false;
        for region in &net.regions {
            if append_region_loops(&mut pb, net, region) {
                any = true;
            }
        }
        return if any { pb.finish() } else { None };
    }
    if net.segments.is_empty() {
        return None;
    }
    let mut pb = PathBuilder::new();
    let mut last_end: Option<usize> = None;
    for seg in &net.segments {
        let (Some(v0), Some(v1)) = (net.vertices.get(seg.start), net.vertices.get(seg.end)) else {
            continue;
        };
        if last_end != Some(seg.start) {
            pb.move_to(v0.x as f32, v0.y as f32);
        }
        let has_t = seg.tangent_start[0].abs() > 1e-6
            || seg.tangent_start[1].abs() > 1e-6
            || seg.tangent_end[0].abs() > 1e-6
            || seg.tangent_end[1].abs() > 1e-6;
        if has_t {
            pb.cubic_to(
                (v0.x + seg.tangent_start[0]) as f32,
                (v0.y + seg.tangent_start[1]) as f32,
                (v1.x + seg.tangent_end[0]) as f32,
                (v1.y + seg.tangent_end[1]) as f32,
                v1.x as f32,
                v1.y as f32,
            );
        } else {
            pb.line_to(v1.x as f32, v1.y as f32);
        }
        last_end = Some(seg.end);
    }
    pb.finish()
}

fn build_region_path(net: &VectorNetwork, region: &anakot_vector::VectorRegion) -> Option<Path> {
    let mut pb = PathBuilder::new();
    if append_region_loops(&mut pb, net, region) {
        pb.finish()
    } else {
        None
    }
}

fn append_region_loops(
    pb: &mut PathBuilder,
    net: &VectorNetwork,
    region: &anakot_vector::VectorRegion,
) -> bool {
    let mut any = false;
    for lp in &region.loops {
        let mut started = false;
        for &seg_idx in lp {
            let Some(seg) = net.segments.get(seg_idx) else {
                continue;
            };
            let (Some(v0), Some(v1)) = (net.vertices.get(seg.start), net.vertices.get(seg.end)) else {
                continue;
            };
            if !started {
                pb.move_to(v0.x as f32, v0.y as f32);
                started = true;
            }
            let has_t = seg.tangent_start[0].abs() > 1e-6
                || seg.tangent_start[1].abs() > 1e-6
                || seg.tangent_end[0].abs() > 1e-6
                || seg.tangent_end[1].abs() > 1e-6;
            if has_t {
                pb.cubic_to(
                    (v0.x + seg.tangent_start[0]) as f32,
                    (v0.y + seg.tangent_start[1]) as f32,
                    (v1.x + seg.tangent_end[0]) as f32,
                    (v1.y + seg.tangent_end[1]) as f32,
                    v1.x as f32,
                    v1.y as f32,
                );
            } else {
                pb.line_to(v1.x as f32, v1.y as f32);
            }
        }
        if started {
            pb.close();
            any = true;
        }
    }
    any
}

fn build_polygon_path_f32(pts: &[[f32; 2]]) -> Option<Path> {
    if pts.len() < 3 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0][0], pts[0][1]);
    for &p in &pts[1..] {
        pb.line_to(p[0], p[1]);
    }
    pb.close();
    pb.finish()
}

// ---------------------------------------------------------------------------
// Blending, Blitting, Blur, and Hashing Helpers
// ---------------------------------------------------------------------------

fn map_winding(rule: WindingRule) -> FillRule {
    match rule {
        WindingRule::NonZero => FillRule::Winding,
        WindingRule::EvenOdd => FillRule::EvenOdd,
    }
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

fn blit_straight_rgba_over_pixmap(
    dst: &mut Pixmap,
    src_straight: &[u8],
    sw: u32,
    sh: u32,
    dst_x: i32,
    dst_y: i32,
    opacity: f32,
) {
    let Some(mut src_pm) = Pixmap::new(sw.max(1), sh.max(1)) else {
        return;
    };
    if src_straight.len() != (sw as usize) * (sh as usize) * 4 {
        return;
    }
    for (px, chunk) in src_pm
        .pixels_mut()
        .iter_mut()
        .zip(src_straight.as_chunks::<4>().0)
    {
        let a = chunk[3];
        *px = PremultipliedColorU8::from_rgba(
            premul_u8(chunk[0], a),
            premul_u8(chunk[1], a),
            premul_u8(chunk[2], a),
            a,
        )
        .unwrap_or(PremultipliedColorU8::TRANSPARENT);
    }
    let paint = PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
        blend_mode: SkiaBlend::SourceOver,
        quality: FilterQuality::Nearest,
    };
    dst.draw_pixmap(dst_x, dst_y, src_pm.as_ref(), &paint, Transform::identity(), None);
}

/// Deterministic FNV-1a hash over an entire evaluated subtree (geometry, paint,
/// stroke, effects, mask/clip flags, text content, and child order) so any scene
/// mutation or reused node ID cleanly invalidates tile cache entries.
pub(crate) fn compute_subtree_hash(scene: &SceneStore, evaluated: &EvaluatedVectorClip) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&mut h, &evaluated.root_id.0.to_le_bytes());
    mix(&mut h, &evaluated.active_cel_id.map(|i| i.0).unwrap_or(0).to_le_bytes());
    mix(&mut h, &evaluated.prev_onion_cel_id.map(|i| i.0).unwrap_or(0).to_le_bytes());
    mix(&mut h, &evaluated.next_onion_cel_id.map(|i| i.0).unwrap_or(0).to_le_bytes());

    let mut stack = vec![evaluated.root_id];
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(node) = evaluated.node(scene, id) else {
            continue;
        };
        mix(&mut h, &compute_node_hash(node).to_le_bytes());
        mix(&mut h, &node.transform.x.to_bits().to_le_bytes());
        mix(&mut h, &node.transform.y.to_bits().to_le_bytes());
        mix(
            &mut h,
            &[
                u8::from(node.clip_content),
                u8::from(node.is_mask),
                node.mask_type as u8,
                u8::from(node.show_mask),
            ],
        );
        mix(&mut h, &node.children.len().to_le_bytes());
        for &cid in node.children.iter().rev() {
            stack.push(cid);
        }
    }
    h
}

fn compute_node_hash(node: &VectorNode) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&mut h, &node.id.0.to_le_bytes());
    mix(&mut h, &node.transform.width.to_bits().to_le_bytes());
    mix(&mut h, &node.transform.height.to_bits().to_le_bytes());
    mix(&mut h, &node.transform.rotation_deg.to_bits().to_le_bytes());
    mix(&mut h, &[u8::from(node.transform.flip_x), u8::from(node.transform.flip_y), u8::from(node.visible), node.blend as u8]);
    mix(&mut h, &node.opacity.to_bits().to_le_bytes());
    match &node.kind {
        NodeKind::Frame { corners } | NodeKind::Rect { corners } => {
            mix(&mut h, &[1, corners.style as u8]);
            mix(&mut h, &corners.smoothing.to_bits().to_le_bytes());
            for r in [corners.radii.tl, corners.radii.tr, corners.radii.br, corners.radii.bl] {
                mix(&mut h, &r.to_bits().to_le_bytes());
            }
        }
        NodeKind::Ellipse { arc_start_deg, arc_sweep_deg, inner_radius_ratio } => {
            mix(&mut h, &[2]);
            for v in [*arc_start_deg, *arc_sweep_deg, *inner_radius_ratio] {
                mix(&mut h, &v.to_bits().to_le_bytes());
            }
        }
        NodeKind::Polygon { sides, corners } => {
            mix(&mut h, &[3, corners.style as u8]);
            mix(&mut h, &sides.to_le_bytes());
            mix(&mut h, &corners.radii.tl.to_bits().to_le_bytes());
            mix(&mut h, &corners.smoothing.to_bits().to_le_bytes());
        }
        NodeKind::Star { points, inner_radius_ratio, corners } => {
            mix(&mut h, &[4, corners.style as u8]);
            mix(&mut h, &points.to_le_bytes());
            mix(&mut h, &inner_radius_ratio.to_bits().to_le_bytes());
            mix(&mut h, &corners.radii.tl.to_bits().to_le_bytes());
            mix(&mut h, &corners.smoothing.to_bits().to_le_bytes());
        }
        NodeKind::ParametricShape { kind, corners } => {
            mix(&mut h, &[5, corners.style as u8]);
            mix(&mut h, &corners.radii.tl.to_bits().to_le_bytes());
            mix(&mut h, &corners.smoothing.to_bits().to_le_bytes());
            match *kind {
                ParametricShapeKind::Heart => mix(&mut h, &[1]),
                ParametricShapeKind::Diamond => mix(&mut h, &[2]),
                ParametricShapeKind::Cross { arm_thickness_percent } => {
                    mix(&mut h, &[3]);
                    mix(&mut h, &arm_thickness_percent.to_bits().to_le_bytes());
                }
                ParametricShapeKind::BlockArrow { shaft_width_percent, head_length_percent } => {
                    mix(&mut h, &[4]);
                    mix(&mut h, &shaft_width_percent.to_bits().to_le_bytes());
                    mix(&mut h, &head_length_percent.to_bits().to_le_bytes());
                }
            }
        }
        NodeKind::Vector { network } => {
            mix(&mut h, &[6]);
            mix(&mut h, &network.vertices.len().to_le_bytes());
            for v in &network.vertices {
                mix(&mut h, &v.x.to_bits().to_le_bytes());
                mix(&mut h, &v.y.to_bits().to_le_bytes());
                mix(&mut h, &v.pressure.unwrap_or(-1.0).to_bits().to_le_bytes());
            }
            mix(&mut h, &network.segments.len().to_le_bytes());
            for s in &network.segments {
                mix(&mut h, &s.start.to_le_bytes());
                mix(&mut h, &s.end.to_le_bytes());
                for c in s.tangent_start.into_iter().chain(s.tangent_end) {
                    mix(&mut h, &c.to_bits().to_le_bytes());
                }
            }
            mix(&mut h, &network.regions.len().to_le_bytes());
            for r in &network.regions {
                mix(&mut h, &[r.winding_rule as u8]);
                mix(&mut h, &r.loops.len().to_le_bytes());
                for lp in &r.loops {
                    mix(&mut h, &lp.len().to_le_bytes());
                    for &seg_idx in lp {
                        mix(&mut h, &seg_idx.to_le_bytes());
                    }
                }
                mix(&mut h, &r.fills.len().to_le_bytes());
                for f in &r.fills {
                    mix_vec_paint(&mut h, f);
                }
            }
        }
        NodeKind::Text { data } => {
            mix(&mut h, &[7]);
            mix(&mut h, data.characters.as_bytes());
            mix(&mut h, &data.base_style.font_size.to_bits().to_le_bytes());
            mix(&mut h, &data.base_style.font_weight.to_le_bytes());
            mix(&mut h, &[
                data.base_style.font_style as u8,
                data.base_style.decoration as u8,
                data.base_style.text_case as u8,
                data.paragraph.align as u8,
                data.paragraph.valign as u8,
                data.paragraph.direction as u8,
                data.paragraph.wrap_style as u8,
                data.paragraph.list_style as u8,
                u8::from(data.paragraph.ellipsis),
                data.auto_resize as u8,
            ]);
            mix(&mut h, &data.base_style.tracking.to_bits().to_le_bytes());
            mix(&mut h, &data.base_style.line_height.to_bits().to_le_bytes());
            mix(&mut h, data.base_style.font_family.as_bytes());
            mix(&mut h, &data.paragraph.spacing.to_bits().to_le_bytes());
            mix(&mut h, &data.paragraph.indent.to_bits().to_le_bytes());
            mix(&mut h, &data.paragraph.max_lines.unwrap_or(0).to_le_bytes());
            for f in &data.base_style.fills {
                mix_vec_paint(&mut h, f);
            }
            for run in &data.runs {
                mix(&mut h, &run.start.to_le_bytes());
                mix(&mut h, &run.end.to_le_bytes());
                mix(&mut h, &run.style.font_size.to_bits().to_le_bytes());
                mix(&mut h, &run.style.font_weight.to_le_bytes());
                mix(&mut h, &[run.style.font_style as u8, run.style.decoration as u8, run.style.text_case as u8]);
                mix(&mut h, &run.style.tracking.to_bits().to_le_bytes());
                mix(&mut h, &run.style.line_height.to_bits().to_le_bytes());
                mix(&mut h, run.style.font_family.as_bytes());
                for f in &run.style.fills {
                    mix_vec_paint(&mut h, f);
                }
            }
        }
        NodeKind::BooleanOp { op } => {
            mix(&mut h, &[8, *op as u8]);
        }
        _ => mix(&mut h, &[0]),
    }
    for f in &node.fills {
        mix_vec_paint(&mut h, f);
    }
    mix(&mut h, &node.stroke.weight.to_bits().to_le_bytes());
    mix(&mut h, &[node.stroke.align as u8, node.stroke.start_cap as u8, node.stroke.end_cap as u8, node.stroke.join as u8]);
    if let Some(ps) = &node.stroke.per_side {
        for v in [ps.top, ps.right, ps.bottom, ps.left] {
            mix(&mut h, &v.to_bits().to_le_bytes());
        }
    }
    if let Some(wp) = &node.stroke.width_profile {
        mix(&mut h, &wp.stops.len().to_le_bytes());
        for s in &wp.stops {
            mix(&mut h, &s.t.to_bits().to_le_bytes());
            mix(&mut h, &s.width_ratio.to_bits().to_le_bytes());
        }
    }
    if let Some(ds) = &node.stroke.dynamic_stroke {
        mix(&mut h, &ds.frequency.to_bits().to_le_bytes());
        mix(&mut h, &ds.amplitude.to_bits().to_le_bytes());
        mix(&mut h, &ds.seed.to_le_bytes());
    }
    for d in &node.stroke.dashes {
        mix(&mut h, &d.to_bits().to_le_bytes());
    }
    mix(&mut h, &node.stroke.dash_offset.to_bits().to_le_bytes());
    if let Some(fh) = &node.stroke.freehand {
        mix(&mut h, &[1, u8::from(fh.start_cap), u8::from(fh.end_cap), fh.taper_mode as u8]);
        for v in [
            fh.width_scale,
            fh.thinning,
            fh.smoothing,
            fh.streamline,
            fh.simplification_tolerance,
            fh.max_subdivision_spacing,
            fh.taper_distance,
        ] {
            mix(&mut h, &v.to_bits().to_le_bytes());
        }
    }
    for s in &node.strokes {
        mix_vec_paint(&mut h, s);
    }
    for eff in &node.effects {
        mix(&mut h, &[u8::from(eff.visible), eff.blend as u8]);
        match &eff.kind {
            EffectKind::DropShadow { color, offset_x, offset_y, blur, spread, show_behind_transparent } => {
                mix(&mut h, &[1, u8::from(*show_behind_transparent)]);
                for c in color.to_rgba_f32() {
                    mix(&mut h, &c.to_bits().to_le_bytes());
                }
                for v in [*offset_x, *offset_y, *blur, *spread] {
                    mix(&mut h, &v.to_bits().to_le_bytes());
                }
            }
            EffectKind::InnerShadow { color, offset_x, offset_y, blur, spread } => {
                mix(&mut h, &[2]);
                for c in color.to_rgba_f32() {
                    mix(&mut h, &c.to_bits().to_le_bytes());
                }
                for v in [*offset_x, *offset_y, *blur, *spread] {
                    mix(&mut h, &v.to_bits().to_le_bytes());
                }
            }
            EffectKind::LayerBlur { radius, progressive } => {
                mix(&mut h, &[3]);
                mix(&mut h, &radius.to_bits().to_le_bytes());
                if let Some(pg) = progressive {
                    mix(&mut h, &[1]);
                    for v in [pg.start_radius, pg.end_radius, pg.start[0], pg.start[1], pg.end[0], pg.end[1]] {
                        mix(&mut h, &v.to_bits().to_le_bytes());
                    }
                }
            }
            EffectKind::BackgroundBlur { radius, progressive } => {
                mix(&mut h, &[4]);
                mix(&mut h, &radius.to_bits().to_le_bytes());
                if let Some(pg) = progressive {
                    mix(&mut h, &[1]);
                    for v in [pg.start_radius, pg.end_radius, pg.start[0], pg.start[1], pg.end[0], pg.end[1]] {
                        mix(&mut h, &v.to_bits().to_le_bytes());
                    }
                }
            }
            EffectKind::Noise { intensity, scale, monochrome, seed } => {
                mix(&mut h, &[5, u8::from(*monochrome)]);
                mix(&mut h, &intensity.to_bits().to_le_bytes());
                mix(&mut h, &scale.to_bits().to_le_bytes());
                mix(&mut h, &seed.to_le_bytes());
            }
            EffectKind::Texture { strength, scale, angle_deg, seed } => {
                mix(&mut h, &[6]);
                mix(&mut h, &strength.to_bits().to_le_bytes());
                mix(&mut h, &scale.to_bits().to_le_bytes());
                mix(&mut h, &angle_deg.to_bits().to_le_bytes());
                mix(&mut h, &seed.to_le_bytes());
            }
            EffectKind::Glass { refraction, dispersion, depth, frost, specular } => {
                mix(&mut h, &[7]);
                for v in [*refraction, *dispersion, *depth, *frost, *specular] {
                    mix(&mut h, &v.to_bits().to_le_bytes());
                }
            }
            EffectKind::Shader { shader_id, params } => {
                mix(&mut h, &[8]);
                mix(&mut h, shader_id.as_bytes());
                mix(&mut h, &params.len().to_le_bytes());
                for (k, v) in params {
                    mix(&mut h, k.as_bytes());
                    mix(&mut h, &v.to_bits().to_le_bytes());
                }
            }
        }
    }
    h
}

fn mix_vec_paint(h: &mut u64, p: &VecPaint) {
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(h, &[u8::from(p.visible), p.blend as u8]);
    mix(h, &p.opacity.to_bits().to_le_bytes());
    match &p.kind {
        PaintKind::Solid { color } => {
            mix(h, &[1]);
            for c in color.to_rgba_f32() {
                mix(h, &c.to_bits().to_le_bytes());
            }
        }
        PaintKind::Image(img) => {
            mix(h, &[2, img.scale_mode as u8]);
            mix(h, img.asset_path.as_bytes());
            mix(h, &img.tile_scale.to_bits().to_le_bytes());
            mix(h, &img.rotation_deg.to_bits().to_le_bytes());
            for v in [
                img.filters.exposure,
                img.filters.contrast,
                img.filters.saturation,
                img.filters.temperature,
                img.filters.tint,
                img.filters.highlights,
                img.filters.shadows,
            ] {
                mix(h, &v.to_bits().to_le_bytes());
            }
        }
        PaintKind::Gradient(g) => {
            mix(h, &[3, g.kind as u8]);
            for p_xy in [g.handles.start, g.handles.end, g.handles.width] {
                mix(h, &p_xy[0].to_bits().to_le_bytes());
                mix(h, &p_xy[1].to_bits().to_le_bytes());
            }
            for stop in &g.stops {
                mix(h, &stop.position.to_bits().to_le_bytes());
                for c in stop.color.to_rgba_f32() {
                    mix(h, &c.to_bits().to_le_bytes());
                }
            }
        }
        PaintKind::Pattern(pat) => {
            mix(h, &[4, pat.tile_type as u8]);
            mix(h, &pat.source_node_id.unwrap_or(0).to_le_bytes());
            if let Some(a) = &pat.asset_path {
                mix(h, a.as_bytes());
            }
            mix(h, &pat.scale.to_bits().to_le_bytes());
            mix(h, &pat.spacing[0].to_bits().to_le_bytes());
            mix(h, &pat.spacing[1].to_bits().to_le_bytes());
            mix(h, &pat.rotation_deg.to_bits().to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vector_raster::{VectorRasterCache, VectorStagePlacement, ViewportRect};
    use anakot_core::{
        evaluate_vector_clip_at, Clip, RunStyle, SceneStore, StyleRun, TrackKind, VectorTextData,
    };
    use anakot_vector::{
        Color, DynamicStroke, Effect, GradientHandles, GradientKind, GradientPaint, GradientStop,
        ImageFilters, ImagePaint, ImageScaleMode, NodeTransform, PatternPaint, PatternTileType,
        PerSideWeight, StrokeAlign, StrokeCap, StrokeProps, WidthProfile, WidthStop,
    };
    use std::collections::BTreeMap;

    fn render_scene(
        scene: &SceneStore,
        root_id: VectorNodeId,
        w: u32,
        h: u32,
        stage_underlay: Option<(&[u8], u32, u32)>,
    ) -> Vec<u8> {
        let mut clip = Clip::new("w2b", "v1", TrackKind::Video, "W2B", 0.0, 2.0);
        clip.vector = Some(root_id);
        let ev = evaluate_vector_clip_at(&clip, scene, 0.0).expect("evaluated clip");
        let mut cache = VectorRasterCache::new();
        let vp = ViewportRect::from_size(w as f64, h as f64);
        let plan = cache.render_evaluated_clip_with_underlay(
            &clip,
            scene,
            &ev,
            w,
            h,
            vp,
            VectorStagePlacement::TopLeft,
            1.0,
            PaintOnionSkinFlags::NONE,
            None,
            stage_underlay.map(|(b, uw, uh)| (b, uw, uh, [0.0, 0.0])),
        );
        let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
        for tile in &plan.tiles {
            for sy in 0..tile.height {
                let dy = tile.stage_y.round() as i64 + sy as i64;
                if dy < 0 || dy >= h as i64 {
                    continue;
                }
                for sx in 0..tile.width {
                    let dx = tile.stage_x.round() as i64 + sx as i64;
                    if dx < 0 || dx >= w as i64 {
                        continue;
                    }
                    let si = ((sy * tile.width + sx) * 4) as usize;
                    let di = ((dy as u32 * w + dx as u32) * 4) as usize;
                    out[di..di + 4].copy_from_slice(&tile.rgba[si..si + 4]);
                }
            }
        }
        out
    }

    fn px(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn boolean_op_subtract_and_aligned_strokes_render_via_walker() {
        let mut scene = SceneStore::default();
        let bool_id = scene.insert_root(VectorNode::new(
            VectorNodeId(0),
            "Cutout",
            NodeKind::BooleanOp {
                op: BoolOpKind::Subtract,
            },
        ));
        let outer_id = scene.alloc_id();
        let outer = VectorNode {
            transform: NodeTransform {
                x: 20.0,
                y: 20.0,
                width: 120.0,
                height: 120.0,
                ..NodeTransform::default()
            },
            fills: vec![VecPaint::solid(Color::from_rgba_f32(0.2, 0.6, 1.0, 1.0))],
            ..VectorNode::new(outer_id, "Outer", NodeKind::Rect { corners: Corners::default() })
        };
        let hole_id = scene.alloc_id();
        let hole = VectorNode {
            transform: NodeTransform {
                x: 50.0,
                y: 50.0,
                width: 60.0,
                height: 60.0,
                ..NodeTransform::default()
            },
            ..VectorNode::new(hole_id, "Hole", NodeKind::Rect { corners: Corners::default() })
        };
        scene.insert_child(bool_id, outer, None).unwrap();
        scene.insert_child(bool_id, hole, None).unwrap();
        if let Some(bn) = scene.get_mut(bool_id) {
            bn.transform = NodeTransform {
                width: 160.0,
                height: 160.0,
                ..NodeTransform::default()
            };
            bn.fills = vec![VecPaint::solid(Color::from_rgba_f32(0.2, 0.6, 1.0, 1.0))];
            bn.strokes = vec![VecPaint::solid(Color::from_rgba_f32(1.0, 1.0, 1.0, 1.0))];
            bn.stroke = StrokeProps {
                weight: 4.0,
                align: StrokeAlign::Outside,
                ..StrokeProps::default()
            };
        }

        let buf = render_scene(&scene, bool_id, 160, 160, None);
        // Center hole must be transparent (subtracted), rim filled blue, outside stroke white.
        assert_eq!(px(&buf, 160, 80, 80)[3], 0, "subtract hole should be empty");
        let rim = px(&buf, 160, 35, 80);
        assert!(rim[2] > 200 && rim[3] == 255, "expected blue cutout rim, got {rim:?}");
        let out_stroke = px(&buf, 160, 18, 80);
        assert!(out_stroke[0] > 200 && out_stroke[3] > 200, "expected white outside stroke, got {out_stroke:?}");

        // Exercise per-side weights, arrowheads, width profile, and dynamic wobble.
        let mut s2 = SceneStore::default();
        let rect_id = s2.insert_root(VectorNode {
            transform: NodeTransform {
                x: 20.0,
                y: 20.0,
                width: 100.0,
                height: 80.0,
                ..NodeTransform::default()
            },
            strokes: vec![VecPaint::solid(Color::from_rgba_f32(1.0, 0.4, 0.2, 1.0))],
            stroke: StrokeProps {
                weight: 6.0,
                per_side: Some(PerSideWeight {
                    top: 10.0,
                    right: 2.0,
                    bottom: 4.0,
                    left: 6.0,
                }),
                align: StrokeAlign::Inside,
                start_cap: StrokeCap::ArrowLines,
                end_cap: StrokeCap::Diamond,
                width_profile: Some(WidthProfile {
                    stops: vec![
                        WidthStop { t: 0.0, width_ratio: 0.5 },
                        WidthStop { t: 0.5, width_ratio: 1.5 },
                        WidthStop { t: 1.0, width_ratio: 0.5 },
                    ],
                }),
                dynamic_stroke: Some(DynamicStroke {
                    frequency: 4.0,
                    amplitude: 1.5,
                    seed: 7,
                }),
                ..StrokeProps::default()
            },
            ..VectorNode::new(VectorNodeId(0), "FancyStroke", NodeKind::Rect { corners: Corners::default() })
        });
        let sbuf = render_scene(&s2, rect_id, 160, 140, None);
        assert!(sbuf.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }

    #[test]
    fn four_gradients_pattern_source_node_and_safe_blend_modes_render() {
        let mut scene = SceneStore::default();
        let root = scene.insert_root(VectorNode {
            transform: NodeTransform {
                width: 240.0,
                height: 160.0,
                ..NodeTransform::default()
            },
            ..VectorNode::new(VectorNodeId(0), "Root", NodeKind::Group)
        });
        let pat_src = scene.insert_root(VectorNode {
            transform: NodeTransform {
                x: 0.0,
                y: 0.0,
                width: 16.0,
                height: 16.0,
                ..NodeTransform::default()
            },
            fills: vec![VecPaint::solid(Color::from_rgba_f32(0.9, 0.2, 0.6, 1.0))],
            visible: true,
            ..VectorNode::new(VectorNodeId(0), "PatSrc", NodeKind::Rect { corners: Corners::default() })
        });

        for (i, kind) in [
            GradientKind::Linear,
            GradientKind::Radial,
            GradientKind::Angular,
            GradientKind::Diamond,
        ]
        .into_iter()
        .enumerate()
        {
            let gid = scene.alloc_id();
            let node = VectorNode {
                transform: NodeTransform {
                    x: (i as f64) * 60.0,
                    y: 0.0,
                    width: 56.0,
                    height: 56.0,
                    ..NodeTransform::default()
                },
                blend: if i == 2 {
                    VectorBlendMode::Overlay
                } else if i == 3 {
                    VectorBlendMode::HardLight
                } else {
                    VectorBlendMode::Normal
                },
                fills: vec![VecPaint {
                    visible: true,
                    opacity: 1.0,
                    blend: VectorBlendMode::Normal,
                    palette_slot: None,
                    kind: PaintKind::Gradient(GradientPaint {
                        kind,
                        stops: vec![
                            GradientStop {
                                position: 0.0,
                                color: Color::from_rgba_f32(1.0, 0.0, 0.0, 1.0),
                            },
                            GradientStop {
                                position: 1.0,
                                color: Color::from_rgba_f32(0.0, 0.0, 1.0, 1.0),
                            },
                        ],
                        handles: GradientHandles::default(),
                    }),
                }],
                ..VectorNode::new(gid, "Grad", NodeKind::Rect { corners: Corners::default() })
            };
            scene.insert_child(root, node, None).unwrap();
        }

        // Source-node pattern fill + missing image paint (safe no-op) + filters hash coverage.
        let pid = scene.alloc_id();
        let pat_node = VectorNode {
            transform: NodeTransform {
                x: 0.0,
                y: 64.0,
                width: 80.0,
                height: 80.0,
                ..NodeTransform::default()
            },
            fills: vec![
                VecPaint {
                    visible: true,
                    opacity: 1.0,
                    blend: VectorBlendMode::Normal,
                    palette_slot: None,
                    kind: PaintKind::Pattern(PatternPaint {
                        source_node_id: Some(pat_src.0),
                        asset_path: None,
                        tile_type: PatternTileType::BrickHorizontal,
                        scale: 1.0,
                        spacing: [2.0, 2.0],
                        rotation_deg: 0.0,
                    }),
                },
                VecPaint {
                    visible: true,
                    opacity: 0.5,
                    blend: VectorBlendMode::Normal,
                    palette_slot: None,
                    kind: PaintKind::Image(ImagePaint {
                        asset_path: String::new(),
                        scale_mode: ImageScaleMode::Fill,
                        crop_rect: None,
                        tile_scale: 1.0,
                        rotation_deg: 0.0,
                        filters: ImageFilters::default(),
                    }),
                },
            ],
            ..VectorNode::new(pid, "PatNode", NodeKind::Rect { corners: Corners::default() })
        };
        scene.insert_child(root, pat_node, None).unwrap();
        let buf = render_scene(&scene, root, 240, 160, None);
        assert!(px(&buf, 240, 10, 28)[3] > 200);
        assert!(px(&buf, 240, 70, 28)[3] > 200);
        assert!(px(&buf, 240, 148, 28)[3] > 200);
        assert!(px(&buf, 240, 208, 28)[3] > 200);
        assert!(px(&buf, 240, 8, 72)[0] > 180 && px(&buf, 240, 8, 72)[3] > 200);
    }

    #[test]
    fn rich_text_outlines_gradients_decorations_and_effects_render() {
        let mut scene = SceneStore::default();
        let mut data = VectorTextData {
            characters: "Hi 😀!".to_string(),
            ..VectorTextData::default()
        };
        data.base_style.font_size = 42.0;
        data.base_style.line_height = 1.2;
        data.base_style.decoration = TextDecoration::Underline;
        data.runs.push(StyleRun {
            start: 0,
            end: 2,
            style: RunStyle {
                font_size: 46.0,
                font_weight: 700,
                fills: vec![VecPaint {
                    visible: true,
                    opacity: 1.0,
                    blend: VectorBlendMode::Normal,
                    palette_slot: None,
                    kind: PaintKind::Gradient(GradientPaint {
                        kind: GradientKind::Linear,
                        stops: vec![
                            GradientStop {
                                position: 0.0,
                                color: Color::from_rgba_f32(1.0, 0.2, 0.2, 1.0),
                            },
                            GradientStop {
                                position: 1.0,
                                color: Color::from_rgba_f32(0.2, 0.4, 1.0, 1.0),
                            },
                        ],
                        handles: GradientHandles::default(),
                    }),
                }],
                ..RunStyle::default()
            },
        });
        let tid = scene.insert_root(VectorNode {
            transform: NodeTransform {
                x: 16.0,
                y: 20.0,
                width: 300.0,
                height: 80.0,
                ..NodeTransform::default()
            },
            effects: vec![Effect::new(
                "t-shadow",
                EffectKind::DropShadow {
                    color: Color::from_rgba_f32(0.0, 0.0, 0.0, 0.6),
                    offset_x: 3.0,
                    offset_y: 4.0,
                    blur: 4.0,
                    spread: 0.0,
                    show_behind_transparent: false,
                },
            )],
            ..VectorNode::new(VectorNodeId(0), "RichText", NodeKind::Text { data })
        });
        let buf = render_scene(&scene, tid, 320, 120, None);
        let opaque = buf.as_chunks::<4>().0.iter().filter(|p| p[3] > 100).count();
        assert!(opaque > 200, "expected rich outlined text pixels, got {opaque}");
    }

    #[test]
    fn all_eight_effects_and_within_scene_underlay_blur_render() {
        let mut scene = SceneStore::default();
        let root = scene.insert_root(VectorNode {
            transform: NodeTransform {
                width: 240.0,
                height: 160.0,
                ..NodeTransform::default()
            },
            ..VectorNode::new(VectorNodeId(0), "FxRoot", NodeKind::Group)
        });
        // High-contrast sibling stripes behind frosted BackgroundBlur/Glass card.
        let left_id = scene.alloc_id();
        let left_bar = VectorNode {
            transform: NodeTransform {
                x: 0.0,
                y: 0.0,
                width: 120.0,
                height: 160.0,
                ..NodeTransform::default()
            },
            fills: vec![VecPaint::solid(Color::from_rgba_f32(1.0, 0.0, 0.0, 1.0))],
            ..VectorNode::new(left_id, "RedHalf", NodeKind::Rect { corners: Corners::default() })
        };
        let right_id = scene.alloc_id();
        let right_bar = VectorNode {
            transform: NodeTransform {
                x: 120.0,
                y: 0.0,
                width: 120.0,
                height: 160.0,
                ..NodeTransform::default()
            },
            fills: vec![VecPaint::solid(Color::from_rgba_f32(0.0, 0.0, 1.0, 1.0))],
            ..VectorNode::new(right_id, "BlueHalf", NodeKind::Rect { corners: Corners::default() })
        };
        let card_id = scene.alloc_id();
        let card = VectorNode {
            transform: NodeTransform {
                x: 80.0,
                y: 40.0,
                width: 80.0,
                height: 80.0,
                ..NodeTransform::default()
            },
            fills: vec![VecPaint::solid(Color::from_rgba_f32(1.0, 1.0, 1.0, 0.1))],
            effects: vec![
                Effect::new("bg", EffectKind::BackgroundBlur { radius: 18.0, progressive: None }),
                Effect::new(
                    "gl",
                    EffectKind::Glass {
                        refraction: 0.4,
                        dispersion: 0.2,
                        depth: 0.5,
                        frost: 0.3,
                        specular: 0.5,
                    },
                ),
                Effect::new(
                    "sh",
                    EffectKind::DropShadow {
                        color: Color::from_rgba_f32(0.0, 0.0, 0.0, 0.5),
                        offset_x: 0.0,
                        offset_y: 4.0,
                        blur: 6.0,
                        spread: 0.0,
                        show_behind_transparent: false,
                    },
                ),
                Effect::new(
                    "is",
                    EffectKind::InnerShadow {
                        color: Color::from_rgba_f32(1.0, 1.0, 1.0, 0.3),
                        offset_x: 0.0,
                        offset_y: 2.0,
                        blur: 3.0,
                        spread: 0.0,
                    },
                ),
                Effect::new("ns", EffectKind::Noise { intensity: 0.1, scale: 1.0, monochrome: true, seed: 42 }),
                Effect::new("tx", EffectKind::Texture { strength: 0.1, scale: 2.0, angle_deg: 20.0, seed: 9 }),
                Effect::new("lb", EffectKind::LayerBlur { radius: 1.0, progressive: None }),
                Effect::new("sd", EffectKind::Shader { shader_id: "vignette".into(), params: BTreeMap::new() }),
            ],
            ..VectorNode::new(card_id, "GlassCard", NodeKind::Rect { corners: Corners::default() })
        };
        scene.insert_child(root, left_bar, None).unwrap();
        scene.insert_child(root, right_bar, None).unwrap();
        scene.insert_child(root, card, None).unwrap();
        assert!(effects::subtree_needs_stage_underlay(&scene, root));
        let buf = render_scene(&scene, root, 240, 160, None);
        // Right across x=120 inside the glass card, red & blue blurred together!
        let mid = px(&buf, 240, 120, 80);
        assert!(mid[0] > 40 && mid[2] > 40 && mid[3] == 255, "expected blurred purple blend across seam, got {mid:?}");
    }

    #[test]
    fn compute_node_hash_tracks_vector_region_edits() {
        use anakot_vector::{VectorRegion, VectorSegment, VectorVertex};
        let mut net = VectorNetwork {
            vertices: vec![
                VectorVertex { x: 0.0, y: 0.0, ..VectorVertex::default() },
                VectorVertex { x: 50.0, y: 0.0, ..VectorVertex::default() },
                VectorVertex { x: 50.0, y: 50.0, ..VectorVertex::default() },
            ],
            segments: vec![
                VectorSegment { start: 0, end: 1, tangent_start: [0.0, 0.0], tangent_end: [0.0, 0.0] },
                VectorSegment { start: 1, end: 2, tangent_start: [0.0, 0.0], tangent_end: [0.0, 0.0] },
                VectorSegment { start: 2, end: 0, tangent_start: [0.0, 0.0], tangent_end: [0.0, 0.0] },
            ],
            regions: vec![VectorRegion {
                winding_rule: WindingRule::NonZero,
                loops: vec![vec![0, 1, 2]],
                fills: vec![VecPaint::solid(Color::from_rgba8(255, 0, 0, 255))],
            }],
        };
        let base_node = VectorNode::new(VectorNodeId(1), "Net", NodeKind::Vector { network: net.clone() });
        let h_base = compute_node_hash(&base_node);

        net.regions[0].winding_rule = WindingRule::EvenOdd;
        let h_winding = compute_node_hash(&VectorNode::new(
            VectorNodeId(1),
            "Net",
            NodeKind::Vector { network: net.clone() },
        ));
        assert_ne!(h_base, h_winding, "winding_rule edit must invalidate node hash");

        net.regions[0].fills = vec![VecPaint::solid(Color::from_rgba8(0, 255, 0, 255))];
        let h_fill = compute_node_hash(&VectorNode::new(
            VectorNodeId(1),
            "Net",
            NodeKind::Vector { network: net.clone() },
        ));
        assert_ne!(h_winding, h_fill, "region fill edit must invalidate node hash");

        net.regions[0].loops = vec![vec![0, 2, 1]];
        let h_loops = compute_node_hash(&VectorNode::new(
            VectorNodeId(1),
            "Net",
            NodeKind::Vector { network: net },
        ));
        assert_ne!(h_fill, h_loops, "region loop edit must invalidate node hash");
    }
}

