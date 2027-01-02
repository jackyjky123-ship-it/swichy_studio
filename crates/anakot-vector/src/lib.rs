//! Pure Layer-0 vector types for Anakot Studio.
//!
//! Contains geometry primitives, color spaces and blend modes, multi-paint
//! stacks, stroke geometry, ordered visual effects, editable vector
//! networks, and path boolean/stroke operations with zero dependencies on
//! other `anakot-*` crates.

pub mod color;
pub mod effect;
pub mod geom;
pub mod paint;
pub mod pathops;
pub mod stroke;
pub mod vector_network;

pub use color::{Color, ColorSpace, VectorBlendMode};
pub use effect::{BlurGradient, Effect, EffectKind};
pub use geom::{
    adaptive_arc_tolerance, apply_handle_mirroring, arrow_path, bezpath_to_network,
    block_arrow_path, cross_path, diamond_path, ellipse_arc_path, ellipse_path,
    fit_cubics_to_polyline, heart_path, line_path, network_to_bezpath, polygon_path, rect_path,
    round_network_vertex_corners, round_polygon_corners, rounded_polygon_path, rounded_star_path,
    sanitize_coord, sanitize_dim, sanitize_f32, sanitize_f64, simplify_path,
    simplify_polyline_rdp, smooth_stroke, star_path, Affine, BezPath, CornerRadii, CornerStyle,
    Corners, CubicBez, NodeTransform, PathEl, Point, QuadBez, Rect, Size, Vec2,
    DEFAULT_ARC_TOLERANCE, MAX_COORD,
};
pub use paint::{
    GradientHandles, GradientKind, GradientPaint, GradientStop, ImageFilters, ImagePaint,
    ImageScaleMode, Paint, PaintKind, PatternPaint, PatternTileType,
};
pub use pathops::{
    boolean_op, boolean_op_many, boolean_op_with_rule, ensure_closed_path, outline_stroke,
    round_path_corners, sanitize_path, BoolOp, PathOpError,
};
pub use stroke::{
    DynamicStroke, FreehandStrokeOptions, FreehandTaperMode, PerSideWeight, StrokeAlign,
    StrokeCap, StrokeJoin, StrokeProps, WidthProfile, WidthStop,
};
pub use vector_network::{
    HandleMirroring, VectorNetwork, VectorRegion, VectorSegment, VectorVertex, WindingRule,
};

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;
    use std::collections::BTreeMap;

    #[test]
    fn color_parsing_and_space_conversions_round_trip() {
        let hex = Color::from_hex("#3584e4").expect("hex");
        assert_eq!(hex.to_hex(), "#3584e4");
        assert_eq!(Color::from_hex("#f0a").expect("short hex").to_rgba8(), [255, 0, 170, 255]);
        assert_eq!(
            Color::parse_css("rgba(53, 132, 228, 0.5)")
                .expect("rgba")
                .to_rgba8()[0..3],
            [53, 132, 228]
        );
        assert!(Color::parse_css("hsl(210 76% 55% / 80%)").is_some());
        assert!(Color::parse_css("oklch(0.62 0.15 250 / 1)").is_some());
        assert_eq!(Color::parse_css("white"), Some(Color::WHITE));

        let [h, s, b] = hex.to_hsb();
        let back_hsb = Color::from_hsb(h, s, b, hex.a);
        assert!((back_hsb.r - hex.r).abs() < 0.01);
        assert!((back_hsb.g - hex.g).abs() < 0.01);
        assert!((back_hsb.b - hex.b).abs() < 0.01);

        let [hl, hs, l] = hex.to_hsl();
        let back_hsl = Color::from_hsl(hl, hs, l, hex.a);
        assert!((back_hsl.r - hex.r).abs() < 0.01);
        assert!((back_hsl.g - hex.g).abs() < 0.01);
        assert!((back_hsl.b - hex.b).abs() < 0.01);

        let [ol, oc, oh] = hex.to_oklch();
        let back_ok = Color::from_oklch(ol, oc, oh, hex.a);
        assert!((back_ok.r - hex.r).abs() < 0.02);
        assert!((back_ok.g - hex.g).abs() < 0.02);
        assert!((back_ok.b - hex.b).abs() < 0.02);

        assert_eq!(VectorBlendMode::ALL.len(), 17);
    }

    #[test]
    fn sanitization_clamps_nan_inf_and_huge_values() {
        let mut xf = NodeTransform {
            x: f64::NAN,
            y: f64::INFINITY,
            width: -10.0,
            height: 1e12,
            rotation_deg: f64::NEG_INFINITY,
            flip_x: true,
            flip_y: false,
        };
        xf.sanitize();
        assert_eq!(xf.x, 0.0);
        assert_eq!(xf.y, 0.0);
        assert_eq!(xf.width, 0.0);
        assert_eq!(xf.height, MAX_COORD);
        assert_eq!(xf.rotation_deg, 0.0);

        let mut corners = Corners {
            radii: CornerRadii {
                tl: f64::NAN,
                tr: 1e12,
                br: -5.0,
                bl: 20.0,
            },
            style: CornerStyle::Round,
            smoothing: 2.5,
        };
        corners.sanitize();
        assert_eq!(corners.radii.tl, 0.0);
        assert_eq!(corners.radii.tr, MAX_COORD);
        assert_eq!(corners.radii.br, 0.0);
        assert_eq!(corners.smoothing, 1.0);
        let clamped = corners.radii.clamped_to_box(100.0, 60.0);
        assert!(clamped.tl + clamped.tr <= 100.0 + 1e-6);

        let mut stroke = StrokeProps {
            weight: f64::NAN,
            miter_limit: 0.2,
            dashes: vec![-5.0, f64::INFINITY, 12.0],
            dash_offset: f64::NAN,
            freehand: Some(FreehandStrokeOptions {
                thinning: 5.0,
                smoothing: -2.0,
                ..FreehandStrokeOptions::default()
            }),
            ..StrokeProps::default()
        };
        stroke.sanitize();
        assert_eq!(stroke.weight, 1.0);
        assert_eq!(stroke.miter_limit, 1.0);
        assert_eq!(stroke.dashes, vec![0.0, 0.0, 12.0]);
        assert_eq!(stroke.freehand.as_ref().unwrap().thinning, 1.0);
        assert_eq!(stroke.freehand.as_ref().unwrap().smoothing, 0.0);

        let mut effect = Effect::new(
            "e1",
            EffectKind::Shader {
                shader_id: "grain".into(),
                params: BTreeMap::from([("amt".into(), f64::NAN), ("big".into(), 1e9)]),
            },
        );
        effect.sanitize();
        if let EffectKind::Shader { params, .. } = effect.kind {
            assert_eq!(params["amt"], 0.0);
            assert_eq!(params["big"], 1e6);
        }
    }

    #[test]
    fn vector_network_prunes_invalid_indices_and_round_trips_serde() {
        let mut net = VectorNetwork {
            vertices: vec![
                VectorVertex::with_pressure(0.0, 0.0, Some(f32::NAN)),
                VectorVertex::with_pressure(10.0, 0.0, Some(1.5)),
                VectorVertex::with_pressure(10.0, 10.0, Some(0.5)),
            ],
            segments: vec![
                VectorSegment::line(0, 1),
                VectorSegment::line(1, 2),
                VectorSegment::line(2, 99), // invalid
                VectorSegment::line(2, 0),
            ],
            regions: vec![
                VectorRegion {
                    winding_rule: WindingRule::EvenOdd,
                    loops: vec![vec![0, 1, 2, 42]],
                    fills: vec![Paint::solid(Color::from_rgba8(20, 40, 60, 255))],
                },
                VectorRegion {
                    winding_rule: WindingRule::NonZero,
                    loops: vec![vec![999]],
                    fills: Vec::new(),
                },
            ],
        };
        net.sanitize();
        assert_eq!(net.vertices[0].pressure, None);
        assert_eq!(net.vertices[1].pressure, Some(1.0));
        assert_eq!(net.segments.len(), 3);
        assert_eq!(net.regions.len(), 1);
        assert_eq!(net.regions[0].loops[0], vec![0, 1, 2]);

        let json = serde_json::to_string(&net).expect("serialize");
        let back: VectorNetwork = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(net, back);
    }

    #[test]
    fn paint_effect_and_builders_round_trip() {
        let paints = vec![
            Paint::solid(Color::from_hex("#ff5577").unwrap()),
            Paint {
                visible: true,
                opacity: 0.75,
                blend: VectorBlendMode::Multiply,
                kind: PaintKind::Gradient(GradientPaint {
                    kind: GradientKind::Angular,
                    stops: vec![
                        GradientStop {
                            position: 0.0,
                            color: Color::BLACK,
                        },
                        GradientStop {
                            position: 1.0,
                            color: Color::WHITE,
                        },
                    ],
                    handles: GradientHandles::default(),
                }),
                palette_slot: Some(2),
            },
            Paint {
                visible: true,
                opacity: 1.0,
                blend: VectorBlendMode::Normal,
                kind: PaintKind::Image(ImagePaint {
                    asset_path: "assets/tex.png".into(),
                    scale_mode: ImageScaleMode::Tile,
                    tile_scale: 1.5,
                    rotation_deg: 15.0,
                    crop_rect: None,
                    filters: ImageFilters::default(),
                }),
                palette_slot: None,
            },
            Paint {
                visible: true,
                opacity: 1.0,
                blend: VectorBlendMode::Normal,
                kind: PaintKind::Pattern(PatternPaint {
                    source_node_id: Some(7),
                    asset_path: None,
                    tile_type: PatternTileType::BrickHorizontal,
                    scale: 2.0,
                    spacing: [4.0, 6.0],
                    rotation_deg: 30.0,
                }),
                palette_slot: None,
            },
        ];
        let json = serde_json::to_string(&paints).unwrap();
        let back: Vec<Paint> = serde_json::from_str(&json).unwrap();
        assert_eq!(paints, back);

        assert!(Effect::new(
            "g1",
            EffectKind::Glass {
                refraction: 0.4,
                dispersion: 0.2,
                depth: 0.5,
                frost: 0.3,
                specular: 0.6,
            }
        )
        .requires_underlay());
        assert!(!Effect::new(
            "d1",
            EffectKind::DropShadow {
                color: Color::BLACK,
                offset_x: 0.0,
                offset_y: 4.0,
                blur: 8.0,
                spread: 0.0,
                show_behind_transparent: false,
            }
        )
        .requires_underlay());

        assert!(!rect_path(120.0, 80.0, &Corners::uniform(12.0, CornerStyle::Round, 0.6)).is_empty());
        assert!(!ellipse_path(80.0, 80.0).is_empty());
        assert!(!polygon_path(80.0, 80.0, 6).is_empty());
        assert!(!star_path(80.0, 80.0, 5, 0.45).is_empty());
        assert!(!line_path(100.0, 0.0).is_empty());
    }

    fn all_elements_finite(path: &BezPath) -> bool {
        path.iter().all(geom::el_is_finite)
    }

    fn path_area(path: &BezPath) -> f64 {
        path.area()
    }

    mod geom_tests {
        use super::*;

        #[test]
        fn rect_independent_radii_styles_and_squircle_smoothing() {
            let mixed = Corners {
                radii: CornerRadii {
                    tl: 16.0,
                    tr: 8.0,
                    br: 24.0,
                    bl: 0.0,
                },
                style: CornerStyle::Round,
                smoothing: 0.0,
            };
            let circular = rect_path(120.0, 80.0, &mixed);
            assert!(all_elements_finite(&circular));
            let bb = circular.bounding_box();
            assert!((bb.x0).abs() < 1e-6 && (bb.y0).abs() < 1e-6);
            assert!((bb.x1 - 120.0).abs() < 1e-6 && (bb.y1 - 80.0).abs() < 1e-6);

            let squircle = rect_path(
                120.0,
                80.0,
                &Corners {
                    smoothing: 0.6,
                    ..mixed
                },
            );
            assert!(all_elements_finite(&squircle));
            // Continuous smoothing emits shoulder cubics around each rounded corner.
            assert!(squircle.elements().len() > circular.elements().len());
            assert!(path_area(&squircle).abs() < path_area(&circular).abs() + 50.0);

            for style in [
                CornerStyle::Round,
                CornerStyle::Chamfer,
                CornerStyle::Concave,
                CornerStyle::Notch,
            ] {
                let p = rect_path(100.0, 60.0, &Corners::uniform(12.0, style, 0.5));
                assert!(all_elements_finite(&p));
                assert!(path_area(&p).abs() > 1000.0);
            }

            // Huge 1e9 radii and NaN radii clamp cleanly without overflow or NaN.
            let huge = rect_path(100.0, 60.0, &Corners::uniform(1e9, CornerStyle::Round, 0.8));
            assert!(all_elements_finite(&huge));
            assert!(path_area(&huge).abs() > 100.0);
            let nan_r = Corners {
                radii: CornerRadii {
                    tl: f64::NAN,
                    tr: f64::INFINITY,
                    br: -40.0,
                    bl: 1e12,
                },
                style: CornerStyle::Round,
                smoothing: f64::NAN,
            };
            let nan_rect = rect_path(100.0, 60.0, &nan_r);
            assert!(all_elements_finite(&nan_rect));
        }

        #[test]
        fn ellipse_arcs_pie_ring_and_partial_ring() {
            let full = ellipse_arc_path(100.0, 100.0, 0.0, 360.0, 0.0);
            assert!(all_elements_finite(&full));
            let expected = std::f64::consts::PI * 50.0 * 50.0;
            assert!((full.area().abs() - expected).abs() < 25.0);

            let ring = ellipse_arc_path(100.0, 100.0, -90.0, 360.0, 0.5);
            assert!(all_elements_finite(&ring));
            let ring_expected = expected * 0.75;
            assert!((ring.area().abs() - ring_expected).abs() < 30.0);

            let pie = ellipse_arc_path(100.0, 100.0, -90.0, 90.0, 0.0);
            assert!(all_elements_finite(&pie));
            assert!((pie.area().abs() - expected * 0.25).abs() < 20.0);

            let sector = ellipse_arc_path(100.0, 100.0, 0.0, 180.0, 0.5);
            assert!(all_elements_finite(&sector));
            assert!((sector.area().abs() - ring_expected * 0.5).abs() < 30.0);

            assert!(ellipse_arc_path(100.0, 100.0, 0.0, 0.0, 0.0).is_empty());
            assert!(all_elements_finite(&ellipse_arc_path(
                100.0,
                80.0,
                f64::NAN,
                -270.0,
                f64::INFINITY,
            )));
        }

        #[test]
        fn all_primitive_and_legacy_builders_produce_finite_geometry() {
            let corners = Corners::uniform(6.0, CornerStyle::Round, 0.4);
            for (name, p) in [
                ("poly3", rounded_polygon_path(80.0, 80.0, 3, &corners)),
                ("poly6", polygon_path(80.0, 80.0, 6)),
                ("poly8", rounded_polygon_path(80.0, 80.0, 8, &corners)),
                ("star5", rounded_star_path(80.0, 80.0, 5, 0.45, &corners)),
                ("line", line_path(100.0, 0.0)),
                ("vline", line_path(0.0, 100.0)),
                ("arrow", arrow_path(120.0, 32.0)),
                ("arrow_h0", arrow_path(100.0, 0.0)),
                ("heart", heart_path(80.0, 80.0)),
                ("diamond", diamond_path(80.0, 80.0, &corners)),
                ("cross", cross_path(80.0, 80.0, 33.0, &corners)),
                ("block_arrow", block_arrow_path(120.0, 60.0, 40.0, 35.0, &corners)),
            ] {
                assert!(!p.is_empty(), "{name} empty");
                assert!(all_elements_finite(&p), "{name} non-finite");
            }

            // Huge/NaN dimension stress check.
            assert!(heart_path(0.0, 50.0).is_empty());
            assert!(diamond_path(f64::NAN, 50.0, &Corners::default()).is_empty());
            assert!(all_elements_finite(&cross_path(100.0, 100.0, 1e9, &Corners::uniform(1e9, CornerStyle::Notch, 1.0))));
        }

        #[test]
        fn simplify_and_smooth_stroke_handle_edge_cases() {
            let mut dense = BezPath::new();
            dense.move_to((0.0, 0.0));
            for i in 1..=100 {
                let x = i as f64 * 2.0;
                let y = (x * 0.05).sin() * 40.0;
                dense.line_to((x, y));
            }
            let simplified = simplify_path(&dense, 1.5);
            assert!(all_elements_finite(&simplified));
            assert!(simplified.elements().len() < dense.elements().len());
            assert!(simplified
                .elements()
                .iter()
                .any(|el| matches!(el, PathEl::CurveTo(..))));

            // Single-point, NaN, and pressure-varied freehand strokes.
            let opts = FreehandStrokeOptions {
                taper_mode: FreehandTaperMode::Distance,
                taper_distance: 18.0,
                ..FreehandStrokeOptions::default()
            };
            let dot = smooth_stroke(&[(10.0, 20.0, Some(0.8))], &opts, 12.0);
            assert!(all_elements_finite(&dot) && dot.area().abs() > 1.0);

            let empty = smooth_stroke(&[(f64::NAN, 10.0, None)], &opts, 10.0);
            assert!(empty.is_empty());

            let stroke_pts = vec![
                (0.0, 0.0, Some(0.2)),
                (15.0, 4.0, Some(0.7)),
                (35.0, 12.0, None),
                (60.0, 5.0, Some(0.9)),
                (85.0, 20.0, Some(0.3)),
            ];
            let outline = smooth_stroke(&stroke_pts, &opts, 14.0);
            assert!(all_elements_finite(&outline));
            assert!(outline.area().abs() > 50.0);
        }

        #[test]
        fn vector_network_conversion_rounding_and_mirroring() {
            let src = rect_path(80.0, 50.0, &Corners::uniform(10.0, CornerStyle::Round, 0.0));
            let net = bezpath_to_network(&src);
            assert!(!net.vertices.is_empty());
            assert!(!net.segments.is_empty());
            assert_eq!(net.regions.len(), 1);
            let back = network_to_bezpath(&net);
            assert!(all_elements_finite(&back));
            assert!((back.area().abs() - src.area().abs()).abs() < 2.0);

            // Quadratic segment elevates cleanly to cubic tangents.
            let mut quad = BezPath::new();
            quad.move_to((0.0, 0.0));
            quad.quad_to((50.0, 80.0), (100.0, 0.0));
            let qnet = bezpath_to_network(&quad);
            let qback = network_to_bezpath(&qnet);
            assert!((qback.bounding_box().y1 - quad.bounding_box().y1).abs() < 1e-4);

            // Vertex corner rounding on square network.
            let mut sq = VectorNetwork::from_polygon_loops(
                &[vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]]],
                WindingRule::NonZero,
                Vec::new(),
            );
            sq.vertices[0].corner_radius = 20.0;
            let rounded = round_network_vertex_corners(&sq, CornerStyle::Round, 0.0);
            assert!(all_elements_finite(&rounded));
            assert!(rounded.area().abs() < 10_000.0 && rounded.area().abs() > 9_000.0);

            // Handle mirroring: Angle preserves opposite handle length; AngleAndLength copies length.
            let mut mnet = VectorNetwork {
                vertices: vec![
                    VectorVertex::new(0.0, 0.0),
                    VectorVertex {
                        x: 50.0,
                        y: 0.0,
                        corner_radius: 0.0,
                        handle_mirroring: HandleMirroring::Angle,
                        pressure: None,
                    },
                    VectorVertex::new(100.0, 0.0),
                ],
                segments: vec![
                    VectorSegment {
                        start: 0,
                        end: 1,
                        tangent_start: [0.0, 0.0],
                        tangent_end: [-20.0, 0.0],
                    },
                    VectorSegment {
                        start: 1,
                        end: 2,
                        tangent_start: [10.0, 0.0],
                        tangent_end: [0.0, 0.0],
                    },
                ],
                regions: Vec::new(),
            };
            mnet.segments[0].tangent_end = [0.0, -30.0];
            apply_handle_mirroring(&mut mnet, 1, 0, false);
            assert!((mnet.segments[1].tangent_start[0]).abs() < 1e-6);
            assert!((mnet.segments[1].tangent_start[1] - 10.0).abs() < 1e-6);

            mnet.vertices[1].handle_mirroring = HandleMirroring::AngleAndLength;
            mnet.segments[0].tangent_end = [-12.0, -16.0];
            apply_handle_mirroring(&mut mnet, 1, 0, false);
            assert!((mnet.segments[1].tangent_start[0] - 12.0).abs() < 1e-6);
            assert!((mnet.segments[1].tangent_start[1] - 16.0).abs() < 1e-6);

            // Unsanitized NaN/Inf vertices & tangents must never leak non-finite output.
            let bad_closed = VectorNetwork {
                vertices: vec![
                    VectorVertex {
                        x: f64::NAN,
                        y: 0.0,
                        corner_radius: 12.0,
                        handle_mirroring: HandleMirroring::None,
                        pressure: None,
                    },
                    VectorVertex {
                        x: 100.0,
                        y: f64::INFINITY,
                        corner_radius: 12.0,
                        handle_mirroring: HandleMirroring::None,
                        pressure: None,
                    },
                    VectorVertex {
                        x: 100.0,
                        y: 100.0,
                        corner_radius: 12.0,
                        handle_mirroring: HandleMirroring::None,
                        pressure: None,
                    },
                    VectorVertex {
                        x: 0.0,
                        y: 100.0,
                        corner_radius: 12.0,
                        handle_mirroring: HandleMirroring::None,
                        pressure: None,
                    },
                ],
                segments: vec![
                    VectorSegment::line(0, 1),
                    VectorSegment::line(1, 2),
                    VectorSegment::line(2, 3),
                    VectorSegment::line(3, 0),
                ],
                regions: vec![VectorRegion {
                    winding_rule: WindingRule::NonZero,
                    loops: vec![vec![0, 1, 2, 3]],
                    fills: Vec::new(),
                }],
            };
            assert!(all_elements_finite(&round_network_vertex_corners(
                &bad_closed,
                CornerStyle::Round,
                0.5,
            )));
            let bad_open = VectorNetwork {
                regions: Vec::new(),
                ..bad_closed
            };
            assert!(all_elements_finite(&round_network_vertex_corners(
                &bad_open,
                CornerStyle::Round,
                0.5,
            )));

            mnet.vertices[1].handle_mirroring = HandleMirroring::Angle;
            mnet.segments[1].tangent_start = [f64::NAN, f64::INFINITY];
            mnet.segments[0].tangent_end = [0.0, -20.0];
            apply_handle_mirroring(&mut mnet, 1, 0, false);
            assert!(mnet.segments[1].tangent_start[0].is_finite());
            assert!(mnet.segments[1].tangent_start[1].is_finite());
        }
    }

    mod pathops_tests {
        use super::*;

        fn square(x: f64, y: f64, s: f64) -> BezPath {
            let mut p = rect_path(s, s, &Corners::default());
            p.apply_affine(Affine::translate((x, y)));
            p
        }

        #[test]
        fn boolean_ops_exact_areas_for_overlapping_squares() {
            let a = square(0.0, 0.0, 100.0);
            let b = square(50.0, 0.0, 100.0);

            let u = boolean_op(&a, &b, BoolOp::Union).expect("union");
            assert!((u.area().abs() - 15_000.0).abs() < 1.0);

            let i = boolean_op(&a, &b, BoolOp::Intersect).expect("intersect");
            assert!((i.area().abs() - 5_000.0).abs() < 1.0);

            let s = boolean_op(&a, &b, BoolOp::Subtract).expect("subtract");
            assert!((s.area().abs() - 5_000.0).abs() < 1.0);

            let x = boolean_op(&a, &b, BoolOp::Exclude).expect("exclude");
            assert!((x.area().abs() - 10_000.0).abs() < 1.0);

            let many = boolean_op_many(&[a.clone(), b.clone(), square(100.0, 0.0, 100.0)], BoolOp::Union)
                .expect("many union");
            assert!((many.area().abs() - 20_000.0).abs() < 1.0);
        }

        #[test]
        fn boolean_ops_handle_degenerate_nan_self_intersection_and_huge_coords() {
            // NaN & zero-length segments stripped cleanly before linesweeper.
            let mut dirty = BezPath::new();
            dirty.move_to((0.0, 0.0));
            dirty.line_to((0.0, 0.0));
            dirty.line_to((f64::NAN, 10.0));
            dirty.line_to((50.0, 0.0));
            dirty.line_to((50.0, 50.0));
            dirty.line_to((0.0, 50.0));
            dirty.close_path();

            let b = square(25.0, 25.0, 50.0);
            let res = boolean_op(&dirty, &b, BoolOp::Union).expect("dirty union");
            assert!(all_elements_finite(&res));
            assert!(res.area().abs() > 4_000.0);

            // Empty inputs short-circuit cleanly.
            assert!(boolean_op(&BezPath::new(), &b, BoolOp::Intersect).unwrap().is_empty());
            assert!(!boolean_op(&BezPath::new(), &b, BoolOp::Union).unwrap().is_empty());
            assert_eq!(boolean_op_many(&[], BoolOp::Union), Err(PathOpError::EmptyInput));

            // Self-intersecting bowtie (figure-8) + square.
            let mut bowtie = BezPath::new();
            bowtie.move_to((0.0, 0.0));
            bowtie.line_to((100.0, 100.0));
            bowtie.line_to((100.0, 0.0));
            bowtie.line_to((0.0, 100.0));
            bowtie.close_path();
            let bt = boolean_op_with_rule(&bowtie, &b, BoolOp::Union, WindingRule::EvenOdd)
                .expect("bowtie union");
            assert!(all_elements_finite(&bt));
            assert!(bt.area().abs() > 4_000.0);

            // Curved self-intersecting loop.
            let mut curve_loop = BezPath::new();
            curve_loop.move_to((0.0, 50.0));
            curve_loop.curve_to((100.0, -50.0), (100.0, 150.0), (0.0, 50.0));
            curve_loop.curve_to((40.0, 10.0), (60.0, 90.0), (100.0, 50.0));
            curve_loop.line_to((0.0, 50.0));
            curve_loop.close_path();
            let cl = boolean_op(&curve_loop, &b, BoolOp::Union).expect("curve loop union");
            assert!(all_elements_finite(&cl));

            // Huge 1e9 coordinates clamped and resolved stably.
            let huge_a = square(1e9 - 100.0, 1e9 - 100.0, 100.0);
            let huge_b = square(1e9 - 50.0, 1e9 - 100.0, 100.0);
            let huge_u = boolean_op(&huge_a, &huge_b, BoolOp::Union).expect("huge union");
            assert!(all_elements_finite(&huge_u));
            assert!(huge_u.area().abs() > 1_000.0);

            // Disjoint open zero-length line path yields empty / safe result.
            let mut deg = BezPath::new();
            deg.move_to((5.0, 5.0));
            deg.line_to((5.0, 5.0));
            deg.close_path();
            let out = boolean_op(&deg, &b, BoolOp::Subtract).expect("degenerate subtract");
            assert!(out.is_empty());

            // Shared collinear edge union, tangent circles, nested hole subtract, collinear zero-area triangle.
            let adj_a = square(0.0, 0.0, 50.0);
            let adj_b = square(50.0, 0.0, 50.0);
            let adj_u = boolean_op(&adj_a, &adj_b, BoolOp::Union).expect("adjacent union");
            assert!((adj_u.area().abs() - 5_000.0).abs() < 1.0);

            let c1 = ellipse_path(60.0, 60.0);
            let mut c2 = ellipse_path(60.0, 60.0);
            c2.apply_affine(Affine::translate((60.0, 0.0)));
            let tan_u = boolean_op(&c1, &c2, BoolOp::Union).expect("tangent circles union");
            assert!(all_elements_finite(&tan_u));
            assert!((tan_u.area().abs() - 2.0 * std::f64::consts::PI * 900.0).abs() < 40.0);

            let outer = square(0.0, 0.0, 100.0);
            let inner = square(25.0, 25.0, 50.0);
            let hole = boolean_op(&outer, &inner, BoolOp::Subtract).expect("hole subtract");
            assert!((hole.area().abs() - 7_500.0).abs() < 1.0);

            let mut collin = BezPath::new();
            collin.move_to((0.0, 0.0));
            collin.line_to((50.0, 0.0));
            collin.line_to((100.0, 0.0));
            collin.close_path();
            let col_out = boolean_op(&outer, &collin, BoolOp::Subtract).expect("collinear subtract");
            assert!((col_out.area().abs() - 10_000.0).abs() < 1.0);
        }

        #[test]
        fn outline_stroke_alignment_dashes_caps_perside_width_and_wobble() {
            let sq = square(0.0, 0.0, 100.0);

            let inside = outline_stroke(
                &sq,
                &StrokeProps {
                    weight: 10.0,
                    align: StrokeAlign::Inside,
                    ..StrokeProps::default()
                },
                true,
            );
            let outside = outline_stroke(
                &sq,
                &StrokeProps {
                    weight: 10.0,
                    align: StrokeAlign::Outside,
                    ..StrokeProps::default()
                },
                true,
            );
            let center = outline_stroke(
                &sq,
                &StrokeProps {
                    weight: 10.0,
                    align: StrokeAlign::Center,
                    ..StrokeProps::default()
                },
                true,
            );
            assert!(all_elements_finite(&inside) && all_elements_finite(&outside) && all_elements_finite(&center));
            let ib = inside.bounding_box();
            let ob = outside.bounding_box();
            assert!(ib.x0 >= -0.5 && ib.x1 <= 100.5 && ib.y0 >= -0.5 && ib.y1 <= 100.5);
            assert!(ob.x0 <= -9.5 && ob.x1 >= 109.5 && ob.y0 <= -9.5 && ob.y1 >= 109.5);

            // Open line with Inside/Outside alignment must match Center width (never 2x).
            let line = line_path(120.0, 20.0);
            let open_center = outline_stroke(
                &line,
                &StrokeProps {
                    weight: 10.0,
                    align: StrokeAlign::Center,
                    ..StrokeProps::default()
                },
                false,
            );
            let open_inside = outline_stroke(
                &line,
                &StrokeProps {
                    weight: 10.0,
                    align: StrokeAlign::Inside,
                    ..StrokeProps::default()
                },
                false,
            );
            let open_outside = outline_stroke(
                &line,
                &StrokeProps {
                    weight: 10.0,
                    align: StrokeAlign::Outside,
                    ..StrokeProps::default()
                },
                false,
            );
            let cb = open_center.bounding_box();
            assert!((cb.height() - 10.0).abs() < 1e-6);
            assert!((open_inside.bounding_box().height() - cb.height()).abs() < 1e-6);
            assert!((open_outside.bounding_box().height() - cb.height()).abs() < 1e-6);

            // Per-side rectangle border weights.
            let ps = outline_stroke(
                &sq,
                &StrokeProps {
                    weight: 1.0,
                    align: StrokeAlign::Inside,
                    per_side: Some(PerSideWeight {
                        top: 4.0,
                        right: 8.0,
                        bottom: 12.0,
                        left: 16.0,
                    }),
                    ..StrokeProps::default()
                },
                true,
            );
            assert!(all_elements_finite(&ps));
            let expected_area = 100.0 * 100.0 - (100.0 - 24.0) * (100.0 - 16.0);
            assert!((ps.area().abs() - expected_area).abs() < 1.0);

            // Open dashed line with arrowheads, joins, miter limit.
            let dashed = outline_stroke(
                &line,
                &StrokeProps {
                    weight: 6.0,
                    start_cap: StrokeCap::Circle,
                    end_cap: StrokeCap::ArrowTriangle,
                    join: StrokeJoin::Miter,
                    miter_limit: 4.0,
                    dashes: vec![12.0, 8.0],
                    dash_offset: 3.0,
                    ..StrokeProps::default()
                },
                false,
            );
            assert!(all_elements_finite(&dashed) && !dashed.is_empty());

            // All arrowhead / cap variants produce finite geometry.
            for cap in [
                StrokeCap::None,
                StrokeCap::Round,
                StrokeCap::Square,
                StrokeCap::ArrowLines,
                StrokeCap::ArrowEquilateral,
                StrokeCap::ArrowTriangle,
                StrokeCap::Diamond,
                StrokeCap::Circle,
            ] {
                let cap_out = outline_stroke(
                    &line,
                    &StrokeProps {
                        weight: 4.0,
                        start_cap: cap,
                        end_cap: cap,
                        ..StrokeProps::default()
                    },
                    false,
                );
                assert!(all_elements_finite(&cap_out) && !cap_out.is_empty());
            }

            // Variable width profile + dynamic wobble.
            let tapered = outline_stroke(
                &line,
                &StrokeProps {
                    weight: 10.0,
                    width_profile: Some(WidthProfile {
                        stops: vec![
                            WidthStop { t: 0.0, width_ratio: 0.2 },
                            WidthStop { t: 0.5, width_ratio: 2.0 },
                            WidthStop { t: 1.0, width_ratio: 0.2 },
                        ],
                    }),
                    dynamic_stroke: Some(DynamicStroke {
                        frequency: 2.5,
                        amplitude: 3.0,
                        seed: 42,
                    }),
                    ..StrokeProps::default()
                },
                false,
            );
            assert!(all_elements_finite(&tapered) && !tapered.is_empty());
        }

        #[test]
        fn round_path_corners_supports_closed_open_and_preserves_curves() {
            let sq = square(0.0, 0.0, 100.0);
            for style in [
                CornerStyle::Round,
                CornerStyle::Chamfer,
                CornerStyle::Concave,
                CornerStyle::Notch,
            ] {
                let r = round_path_corners(&sq, &Corners::uniform(15.0, style, 0.6));
                assert!(all_elements_finite(&r));
                assert!(r.area().abs() < 10_000.0 && r.area().abs() > 7_000.0);
            }

            let mut open = BezPath::new();
            open.move_to((0.0, 0.0));
            open.line_to((50.0, 0.0));
            open.line_to((50.0, 50.0));
            let ro = round_path_corners(&open, &Corners::uniform(10.0, CornerStyle::Round, 0.0));
            assert!(all_elements_finite(&ro));
            assert!(ro.elements().iter().any(|e| matches!(e, PathEl::CurveTo(..))));

            let ell = ellipse_path(80.0, 60.0);
            let re = round_path_corners(&ell, &Corners::uniform(10.0, CornerStyle::Round, 0.0));
            assert_eq!(re.elements().len(), ell.elements().len());
        }
    }
}
