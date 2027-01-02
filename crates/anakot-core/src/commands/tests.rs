//! Unit tests for `anakot_core::commands` organized by category submodule so
//! `tasks.md` cargo filters (`commands::tests::shape`, `::vector`, `::layout`, etc.) match.

use super::{dispatch_command, list_commands, CommandServices, SceneSelection};
use crate::project::ProjectManifest;
use crate::scene::layout_data::{
    AxisSizing, ConstraintAxis, LayoutGridKind, LayoutMode,
};
use crate::scene::node::{BoolOpKind, NodeKind, SceneStore, VectorNode, VectorNodeId};
use crate::scene::services::{
    LayoutRunOutcome, NoopLayoutRunner, NoopTextMeasure, SceneLayoutRunner, SceneTextMeasure,
};
use crate::scene::text_data::{
    TextAutoResize, TextDecoration, TextHorizontalAlign, TextListStyle, TextWrapStyle,
    VectorTextData,
};
use anakot_vector::{
    Color, CornerStyle, Corners, HandleMirroring, Paint, PaintKind, StrokeAlign, StrokeCap,
    StrokeJoin, VectorBlendMode, VectorNetwork,
};
use serde_json::json;
use std::cell::Cell;
use std::collections::HashSet;

fn empty_manifest() -> ProjectManifest {
    ProjectManifest {
        version: "3.0.0".to_string(),
        id: "test-project".to_string(),
        name: "Test".to_string(),
        root_dir: ".".to_string(),
        width: 1920,
        height: 1080,
        fps: 30.0,
        tracks: Vec::new(),
        clips: Vec::new(),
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
    }
}

fn noop_services<'a>(
    text: &'a NoopTextMeasure,
    layout: &'a NoopLayoutRunner,
) -> CommandServices<'a> {
    CommandServices {
        text_measure: text,
        layout_runner: layout,
    }
}

fn add_node(m: &mut ProjectManifest, name: &str, kind: NodeKind, w: f64, h: f64) -> VectorNodeId {
    let id = m.scene.alloc_id();
    let mut node = VectorNode::new(id, name, kind);
    node.transform.width = w;
    node.transform.height = h;
    m.scene.insert_root(node)
}

#[derive(Default)]
struct CountingLayoutRunner {
    calls: Cell<usize>,
    last_root: Cell<Option<VectorNodeId>>,
}

impl SceneLayoutRunner for CountingLayoutRunner {
    fn run_layout(
        &self,
        _scene: &mut SceneStore,
        root_id: VectorNodeId,
        _text_measure: &dyn SceneTextMeasure,
    ) -> LayoutRunOutcome {
        self.calls.set(self.calls.get() + 1);
        self.last_root.set(Some(root_id));
        LayoutRunOutcome {
            updated_nodes: vec![root_id],
        }
    }
}

#[test]
fn registry_contains_58_unique_commands() {
    let specs = list_commands();
    assert_eq!(specs.len(), 58);
    let mut seen = HashSet::new();
    for spec in specs {
        assert!(seen.insert(spec.id), "duplicate command id `{}`", spec.id);
    }
}

mod shape {
    use super::*;

    #[test]
    fn corners_arc_polygon_star_and_boolean_commands() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = noop_services(&ts, &ls);

        let rect = add_node(
            &mut m,
            "Rect",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            200.0,
            100.0,
        );
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.set_corners",
            json!({
                "nodeId": rect,
                "radius": 12.0,
                "tr": 1e12,
                "bl": -5.0,
                "style": "chamfer",
                "smoothing": 1.8
            }),
        )
        .unwrap();
        if let NodeKind::Rect { corners } = &m.scene.get(rect).unwrap().kind {
            assert_eq!(corners.radii.tl, 12.0);
            assert_eq!(corners.radii.tr, anakot_vector::MAX_COORD);
            assert_eq!(corners.radii.br, 12.0);
            assert_eq!(corners.radii.bl, 0.0);
            assert_eq!(corners.style, CornerStyle::Chamfer);
            assert_eq!(corners.smoothing, 1.0);
        } else {
            panic!("expected Rect");
        }

        let ellipse = add_node(
            &mut m,
            "Ellipse",
            NodeKind::Ellipse {
                arc_start_deg: 0.0,
                arc_sweep_deg: 360.0,
                inner_radius_ratio: 0.0,
            },
            100.0,
            100.0,
        );
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.set_ellipse_arc",
            json!({
                "nodeId": ellipse,
                "arcStartDeg": 450.0,
                "arcSweepDeg": 999.0,
                "innerRadiusRatio": 1.5
            }),
        )
        .unwrap();
        if let NodeKind::Ellipse {
            arc_start_deg,
            arc_sweep_deg,
            inner_radius_ratio,
        } = m.scene.get(ellipse).unwrap().kind
        {
            assert!((arc_start_deg - 90.0).abs() < 1e-6);
            assert!((arc_sweep_deg - 360.0).abs() < 1e-6);
            assert!((inner_radius_ratio - 0.99).abs() < 1e-6);
        } else {
            panic!("expected Ellipse");
        }

        let poly = add_node(
            &mut m,
            "Poly",
            NodeKind::Polygon {
                sides: 6,
                corners: Corners::default(),
            },
            80.0,
            80.0,
        );
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.set_polygon_sides",
            json!({ "nodeId": poly, "sides": 1 }),
        )
        .unwrap();
        assert!(matches!(
            m.scene.get(poly).unwrap().kind,
            NodeKind::Polygon { sides: 3, .. }
        ));
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.set_polygon_sides",
            json!({ "nodeId": poly, "sides": 500 }),
        )
        .unwrap();
        assert!(matches!(
            m.scene.get(poly).unwrap().kind,
            NodeKind::Polygon { sides: 128, .. }
        ));

        let star = add_node(
            &mut m,
            "Star",
            NodeKind::Star {
                points: 5,
                inner_radius_ratio: 0.45,
                corners: Corners::default(),
            },
            80.0,
            80.0,
        );
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.set_star",
            json!({ "nodeId": star, "points": 2, "innerRadiusRatio": 0.0 }),
        )
        .unwrap();
        if let NodeKind::Star {
            points,
            inner_radius_ratio,
            ..
        } = m.scene.get(star).unwrap().kind
        {
            assert_eq!(points, 3);
            assert!((inner_radius_ratio - 0.01).abs() < 1e-6);
        } else {
            panic!("expected Star");
        }

        // Style first child so boolean container inherits fill.
        m.scene.get_mut(rect).unwrap().fills = vec![Paint::solid(Color::from_rgba8(255, 0, 0, 255))];
        let bool_id = dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.boolean",
            json!({ "nodeIds": [rect, ellipse], "op": "subtract", "name": "Cutout" }),
        )
        .unwrap()
        .created_ids[0];
        let bnode = m.scene.get(bool_id).unwrap();
        assert_eq!(bnode.name, "Cutout");
        assert!(matches!(
            bnode.kind,
            NodeKind::BooleanOp {
                op: BoolOpKind::Subtract
            }
        ));
        assert_eq!(bnode.children, vec![rect, ellipse]);
        assert_eq!(bnode.fills.len(), 1);
        assert_eq!(sel.node_ids, vec![bool_id]);

        // Reject boolean with < 2 nodes.
        assert!(dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.boolean",
            json!({ "nodeIds": [poly], "op": "union" }),
        )
        .is_err());

        // Reject arc command on non-ellipse.
        assert!(dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.set_ellipse_arc",
            json!({ "nodeId": poly, "arcSweepDeg": 180.0 }),
        )
        .is_err());
    }

    #[test]
    fn flatten_and_outline_stroke_produce_vector_networks() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = noop_services(&ts, &ls);

        let a = add_node(
            &mut m,
            "A",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            100.0,
            100.0,
        );
        m.scene.get_mut(a).unwrap().fills = vec![Paint::solid(Color::from_rgba8(255, 80, 40, 255))];
        let b = add_node(
            &mut m,
            "B",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            100.0,
            100.0,
        );
        m.scene.get_mut(b).unwrap().transform.x = 50.0;

        let bool_id = dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.boolean",
            json!({ "nodeIds": [a, b], "op": "union" }),
        )
        .unwrap()
        .created_ids[0];

        let flat_out = dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.flatten",
            json!({ "nodeId": bool_id }),
        )
        .unwrap();
        assert_eq!(flat_out.removed_ids.len(), 2);
        assert!(!m.scene.contains(a));
        assert!(!m.scene.contains(b));
        if let NodeKind::Vector { network } = &m.scene.get(bool_id).unwrap().kind {
            assert!(!network.vertices.is_empty());
            assert!(!network.segments.is_empty());
        } else {
            panic!("expected flattened Vector node");
        }

        // Outline stroke converts an open Line stroke into a closed Vector fill.
        let line = add_node(&mut m, "Line", NodeKind::Line, 120.0, 20.0);
        // Reject when no stroke paint exists.
        assert!(dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.outline_stroke",
            json!({ "nodeId": line }),
        )
        .is_err());

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.add_stroke",
            json!({ "nodeId": line, "color": { "r": 0.1, "g": 0.6, "b": 0.9, "a": 1.0 } }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "stroke.set_props",
            json!({ "nodeId": line, "weight": 8.0, "startCap": "round", "endCap": "round" }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "shape.outline_stroke",
            json!({ "nodeId": line }),
        )
        .unwrap();
        let outlined = m.scene.get(line).unwrap();
        assert!(outlined.strokes.is_empty());
        assert_eq!(outlined.stroke.weight, 0.0);
        assert_eq!(outlined.fills.len(), 1);
        if let NodeKind::Vector { network } = &outlined.kind {
            assert!(network.vertices.len() >= 4);
            assert!(network.segments.len() >= 4);
        } else {
            panic!("expected Vector node after outline_stroke");
        }
    }
}

mod vector {
    use super::*;

    #[test]
    fn vector_network_crud_handle_mirroring_delete_remap_and_close() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = noop_services(&ts, &ls);

        let vid = add_node(
            &mut m,
            "Path",
            NodeKind::Vector {
                network: VectorNetwork::default(),
            },
            100.0,
            100.0,
        );

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.add_vertex",
            json!({ "nodeId": vid, "x": 0.0, "y": 0.0, "pressure": 1.5 }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.add_vertex",
            json!({
                "nodeId": vid,
                "x": 50.0,
                "y": 0.0,
                "connectFrom": 0,
                "handleMirroring": "angle_and_length"
            }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.add_vertex",
            json!({ "nodeId": vid, "x": 100.0, "y": 50.0, "connectFrom": 1 }),
        )
        .unwrap();

        // Set tangent on segment 0's end vertex (vertex 1); should mirror to segment 1's start.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.set_handles",
            json!({
                "nodeId": vid,
                "segmentIndex": 0,
                "tangentEnd": [-10.0, 0.0],
                "mirror": true
            }),
        )
        .unwrap();
        if let NodeKind::Vector { network } = &m.scene.get(vid).unwrap().kind {
            assert_eq!(network.vertices[0].pressure, Some(1.0));
            assert!((network.segments[1].tangent_start[0] - 10.0).abs() < 1e-6);
            assert!(network.segments[1].tangent_start[1].abs() < 1e-6);
        } else {
            panic!("expected Vector");
        }

        // Move vertex by delta and check handle_mirroring angle-only switch.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.move_vertex",
            json!({
                "nodeId": vid,
                "vertexIndex": 2,
                "dx": 10.0,
                "dy": -5.0,
                "handleMirroring": "angle",
                "pressure": null
            }),
        )
        .unwrap();
        if let NodeKind::Vector { network } = &m.scene.get(vid).unwrap().kind {
            assert!((network.vertices[2].x - 110.0).abs() < 1e-6);
            assert!((network.vertices[2].y - 45.0).abs() < 1e-6);
            assert_eq!(network.vertices[2].handle_mirroring, HandleMirroring::Angle);
            assert_eq!(network.vertices[2].pressure, None);
        }

        // Close path connects endpoints (2 -> 0).
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.close_path",
            json!({ "nodeId": vid }),
        )
        .unwrap();
        if let NodeKind::Vector { network } = &m.scene.get(vid).unwrap().kind {
            assert_eq!(network.segments.len(), 3);
        }

        // Replace with 4-vertex network with region, delete vertex 0, verify region remaps cleanly.
        let quad = VectorNetwork::from_polygon_loops(
            &[vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]],
            anakot_vector::WindingRule::NonZero,
            vec![Paint::solid(Color::WHITE)],
        );
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.set_network",
            json!({ "nodeId": vid, "network": quad }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "vector.delete_vertex",
            json!({ "nodeId": vid, "vertexIndex": 0 }),
        )
        .unwrap();
        if let NodeKind::Vector { network } = &m.scene.get(vid).unwrap().kind {
            assert_eq!(network.vertices.len(), 3);
            assert_eq!(network.segments.len(), 2);
            assert_eq!(network.regions.len(), 1);
            assert_eq!(network.regions[0].loops[0], vec![0, 1]);
        }
    }
}

mod paint {
    use super::*;

    #[test]
    fn fill_stroke_stack_and_eyedropper_sampling() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = noop_services(&ts, &ls);

        let src = add_node(
            &mut m,
            "Swatch",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            100.0,
            100.0,
        );
        m.scene.get_mut(src).unwrap().transform.x = 50.0;
        m.scene.get_mut(src).unwrap().transform.y = 50.0;

        let dst = add_node(
            &mut m,
            "Target",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            100.0,
            100.0,
        );
        m.scene.get_mut(dst).unwrap().transform.x = 200.0;

        // Add two fills to src, reorder, update opacity/blend, sample by coordinates and node.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.add_fill",
            json!({ "nodeId": src, "color": { "r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0 } }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.add_fill",
            json!({ "nodeId": src, "color": { "r": 0.0, "g": 0.0, "b": 1.0, "a": 1.0 } }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.reorder_fill",
            json!({ "nodeId": src, "fromIndex": 0, "toIndex": 1 }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.update_fill",
            json!({
                "nodeId": src,
                "index": 1,
                "opacity": 2.5,
                "blend": "screen",
                "paletteSlot": 3
            }),
        )
        .unwrap();
        let top = &m.scene.get(src).unwrap().fills[1];
        assert_eq!(top.opacity, 1.0);
        assert_eq!(top.blend, VectorBlendMode::Screen);
        assert_eq!(top.palette_slot, Some(3));
        assert_eq!(
            top.kind,
            PaintKind::Solid {
                color: Color::from_rgba_f32(1.0, 0.0, 0.0, 1.0)
            }
        );

        // Stroke stack add / update / remove.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.add_stroke",
            json!({ "nodeId": src, "color": { "r": 0.2, "g": 0.8, "b": 0.2, "a": 1.0 } }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.update_stroke",
            json!({ "nodeId": src, "index": 0, "visible": false, "opacity": -1.0 }),
        )
        .unwrap();
        assert!(!m.scene.get(src).unwrap().strokes[0].visible);
        assert_eq!(m.scene.get(src).unwrap().strokes[0].opacity, 0.0);
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.remove_stroke",
            json!({ "nodeId": src, "index": 0 }),
        )
        .unwrap();
        assert!(m.scene.get(src).unwrap().strokes.is_empty());

        // Eyedropper by scene point hits `src` at (75, 75) and picks top visible fill (red).
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.sample_eyedropper",
            json!({ "nodeId": dst, "x": 75.0, "y": 75.0, "target": "fill" }),
        )
        .unwrap();
        assert_eq!(
            m.scene.get(dst).unwrap().fills[0].kind,
            PaintKind::Solid {
                color: Color::from_rgba_f32(1.0, 0.0, 0.0, 1.0)
            }
        );

        // Eyedropper via CSS onto stroke of current selection.
        sel = SceneSelection::single(dst);
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.sample_eyedropper",
            json!({ "css": "#00ff88", "target": "stroke" }),
        )
        .unwrap();
        assert_eq!(
            m.scene.get(dst).unwrap().strokes[0].kind,
            PaintKind::Solid {
                color: Color::from_hex("#00ff88").unwrap()
            }
        );

        // Remove fill.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "paint.remove_fill",
            json!({ "nodeId": src, "index": 0 }),
        )
        .unwrap();
        assert_eq!(m.scene.get(src).unwrap().fills.len(), 1);
    }
}

mod stroke {
    use super::*;

    #[test]
    fn set_props_patches_clears_and_sanitizes() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = noop_services(&ts, &ls);

        let nid = add_node(
            &mut m,
            "Box",
            NodeKind::Rect {
                corners: Corners::default(),
            },
            100.0,
            60.0,
        );
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "stroke.set_props",
            json!({
                "nodeId": nid,
                "weight": 9999.0,
                "align": "inside",
                "startCap": "arrow_triangle",
                "endCap": "round",
                "join": "bevel",
                "miterLimit": 0.1,
                "dashes": [-3.0, 8.0, 4.0],
                "dashOffset": 2.0,
                "perSide": { "top": 2.0, "right": 4.0, "bottom": 2.0, "left": 4.0 }
            }),
        )
        .unwrap();
        let st = &m.scene.get(nid).unwrap().stroke;
        assert_eq!(st.weight, 1024.0);
        assert_eq!(st.align, StrokeAlign::Inside);
        assert_eq!(st.start_cap, StrokeCap::ArrowTriangle);
        assert_eq!(st.end_cap, StrokeCap::Round);
        assert_eq!(st.join, StrokeJoin::Bevel);
        assert_eq!(st.miter_limit, 1.0);
        assert_eq!(st.dashes, vec![0.0, 8.0, 4.0]);
        assert!(st.per_side.is_some());

        // Clearing optional perSide with explicit null leaves other fields intact.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "stroke.set_props",
            json!({ "nodeId": nid, "perSide": null }),
        )
        .unwrap();
        let st = &m.scene.get(nid).unwrap().stroke;
        assert!(st.per_side.is_none());
        assert_eq!(st.align, StrokeAlign::Inside);
    }
}

mod text {
    use super::*;

    #[test]
    fn text_commands_handle_utf8_runs_paragraph_and_reflow() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = noop_services(&ts, &ls);

        let tid = add_node(
            &mut m,
            "Heading",
            NodeKind::Text {
                data: VectorTextData::default(),
            },
            200.0,
            40.0,
        );
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "text.set_characters",
            json!({ "nodeId": tid, "characters": "Hello ไทย!" }),
        )
        .unwrap();
        assert!(m.scene.get(tid).unwrap().transform.width > 0.0);

        // Style "ไทย" (byte range 6..15, UTF-8 3 bytes each).
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "text.set_run_style",
            json!({
                "nodeId": tid,
                "start": 6,
                "end": 15,
                "fontWeight": 700,
                "fontSize": 999.0,
                "decoration": "underline"
            }),
        )
        .unwrap();
        if let NodeKind::Text { data } = &m.scene.get(tid).unwrap().kind {
            assert_eq!(data.runs.len(), 1);
            assert_eq!(data.runs[0].start, 6);
            assert_eq!(data.runs[0].end, 15);
            assert_eq!(data.runs[0].style.font_weight, 700);
            assert_eq!(data.runs[0].style.font_size, 512.0);
            assert_eq!(data.runs[0].style.decoration, TextDecoration::Underline);
        }

        // Insert prefix shifts existing run cleanly.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "text.insert_range",
            json!({ "nodeId": tid, "index": 0, "text": "Hi! " }),
        )
        .unwrap();
        if let NodeKind::Text { data } = &m.scene.get(tid).unwrap().kind {
            assert_eq!(data.characters, "Hi! Hello ไทย!");
            assert_eq!(data.runs[0].start, 10);
            assert_eq!(data.runs[0].end, 19);
        }

        // Delete "Hi! " shifts run back; mid-char byte index is safely clamped.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "text.delete_range",
            json!({ "nodeId": tid, "start": 0, "end": 4 }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "text.set_run_style",
            json!({ "nodeId": tid, "start": 7, "end": 10, "fontWeight": 500 }),
        )
        .unwrap();
        if let NodeKind::Text { data } = &m.scene.get(tid).unwrap().kind {
            assert_eq!(data.characters, "Hello ไทย!");
            assert!(data.characters.is_char_boundary(data.runs[0].start));
            assert!(data.characters.is_char_boundary(data.runs[0].end));
        }

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "text.set_paragraph",
            json!({
                "nodeId": tid,
                "align": "center",
                "wrapStyle": "balance",
                "listStyle": "bullet",
                "maxLines": 0,
                "ellipsis": true
            }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "text.set_auto_resize",
            json!({ "nodeId": tid, "autoResize": "none" }),
        )
        .unwrap();
        if let NodeKind::Text { data } = &m.scene.get(tid).unwrap().kind {
            assert_eq!(data.paragraph.align, TextHorizontalAlign::Center);
            assert_eq!(data.paragraph.wrap_style, TextWrapStyle::Balance);
            assert_eq!(data.paragraph.list_style, TextListStyle::Bullet);
            assert_eq!(data.paragraph.max_lines, Some(1));
            assert!(data.paragraph.ellipsis);
            assert_eq!(data.auto_resize, TextAutoResize::None);
        }
    }
}

mod effect {
    use super::*;

    #[test]
    fn effect_stack_crud_and_underlay_propagation() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = NoopLayoutRunner;
        let mut svc = noop_services(&ts, &ls);

        let root = add_node(
            &mut m,
            "Frame",
            NodeKind::Frame {
                corners: Corners::default(),
            },
            300.0,
            200.0,
        );
        let child_id = m.scene.alloc_id();
        let child = VectorNode::new(
            child_id,
            "Card",
            NodeKind::Rect {
                corners: Corners::default(),
            },
        );
        m.scene.insert_child(root, child, None).unwrap();

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "effect.add",
            json!({
                "nodeId": child_id,
                "id": "shadow-1",
                "kind": {
                    "type": "drop_shadow",
                    "color": { "r": 0.0, "g": 0.0, "b": 0.0, "a": 0.5 },
                    "offsetY": 8.0,
                    "blur": 9999.0
                }
            }),
        )
        .unwrap();
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "effect.add",
            json!({
                "nodeId": child_id,
                "id": "glass-1",
                "kind": { "type": "glass", "refraction": 0.5, "frost": 2.0 }
            }),
        )
        .unwrap();
        assert!(m.scene.get(child_id).unwrap().needs_stage_underlay);
        assert!(m.scene.get(root).unwrap().needs_stage_underlay);

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "effect.toggle",
            json!({ "nodeId": child_id, "effectId": "glass-1" }),
        )
        .unwrap();
        assert!(!m.scene.get(child_id).unwrap().needs_stage_underlay);
        assert!(!m.scene.get(root).unwrap().needs_stage_underlay);

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "effect.toggle",
            json!({ "nodeId": child_id, "effectId": "glass-1", "visible": true }),
        )
        .unwrap();
        assert!(m.scene.get(root).unwrap().needs_stage_underlay);

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "effect.reorder",
            json!({ "nodeId": child_id, "fromIndex": 1, "toIndex": 0 }),
        )
        .unwrap();
        assert_eq!(m.scene.get(child_id).unwrap().effects[0].id, "glass-1");

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "effect.update",
            json!({
                "nodeId": child_id,
                "effectId": "shadow-1",
                "blend": "multiply",
                "kind": { "type": "layer_blur", "radius": 12.0 }
            }),
        )
        .unwrap();
        assert_eq!(
            m.scene.get(child_id).unwrap().effects[1].blend,
            VectorBlendMode::Multiply
        );

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "effect.remove",
            json!({ "nodeId": child_id, "effectId": "glass-1" }),
        )
        .unwrap();
        assert_eq!(m.scene.get(child_id).unwrap().effects.len(), 1);
        assert!(!m.scene.get(root).unwrap().needs_stage_underlay);
    }
}

mod layout {
    use super::*;

    #[test]
    fn layout_commands_invoke_runner_and_align_distribute_tidy() {
        let mut m = empty_manifest();
        let mut sel = SceneSelection::default();
        let ts = NoopTextMeasure;
        let ls = CountingLayoutRunner::default();
        let mut svc = CommandServices {
            text_measure: &ts,
            layout_runner: &ls,
        };

        let frame = add_node(
            &mut m,
            "Frame",
            NodeKind::Frame {
                corners: Corners::default(),
            },
            400.0,
            200.0,
        );
        let a = m.scene.alloc_id();
        let mut na = VectorNode::new(
            a,
            "A",
            NodeKind::Rect {
                corners: Corners::default(),
            },
        );
        na.transform.x = 0.0;
        na.transform.y = 10.0;
        na.transform.width = 40.0;
        na.transform.height = 40.0;
        m.scene.insert_child(frame, na, None).unwrap();

        let b = m.scene.alloc_id();
        let mut nb = VectorNode::new(
            b,
            "B",
            NodeKind::Rect {
                corners: Corners::default(),
            },
        );
        nb.transform.x = 50.0;
        nb.transform.y = 30.0;
        nb.transform.width = 60.0;
        nb.transform.height = 20.0;
        m.scene.insert_child(frame, nb, None).unwrap();

        let c = m.scene.alloc_id();
        let mut nc = VectorNode::new(
            c,
            "C",
            NodeKind::Rect {
                corners: Corners::default(),
            },
        );
        nc.transform.x = 200.0;
        nc.transform.y = 50.0;
        nc.transform.width = 40.0;
        nc.transform.height = 60.0;
        m.scene.insert_child(frame, nc, None).unwrap();

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.enable",
            json!({ "nodeId": frame, "mode": "horizontal", "gap": 12.0 }),
        )
        .unwrap();
        assert_eq!(
            m.scene.get(frame).unwrap().auto_layout.as_ref().unwrap().mode,
            LayoutMode::Horizontal
        );
        assert_eq!(ls.calls.get(), 1);
        assert_eq!(ls.last_root.get(), Some(frame));

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.set_props",
            json!({
                "nodeId": frame,
                "mode": "wrap",
                "padding": { "top": 8.0, "right": 8.0, "bottom": 8.0, "left": 8.0 },
                "gap": 16.0,
                "crossGap": -5.0
            }),
        )
        .unwrap();
        let al = m.scene.get(frame).unwrap().auto_layout.as_ref().unwrap();
        assert_eq!(al.mode, LayoutMode::Wrap);
        assert_eq!(al.cross_gap, 0.0);
        assert_eq!(ls.calls.get(), 2);

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.set_child",
            json!({
                "nodeId": a,
                "sizingH": "fill",
                "minWidth": 100.0,
                "maxWidth": 50.0,
                "colSpan": 0.2
            }),
        )
        .unwrap();
        let cl = m.scene.get(a).unwrap().child_layout.as_ref().unwrap();
        assert_eq!(cl.sizing_h, AxisSizing::Fill);
        assert_eq!(cl.max_width, Some(100.0)); // clamped >= min_width
        assert_eq!(cl.col_span, 1.0);
        assert_eq!(ls.calls.get(), 3);
        assert_eq!(ls.last_root.get(), Some(frame));

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.set_constraints",
            json!({ "nodeId": a, "horizontal": "min_max", "vertical": "scale" }),
        )
        .unwrap();
        assert_eq!(m.scene.get(a).unwrap().constraints.horizontal, ConstraintAxis::MinMax);
        assert_eq!(m.scene.get(a).unwrap().constraints.vertical, ConstraintAxis::Scale);

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.add_grid",
            json!({
                "nodeId": frame,
                "grid": {
                    "visible": true,
                    "kind": "columns",
                    "color": { "r": 1.0, "g": 0.0, "b": 0.0, "a": 0.1 },
                    "size": 0.0,
                    "count": 999,
                    "gutter": 16.0,
                    "margin": 24.0,
                    "offset": 0.0
                }
            }),
        )
        .unwrap();
        let g = &m.scene.get(frame).unwrap().layout_grids[0];
        assert_eq!(g.kind, LayoutGridKind::Columns);
        assert_eq!(g.size, 1.0);
        assert_eq!(g.count, 256);

        // Align single node to parent right edge.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.align",
            json!({ "nodeIds": [a], "mode": "right" }),
        )
        .unwrap();
        assert!((m.scene.get(a).unwrap().transform.x - 360.0).abs() < 1e-6);

        // Distribute three nodes horizontally between 0 and 240 (total width 140 => gap 50).
        m.scene.get_mut(a).unwrap().transform.x = 0.0;
        m.scene.get_mut(b).unwrap().transform.x = 50.0;
        m.scene.get_mut(c).unwrap().transform.x = 200.0;
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.distribute",
            json!({ "nodeIds": [a, b, c], "axis": "horizontal" }),
        )
        .unwrap();
        assert!((m.scene.get(a).unwrap().transform.x - 0.0).abs() < 1e-6);
        assert!((m.scene.get(b).unwrap().transform.x - 90.0).abs() < 1e-6);
        assert!((m.scene.get(c).unwrap().transform.x - 200.0).abs() < 1e-6);

        // Tidy aligns cross-axis centers and applies uniform explicit spacing.
        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.tidy",
            json!({ "nodeIds": [a, b, c], "axis": "horizontal", "spacing": 10.0 }),
        )
        .unwrap();
        assert!((m.scene.get(a).unwrap().transform.x - 0.0).abs() < 1e-6);
        assert!((m.scene.get(b).unwrap().transform.x - 50.0).abs() < 1e-6);
        assert!((m.scene.get(c).unwrap().transform.x - 120.0).abs() < 1e-6);
        let cy_a = m.scene.get(a).unwrap().transform.y + m.scene.get(a).unwrap().transform.height * 0.5;
        let cy_b = m.scene.get(b).unwrap().transform.y + m.scene.get(b).unwrap().transform.height * 0.5;
        assert!((cy_a - cy_b).abs() < 1e-6);

        dispatch_command(
            &mut m,
            &mut sel,
            &mut svc,
            "layout.disable",
            json!({ "nodeId": frame }),
        )
        .unwrap();
        assert!(m.scene.get(frame).unwrap().auto_layout.is_none());
    }
}
