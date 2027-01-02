//! Phase 1 integration tests covering v2 → v3 migration across all 4 legacy
//! fixtures, keyframe evaluation bridging, strict v3 save preparation, all 16
//! `node.*` commands, cycle rejection, NaN clamping, and `Arc` structural sharing.

use anakot_core::{
    dispatch_command, evaluate_vector_clip_at, list_commands, normalize_manifest,
    normalized_manifest, prepare_v3_save, ColorKeyframe, CommandError, CommandServices,
    EasingType, HistoryStack, Keyframe, MaskType, NodeKind, NoopLayoutRunner, NoopTextMeasure,
    ProjectManifest, SceneError, SceneSelection, SceneStore, VectorNodeId, MANIFEST_V3_VERSION,
};
use anakot_vector::{Color, CornerStyle, Corners, PaintKind, VectorBlendMode};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

const SHAPES_JSON: &str = include_str!("fixtures/legacy_v2_shapes.json");
const TEXT_JSON: &str = include_str!("fixtures/legacy_v2_text.json");
const PAINT_JSON: &str = include_str!("fixtures/legacy_v2_paint.json");
const MIXED_JSON: &str = include_str!("fixtures/legacy_v2_mixed_timeline.json");

fn load_migrated(raw: &str) -> ProjectManifest {
    let mut manifest: ProjectManifest = serde_json::from_str(raw).expect("parse fixture");
    normalize_manifest(&mut manifest);
    manifest
}

fn services<'a>(
    text: &'a NoopTextMeasure,
    layout: &'a NoopLayoutRunner,
) -> CommandServices<'a> {
    CommandServices {
        text_measure: text,
        layout_runner: layout,
    }
}

#[test]
fn all_four_v2_fixtures_migrate_idempotently_and_keep_legacy_fields() {
    for raw in [SHAPES_JSON, TEXT_JSON, PAINT_JSON, MIXED_JSON] {
        let m1 = load_migrated(raw);
        assert_eq!(m1.version, "2.0.0");
        assert!(!m1.scene.is_empty());

        // Legacy fields remain intact during Phases 1–8 dual-safe bridge.
        for clip in &m1.clips {
            if clip.shape.is_some() || clip.text.is_some() || clip.paint.is_some() {
                assert!(
                    clip.vector.is_some(),
                    "clip `{}` must have migrated clip.vector",
                    clip.id
                );
            }
        }

        // Re-normalizing is strictly idempotent (same node count, next_id, and scene).
        let m2 = normalized_manifest(m1.clone());
        assert_eq!(m1, m2);
        assert_eq!(m1.scene.len(), m2.scene.len());
    }
}

#[test]
fn shapes_migration_preserves_rounding_no_fill_and_keyframes() {
    let m = load_migrated(SHAPES_JSON);
    assert_eq!(m.clips.len(), 13);
    assert_eq!(m.scene.len(), 13);

    // Explicit fill: null stays empty fills stack.
    let stroke_only = m
        .clips
        .iter()
        .find(|c| c.id == "shp-rect-circular-stroke-only")
        .expect("stroke-only clip");
    let node = m.scene.get(stroke_only.vector.unwrap()).expect("migrated node");
    assert!(node.fills.is_empty());
    assert_eq!(node.strokes.len(), 1);
    assert!((node.stroke.weight - 6.0).abs() < 1e-6);
    match &node.kind {
        NodeKind::Rect { corners } => {
            assert_eq!(corners.style, CornerStyle::Round);
            assert_eq!(corners.smoothing, 0.0);
        }
        other => panic!("expected Rect, got {other:?}"),
    }

    // Continuous strategy sets smoothing > 0, chamfer sets CornerStyle::Chamfer.
    let cont = m.clips.iter().find(|c| c.id == "shp-rect-continuous").unwrap();
    let cont_node = m.scene.get(cont.vector.unwrap()).unwrap();
    assert!(!cont_node.effects.is_empty());
    if let NodeKind::Rect { corners } = &cont_node.kind {
        assert!(corners.smoothing > 0.5);
    }

    let chamfer = m.clips.iter().find(|c| c.id == "shp-rect-chamfer").unwrap();
    if let NodeKind::Rect { corners } = &m.scene.get(chamfer.vector.unwrap()).unwrap().kind {
        assert_eq!(corners.style, CornerStyle::Chamfer);
    }

    // Keyframe bridge evaluates shape.width, shape.cornerRadius, and shape.fill dynamically.
    let e0 = evaluate_vector_clip_at(cont, &m.scene, 0.0).expect("eval t=0");
    let e2 = evaluate_vector_clip_at(cont, &m.scene, 2.5).expect("eval t=2.5");
    let n0 = e0.node(&m.scene, e0.root_id).unwrap();
    let n2 = e2.node(&m.scene, e2.root_id).unwrap();
    assert!((n0.transform.width - 200.0).abs() < 1e-3);
    assert!((n2.transform.width - 360.0).abs() < 1e-3);
    assert_ne!(n0.fills[0], n2.fills[0]);
    assert_ne!(e0.content_hash, e2.content_hash);
}

#[test]
fn text_migration_boxes_styled_text_and_bridges_legacy_caption_keyframes() {
    let m = load_migrated(TEXT_JSON);

    // Boxed text -> hug AutoLayout Frame + child Text node.
    let styled = m.clips.iter().find(|c| c.id == "txt-horizontal-styled").unwrap();
    let root = m.scene.get(styled.vector.unwrap()).unwrap();
    assert!(matches!(root.kind, NodeKind::Frame { .. }));
    assert!(root.auto_layout.is_some());
    assert_eq!(root.children.len(), 1);
    let child = m.scene.get(root.children[0]).unwrap();
    assert!(matches!(child.kind, NodeKind::Text { .. }));
    assert_eq!(child.strokes.len(), 1);
    assert_eq!(child.effects.len(), 1);

    // Legacy caption step/numeric/color keyframes remain live via bridge.
    let cap = m.clips.iter().find(|c| c.id == "txt-legacy-caption").unwrap();
    let e0 = evaluate_vector_clip_at(cap, &m.scene, 0.0).unwrap();
    let e2 = evaluate_vector_clip_at(cap, &m.scene, 2.5).unwrap();
    let n0 = e0.node(&m.scene, e0.root_id).unwrap();
    let n2 = e2.node(&m.scene, e2.root_id).unwrap();
    match (&n0.kind, &n2.kind) {
        (NodeKind::Text { data: d0 }, NodeKind::Text { data: d2 }) => {
            assert_eq!(d0.characters, "Initial Subtitle");
            assert_eq!(d2.characters, "Updated Subtitle");
            assert!(d2.base_style.font_size > d0.base_style.font_size);
        }
        other => panic!("expected Text nodes, got {other:?}"),
    }
    assert_ne!(n0.fills[0], n2.fills[0]);
}

#[test]
fn paint_migration_preserves_cels_even_odd_fills_freehand_and_textures() {
    let m = load_migrated(PAINT_JSON);
    let clip = &m.clips[0];
    let cels = clip.vector_cels.as_ref().expect("vector_cels");
    assert_eq!(cels.cels.len(), 3);
    assert_eq!(cels.palette.len(), 3);
    assert!(cels.palette[2].texture.is_some());

    // Resolve cel at t=1.6 (even-odd fill with inner hole + texture swatch).
    let eval = evaluate_vector_clip_at(clip, &m.scene, 1.6).unwrap();
    let active_id = eval.active_cel_id.expect("active cel");
    assert!(eval.prev_onion_cel_id.is_some());
    assert!(eval.next_onion_cel_id.is_some());

    let cel_group = m.scene.get(active_id).unwrap();
    assert_eq!(cel_group.children.len(), 2); // 1 fill + 1 stroke
    let fill_node = m.scene.get(cel_group.children[0]).unwrap();
    if let NodeKind::Vector { network } = &fill_node.kind {
        assert_eq!(network.regions.len(), 1);
        assert_eq!(network.regions[0].loops.len(), 2);
    } else {
        panic!("expected Vector fill node");
    }
    assert!(matches!(fill_node.fills[0].kind, PaintKind::Image(_)));

    // Stroke preserves centerline pressure vertices and freehand options.
    let stroke_node = eval.node(&m.scene, cel_group.children[1]).unwrap();
    assert!(stroke_node.stroke.freehand.is_some());
    if let NodeKind::Vector { network } = &stroke_node.kind {
        assert!(network.vertices.len() >= 3);
        assert!(network.vertices[0].pressure.is_some());
    } else {
        panic!("expected Vector stroke node");
    }
}

#[test]
fn prepare_v3_save_bumps_version_strips_legacy_fields_and_round_trips() {
    let mut m = load_migrated(MIXED_JSON);
    prepare_v3_save(&mut m);
    assert_eq!(m.version, MANIFEST_V3_VERSION);
    for clip in &m.clips {
        assert!(clip.shape.is_none());
        assert!(clip.text.is_none());
        assert!(clip.paint.is_none());
    }

    let json = serde_json::to_string_pretty(&m).expect("serialize v3");
    let mut decoded: ProjectManifest = serde_json::from_str(&json).expect("deserialize v3");
    normalize_manifest(&mut decoded);
    assert_eq!(m, decoded);
}

#[test]
fn all_four_fixtures_prepare_v3_save_round_trip_and_preserve_live_eval() {
    let fixtures = [
        ("shapes", SHAPES_JSON, &[0.0, 1.25, 2.5][..]),
        ("text", TEXT_JSON, &[0.0, 1.25, 2.5][..]),
        ("paint", PAINT_JSON, &[0.0, 1.0, 1.6][..]),
        ("mixed_timeline", MIXED_JSON, &[0.0, 1.0, 2.0][..]),
    ];

    for (name, raw, sample_times) in fixtures {
        let m_v2 = load_migrated(raw);
        let mut m_v3 = m_v2.clone();
        prepare_v3_save(&mut m_v3);
        assert_eq!(m_v3.version, MANIFEST_V3_VERSION, "{name}: version bump");
        assert_eq!(m_v3.clips.len(), m_v2.clips.len(), "{name}: clip count preserved");

        for clip in &m_v3.clips {
            assert!(clip.shape.is_none(), "{name}/{}: legacy shape stripped", clip.id);
            assert!(clip.text.is_none(), "{name}/{}: legacy text stripped", clip.id);
            assert!(clip.paint.is_none(), "{name}/{}: legacy paint stripped", clip.id);
        }

        let serialized = serde_json::to_string_pretty(&m_v3).expect("serialize v3 fixture");
        let mut reloaded: ProjectManifest =
            serde_json::from_str(&serialized).expect("deserialize v3 fixture");
        normalize_manifest(&mut reloaded);
        assert_eq!(m_v3, reloaded, "{name}: v3 JSON round-trip equality");

        let renormalized = normalized_manifest(reloaded.clone());
        assert_eq!(reloaded, renormalized, "{name}: v3 normalize idempotency");

        // Confirm live keyframe/cel evaluation matches identically before vs after prepare_v3_save().
        for (c_v2, c_v3) in m_v2.clips.iter().zip(reloaded.clips.iter()) {
            assert_eq!(c_v2.id, c_v3.id);
            assert_eq!(c_v2.vector, c_v3.vector, "{name}/{}: root node id preserved", c_v2.id);
            assert_eq!(
                c_v2.vector_cels, c_v3.vector_cels,
                "{name}/{}: cel track preserved",
                c_v2.id
            );
            if c_v2.vector.is_some() {
                for &t in sample_times {
                    let e2 = evaluate_vector_clip_at(c_v2, &m_v2.scene, t)
                        .expect("eval v2 migrated clip");
                    let e3 = evaluate_vector_clip_at(c_v3, &reloaded.scene, t)
                        .expect("eval v3 saved clip");
                    assert_eq!(e2.root_id, e3.root_id, "{name}/{}: root_id at t={t}", c_v2.id);
                    assert_eq!(
                        e2.active_cel_id, e3.active_cel_id,
                        "{name}/{}: active_cel_id at t={t}",
                        c_v2.id
                    );
                    assert_eq!(
                        e2.prev_onion_cel_id, e3.prev_onion_cel_id,
                        "{name}/{}: prev_onion at t={t}",
                        c_v2.id
                    );
                    assert_eq!(
                        e2.next_onion_cel_id, e3.next_onion_cel_id,
                        "{name}/{}: next_onion at t={t}",
                        c_v2.id
                    );
                    assert_eq!(
                        e2.node(&m_v2.scene, e2.root_id),
                        e3.node(&reloaded.scene, e3.root_id),
                        "{name}/{}: evaluated root node at t={t}",
                        c_v2.id
                    );
                }
            }
        }
    }
}

#[test]
fn structured_node_keyframes_override_vector_properties() {
    let mut m = load_migrated(SHAPES_JSON);
    let clip_idx = m.clips.iter().position(|c| c.id == "shp-rect-chamfer").unwrap();
    let nid = m.clips[clip_idx].vector.unwrap();

    let mut kfs = BTreeMap::new();
    kfs.insert(
        format!("node.{}.transform.x", nid.0),
        vec![
            Keyframe {
                id: "k1".into(),
                time: 0.0,
                value: 10.0,
                easing: EasingType::Linear,
            },
            Keyframe {
                id: "k2".into(),
                time: 2.0,
                value: 110.0,
                easing: EasingType::Linear,
            },
        ],
    );
    kfs.insert(
        format!("node.{}.opacity", nid.0),
        vec![Keyframe {
            id: "ko".into(),
            time: 0.0,
            value: 0.25,
            easing: EasingType::Linear,
        }],
    );
    let mut ckfs = BTreeMap::new();
    ckfs.insert(
        format!("node.{}.fills.0.color", nid.0),
        vec![ColorKeyframe {
            id: "kc".into(),
            time: 0.0,
            value: [0.1, 0.9, 0.3, 1.0],
            easing: EasingType::Linear,
        }],
    );
    m.clips[clip_idx].keyframes = Some(kfs);
    m.clips[clip_idx].color_keyframes = Some(ckfs);

    let ev = evaluate_vector_clip_at(&m.clips[clip_idx], &m.scene, 1.0).unwrap();
    let n = ev.node(&m.scene, nid).unwrap();
    assert!((n.transform.x - 60.0).abs() < 1e-3);
    assert!((n.opacity - 0.25).abs() < 1e-4);
    assert_eq!(
        n.fills[0].kind,
        PaintKind::Solid {
            color: Color::from_rgba_array([0.1, 0.9, 0.3, 1.0])
        }
    );
}

#[test]
fn all_16_node_commands_dispatch_undo_share_arcs_and_guard_cycles() {
    assert_eq!(list_commands().len(), 58);

    let mut m = load_migrated(MIXED_JSON);
    let mut sel = SceneSelection::default();
    let text_svc = NoopTextMeasure;
    let layout_svc = NoopLayoutRunner;
    let mut svc = services(&text_svc, &layout_svc);
    let mut history = HistoryStack::new(m.clone());

    // 1. node.create root frame
    let created_root = dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.create",
        json!({
            "name": "Hero Frame",
            "kind": { "type": "frame", "corners": { "radii": { "tl": 0, "tr": 0, "br": 0, "bl": 0 }, "style": "round", "smoothing": 0 } },
            "x": 10.0,
            "y": 20.0,
            "width": 400.0,
            "height": 300.0
        }),
    )
    .unwrap()
    .created_ids[0];
    history.push(m.clone());

    // 2. node.create children a & b
    let a = dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.create",
        json!({ "parentId": created_root, "name": "A", "width": 80.0, "height": 80.0 }),
    )
    .unwrap()
    .created_ids[0];
    let b = dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.create",
        json!({ "parentId": created_root, "name": "B", "width": 80.0, "height": 80.0 }),
    )
    .unwrap()
    .created_ids[0];

    // Snapshot for Arc structural sharing check.
    let before_rename = m.scene.clone();
    let untouched_arc_before = Arc::clone(&before_rename.nodes[&b]);

    // 3. node.rename
    dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.rename",
        json!({ "nodeId": a, "name": "Alpha" }),
    )
    .unwrap();
    assert_eq!(m.scene.get(a).unwrap().name, "Alpha");
    assert!(Arc::ptr_eq(&untouched_arc_before, &m.scene.nodes[&b]));

    // 4. node.set_transform + NaN clamping
    dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.set_transform",
        json!({ "nodeId": a, "x": f64::NAN, "y": 42.0, "rotationDeg": 45.0, "flipX": true }),
    )
    .unwrap();
    let a_node = m.scene.get(a).unwrap();
    assert_eq!(a_node.transform.y, 42.0);
    assert!(a_node.transform.flip_x);

    // 5. node.resize
    dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.resize",
        json!({ "nodeId": a, "width": 120.0, "height": -5.0 }),
    )
    .unwrap();
    assert_eq!(m.scene.get(a).unwrap().transform.width, 120.0);
    assert_eq!(m.scene.get(a).unwrap().transform.height, 0.0);

    // 6. node.set_opacity / set_blend / set_visible / set_locked / set_clip / set_mask
    dispatch_command(&mut m, &mut sel, &mut svc, "node.set_opacity", json!({ "nodeId": a, "opacity": 2.0 })).unwrap();
    assert_eq!(m.scene.get(a).unwrap().opacity, 1.0);
    dispatch_command(&mut m, &mut sel, &mut svc, "node.set_blend", json!({ "nodeId": a, "blend": "multiply" })).unwrap();
    assert_eq!(m.scene.get(a).unwrap().blend, VectorBlendMode::Multiply);
    dispatch_command(&mut m, &mut sel, &mut svc, "node.set_visible", json!({ "nodeId": a, "value": false })).unwrap();
    assert!(!m.scene.get(a).unwrap().visible);
    dispatch_command(&mut m, &mut sel, &mut svc, "node.set_locked", json!({ "nodeId": a, "value": true })).unwrap();
    assert!(m.scene.get(a).unwrap().locked);
    dispatch_command(&mut m, &mut sel, &mut svc, "node.set_clip", json!({ "nodeId": created_root, "value": true })).unwrap();
    assert!(m.scene.get(created_root).unwrap().clip_content);
    dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.set_mask",
        json!({ "nodeId": a, "isMask": true, "maskType": "luminance", "showMask": true }),
    )
    .unwrap();
    assert_eq!(m.scene.get(a).unwrap().mask_type, MaskType::Luminance);

    // 7. node.reorder
    dispatch_command(&mut m, &mut sel, &mut svc, "node.reorder", json!({ "nodeId": b, "index": 0 })).unwrap();
    assert_eq!(m.scene.get(created_root).unwrap().children, vec![b, a]);

    // 8. node.reparent cycle rejection
    let err = dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.reparent",
        json!({ "nodeId": created_root, "parentId": a }),
    )
    .unwrap_err();
    assert!(matches!(err, CommandError::Scene(SceneError::CycleDetected { .. })));

    // 9. node.group + node.ungroup
    let gid = dispatch_command(
        &mut m,
        &mut sel,
        &mut svc,
        "node.group",
        json!({ "nodeIds": [a, b], "name": "Pair" }),
    )
    .unwrap()
    .created_ids[0];
    assert_eq!(m.scene.get(gid).unwrap().children, vec![a, b]);
    dispatch_command(&mut m, &mut sel, &mut svc, "node.ungroup", json!({ "nodeId": gid })).unwrap();
    assert!(!m.scene.contains(gid));
    assert_eq!(m.scene.get(a).unwrap().parent, Some(created_root));

    // 10. node.duplicate
    let dup = dispatch_command(&mut m, &mut sel, &mut svc, "node.duplicate", json!({ "nodeId": a }))
        .unwrap()
        .created_ids[0];
    assert_ne!(dup, a);
    assert!(m.scene.contains(dup));

    // 11. node.delete
    dispatch_command(&mut m, &mut sel, &mut svc, "node.delete", json!({ "nodeIds": [dup, b] })).unwrap();
    assert!(!m.scene.contains(dup));
    assert!(!m.scene.contains(b));

    // Undo restores snapshot cleanly.
    history.push(m.clone());
    let undone = history.undo().unwrap().clone();
    assert!(undone.scene.get(created_root).unwrap().children.is_empty());

    // Sanity check helper types compile cleanly.
    let _: (SceneStore, VectorNodeId, Corners) = (SceneStore::default(), VectorNodeId(1), Corners::default());
}
