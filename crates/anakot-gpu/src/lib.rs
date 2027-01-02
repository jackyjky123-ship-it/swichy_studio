//! Pure-Rust `wgpu` rendering engine powered by Khronos Slang shaders compiled
//! to WGSL at build time via `anakot-slang-build`.
//!
//! Public surfaces for `anakot-ui`, `anakot-editor`, and `anakot-export`:
//! - [`GpuContext`]: windowed surface or headless offscreen `wgpu` context + RGBA8 readback.
//! - [`UiBatchRenderer`]: instanced SDF rounded rects, borders, shadows, gradients, lines,
//!   circles, and textured glyph-atlas quads (`shaders/ui_sdf.slang`).
//! - [`StageCompositor`]: multi-layer [`anakot_core::MotionScene`] & media frame compositor
//!   with intro/outro transitions (`shaders/compositor.slang`).
//! - [`WaveformRenderer`]: GPU timeline audio waveforms and right-edge stereo dB meter
//!   (`shaders/waveform.slang`).

pub mod background;
pub mod compositor;
pub mod context;
pub mod modifiers;
pub mod ui_batch;
pub mod vector_raster;
pub mod waveform;

pub use background::BackgroundPipeline;
pub use compositor::{ActiveTransition, ActiveTransitionPreset, StageCompositor};
pub use context::{GpuContext, GpuError, OffscreenTarget, SurfaceState};
pub use modifiers::ModifierPipeline;
pub use ui_batch::{UiBatchRenderer, UiRect};
pub use vector_raster::freehand_helpers::{
    generate_stroke_outline, PaintOnionSkinFlags, ONION_NEXT_TINT, ONION_PREV_TINT,
};
pub use vector_raster::{
    quantize_scale_bucket, NodeCacheKey, RasterizedTile, TileCacheKey, VectorRasterCache,
    VectorRenderPlan, VectorStagePlacement, ViewportRect, DEFAULT_VECTOR_CACHE_BUDGET_BYTES,
    VECTOR_TILE_SIZE,
};
pub use waveform::{StereoMeterDraw, WaveformDraw, WaveformRenderer};

/// Compiled WGSL source produced from `shaders/ui_sdf.slang` by `slangc`.
pub const UI_SDF_WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/ui_sdf.wgsl"));
/// Compiled WGSL source produced from `shaders/compositor.slang` by `slangc`.
pub const COMPOSITOR_WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/compositor.wgsl"));
/// Compiled WGSL source produced from `shaders/waveform.slang` by `slangc`.
pub const WAVEFORM_WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/waveform.wgsl"));
/// Compiled WGSL source produced from `shaders/modifiers.slang` by `slangc`.
pub const MODIFIERS_WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/modifiers.wgsl"));
/// Compiled WGSL source produced from `shaders/background.slang` by `slangc`.
pub const BACKGROUND_WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/background.wgsl"));

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::{create_demo_project, TransitionKind, TransitionPlacement};

    #[test]
    fn compiled_slang_wgsl_sources_contain_vertex_and_fragment_entrypoints() {
        for (name, wgsl) in [
            ("ui_sdf", UI_SDF_WGSL),
            ("compositor", COMPOSITOR_WGSL),
            ("waveform", WAVEFORM_WGSL),
            ("modifiers", MODIFIERS_WGSL),
            ("background", BACKGROUND_WGSL),
        ] {
            assert!(wgsl.contains("@vertex"), "{name} missing @vertex");
            assert!(wgsl.contains("@fragment"), "{name} missing @fragment");
            assert!(wgsl.contains("vs_main"), "{name} missing vs_main");
            assert!(wgsl.contains("fs_main"), "{name} missing fs_main");
        }
    }

    #[test]
    fn headless_wgpu_pipelines_and_offscreen_motion_scene_render_succeed() {
        let Ok(ctx) = GpuContext::new_headless() else {
            // Gracefully skip GPU execution only if a sandbox has zero Vulkan/software adapter.
            return;
        };

        let mut ui = UiBatchRenderer::new(&ctx, ctx.surface_format());
        let mut comp = StageCompositor::new(&ctx, ctx.surface_format());
        let mut wf = WaveformRenderer::new(&ctx, ctx.surface_format());

        // Render a MotionScene offscreen and verify non-black RGBA8 pixels are produced.
        let demo = create_demo_project();
        let scene = demo.motion_scenes.values().next().unwrap();
        let pixels = comp
            .render_scene_to_rgba8(
                &ctx,
                scene,
                1.0,
                320,
                180,
                Some(ActiveTransition {
                    kind: TransitionKind::Fade,
                    placement: TransitionPlacement::Intro,
                    progress: 0.85,
                }),
            )
            .expect("headless offscreen MotionScene render should succeed");
        assert_eq!(pixels.len(), 320 * 180 * 4);
        let non_zero = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 0 || px[1] > 0 || px[2] > 0)
            .count();
        assert!(non_zero > 1000, "expected rendered scene pixels, got {non_zero}");

        // Exercise UiBatchRenderer + WaveformRenderer into an offscreen target.
        let target = ctx.create_offscreen_target(320, 180);
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("headless-test-encoder"),
            });

        ui.begin_frame(320.0, 180.0, 1.0, 0.0);
        ui.push_rounded_rect(
            UiRect::new(16.0, 16.0, 120.0, 40.0),
            [0.21, 0.52, 0.89, 1.0],
            9.0,
            [1.0, 1.0, 1.0, 0.25],
            1.5,
        );
        ui.push_line([10.0, 80.0], [300.0, 80.0], 2.0, [0.95, 0.95, 0.96, 1.0]);
        ui.push_circle(260.0, 36.0, 12.0, [0.18, 0.60, 0.36, 1.0], [0.0; 4], 0.0);
        ui.render(&ctx, &mut encoder, &target.view, Some(wgpu::Color::BLACK));

        wf.begin_frame(320.0, 180.0, 1.0, 0.0);
        wf.push_waveform(&WaveformDraw {
            rect: UiRect::new(16.0, 100.0, 240.0, 56.0),
            clip_rect: None,
            peaks: &[0.2, 0.8, 0.5, 0.95, 0.4, 0.7],
            color_low: [0.18, 0.60, 0.36, 1.0],
            color_high: [0.43, 0.91, 0.61, 1.0],
        });
        wf.push_stereo_meter(&StereoMeterDraw {
            rect: UiRect::new(280.0, 16.0, 24.0, 148.0),
            clip_rect: None,
            left_norm: 0.75,
            right_norm: 0.68,
            left_peak_norm: 0.88,
            right_peak_norm: 0.82,
        });
        wf.render(&ctx, &mut encoder, &target.view);

        ctx.queue().submit(Some(encoder.finish()));
        let ui_pixels = ctx.readback_rgba8(&target).unwrap();
        assert_eq!(ui_pixels.len(), 320 * 180 * 4);
        assert!(ui_pixels.iter().any(|&b| b > 20));
    }

    #[test]
    fn review1_high3_sub_viewport_compositing_external_blit_and_white_alpha_glyphs() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        let demo = create_demo_project();
        let scene = demo.motion_scenes.values().next().unwrap();

        // 1. Sub-viewport compositing preserves UI pixels outside the stage rectangle.
        let mut ui = UiBatchRenderer::new(&ctx, ctx.surface_format());
        let mut comp = StageCompositor::new(&ctx, ctx.surface_format());
        let target = ctx.create_offscreen_target(320, 180);
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("sub-viewport-test"),
            });

        // Paint whole window solid bright green via UiBatchRenderer first.
        ui.begin_frame(320.0, 180.0, 1.0, 0.0);
        ui.push_rect(UiRect::new(0.0, 0.0, 320.0, 180.0), [0.0, 1.0, 0.0, 1.0]);
        ui.render(&ctx, &mut encoder, &target.view, Some(wgpu::Color::BLACK));

        // Composite MotionScene strictly inside sub-viewport (80, 40, 160, 90).
        comp.render_scene_in_viewport(
            &ctx,
            &mut encoder,
            &target.view,
            scene,
            1.0,
            None,
            Some(UiRect::new(80.0, 40.0, 160.0, 90.0)),
            true,
        );
        ctx.queue().submit(Some(encoder.finish()));

        let pixels = ctx.readback_rgba8(&target).unwrap();
        let px_at = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 320 + x) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        // Pixel outside sub-viewport (10, 10) must remain green UI chrome!
        let outside = px_at(10, 10);
        assert!(outside[1] > 240 && outside[0] < 10 && outside[2] < 10, "outside={outside:?}");
        // Pixel inside sub-viewport (160, 85) must be rendered MotionScene (not pure green)!
        let inside = px_at(160, 85);
        assert!(inside[1] < 220, "inside sub-viewport should render scene, got {inside:?}");

        // 2. Zero-readback OffscreenTarget blit into UiBatchRenderer works in the same encoder.
        let stage_tex = ctx.create_offscreen_target(160, 90);
        let blit_target = ctx.create_offscreen_target(320, 180);
        let mut enc2 = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("offscreen-blit-test"),
            });
        comp.render_scene(&ctx, &mut enc2, &stage_tex.view, scene, 1.0, None);
        ui.begin_frame(320.0, 180.0, 1.0, 0.0);
        ui.push_rect(UiRect::new(0.0, 0.0, 320.0, 180.0), [1.0, 0.0, 0.0, 1.0]);
        ui.render(&ctx, &mut enc2, &blit_target.view, Some(wgpu::Color::BLACK));
        ui.draw_offscreen_target(
            &ctx,
            &mut enc2,
            &blit_target.view,
            &stage_tex,
            UiRect::new(80.0, 40.0, 160.0, 90.0),
            6.0,
        );
        ctx.queue().submit(Some(enc2.finish()));
        let blit_px = ctx.readback_rgba8(&blit_target).unwrap();
        let b_at = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 320 + x) * 4;
            [blit_px[i], blit_px[i + 1], blit_px[i + 2], blit_px[i + 3]]
        };
        assert!(b_at(10, 10)[0] > 240 && b_at(10, 10)[2] < 10);
        assert!(b_at(160, 85)[0] < 200, "blitted stage should overwrite center rect");

        // 3. White+alpha RGBA8 glyph mask ([255, 255, 255, cov]) preserves alpha anti-aliasing.
        // Left half of 2x1 atlas has alpha=0 (transparent background), right half has alpha=255 (glyph ink).
        let atlas_rgba: [u8; 8] = [
            255, 255, 255, 0, // pixel 0: white RGB, 0 coverage -> MUST stay transparent
            255, 255, 255, 255, // pixel 1: white RGB, full coverage -> MUST draw glyph color
        ];
        ui.upload_atlas_rgba8(&ctx, 2, 1, &atlas_rgba);
        let glyph_target = ctx.create_offscreen_target(64, 32);
        let mut enc3 = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("glyph-alpha-test"),
            });
        ui.begin_frame(64.0, 32.0, 1.0, 0.0);
        // Draw quad sampling ONLY the alpha=0 texel on the left (u in 0.0..0.25)
        // and another quad sampling ONLY the alpha=255 texel on the right (u in 0.75..1.0).
        ui.push_glyph(
            UiRect::new(4.0, 4.0, 20.0, 20.0),
            [0.0, 0.0, 0.25, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        ui.push_glyph(
            UiRect::new(36.0, 4.0, 20.0, 20.0),
            [0.75, 0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        ui.render(&ctx, &mut enc3, &glyph_target.view, Some(wgpu::Color::BLACK));
        ctx.queue().submit(Some(enc3.finish()));

        let g_px = ctx.readback_rgba8(&glyph_target).unwrap();
        let g_at = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 64 + x) * 4;
            [g_px[i], g_px[i + 1], g_px[i + 2], g_px[i + 3]]
        };
        let transparent_side = g_at(12, 12);
        let ink_side = g_at(44, 12);
        assert!(
            transparent_side[0] < 10 && transparent_side[1] < 10 && transparent_side[2] < 10,
            "white+alpha=0 glyph pixel must stay black background, got {transparent_side:?}"
        );
        assert!(
            ink_side[0] > 240 && ink_side[1] > 240 && ink_side[2] > 240,
            "white+alpha=255 glyph pixel must render white ink, got {ink_side:?}"
        );
    }

    #[test]
    fn phase6_nearest_glyph_rendering_has_zero_bilinear_blur_and_no_edge_sdf_fade() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        let mut ui = UiBatchRenderer::new(&ctx, ctx.surface_format());
        // 4x1 glyph atlas: col 0 = full ink (edge of quad!), col 1 = transparent,
        // col 2 = full ink (1px stem), col 3 = transparent.
        let atlas_rgba: [u8; 16] = [
            255, 255, 255, 255, // x=0: full ink on very left edge of glyph quad
            255, 255, 255, 0,   // x=1: transparent gap (must stay 0, zero bilinear smear!)
            255, 255, 255, 255, // x=2: 1px vertical stem
            255, 255, 255, 0,   // x=3: transparent gap
        ];
        ui.upload_atlas_rgba8(&ctx, 4, 1, &atlas_rgba);

        let target = ctx.create_offscreen_target(16, 8);
        let mut enc = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("crisp-nearest-glyph-test"),
            });
        ui.begin_frame(16.0, 8.0, 1.0, 0.0);
        // Exact 1:1 physical pixel placement (4x4 quad at integer x=4, y=2).
        ui.push_glyph(
            UiRect::new(4.0, 2.0, 4.0, 4.0),
            [0.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        ui.render(&ctx, &mut enc, &target.view, Some(wgpu::Color::BLACK));
        ctx.queue().submit(Some(enc.finish()));

        let px = ctx.readback_rgba8(&target).unwrap();
        let at = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 16 + x) * 4;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };

        // Outside left/right of the glyph quad must be pure black (zero 1.5px pad bleed!).
        assert_eq!(at(3, 3)[0], 0, "pixel left of glyph quad must stay black");
        assert_eq!(at(8, 3)[0], 0, "pixel right of glyph quad must stay black");

        // Exact 1:1 texels inside the glyph quad: [255, 0, 255, 0] with zero outer_a edge fade!
        assert!(at(4, 3)[0] >= 250, "left-edge glyph pixel must be crisp full 255, got {:?}", at(4, 3));
        assert_eq!(at(5, 3)[0], 0, "gap pixel between stems must stay 0 (Nearest), got {:?}", at(5, 3));
        assert!(at(6, 3)[0] >= 250, "1px stem pixel must be crisp full 255, got {:?}", at(6, 3));
        assert_eq!(at(7, 3)[0], 0, "right transparent pixel must stay 0, got {:?}", at(7, 3));
    }

    #[test]
    fn phase6_gpu_visual_modifiers_produce_verified_pixel_changes() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        use anakot_core::{
            BlendMode, ColorRgba, LayerKind, MotionLayer, MotionScene, VisualModifier,
            VisualModifierEffect,
        };
        use std::collections::BTreeMap;

        let make_rect = |id: &str, x: f64, y: f64, w: f64, h: f64, hex: &str| MotionLayer {
            id: id.into(),
            name: None,
            kind: LayerKind::Rect,
            start_time: 0.0,
            end_time: None,
            x,
            y,
            width: w,
            height: h,
            anchor_x: 0.5,
            anchor_y: 0.5,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            opacity: 1.0,
            corner_radius: 0.0,
            fill: Some(ColorRgba::from_hex(hex).unwrap()),
            stroke: None,
            gradient: None,
            text: None,
            image_path: None,
            shader: None,
            blend_mode: BlendMode::Normal,
            keyframes: BTreeMap::new(),
        };

        // Build a deterministic 2-half test scene: left half solid red, right half chroma-key green
        // with a high-frequency white stripe for pixelate/glitch verification.
        let scene = MotionScene {
            version: "1.0".into(),
            id: Some("mod-test".into()),
            name: Some("Modifier Test".into()),
            width: 128,
            height: 64,
            fps: 30.0,
            duration: 2.0,
            background: ColorRgba::from_hex("#102030").unwrap(),
            layers: vec![
                make_rect("left-red", 0.0, 0.0, 64.0, 64.0, "#e03030"),
                make_rect("right-green", 64.0, 0.0, 64.0, 64.0, "#00dc30"),
                make_rect("stripe", 20.0, 16.0, 4.0, 32.0, "#ffffff"),
            ],
        };

        let mut comp = StageCompositor::new(&ctx, ctx.surface_format());
        let base = comp
            .render_scene_with_modifiers_to_rgba8(&ctx, &scene, 0.5, 128, 64, None, &[])
            .unwrap();
        let px_of = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 128 + x) * 4;
            [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
        };

        // 1. ColorCorrection (exposure +1.5 -> brightens red/blue channels)
        let cc = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.5,
                128,
                64,
                None,
                &[VisualModifier::new(
                    "m-cc",
                    VisualModifierEffect::ColorCorrection {
                        exposure: 1.5,
                        brightness: 0.15,
                        contrast: 1.0,
                        saturation: 1.0,
                        temperature: 0.0,
                        tint: 0.0,
                        hue: 0.0,
                    },
                )],
            )
            .unwrap();
        assert!(
            px_of(&cc, 10, 32)[0] > px_of(&base, 10, 32)[0]
                || px_of(&cc, 10, 32)[1] > px_of(&base, 10, 32)[1],
            "ColorCorrection should brighten pixels"
        );

        // 2. Invert (amount = 1.0 -> red [224,48,48] becomes cyan [~31,~207,~207])
        let inv = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.5,
                128,
                64,
                None,
                &[VisualModifier::new("m-inv", VisualModifierEffect::Invert { amount: 1.0 })],
            )
            .unwrap();
        let base_left = px_of(&base, 10, 32);
        let inv_left = px_of(&inv, 10, 32);
        assert!(
            base_left[0] > 180 && inv_left[0] < 80 && inv_left[2] > 160,
            "Invert expected cyan from red: base={base_left:?} inv={inv_left:?}"
        );

        // 3. Pixelate (block_size = 16 -> merges thin 4px white stripe into surrounding 16px block)
        let pix = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.5,
                128,
                64,
                None,
                &[VisualModifier::new(
                    "m-pix",
                    VisualModifierEffect::Pixelate { block_size: 16.0 },
                )],
            )
            .unwrap();
        // Inside the same 16x16 block (x=16..31, y=16..31), all pixels must be identical.
        assert_eq!(px_of(&pix, 17, 20), px_of(&pix, 28, 28));
        assert_ne!(pix, base, "Pixelate must alter high-frequency detail");

        // 4. Vignette (corner darkens noticeably compared to center)
        let vig = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.5,
                128,
                64,
                None,
                &[VisualModifier::new(
                    "m-vig",
                    VisualModifierEffect::Vignette {
                        intensity: 1.0,
                        softness: 0.4,
                        roundness: 1.0,
                    },
                )],
            )
            .unwrap();
        let corner_base = px_of(&base, 2, 2);
        let corner_vig = px_of(&vig, 2, 2);
        assert!(
            corner_vig[0] < corner_base[0] / 2,
            "Vignette should darken corners: base={corner_base:?} vig={corner_vig:?}"
        );

        // 5. Crop (left = 0.25 -> x=10 becomes black/transparent, x=48 stays red)
        let cropped = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.5,
                128,
                64,
                None,
                &[VisualModifier::new(
                    "m-crop",
                    VisualModifierEffect::Crop {
                        top: 0.0,
                        bottom: 0.0,
                        left: 0.25,
                        right: 0.0,
                        feather: 0.0,
                    },
                )],
            )
            .unwrap();
        assert_eq!(px_of(&cropped, 10, 32), [0, 0, 0, 0]);
        assert!(px_of(&cropped, 48, 32)[0] > 180);

        // 6. ChromaKey (green screen on right half keyed out to [0,0,0,0], red left stays opaque)
        let keyed = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.5,
                128,
                64,
                None,
                &[VisualModifier::new(
                    "m-key",
                    VisualModifierEffect::ChromaKey {
                        key_color: [0.0, 0.86, 0.19, 1.0],
                        similarity: 0.28,
                        smoothness: 0.08,
                        spill_suppression: 0.3,
                    },
                )],
            )
            .unwrap();
        assert!(
            px_of(&keyed, 96, 32)[3] < 20,
            "ChromaKey should key out green half, got {:?}",
            px_of(&keyed, 96, 32)
        );
        assert!(
            px_of(&keyed, 10, 32)[3] > 230 && px_of(&keyed, 10, 32)[0] > 180,
            "ChromaKey should preserve red half, got {:?}",
            px_of(&keyed, 10, 32)
        );

        // 7. Glitch + multi-pass ping-pong stack (GaussianBlur + Glitch)
        let glitched = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.75,
                128,
                64,
                None,
                &[
                    VisualModifier::new("m-blur", VisualModifierEffect::GaussianBlur { radius: 4.0 }),
                    VisualModifier::new(
                        "m-glitch",
                        VisualModifierEffect::Glitch {
                            intensity: 0.85,
                            block_size: 8.0,
                            rgb_split: 10.0,
                        },
                    ),
                ],
            )
            .unwrap();
        assert_ne!(glitched, base, "Multi-pass GaussianBlur + Glitch stack must transform pixels");
    }

    #[test]
    fn phase6_review1_high2_nan_and_inf_modifier_params_never_blackout_frame() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        use anakot_core::{
            BlendMode, ColorRgba, LayerKind, MotionLayer, MotionScene, VisualModifier,
            VisualModifierEffect,
        };
        use std::collections::BTreeMap;

        let scene = MotionScene {
            version: "1.0".into(),
            id: Some("nan-test".into()),
            name: Some("NaN Safety Test".into()),
            width: 64,
            height: 32,
            fps: 30.0,
            duration: 2.0,
            background: ColorRgba::from_hex("#204060").unwrap(),
            layers: vec![MotionLayer {
                id: "red".into(),
                name: None,
                kind: LayerKind::Rect,
                start_time: 0.0,
                end_time: None,
                x: 0.0,
                y: 0.0,
                width: 64.0,
                height: 32.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 0.0,
                fill: Some(ColorRgba::from_hex("#e04040").unwrap()),
                stroke: None,
                gradient: None,
                text: None,
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            }],
        };

        let mut comp = StageCompositor::new(&ctx, ctx.surface_format());
        let nasty_mods = vec![
            VisualModifier::new(
                "nan-cc",
                VisualModifierEffect::ColorCorrection {
                    exposure: f32::NAN,
                    brightness: f32::INFINITY,
                    contrast: f32::NEG_INFINITY,
                    saturation: f32::NAN,
                    temperature: f32::NAN,
                    tint: f32::INFINITY,
                    hue: f32::NAN,
                },
            ),
            VisualModifier::new(
                "nan-blur",
                VisualModifierEffect::GaussianBlur { radius: f32::NAN },
            ),
            VisualModifier::new(
                "nan-posterize",
                VisualModifierEffect::Posterize { levels: 0.0 },
            ),
            VisualModifier::new(
                "inf-pixelate",
                VisualModifierEffect::Pixelate {
                    block_size: f32::INFINITY,
                },
            ),
        ];

        let pixels = comp
            .render_scene_with_modifiers_to_rgba8(&ctx, &scene, f64::NAN, 64, 32, None, &nasty_mods)
            .expect("NaN/Inf modifier render should succeed cleanly");
        let non_black = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 100 && px[3] > 200)
            .count();
        assert_eq!(
            non_black,
            64 * 32,
            "sanitized NaN/Inf modifiers must preserve visible non-black frame (got {non_black} valid pixels)"
        );
    }

    #[test]
    fn phase6_review1_medium2_bgra8_compositor_readback_returns_valid_rgba8() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        use anakot_core::{
            BlendMode, ColorRgba, LayerKind, MotionLayer, MotionScene, VisualModifier,
            VisualModifierEffect,
        };
        use std::collections::BTreeMap;

        let scene = MotionScene {
            version: "1.0".into(),
            id: Some("bgra-test".into()),
            name: None,
            width: 64,
            height: 32,
            fps: 30.0,
            duration: 1.0,
            background: ColorRgba::from_hex("#102030").unwrap(),
            layers: vec![MotionLayer {
                id: "red-fill".into(),
                name: None,
                kind: LayerKind::Rect,
                start_time: 0.0,
                end_time: None,
                x: 0.0,
                y: 0.0,
                width: 64.0,
                height: 32.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 0.0,
                fill: Some(ColorRgba::from_hex("#e02020").unwrap()),
                stroke: None,
                gradient: None,
                text: None,
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            }],
        };

        // Create StageCompositor with Bgra8Unorm (Linux X11 swapchain format) and verify
        // both direct readback and multi-pass modifier readback succeed with true RGBA8 order!
        let mut comp = StageCompositor::new(&ctx, wgpu::TextureFormat::Bgra8Unorm);

        let direct = comp
            .render_scene_to_rgba8(&ctx, &scene, 0.5, 64, 32, None)
            .expect("Bgra8Unorm direct readback must not panic");
        let center_idx = (16 * 64 + 32) * 4;
        assert!(
            direct[center_idx] > 180 && direct[center_idx + 2] < 60,
            "Bgra8Unorm readback must swizzle BGRA->RGBA (red high, blue low), got {:?}",
            &direct[center_idx..center_idx + 4]
        );

        let inverted = comp
            .render_scene_with_modifiers_to_rgba8(
                &ctx,
                &scene,
                0.5,
                64,
                32,
                None,
                &[
                    VisualModifier::new("b-blur", VisualModifierEffect::GaussianBlur { radius: 2.0 }),
                    VisualModifier::new("b-inv", VisualModifierEffect::Invert { amount: 1.0 }),
                ],
            )
            .expect("Bgra8Unorm multi-pass modifier readback must succeed");
        // Inverted red -> cyan (R low, G high, B high).
        assert!(
            inverted[center_idx] < 70 && inverted[center_idx + 1] > 180 && inverted[center_idx + 2] > 180,
            "Bgra8Unorm multi-pass inverted red should read back as RGBA cyan, got {:?}",
            &inverted[center_idx..center_idx + 4]
        );
    }

    #[test]
    fn background_slang_all_ten_generators_and_non_destructive_layering_render_cleanly() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };

        use anakot_core::{
            resolve_background_for_clip, BackgroundGeneratorKind, BackgroundStripData, BlendMode,
            Clip, ShapeStripData, StripType, TrackKind, VisualModifier, VisualModifierEffect,
        };

        let mut comp = StageCompositor::new(&ctx, ctx.surface_format());

        // Verify all 10 procedural generators execute cleanly on GPU and produce non-empty frames.
        for kind in BackgroundGeneratorKind::ALL {
            let mut clip = Clip::new("c-bg", "v1", TrackKind::Video, kind.label(), 0.0, 4.0);
            clip.strip_type = Some(StripType::Background);
            clip.background = Some(BackgroundStripData::new(kind));
            let resolved = resolve_background_for_clip(&clip, 0.5).unwrap();
            let px = comp
                .render_background_to_rgba8(&ctx, &resolved, 64, 36, &[])
                .expect("background generator render should succeed");
            assert_eq!(px.len(), 64 * 36 * 4);
            let visible = px.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).count();
            assert_eq!(visible, 64 * 36, "generator {:?} should fill frame", kind);
        }

        // Verify non-destructive layering: Background (solid red) below a Shape with Invert modifier
        // must preserve the red Background pixels outside the Shape!
        let mut bg_clip = Clip::new("c-bg", "v1", TrackKind::Video, "Red BG", 0.0, 4.0);
        bg_clip.strip_type = Some(StripType::Background);
        bg_clip.background = Some(BackgroundStripData::solid([0.9, 0.1, 0.1, 1.0]));
        let resolved_bg = resolve_background_for_clip(&bg_clip, 0.0).unwrap();

        let mut shp_clip = Clip::new("c-shp", "v2", TrackKind::Video, "Shape", 0.0, 4.0);
        shp_clip.strip_type = Some(StripType::Shape);
        shp_clip.shape = Some(ShapeStripData {
            width: 32.0,
            height: 18.0,
            corner_radius: 0.0,
            fill: Some("#2040e0".to_string()),
            ..ShapeStripData::default()
        });
        let shp_scene = anakot_core::build_shape_motion_scene(&shp_clip, 0.0, 128, 72, 30.0).unwrap();

        let target = ctx.create_offscreen_target_with_format(128, 72, ctx.surface_format());
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("layered-bg-shape-test"),
            });
        comp.begin_frame();
        comp.clear_stage(&mut encoder, &target, [0.0, 0.0, 0.0, 1.0]);
        comp.render_background_layer(
            &ctx,
            &mut encoder,
            &target,
            &resolved_bg,
            128,
            72,
            [0.0, 0.0],
            [1.0, 1.0],
            0.0,
            1.0,
            BlendMode::Normal,
            None,
            &[],
        );
        comp.render_scene_layer_with_blend(
            &ctx,
            &mut encoder,
            &target,
            &shp_scene,
            0.0,
            [0.0, 0.0],
            [1.0, 1.0],
            1.0,
            BlendMode::Normal,
            None,
            &[VisualModifier::new("inv", VisualModifierEffect::Invert { amount: 1.0 })],
            false,
        );
        ctx.queue().submit(Some(encoder.finish()));

        let pixels = ctx.readback_rgba8(&target).unwrap();
        let px_at = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 128 + x) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        // Corner (4, 4) must remain red from the Background layer underneath!
        let corner = px_at(4, 4);
        assert!(
            corner[0] > 200 && corner[1] < 50 && corner[2] < 50,
            "corner must preserve red Background under modified Shape, got {corner:?}"
        );
        // Center (64, 36) is inverted blue (#2040e0 -> yellow-ish high R/G, low B).
        let center = px_at(64, 36);
        assert!(
            center[0] > 180 && center[1] > 150 && center[2] < 80,
            "center must show inverted Shape, got {center:?}"
        );
    }
}
