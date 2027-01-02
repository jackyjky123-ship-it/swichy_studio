use anakot_core::{
    AutoLayout, AxisSizing, ChildLayout, ConstraintAxis, Constraints, ContentAlign, CrossAlign,
    GridTrack, LayoutGrid, LayoutGridKind, LayoutMode, LayoutPadding, MainAlign, NodeKind,
    NoopTextMeasure, SceneLayoutRunner, SceneStore, SceneTextMeasure, TextAutoResize,
    TextMeasureResult, VectorNode, VectorNodeId, VectorTextData,
};
use anakot_layout::{
    apply_axis_constraint, apply_constraints, compute_grid_geometry, grid_snap_lines,
    layout_grid_geometry, resize_with_constraints, scale_group_proportional, LayoutEngine,
};
use anakot_vector::{Color, NodeTransform, Paint, PerSideWeight, StrokeAlign, StrokeProps};
use std::sync::Arc;

const TOL: f64 = 1e-4;

fn assert_near(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= TOL,
        "{label}: expected {expected}, got {actual}"
    );
}

fn make_frame(scene: &mut SceneStore, x: f64, y: f64, w: f64, h: f64, al: AutoLayout) -> VectorNodeId {
    let id = scene.alloc_id();
    let mut node = VectorNode::new(id, "Frame", NodeKind::Frame { corners: Default::default() });
    node.transform = NodeTransform::new(x, y, w, h);
    node.auto_layout = Some(al);
    scene.insert_root(node)
}

fn add_rect(
    scene: &mut SceneStore,
    parent: VectorNodeId,
    w: f64,
    h: f64,
    cl: Option<ChildLayout>,
) -> VectorNodeId {
    let id = scene.alloc_id();
    let mut node = VectorNode::new(id, "Rect", NodeKind::Rect { corners: Default::default() });
    node.transform = NodeTransform::new(0.0, 0.0, w, h);
    node.child_layout = cl;
    scene.insert_child(parent, node, None).unwrap()
}

fn add_text(
    scene: &mut SceneStore,
    parent: VectorNodeId,
    text: &str,
    auto_resize: TextAutoResize,
    w: f64,
    cl: Option<ChildLayout>,
) -> VectorNodeId {
    let id = scene.alloc_id();
    let data = VectorTextData {
        characters: text.to_string(),
        auto_resize,
        ..VectorTextData::default()
    };
    let mut node = VectorNode::new(id, "Text", NodeKind::Text { data });
    node.transform = NodeTransform::new(0.0, 0.0, w, 0.0);
    node.child_layout = cl;
    scene.insert_child(parent, node, None).unwrap()
}

/// Deterministic wrapping mock text measurer: 10 px per glyph, 20 px per line, 16 px baseline.
struct MockWrapTextMeasure;

impl SceneTextMeasure for MockWrapTextMeasure {
    fn measure_text(
        &self,
        data: &VectorTextData,
        max_width: Option<f64>,
        _max_height: Option<f64>,
    ) -> TextMeasureResult {
        let char_w = 10.0;
        let line_h = 20.0;
        let mut total_lines = 0usize;
        let mut widest = 0.0_f64;

        for para in data.characters.split('\n') {
            let len = para.chars().count();
            if len == 0 {
                total_lines += 1;
                continue;
            }
            let raw_w = len as f64 * char_w;
            match max_width {
                Some(limit) if limit > 0.0 && raw_w > limit => {
                    let chars_per_line = (limit / char_w).floor().max(1.0) as usize;
                    let lines = len.div_ceil(chars_per_line);
                    total_lines += lines;
                    widest = widest.max((chars_per_line as f64 * char_w).min(limit));
                }
                _ => {
                    total_lines += 1;
                    widest = widest.max(raw_w);
                }
            }
        }
        let line_count = total_lines.max(1);
        TextMeasureResult {
            width: widest,
            height: line_count as f64 * line_h,
            baseline: 16.0,
            line_count,
        }
    }
}

#[test]
fn horizontal_hug_padding_and_gap() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        50.0,
        60.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding {
                top: 10.0,
                right: 12.0,
                bottom: 14.0,
                left: 8.0,
            },
            gap: 6.0,
            cross_align: CrossAlign::Center,
            ..AutoLayout::default()
        },
    );
    let a = add_rect(&mut scene, frame, 40.0, 20.0, None);
    let b = add_rect(&mut scene, frame, 30.0, 50.0, None);

    let outcome = LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert!(outcome.updated_nodes.contains(&frame));
    assert!(outcome.updated_nodes.contains(&a));
    assert!(outcome.updated_nodes.contains(&b));

    let ft = scene.get(frame).unwrap().transform;
    assert_near(ft.x, 50.0, "root x preserved");
    assert_near(ft.y, 60.0, "root y preserved");
    assert_near(ft.width, 8.0 + 40.0 + 6.0 + 30.0 + 12.0, "frame hug width");
    assert_near(ft.height, 10.0 + 50.0 + 14.0, "frame hug height");

    let at = scene.get(a).unwrap().transform;
    let bt = scene.get(b).unwrap().transform;
    assert_near(at.x, 8.0, "a.x");
    assert_near(at.y, 10.0 + (50.0 - 20.0) * 0.5, "a.y centered");
    assert_near(bt.x, 8.0 + 40.0 + 6.0, "b.x");
    assert_near(bt.y, 10.0, "b.y");
}

#[test]
fn fill_water_filling_with_min_max_and_space_between() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        420.0,
        100.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Fixed,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            cross_align: CrossAlign::Stretch,
            ..AutoLayout::default()
        },
    );
    // inner width = 400; minus 3 gaps (30) = 370; minus fixed (80) = 290 across 3 Fill children.
    // c1 has max_width = 60 -> frozen at 60, remaining 230 split across c2 and c3 (115 each).
    // c2 has min_width = 150 -> frozen at 150, remaining 80 goes to c3!
    let fixed = add_rect(&mut scene, frame, 80.0, 20.0, None);
    let c1 = add_rect(
        &mut scene,
        frame,
        10.0,
        20.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            max_width: Some(60.0),
            ..ChildLayout::default()
        }),
    );
    let c2 = add_rect(
        &mut scene,
        frame,
        10.0,
        20.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            min_width: Some(150.0),
            ..ChildLayout::default()
        }),
    );
    let c3 = add_rect(
        &mut scene,
        frame,
        10.0,
        20.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            ..ChildLayout::default()
        }),
    );

    LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert_near(scene.get(fixed).unwrap().transform.width, 80.0, "fixed width");
    assert_near(scene.get(c1).unwrap().transform.width, 60.0, "c1 max clamped");
    assert_near(scene.get(c2).unwrap().transform.width, 150.0, "c2 min clamped");
    assert_near(scene.get(c3).unwrap().transform.width, 80.0, "c3 remainder");
    assert_near(scene.get(fixed).unwrap().transform.height, 80.0, "stretch height");

    // Switch to SpaceBetween with Fixed children.
    let sb_frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        220.0,
        40.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Fixed,
            padding: LayoutPadding::uniform(10.0),
            gap: 99.0, // ignored by SpaceBetween
            main_align: MainAlign::SpaceBetween,
            ..AutoLayout::default()
        },
    );
    let s1 = add_rect(&mut scene, sb_frame, 20.0, 20.0, None);
    let s2 = add_rect(&mut scene, sb_frame, 20.0, 20.0, None);
    let s3 = add_rect(&mut scene, sb_frame, 20.0, 20.0, None);
    LayoutEngine::new().run_layout(&mut scene, sb_frame, &NoopTextMeasure);
    assert_near(scene.get(s1).unwrap().transform.x, 10.0, "s1.x");
    assert_near(scene.get(s2).unwrap().transform.x, 100.0, "s2.x");
    assert_near(scene.get(s3).unwrap().transform.x, 190.0, "s3.x");
}

#[test]
fn nested_hug_fill_and_text_reflow() {
    let mut scene = SceneStore::default();
    let outer = make_frame(
        &mut scene,
        0.0,
        0.0,
        120.0, // inner width = 100
        0.0,
        AutoLayout {
            mode: LayoutMode::Vertical,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 8.0,
            ..AutoLayout::default()
        },
    );
    let inner_id = scene.alloc_id();
    let mut inner = VectorNode::new(inner_id, "Inner", NodeKind::Frame { corners: Default::default() });
    inner.auto_layout = Some(AutoLayout {
        mode: LayoutMode::Horizontal,
        sizing_h: AxisSizing::Fill,
        sizing_v: AxisSizing::Hug,
        padding: LayoutPadding::uniform(10.0),
        ..AutoLayout::default()
    });
    inner.child_layout = Some(ChildLayout {
        sizing_h: AxisSizing::Fill,
        ..ChildLayout::default()
    });
    scene.insert_child(outer, inner, None).unwrap();

    // 20 chars * 10px = 200px natural width; inside inner (80px available) wraps to 3 lines (60px).
    let txt = add_text(
        &mut scene,
        inner_id,
        "12345678901234567890",
        TextAutoResize::Height,
        200.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            ..ChildLayout::default()
        }),
    );

    let footer = add_rect(&mut scene, outer, 50.0, 20.0, None);
    LayoutEngine::new().run_layout(&mut scene, outer, &MockWrapTextMeasure);

    let txt_t = scene.get(txt).unwrap().transform;
    assert_near(txt_t.width, 80.0, "text wrapped width");
    assert_near(txt_t.height, 60.0, "text 3-line height");

    let inner_t = scene.get(inner_id).unwrap().transform;
    assert_near(inner_t.width, 100.0, "inner fill width");
    assert_near(inner_t.height, 80.0, "inner hug height");

    let footer_t = scene.get(footer).unwrap().transform;
    assert_near(footer_t.y, 10.0 + 80.0 + 8.0, "footer pushed below reflowed text");

    let outer_t = scene.get(outer).unwrap().transform;
    assert_near(outer_t.width, 120.0, "outer fixed width");
    assert_near(outer_t.height, 10.0 + 80.0 + 8.0 + 20.0 + 10.0, "outer hug height");
}

#[test]
fn vertical_text_reflow_rebalances_sibling_fill_height() {
    let mut scene = SceneStore::default();
    let card = make_frame(
        &mut scene,
        0.0,
        0.0,
        120.0, // inner width = 100
        220.0, // inner height = 200
        AutoLayout {
            mode: LayoutMode::Vertical,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Fixed,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            ..AutoLayout::default()
        },
    );
    // 25 chars => 250px wide initially (1 line = 20px). Forced to 100px => 3 lines (60px).
    let title = add_text(
        &mut scene,
        card,
        "1234567890123456789012345",
        TextAutoResize::WidthAndHeight,
        250.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            ..ChildLayout::default()
        }),
    );
    let body = add_rect(
        &mut scene,
        card,
        100.0,
        20.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            sizing_v: AxisSizing::Fill,
            ..ChildLayout::default()
        }),
    );

    LayoutEngine::new().run_layout(&mut scene, card, &MockWrapTextMeasure);
    assert_near(scene.get(title).unwrap().transform.height, 60.0, "title height");
    assert_near(scene.get(body).unwrap().transform.y, 10.0 + 60.0 + 10.0, "body y");
    assert_near(scene.get(body).unwrap().transform.height, 130.0, "body fills remaining 130");
}

#[test]
fn wrap_layout_with_cross_gap_and_content_align() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        150.0, // inner width = 130
        200.0, // inner height = 180
        AutoLayout {
            mode: LayoutMode::Wrap,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Fixed,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            cross_gap: 12.0,
            content_align: ContentAlign::SpaceBetween,
            ..AutoLayout::default()
        },
    );
    // Row 1: a (60) + 10 + b (60) = 130 (fits!)
    // Row 2: c (60) + 10 + d (50) = 120 (wraps!)
    let a = add_rect(&mut scene, frame, 60.0, 30.0, None);
    let b = add_rect(&mut scene, frame, 60.0, 40.0, None);
    let c = add_rect(&mut scene, frame, 60.0, 20.0, None);
    let d = add_rect(&mut scene, frame, 50.0, 20.0, None);

    LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert_near(scene.get(a).unwrap().transform.x, 10.0, "a.x");
    assert_near(scene.get(a).unwrap().transform.y, 10.0, "a.y");
    assert_near(scene.get(b).unwrap().transform.x, 80.0, "b.x");
    assert_near(scene.get(b).unwrap().transform.y, 10.0, "b.y");
    // SpaceBetween pushes Row 2 bottom to 190 (y = 190 - 20 = 170).
    assert_near(scene.get(c).unwrap().transform.x, 10.0, "c.x");
    assert_near(scene.get(c).unwrap().transform.y, 170.0, "c.y");
    assert_near(scene.get(d).unwrap().transform.x, 80.0, "d.x");
    assert_near(scene.get(d).unwrap().transform.y, 170.0, "d.y");

    // Hug height honors cross_gap.
    let hug_frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        150.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Wrap,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            cross_gap: 12.0,
            ..AutoLayout::default()
        },
    );
    let _x1 = add_rect(&mut scene, hug_frame, 60.0, 30.0, None);
    let _x2 = add_rect(&mut scene, hug_frame, 60.0, 40.0, None);
    let x3 = add_rect(&mut scene, hug_frame, 60.0, 20.0, None);
    LayoutEngine::new().run_layout(&mut scene, hug_frame, &NoopTextMeasure);
    assert_near(scene.get(x3).unwrap().transform.y, 10.0 + 40.0 + 12.0, "x3.y cross_gap");
    assert_near(
        scene.get(hug_frame).unwrap().transform.height,
        10.0 + 40.0 + 12.0 + 20.0 + 10.0,
        "hug_frame wrap height",
    );
}

#[test]
fn strokes_included_in_layout_and_per_side_weights() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 4.0,
            strokes_included_in_layout: true,
            ..AutoLayout::default()
        },
    );
    if let Some(f) = scene.get_mut(frame) {
        f.strokes.push(Paint::solid(Color::WHITE));
        f.stroke = StrokeProps {
            align: StrokeAlign::Inside,
            per_side: Some(PerSideWeight {
                top: 2.0,
                right: 6.0,
                bottom: 4.0,
                left: 8.0,
            }),
            ..StrokeProps::default()
        };
    }
    let child_id = add_rect(&mut scene, frame, 50.0, 30.0, None);
    if let Some(c) = scene.get_mut(child_id) {
        c.strokes.push(Paint::solid(Color::WHITE));
        c.stroke = StrokeProps {
            weight: 4.0,
            align: StrokeAlign::Outside,
            ..StrokeProps::default()
        };
    }

    LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    let ct = scene.get(child_id).unwrap().transform;
    let ft = scene.get(frame).unwrap().transform;
    // Container inside stroke: left=8, top=2, right=6, bottom=4; child outside bleed: 4 on all sides.
    assert_near(ct.x, 10.0 + 8.0 + 4.0, "child.x includes container+child stroke");
    assert_near(ct.y, 10.0 + 2.0 + 4.0, "child.y includes container+child stroke");
    assert_near(ft.width, 10.0 + 8.0 + 4.0 + 50.0 + 4.0 + 6.0 + 10.0, "frame width");
    assert_near(ft.height, 10.0 + 2.0 + 4.0 + 30.0 + 4.0 + 4.0 + 10.0, "frame height");
}

#[test]
fn absolute_and_hidden_children_excluded_from_flow() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 8.0,
            ..AutoLayout::default()
        },
    );
    let a = add_rect(&mut scene, frame, 40.0, 30.0, None);
    let hidden = add_rect(&mut scene, frame, 200.0, 200.0, None);
    scene.get_mut(hidden).unwrap().visible = false;
    let badge = add_rect(
        &mut scene,
        frame,
        12.0,
        12.0,
        Some(ChildLayout {
            absolute: true,
            ..ChildLayout::default()
        }),
    );
    scene.get_mut(badge).unwrap().transform.x = 77.0;
    scene.get_mut(badge).unwrap().transform.y = 5.0;
    scene.get_mut(badge).unwrap().constraints = Constraints {
        horizontal: ConstraintAxis::Min,
        vertical: ConstraintAxis::Min,
    };
    let b = add_rect(&mut scene, frame, 50.0, 30.0, None);

    LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert_near(scene.get(frame).unwrap().transform.width, 10.0 + 40.0 + 8.0 + 50.0 + 10.0, "hug ignores hidden & abs");
    assert_near(scene.get(a).unwrap().transform.x, 10.0, "a.x");
    assert_near(scene.get(b).unwrap().transform.x, 58.0, "b.x");
    assert_near(scene.get(badge).unwrap().transform.x, 77.0, "badge.x preserved");
    assert_near(scene.get(badge).unwrap().transform.y, 5.0, "badge.y preserved");
}

#[test]
fn grid_tracks_spans_occupancy_and_geometry() {
    let mut scene = SceneStore::default();
    let grid = make_frame(
        &mut scene,
        0.0,
        0.0,
        340.0, // inner w = 320
        0.0,
        AutoLayout {
            mode: LayoutMode::Grid,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,       // col_gap
            cross_gap: 12.0, // row_gap
            columns: vec![
                GridTrack::Fixed { size: 80.0 },
                GridTrack::Fr { weight: 1.0 },
                GridTrack::Fr { weight: 2.0 },
            ],
            rows: vec![GridTrack::Hug],
            main_align: MainAlign::Start,
            cross_align: CrossAlign::Center,
            ..AutoLayout::default()
        },
    );
    // Remaining width = 320 - 80 - 2*10 = 220 => fr weights 1:2 => ~73.333, 146.666
    let header = add_rect(
        &mut scene,
        grid,
        100.0,
        40.0,
        Some(ChildLayout {
            col_span: 2.0,
            sizing_h: AxisSizing::Fill,
            ..ChildLayout::default()
        }),
    );
    let side = add_rect(
        &mut scene,
        grid,
        40.0,
        90.0,
        Some(ChildLayout {
            row_span: 2.0,
            ..ChildLayout::default()
        }),
    );
    let cell_a = add_rect(
        &mut scene,
        grid,
        20.0,
        30.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            ..ChildLayout::default()
        }),
    );
    let cell_b = add_rect(&mut scene, grid, 30.0, 20.0, None);

    let geom = compute_grid_geometry(&scene, grid, &NoopTextMeasure).expect("grid geometry");
    LayoutEngine::new().run_layout(&mut scene, grid, &NoopTextMeasure);

    let col1_w = 220.0 / 3.0;
    let col2_w = 440.0 / 3.0;
    assert_near(geom.columns[0].size, 80.0, "col 0 fixed");
    assert_near(geom.columns[1].size, col1_w, "col 1 1fr");
    assert_near(geom.columns[2].size, col2_w, "col 2 2fr");

    // Occupancy: header at (0,0) span 2x1; side at (2,0) span 1x2; cell_a at (0,1); cell_b at (1,1).
    assert_eq!((geom.placements[0].col, geom.placements[0].row), (0, 0));
    assert_eq!((geom.placements[1].col, geom.placements[1].row), (2, 0));
    assert_eq!((geom.placements[2].col, geom.placements[2].row), (0, 1));
    assert_eq!((geom.placements[3].col, geom.placements[3].row), (1, 1));

    assert_near(scene.get(header).unwrap().transform.width, 80.0 + 10.0 + col1_w, "header span width");
    assert_near(scene.get(cell_a).unwrap().transform.width, 80.0, "cell_a fills col 0");
    assert_near(scene.get(cell_b).unwrap().transform.x, 10.0 + 80.0 + 10.0, "cell_b.x");
    assert_eq!(geom.cell_at_point(15.0, 15.0), Some((0, 0)));
    assert_eq!(geom.cell_at_point(320.0, 20.0), Some((2, 0)));
    assert_eq!(geom.nearest_cell(500.0, 500.0), Some((2, 1)));
    assert!(geom.cell_rect(0, 0, 2, 1).is_some());
    assert_near(scene.get(side).unwrap().transform.height, 90.0, "side row span height");
}

#[test]
fn resize_constraints_and_group_scaling() {
    // Axis-level check across all 5 modes.
    assert_eq!(apply_axis_constraint(10.0, 20.0, 100.0, 200.0, ConstraintAxis::Min), (10.0, 20.0));
    assert_eq!(apply_axis_constraint(10.0, 20.0, 100.0, 200.0, ConstraintAxis::Max), (110.0, 20.0));
    assert_eq!(apply_axis_constraint(10.0, 20.0, 100.0, 200.0, ConstraintAxis::MinMax), (10.0, 120.0));
    assert_eq!(apply_axis_constraint(10.0, 20.0, 100.0, 200.0, ConstraintAxis::Center), (60.0, 20.0));
    assert_eq!(apply_axis_constraint(10.0, 20.0, 100.0, 200.0, ConstraintAxis::Scale), (20.0, 40.0));

    let t = apply_constraints(
        &NodeTransform::new(10.0, 20.0, 30.0, 40.0),
        (100.0, 100.0),
        (200.0, 150.0),
        Constraints {
            horizontal: ConstraintAxis::MinMax,
            vertical: ConstraintAxis::Max,
        },
    );
    assert_near(t.x, 10.0, "stretch x");
    assert_near(t.width, 130.0, "stretch width");
    assert_near(t.y, 70.0, "max y");
    assert_near(t.height, 40.0, "max height");

    // Frame resize applies constraints to children while untouched siblings stay structurally shared.
    let mut scene = SceneStore::default();
    let frame = make_frame(&mut scene, 0.0, 0.0, 100.0, 100.0, AutoLayout::default());
    let pinned_min = add_rect(&mut scene, frame, 20.0, 20.0, None);
    let pinned_ptr = Arc::clone(scene.nodes.get(&pinned_min).unwrap());
    let stretched = add_rect(&mut scene, frame, 60.0, 20.0, None);
    scene.get_mut(stretched).unwrap().transform.x = 20.0;
    scene.get_mut(stretched).unwrap().constraints = Constraints {
        horizontal: ConstraintAxis::MinMax,
        vertical: ConstraintAxis::Center,
    };

    let outcome = resize_with_constraints(&mut scene, frame, 180.0, 140.0);
    assert!(outcome.updated_nodes.contains(&frame));
    assert!(outcome.updated_nodes.contains(&stretched));
    assert!(
        Arc::ptr_eq(&pinned_ptr, scene.nodes.get(&pinned_min).unwrap()),
        "unchanged Min-constrained child must keep Arc sharing"
    );
    assert_near(scene.get(stretched).unwrap().transform.width, 140.0, "stretched width");
    assert_near(scene.get(stretched).unwrap().transform.y, 20.0, "centered y");

    // Proportional group scaling.
    let gid = scene.alloc_id();
    let mut group = VectorNode::new(gid, "Group", NodeKind::Group);
    group.transform = NodeTransform::new(0.0, 0.0, 100.0, 50.0);
    let group_id = scene.insert_root(group);
    let c = add_rect(&mut scene, group_id, 40.0, 20.0, None);
    scene.get_mut(c).unwrap().transform.x = 10.0;
    scene.get_mut(c).unwrap().transform.y = 5.0;

    scale_group_proportional(&mut scene, group_id, 200.0, 150.0);
    let ct = scene.get(c).unwrap().transform;
    assert_near(ct.x, 20.0, "group child x scaled 2x");
    assert_near(ct.y, 15.0, "group child y scaled 3x");
    assert_near(ct.width, 80.0, "group child w scaled 2x");
    assert_near(ct.height, 60.0, "group child h scaled 3x");
}

#[test]
fn visual_layout_grids_and_snap_lines() {
    let grid = LayoutGrid {
        visible: true,
        kind: LayoutGridKind::Grid,
        color: Color::WHITE,
        size: 50.0,
        count: 0,
        gutter: 0.0,
        margin: 0.0,
        offset: 0.0,
    };
    let g = layout_grid_geometry(&grid, 150.0, 100.0);
    assert_eq!(g.vertical_lines, vec![0.0, 50.0, 100.0, 150.0]);
    assert_eq!(g.horizontal_lines, vec![0.0, 50.0, 100.0]);

    let cols = LayoutGrid {
        visible: true,
        kind: LayoutGridKind::Columns,
        color: Color::WHITE,
        size: 10.0,
        count: 2,
        gutter: 20.0,
        margin: 10.0,
        offset: 0.0,
    };
    let cg = layout_grid_geometry(&cols, 200.0, 100.0);
    // usable = 200 - 20 - 20 = 160 => 2 columns of 80: [10..90], [110..190]
    assert_eq!(cg.bands.len(), 2);
    assert_near(cg.bands[0].x, 10.0, "col 0 x");
    assert_near(cg.bands[0].width, 80.0, "col 0 w");
    assert_near(cg.bands[1].x, 110.0, "col 1 x");

    let hidden_rows = LayoutGrid {
        visible: false,
        kind: LayoutGridKind::Rows,
        color: Color::WHITE,
        size: 10.0,
        count: 4,
        gutter: 0.0,
        margin: 0.0,
        offset: 0.0,
    };
    let snaps = grid_snap_lines(&[grid, cols, hidden_rows], 200.0, 100.0);
    assert_eq!(snaps.vertical, vec![0.0, 10.0, 50.0, 90.0, 100.0, 110.0, 150.0, 190.0, 200.0]);
    assert_eq!(snaps.horizontal, vec![0.0, 50.0, 100.0]);
}

#[test]
fn arc_sharing_preserved_on_noop_layout_run() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        200.0,
        100.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Fixed,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            ..AutoLayout::default()
        },
    );
    let c1 = add_rect(&mut scene, frame, 40.0, 30.0, None);
    let c2 = add_rect(&mut scene, frame, 50.0, 30.0, None);

    let first = LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert!(!first.updated_nodes.is_empty());

    let p_frame = Arc::clone(scene.nodes.get(&frame).unwrap());
    let p_c1 = Arc::clone(scene.nodes.get(&c1).unwrap());
    let p_c2 = Arc::clone(scene.nodes.get(&c2).unwrap());

    let second = LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert!(second.updated_nodes.is_empty(), "idempotent second pass");
    assert!(Arc::ptr_eq(&p_frame, scene.nodes.get(&frame).unwrap()));
    assert!(Arc::ptr_eq(&p_c1, scene.nodes.get(&c1).unwrap()));
    assert!(Arc::ptr_eq(&p_c2, scene.nodes.get(&c2).unwrap()));
}

#[test]
fn baseline_alignment_and_negative_gap() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 8.0,
            cross_align: CrossAlign::Baseline,
            ..AutoLayout::default()
        },
    );
    // Rect baseline is bottom edge (30.0); mock text baseline is 16.0 with height 20.0.
    let rect = add_rect(&mut scene, frame, 20.0, 30.0, None);
    let txt = add_text(&mut scene, frame, "Hello", TextAutoResize::WidthAndHeight, 0.0, None);

    LayoutEngine::new().run_layout(&mut scene, frame, &MockWrapTextMeasure);
    // max_ascent = 30.0, max_descent = 20.0 - 16.0 = 4.0 => inner cross = 34.0
    assert_near(scene.get(frame).unwrap().transform.height, 10.0 + 34.0 + 10.0, "baseline hug height");
    assert_near(scene.get(rect).unwrap().transform.y, 10.0, "rect at top");
    assert_near(scene.get(txt).unwrap().transform.y, 10.0 + (30.0 - 16.0), "text baseline aligned");

    // Negative gap overlaps siblings cleanly without negative container width.
    let avatars = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(4.0),
            gap: -8.0,
            ..AutoLayout::default()
        },
    );
    let a1 = add_rect(&mut scene, avatars, 24.0, 24.0, None);
    let a2 = add_rect(&mut scene, avatars, 24.0, 24.0, None);
    LayoutEngine::new().run_layout(&mut scene, avatars, &NoopTextMeasure);
    assert_near(scene.get(a1).unwrap().transform.x, 4.0, "avatar 1 x");
    assert_near(scene.get(a2).unwrap().transform.x, 20.0, "avatar 2 overlaps by 8px");
    assert_near(scene.get(avatars).unwrap().transform.width, 4.0 + 40.0 + 4.0, "avatars hug width");
}

#[test]
fn wrap_hug_max_width_and_fill_on_lines() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Wrap,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            cross_gap: 6.0,
            ..AutoLayout::default()
        },
    );
    scene.get_mut(frame).unwrap().child_layout = Some(ChildLayout {
        max_width: Some(140.0), // inner wrap limit = 120
        ..ChildLayout::default()
    });
    let a = add_rect(&mut scene, frame, 70.0, 20.0, None);
    let b = add_rect(&mut scene, frame, 70.0, 20.0, None);
    LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert_near(scene.get(a).unwrap().transform.y, 10.0, "first row");
    assert_near(scene.get(b).unwrap().transform.y, 10.0 + 20.0 + 6.0, "wrapped to second row");
    assert_near(scene.get(frame).unwrap().transform.width, 90.0, "hug width fits widest row");
    assert_near(scene.get(frame).unwrap().transform.height, 66.0, "hug height fits 2 rows");

    // Fill items inside fixed-width wrap share each row's remaining space.
    let fill_wrap = make_frame(
        &mut scene,
        0.0,
        0.0,
        220.0, // inner width = 200
        0.0,
        AutoLayout {
            mode: LayoutMode::Wrap,
            sizing_h: AxisSizing::Fixed,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            cross_gap: 8.0,
            ..AutoLayout::default()
        },
    );
    let f1 = add_rect(
        &mut scene,
        fill_wrap,
        60.0,
        20.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            min_width: Some(60.0),
            ..ChildLayout::default()
        }),
    );
    let f2 = add_rect(
        &mut scene,
        fill_wrap,
        60.0,
        20.0,
        Some(ChildLayout {
            sizing_h: AxisSizing::Fill,
            min_width: Some(60.0),
            ..ChildLayout::default()
        }),
    );
    LayoutEngine::new().run_layout(&mut scene, fill_wrap, &NoopTextMeasure);
    // Both fit on row 1 and split 200 - 10 = 190 => 95 each.
    assert_near(scene.get(f1).unwrap().transform.width, 95.0, "f1 fills half row");
    assert_near(scene.get(f2).unwrap().transform.width, 95.0, "f2 fills half row");
}

#[test]
fn grid_hug_tracks_span_deficit_and_absolute_badge() {
    let mut scene = SceneStore::default();
    let grid = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Grid,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            padding: LayoutPadding::uniform(10.0),
            gap: 10.0,
            cross_gap: 10.0,
            columns: vec![GridTrack::Hug, GridTrack::Hug],
            rows: vec![GridTrack::Hug, GridTrack::Hug],
            main_align: MainAlign::End,
            cross_align: CrossAlign::End,
            ..AutoLayout::default()
        },
    );
    let _c00 = add_rect(&mut scene, grid, 40.0, 20.0, None);
    let _c10 = add_rect(&mut scene, grid, 40.0, 20.0, None);
    // Span 2 columns with width 130 > 40 + 10 + 40 = 90 => deficit 40 => +20 to each Hug col (60 each).
    let span = add_rect(
        &mut scene,
        grid,
        130.0,
        30.0,
        Some(ChildLayout {
            col_span: 2.0,
            ..ChildLayout::default()
        }),
    );
    let badge = add_rect(
        &mut scene,
        grid,
        10.0,
        10.0,
        Some(ChildLayout {
            absolute: true,
            ..ChildLayout::default()
        }),
    );
    scene.get_mut(badge).unwrap().transform.x = 5.0;
    scene.get_mut(badge).unwrap().transform.y = 5.0;

    LayoutEngine::new().run_layout(&mut scene, grid, &NoopTextMeasure);
    let gt = scene.get(grid).unwrap().transform;
    assert_near(gt.width, 10.0 + 60.0 + 10.0 + 60.0 + 10.0, "grid hug width with span deficit");
    assert_near(gt.height, 10.0 + 20.0 + 10.0 + 30.0 + 10.0, "grid hug height");
    assert_near(scene.get(span).unwrap().transform.x, 10.0, "span x");
    assert_near(scene.get(badge).unwrap().transform.x, 5.0, "abs badge stays put");

    // Hug grid with Fr columns should not collapse to zero.
    let fr_hug = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Grid,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            columns: vec![GridTrack::Fr { weight: 1.0 }, GridTrack::Fr { weight: 2.0 }],
            ..AutoLayout::default()
        },
    );
    let _f0 = add_rect(&mut scene, fr_hug, 50.0, 20.0, None);
    let _f1 = add_rect(&mut scene, fr_hug, 60.0, 20.0, None);
    LayoutEngine::new().run_layout(&mut scene, fr_hug, &NoopTextMeasure);
    // fr_unit = max(50/1, 60/2) = 50 => cols = [50, 100] => total 150.
    assert_near(scene.get(fr_hug).unwrap().transform.width, 150.0, "fr hug width");
}

#[test]
fn hugging_text_max_width_triggers_wrap_reflow_and_constraints_nested_sanitize() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        0.0,
        0.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Hug,
            ..AutoLayout::default()
        },
    );
    // 10 chars * 10px = 100px natural, clamped to max_width=40 => wraps to 3 lines (60px height).
    let txt = add_text(
        &mut scene,
        frame,
        "abcdefghij",
        TextAutoResize::WidthAndHeight,
        0.0,
        Some(ChildLayout {
            max_width: Some(40.0),
            ..ChildLayout::default()
        }),
    );
    LayoutEngine::new().run_layout(&mut scene, frame, &MockWrapTextMeasure);
    assert_near(scene.get(txt).unwrap().transform.width, 40.0, "clamped text width");
    assert_near(scene.get(txt).unwrap().transform.height, 60.0, "wrapped text height");

    // NaN / Inf inputs to constraints stay finite and safe.
    let (p, s) = apply_axis_constraint(f64::NAN, f64::INFINITY, f64::NAN, 100.0, ConstraintAxis::Scale);
    assert!(p.is_finite() && s.is_finite() && s >= 0.0);

    // Repeating columns (count = 0), Rows, and huge frame size cap.
    let rep_cols = LayoutGrid {
        visible: true,
        kind: LayoutGridKind::Columns,
        color: Color::WHITE,
        size: 10.0,
        count: 0,
        gutter: 10.0,
        margin: 0.0,
        offset: 5.0,
    };
    let g_huge = layout_grid_geometry(&rep_cols, 1e9, 100.0);
    assert!(g_huge.bands.len() <= 512);
    assert_near(g_huge.bands[0].x, 5.0, "offset respected");

    let rows = LayoutGrid {
        visible: true,
        kind: LayoutGridKind::Rows,
        color: Color::WHITE,
        size: 10.0,
        count: 2,
        gutter: 10.0,
        margin: 5.0,
        offset: 0.0,
    };
    let rg = layout_grid_geometry(&rows, 100.0, 100.0);
    // usable = 100 - 10 - 10 = 80 => 2 rows of 40: [5..45], [55..95]
    assert_eq!(rg.bands.len(), 2);
    assert_near(rg.bands[0].y, 5.0, "row 0 y");
    assert_near(rg.bands[0].height, 40.0, "row 0 h");
    assert_near(rg.bands[1].y, 55.0, "row 1 y");

    // Backward-compatible Default and missing root_id are safe no-ops.
    let engine = <LayoutEngine as Default>::default();
    let empty = engine.run_layout(&mut scene, VectorNodeId(999_999), &NoopTextMeasure);
    assert!(empty.updated_nodes.is_empty());
}

#[test]
fn absolute_child_tracks_hug_container_growth_via_constraints() {
    let mut scene = SceneStore::default();
    let frame = make_frame(
        &mut scene,
        0.0,
        0.0,
        100.0, // initial width before Hug expansion
        40.0,
        AutoLayout {
            mode: LayoutMode::Horizontal,
            sizing_h: AxisSizing::Hug,
            sizing_v: AxisSizing::Fixed,
            padding: LayoutPadding::uniform(10.0),
            ..AutoLayout::default()
        },
    );
    let _content = add_rect(&mut scene, frame, 180.0, 20.0, None); // expands Hug width to 200
    let badge = add_rect(
        &mut scene,
        frame,
        10.0,
        10.0,
        Some(ChildLayout {
            absolute: true,
            ..ChildLayout::default()
        }),
    );
    scene.get_mut(badge).unwrap().transform.x = 85.0; // 5px from right edge of 100px frame
    scene.get_mut(badge).unwrap().constraints = Constraints {
        horizontal: ConstraintAxis::Max,
        vertical: ConstraintAxis::Min,
    };

    LayoutEngine::new().run_layout(&mut scene, frame, &NoopTextMeasure);
    assert_near(scene.get(frame).unwrap().transform.width, 200.0, "hug grew to 200");
    assert_near(scene.get(badge).unwrap().transform.x, 185.0, "right-pinned abs badge shifted");
}
