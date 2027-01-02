//! GPU stage compositor powered by `shaders/compositor.slang`.
//!
//! Renders declarative [`anakot_core::MotionScene`] frames, uploaded media
//! textures, and intro/outro transitions cleanly onto either a windowed preview
//! texture/surface or an offscreen target for headless FFmpeg export.

use crate::background::BackgroundPipeline;
use crate::context::{GpuContext, GpuError, OffscreenTarget};
use crate::modifiers::ModifierPipeline;
use crate::ui_batch::UiRect;
use crate::vector_raster::freehand_helpers::PaintOnionSkinFlags;
use crate::vector_raster::{VectorRasterCache, VectorStagePlacement, ViewportRect};
use crate::COMPOSITOR_WGSL;
use anakot_core::{
    evaluate_scene, BlendMode, EvaluatedFrame, EvaluatedPrimitiveKind, MotionScene,
    ResolvedBackground, ShapeMaskKind, TransitionKind, TransitionPlacement, TransitionPreset,
    VisualModifier, VisualModifierEffect,
};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// Active intro or outro transition applied to a stage scene render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveTransition {
    pub kind: TransitionKind,
    pub placement: TransitionPlacement,
    /// Normalized transition progress in `0.0..=1.0` (0 = invisible/off-stage, 1 = fully visible).
    pub progress: f32,
}

/// Active expanded Shrimply-parity transition preset applied to a stage scene render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveTransitionPreset {
    pub preset: TransitionPreset,
    pub placement: TransitionPlacement,
    /// Normalized transition progress in `0.0..=1.0` (0 = invisible/off-stage, 1 = fully visible).
    pub progress: f32,
}

impl From<ActiveTransition> for ActiveTransitionPreset {
    fn from(tr: ActiveTransition) -> Self {
        Self {
            preset: TransitionPreset::from(tr.kind),
            placement: tr.placement,
            progress: tr.progress,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct StageGlobalsGpu {
    stage_info: [f32; 4],
    transition: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct StageLayerGpu {
    bounds: [f32; 4],
    transform: [f32; 4],
    color_a: [f32; 4],
    color_b: [f32; 4],
    style: [f32; 4],
    extra: [f32; 4],
    shader_params: [f32; 4],
    uv_rect: [f32; 4],
}

struct MediaTextureEntry {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

struct ScratchSlot {
    target: OffscreenTarget,
    tex_bind_group: wgpu::BindGroup,
}

/// Multi-layer `wgpu` compositor backed by `shaders/compositor.slang`,
/// procedural [`BackgroundPipeline`] (`shaders/background.slang`), and
/// integrated ping-pong [`ModifierPipeline`] (`shaders/modifiers.slang`).
pub struct StageCompositor {
    target_format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    pipeline_add: wgpu::RenderPipeline,
    pipeline_multiply: wgpu::RenderPipeline,
    pipeline_screen: wgpu::RenderPipeline,
    pipeline_darken: wgpu::RenderPipeline,
    pipeline_lighten: wgpu::RenderPipeline,
    globals_stride: u64,
    globals_capacity: usize,
    globals_cursor: usize,
    globals_buffer: wgpu::Buffer,
    layers_buffer: wgpu::Buffer,
    layers_capacity: usize,
    layers_cursor: usize,
    bg0_layout: wgpu::BindGroupLayout,
    bg0: wgpu::BindGroup,
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    fallback_tex: MediaTextureEntry,
    media_textures: HashMap<String, MediaTextureEntry>,
    uploaded_raster_hashes: HashMap<String, u64>,
    vector_cache: VectorRasterCache,
    font_families: OnceLock<Vec<String>>,
    modifier_pipeline: ModifierPipeline,
    background_pipeline: BackgroundPipeline,
    scratch_target: Option<ScratchSlot>,
    mod_out_target: Option<ScratchSlot>,
}

fn create_stage_pipeline(
    device: &wgpu::Device,
    label: &str,
    pipeline_layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    target_format: wgpu::TextureFormat,
    blend: wgpu::BlendState,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: Some(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

impl StageCompositor {
    pub fn new(ctx: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let device = ctx.device();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("anakot-compositor-shader"),
            source: wgpu::ShaderSource::Wgsl(COMPOSITOR_WGSL.into()),
        });

        let globals_size = std::mem::size_of::<StageGlobalsGpu>() as u64;
        let min_align = device.limits().min_uniform_buffer_offset_alignment.max(256) as u64;
        let globals_stride = globals_size.div_ceil(min_align) * min_align;

        let bg0_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("compositor-bg0-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: std::num::NonZeroU64::new(globals_size),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("compositor-tex-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("compositor-pipeline-layout"),
            bind_group_layouts: &[&bg0_layout, &tex_layout],
            push_constant_ranges: &[],
        });

        let pipeline = create_stage_pipeline(
            device,
            "compositor-pipeline-normal",
            &pipeline_layout,
            &shader,
            target_format,
            wgpu::BlendState::ALPHA_BLENDING,
        );
        let pipeline_add = create_stage_pipeline(
            device,
            "compositor-pipeline-add",
            &pipeline_layout,
            &shader,
            target_format,
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            },
        );
        let pipeline_multiply = create_stage_pipeline(
            device,
            "compositor-pipeline-multiply",
            &pipeline_layout,
            &shader,
            target_format,
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Dst,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            },
        );
        let pipeline_screen = create_stage_pipeline(
            device,
            "compositor-pipeline-screen",
            &pipeline_layout,
            &shader,
            target_format,
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::OneMinusSrc,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            },
        );
        let pipeline_darken = create_stage_pipeline(
            device,
            "compositor-pipeline-darken",
            &pipeline_layout,
            &shader,
            target_format,
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Min,
                },
                alpha: wgpu::BlendComponent::OVER,
            },
        );
        let pipeline_lighten = create_stage_pipeline(
            device,
            "compositor-pipeline-lighten",
            &pipeline_layout,
            &shader,
            target_format,
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Max,
                },
                alpha: wgpu::BlendComponent::OVER,
            },
        );

        let globals_capacity = 128;
        let globals_buffer = Self::create_globals_buffer(device, globals_stride, globals_capacity);

        let layers_capacity = 1024;
        let layers_buffer = Self::create_layers_buffer(device, layers_capacity);
        let bg0 = Self::create_bg0(
            device,
            &bg0_layout,
            &globals_buffer,
            globals_size,
            &layers_buffer,
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("compositor-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let fallback_tex = Self::create_media_texture(ctx, &tex_layout, &sampler, 1, 1, &[255, 255, 255, 255]);
        let modifier_pipeline = ModifierPipeline::new(ctx, target_format);
        let background_pipeline = BackgroundPipeline::new(ctx, target_format);

        Self {
            target_format,
            pipeline,
            pipeline_add,
            pipeline_multiply,
            pipeline_screen,
            pipeline_darken,
            pipeline_lighten,
            globals_stride,
            globals_capacity,
            globals_cursor: 0,
            globals_buffer,
            layers_buffer,
            layers_capacity,
            layers_cursor: 0,
            bg0_layout,
            bg0,
            tex_layout,
            sampler,
            fallback_tex,
            media_textures: HashMap::new(),
            uploaded_raster_hashes: HashMap::new(),
            vector_cache: VectorRasterCache::new(),
            font_families: OnceLock::new(),
            modifier_pipeline,
            background_pipeline,
            scratch_target: None,
            mod_out_target: None,
        }
    }

    /// Reset per-frame dynamic uniform and layer ring cursors. Call once at the start
    /// of each `CommandEncoder` before compositing one or more stage layers.
    pub fn begin_frame(&mut self) {
        self.globals_cursor = 0;
        self.layers_cursor = 0;
        self.modifier_pipeline.begin_frame();
        self.background_pipeline.begin_frame();
    }

    /// Clear `target` to `rgba` (e.g. dark stage backdrop before compositing layers in channel order).
    pub fn clear_stage(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        rgba: [f32; 4],
    ) {
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stage-clear-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: rgba[0] as f64,
                        g: rgba[1] as f64,
                        b: rgba[2] as f64,
                        a: rgba[3] as f64,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
    }

    fn pipeline_for_blend(&self, mode: BlendMode) -> &wgpu::RenderPipeline {
        match mode {
            BlendMode::Add | BlendMode::ColorDodge => &self.pipeline_add,
            BlendMode::Multiply | BlendMode::ColorBurn => &self.pipeline_multiply,
            BlendMode::Screen | BlendMode::SoftLight | BlendMode::Overlay => &self.pipeline_screen,
            BlendMode::Darken => &self.pipeline_darken,
            BlendMode::Lighten => &self.pipeline_lighten,
            _ => &self.pipeline,
        }
    }

    fn create_globals_buffer(device: &wgpu::Device, stride: u64, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("compositor-globals-ring"),
            size: stride * capacity.max(1) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_layers_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("compositor-layers"),
            size: (capacity.max(1) * std::mem::size_of::<StageLayerGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_bg0(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        globals_size: u64,
        layers: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compositor-bg0"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: globals,
                        offset: 0,
                        size: std::num::NonZeroU64::new(globals_size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: layers.as_entire_binding(),
                },
            ],
        })
    }

    fn create_scratch_slot(&self, ctx: &GpuContext, w: u32, h: u32) -> ScratchSlot {
        let target = ctx.create_offscreen_target_with_format(w, h, self.target_format);
        let tex_bind_group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compositor-scratch-tex-bg"),
            layout: &self.tex_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&target.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        ScratchSlot {
            target,
            tex_bind_group,
        }
    }

    fn ensure_scratch_targets(&mut self, ctx: &GpuContext, w: u32, h: u32) {
        let needs_s1 = self.scratch_target.as_ref().is_none_or(|s| {
            s.target.width != w || s.target.height != h || s.target.format != self.target_format
        });
        if needs_s1 {
            self.scratch_target = Some(self.create_scratch_slot(ctx, w, h));
        }
        let needs_s2 = self.mod_out_target.as_ref().is_none_or(|s| {
            s.target.width != w || s.target.height != h || s.target.format != self.target_format
        });
        if needs_s2 {
            self.mod_out_target = Some(self.create_scratch_slot(ctx, w, h));
        }
    }

    fn create_media_texture(
        ctx: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> MediaTextureEntry {
        let w = width.max(1);
        let h = height.max(1);
        let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("compositor-media-tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if rgba.len() == (w * h * 4) as usize {
            ctx.queue().write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compositor-media-bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        MediaTextureEntry {
            _texture: texture,
            bind_group,
        }
    }

    /// Upload or replace an RGBA8 media frame (decoded video frame, image, or
    /// rasterized text layer) keyed by path/layer ID.
    pub fn upload_media_frame(
        &mut self,
        ctx: &GpuContext,
        key: impl Into<String>,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        let entry =
            Self::create_media_texture(ctx, &self.tex_layout, &self.sampler, width, height, rgba);
        self.media_textures.insert(key.into(), entry);
    }

    pub fn remove_media_frame(&mut self, key: &str) {
        self.media_textures.remove(key);
    }

    pub fn has_media_frame(&self, key: &str) -> bool {
        self.media_textures.contains_key(key)
    }

    /// Lazily return system font family names discovered by the compositor's [`anakot_text::TextEngine`].
    pub fn available_font_families(&self) -> &[String] {
        self.font_families
            .get_or_init(|| self.vector_cache.text_engine().available_font_families())
            .as_slice()
    }

    /// Borrow the compositor's tiled [`VectorRasterCache`].
    pub fn vector_cache(&self) -> &VectorRasterCache {
        &self.vector_cache
    }

    /// Mutably borrow the compositor's tiled [`VectorRasterCache`].
    pub fn vector_cache_mut(&mut self) -> &mut VectorRasterCache {
        &mut self.vector_cache
    }

    /// Rasterize visible `512×512` tiles of an [`anakot_core::EvaluatedVectorClip`],
    /// upload only dirty tiles whose pixel hash changed, and composite seamlessly onto
    /// `target` with full clip transforms, blend modes, transitions, and GPU modifiers.
    #[allow(clippy::too_many_arguments)]
    pub fn render_vector_layer(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        clip_id: &str,
        clip: &anakot_core::Clip,
        scene: &anakot_core::SceneStore,
        evaluated: &anakot_core::EvaluatedVectorClip,
        stage_width: u32,
        stage_height: u32,
        local_time_sec: f64,
        offset_xy: [f64; 2],
        scale_xy: [f64; 2],
        rotation_deg: f64,
        opacity: f64,
        blend_mode: BlendMode,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
        onion: PaintOnionSkinFlags,
        project_root: Option<&Path>,
    ) {
        self.render_vector_layer_with_underlay(
            ctx,
            encoder,
            target,
            clip_id,
            clip,
            scene,
            evaluated,
            stage_width,
            stage_height,
            local_time_sec,
            offset_xy,
            scale_xy,
            rotation_deg,
            opacity,
            blend_mode,
            transition,
            modifiers,
            onion,
            project_root,
            None,
        );
    }

    /// Companion to [`Self::render_vector_layer`] accepting an optional straight-alpha
    /// RGBA8 backdrop snapshot `(rgba, width, height)` copied from lower tracks so
    /// `BackgroundBlur` and `Glass` blur live video/image/background pixels underneath.
    #[allow(clippy::too_many_arguments)]
    pub fn render_vector_layer_with_underlay(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        clip_id: &str,
        clip: &anakot_core::Clip,
        scene: &anakot_core::SceneStore,
        evaluated: &anakot_core::EvaluatedVectorClip,
        stage_width: u32,
        stage_height: u32,
        local_time_sec: f64,
        offset_xy: [f64; 2],
        scale_xy: [f64; 2],
        rotation_deg: f64,
        opacity: f64,
        blend_mode: BlendMode,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
        onion: PaintOnionSkinFlags,
        project_root: Option<&Path>,
        stage_underlay: Option<(&[u8], u32, u32)>,
    ) {
        self.render_vector_layer_lod(
            ctx,
            encoder,
            target,
            clip_id,
            clip,
            scene,
            evaluated,
            stage_width,
            stage_height,
            local_time_sec,
            offset_xy,
            scale_xy,
            rotation_deg,
            opacity,
            blend_mode,
            transition,
            modifiers,
            onion,
            project_root,
            stage_underlay,
            1.0,
        );
    }

    /// LOD-capable vector layer entry point (`render_scale` in `0.125..=4.0`, e.g.
    /// `0.25`/`0.5` during interactive drag/animation and `1.0` on settle/export).
    /// Always keeps tile stage extents in full project stage coordinates.
    #[allow(clippy::too_many_arguments)]
    pub fn render_vector_layer_lod(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        clip_id: &str,
        clip: &anakot_core::Clip,
        scene: &anakot_core::SceneStore,
        evaluated: &anakot_core::EvaluatedVectorClip,
        stage_width: u32,
        stage_height: u32,
        local_time_sec: f64,
        offset_xy: [f64; 2],
        scale_xy: [f64; 2],
        rotation_deg: f64,
        opacity: f64,
        blend_mode: BlendMode,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
        onion: PaintOnionSkinFlags,
        project_root: Option<&Path>,
        stage_underlay: Option<(&[u8], u32, u32)>,
        render_scale: f64,
    ) {
        let safe_op = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if safe_op <= 1e-4 {
            return;
        }
        let sw = stage_width.max(2);
        let sh = stage_height.max(2);
        let safe_scale = if render_scale.is_finite() {
            render_scale.clamp(0.125, 4.0)
        } else {
            1.0
        };
        let placement = VectorStagePlacement::infer_for_clip(clip, scene);
        let underlay_arg = stage_underlay.map(|(buf, uw, uh)| (buf, uw, uh, offset_xy));
        let plan = self.vector_cache.render_evaluated_clip_with_underlay(
            clip,
            scene,
            evaluated,
            sw,
            sh,
            ViewportRect::from_size(sw as f64, sh as f64),
            placement,
            safe_scale,
            onion,
            project_root,
            underlay_arg,
        );
        if plan.tiles.is_empty() {
            return;
        }

        let mut tile_keys = Vec::with_capacity(plan.tiles.len());
        for tile in &plan.tiles {
            let key = format!("__vec_tile_{clip_id}_{}_{}", tile.tile_x, tile.tile_y);
            if self.uploaded_raster_hashes.get(&key) != Some(&tile.content_hash) {
                let entry = Self::create_media_texture(
                    ctx,
                    &self.tex_layout,
                    &self.sampler,
                    tile.width,
                    tile.height,
                    &tile.rgba,
                );
                self.media_textures.insert(key.clone(), entry);
                self.uploaded_raster_hashes.insert(key.clone(), tile.content_hash);
            }
            tile_keys.push((key, tile.stage_x, tile.stage_y, tile.stage_width, tile.stage_height));
        }

        // Single-tile fast path delegates directly to canvas texture compositing.
        if tile_keys.len() == 1 {
            let (ref key, tx, ty, tw, th) = tile_keys[0];
            self.render_canvas_texture_layer(
                ctx,
                encoder,
                target,
                key,
                [tx + offset_xy[0], ty + offset_xy[1], tw, th],
                sw,
                sh,
                local_time_sec,
                scale_xy,
                rotation_deg,
                safe_op,
                blend_mode,
                transition,
                modifiers,
            );
            return;
        }

        // Multi-tile seamless path: stitch all visible tiles into one unified scene/scratch
        // before applying clip-level transform, opacity, blend, transition, or GPU modifiers.
        use anakot_core::{ColorRgba, LayerKind, MotionLayer};
        use std::collections::BTreeMap;

        let t = if local_time_sec.is_finite() {
            local_time_sec.max(0.0)
        } else {
            0.0
        };
        let layers = tile_keys
            .into_iter()
            .enumerate()
            .map(|(i, (key, tx, ty, tw, th))| MotionLayer {
                id: format!("__vec_tile_{i}"),
                name: None,
                kind: LayerKind::Image,
                start_time: 0.0,
                end_time: None,
                x: tx,
                y: ty,
                width: tw,
                height: th,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: None,
                image_path: Some(key),
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            })
            .collect();
        let scene_tiles = MotionScene {
            version: "1.0".to_string(),
            id: Some("__vec_tiles_layer__".to_string()),
            name: None,
            width: sw,
            height: sh,
            fps: 30.0,
            duration: (t + 1.0).max(1.0),
            background: ColorRgba::TRANSPARENT,
            layers,
        };

        let mut combined_mods: Vec<VisualModifier> = modifiers
            .iter()
            .filter(|m| m.enabled)
            .cloned()
            .collect();
        let legacy_tr = transition.map(|tr| {
            let p = if tr.progress.is_finite() {
                tr.progress.clamp(0.0, 1.0)
            } else {
                1.0
            };
            if 1.0 - p > 0.001 {
                if let Some(effect) = transition_preset_post_effect(tr.preset, p) {
                    combined_mods.push(VisualModifier::new("__transition_fx__", effect));
                }
            }
            ActiveTransition {
                kind: tr.preset.to_legacy_kind(),
                placement: tr.placement,
                progress: p,
            }
        });

        let has_transform = offset_xy[0].abs() > 1e-4
            || offset_xy[1].abs() > 1e-4
            || (scale_xy[0] - 1.0).abs() > 1e-4
            || (scale_xy[1] - 1.0).abs() > 1e-4
            || rotation_deg.abs() > 1e-4;
        if !has_transform
            && (safe_op - 1.0).abs() <= 1e-4
            && combined_mods.is_empty()
            && legacy_tr.is_none()
            && matches!(blend_mode, BlendMode::Normal | BlendMode::AlphaOver)
        {
            let frame = evaluate_scene(&scene_tiles, t);
            self.render_evaluated_frame_in_viewport_with_blend(
                ctx,
                encoder,
                &target.view,
                &frame,
                None,
                None,
                false,
                BlendMode::Normal,
            );
            return;
        }

        let tw = target.width.max(1);
        let th = target.height.max(1);
        self.ensure_scratch_targets(ctx, tw, th);
        let scratch = self.scratch_target.take().unwrap();
        let mod_out = self.mod_out_target.take().unwrap();

        let frame = evaluate_scene(&scene_tiles, t);
        self.render_evaluated_frame_in_viewport_with_blend(
            ctx,
            encoder,
            &scratch.target.view,
            &frame,
            None,
            None,
            true,
            BlendMode::Normal,
        );

        let src_bg = if combined_mods.is_empty() {
            &scratch.tex_bind_group
        } else {
            self.modifier_pipeline.apply(
                ctx,
                encoder,
                &scratch.target.view,
                &mod_out.target.view,
                tw,
                th,
                &combined_mods,
                t as f32,
            );
            &mod_out.tex_bind_group
        };

        let scaled_offset = [
            (offset_xy[0] * (tw as f64 / sw as f64)) as f32,
            (offset_xy[1] * (th as f64 / sh as f64)) as f32,
        ];
        self.composite_scratch_quad(
            ctx,
            encoder,
            src_bg,
            &target.view,
            tw as f32,
            th as f32,
            scaled_offset,
            [scale_xy[0] as f32, scale_xy[1] as f32],
            (rotation_deg.to_radians()) as f32,
            safe_op as f32,
            legacy_tr,
            blend_mode,
        );

        self.scratch_target = Some(scratch);
        self.mod_out_target = Some(mod_out);
    }

    /// Render an uploaded media frame texture (decoded video frame or static image)
    /// fitted (`contain`) inside `stage_width x stage_height` with clip transform,
    /// active 29-preset transition, and live GPU [`VisualModifier`] post-processing.
    #[allow(clippy::too_many_arguments)]
    pub fn render_media_frame_with_preset_and_modifiers(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        media_key: &str,
        frame_width: u32,
        frame_height: u32,
        stage_width: u32,
        stage_height: u32,
        local_time_sec: f64,
        offset_xy: [f64; 2],
        scale_xy: [f64; 2],
        rotation_deg: f64,
        opacity: f64,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
    ) {
        self.render_media_layer_with_blend(
            ctx,
            encoder,
            target,
            media_key,
            frame_width,
            frame_height,
            stage_width,
            stage_height,
            local_time_sec,
            offset_xy,
            scale_xy,
            rotation_deg,
            opacity,
            BlendMode::Normal,
            transition,
            modifiers,
            true,
        );
    }

    /// Render an uploaded media frame texture onto `target` with configurable `clear_background`
    /// and [`BlendMode`] so media clips composite cleanly in ascending track channel order.
    #[allow(clippy::too_many_arguments)]
    pub fn render_media_layer_with_blend(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        media_key: &str,
        frame_width: u32,
        frame_height: u32,
        stage_width: u32,
        stage_height: u32,
        local_time_sec: f64,
        offset_xy: [f64; 2],
        scale_xy: [f64; 2],
        rotation_deg: f64,
        opacity: f64,
        blend_mode: BlendMode,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
        clear_background: bool,
    ) {
        use anakot_core::{ColorRgba, LayerKind, MotionLayer};
        use std::collections::BTreeMap;

        let sw = stage_width.max(2);
        let sh = stage_height.max(2);
        let src_aspect = (frame_width.max(1) as f64) / (frame_height.max(1) as f64);
        let dst_aspect = (sw as f64) / (sh as f64);
        let (fit_w, fit_h) = if src_aspect > dst_aspect {
            (sw as f64, (sw as f64 / src_aspect).max(1.0))
        } else {
            ((sh as f64 * src_aspect).max(1.0), sh as f64)
        };
        let x = (sw as f64 - fit_w) * 0.5 + offset_xy[0];
        let y = (sh as f64 - fit_h) * 0.5 + offset_xy[1];
        let t = if local_time_sec.is_finite() {
            local_time_sec.max(0.0)
        } else {
            0.0
        };

        let bg = if clear_background {
            ColorRgba::new(0.0667, 0.0667, 0.1059, 1.0)
        } else {
            ColorRgba::TRANSPARENT
        };

        let scene = MotionScene {
            version: "1.0".to_string(),
            id: Some("__media_preview__".to_string()),
            name: None,
            width: sw,
            height: sh,
            fps: 30.0,
            duration: (t + 1.0).max(1.0),
            background: bg,
            layers: vec![MotionLayer {
                id: "__media_layer__".to_string(),
                name: None,
                kind: LayerKind::Image,
                start_time: 0.0,
                end_time: None,
                x,
                y,
                width: fit_w,
                height: fit_h,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: scale_xy[0],
                scale_y: scale_xy[1],
                rotation: rotation_deg,
                opacity: opacity.clamp(0.0, 1.0),
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: None,
                image_path: Some(media_key.to_string()),
                shader: None,
                blend_mode,
                keyframes: BTreeMap::new(),
            }],
        };

        self.render_scene_layer_with_blend(
            ctx,
            encoder,
            target,
            &scene,
            t,
            [0.0, 0.0],
            [1.0, 1.0],
            1.0,
            blend_mode,
            transition,
            modifiers,
            clear_background,
        );
    }

    /// Composite an uploaded straight-alpha RGBA8 texture (`Shape`, `Text`, or `Paint`)
    /// at an exact canvas-space rectangle `rect_xywh = [x, y, w, h]` inside
    /// `stage_width x stage_height`, with anchor `(0.5, 0.5)`, `scale_xy`, `rotation_deg`,
    /// `opacity`, [`BlendMode`], active [`ActiveTransitionPreset`], and live GPU [`VisualModifier`]s.
    #[allow(clippy::too_many_arguments)]
    pub fn render_canvas_texture_layer(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        tex_key: &str,
        rect_xywh: [f64; 4],
        stage_width: u32,
        stage_height: u32,
        local_time_sec: f64,
        scale_xy: [f64; 2],
        rotation_deg: f64,
        opacity: f64,
        blend_mode: BlendMode,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
    ) {
        use anakot_core::{ColorRgba, LayerKind, MotionLayer};
        use std::collections::BTreeMap;

        let sw = stage_width.max(2);
        let sh = stage_height.max(2);
        let t = if local_time_sec.is_finite() {
            local_time_sec.max(0.0)
        } else {
            0.0
        };
        let safe_op = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if safe_op <= 1e-4 || rect_xywh[2] <= 0.5 || rect_xywh[3] <= 0.5 {
            return;
        }

        let scene = MotionScene {
            version: "1.0".to_string(),
            id: Some("__canvas_tex_layer__".to_string()),
            name: None,
            width: sw,
            height: sh,
            fps: 30.0,
            duration: (t + 1.0).max(1.0),
            background: ColorRgba::TRANSPARENT,
            layers: vec![MotionLayer {
                id: "__canvas_tex_quad__".to_string(),
                name: None,
                kind: LayerKind::Image,
                start_time: 0.0,
                end_time: None,
                x: rect_xywh[0],
                y: rect_xywh[1],
                width: rect_xywh[2],
                height: rect_xywh[3],
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: scale_xy[0],
                scale_y: scale_xy[1],
                rotation: rotation_deg,
                opacity: safe_op,
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: None,
                image_path: Some(tex_key.to_string()),
                shader: None,
                blend_mode,
                keyframes: BTreeMap::new(),
            }],
        };

        self.render_scene_layer_with_blend(
            ctx,
            encoder,
            target,
            &scene,
            t,
            [0.0, 0.0],
            [1.0, 1.0],
            1.0,
            blend_mode,
            transition,
            modifiers,
            false,
        );
    }

    /// Evaluate and render a [`MotionScene`] at `time_sec` into the full `target_view`.
    pub fn render_scene(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        scene: &MotionScene,
        time_sec: f64,
        transition: Option<ActiveTransition>,
    ) {
        let frame = evaluate_scene(scene, time_sec);
        self.render_evaluated_frame_in_viewport(
            ctx,
            encoder,
            target_view,
            &frame,
            transition,
            None,
            true,
        );
    }

    /// Evaluate and render a [`MotionScene`] inside an optional sub-rectangle
    /// `viewport` of `target_view` (e.g. the center preview pane of the main
    /// `winit` swapchain) without disturbing pixels outside `viewport`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_in_viewport(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        scene: &MotionScene,
        time_sec: f64,
        transition: Option<ActiveTransition>,
        viewport: Option<UiRect>,
        clear_background: bool,
    ) {
        let frame = evaluate_scene(scene, time_sec);
        self.render_evaluated_frame_in_viewport(
            ctx,
            encoder,
            target_view,
            &frame,
            transition,
            viewport,
            clear_background,
        );
    }

    /// Render a pre-evaluated [`EvaluatedFrame`] into the full `target_view`.
    pub fn render_evaluated_frame(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        frame: &EvaluatedFrame,
        transition: Option<ActiveTransition>,
    ) {
        self.render_evaluated_frame_in_viewport(
            ctx,
            encoder,
            target_view,
            frame,
            transition,
            None,
            true,
        );
    }

    /// Render a pre-evaluated [`EvaluatedFrame`] into `target_view`, optionally
    /// constrained to a sub-rectangle `viewport` (physical pixels) for direct
    /// zero-readback compositing alongside `UiBatchRenderer`.
    ///
    /// - When `viewport` is `Some(rect)`, the render pass uses `LoadOp::Load` and
    ///   restricts drawing with `set_viewport` + `set_scissor_rect` so surrounding
    ///   UI panels remain untouched; if `clear_background` is `true`, the scene's
    ///   background color is painted as an opaque backdrop quad inside `rect`.
    /// - When `viewport` is `None`, `clear_background = true` clears the entire
    ///   target with `frame.background` (`LoadOp::Clear`), while `false` preserves
    ///   prior target contents (`LoadOp::Load`).
    #[allow(clippy::too_many_arguments)]
    pub fn render_evaluated_frame_in_viewport(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        frame: &EvaluatedFrame,
        transition: Option<ActiveTransition>,
        viewport: Option<UiRect>,
        clear_background: bool,
    ) {
        self.render_evaluated_frame_in_viewport_with_blend(
            ctx,
            encoder,
            target_view,
            frame,
            transition,
            viewport,
            clear_background,
            BlendMode::Normal,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_evaluated_frame_in_viewport_with_blend(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        frame: &EvaluatedFrame,
        transition: Option<ActiveTransition>,
        viewport: Option<UiRect>,
        clear_background: bool,
        blend_mode: BlendMode,
    ) {
        let scene_w = frame.width.max(1) as f32;
        let scene_h = frame.height.max(1) as f32;

        // Compute transition transform & shader params.
        let (trans_code, trans_p, trans_opacity, offset_x, offset_y, zoom_scale) =
            match transition {
                None => (0.0_f32, 1.0_f32, 1.0_f32, 0.0_f32, 0.0_f32, 1.0_f32),
                Some(tr) => {
                    let p = tr.progress.clamp(0.0, 1.0);
                    let inv = 1.0 - p;
                    match tr.kind {
                        TransitionKind::None => (0.0, 1.0, 1.0, 0.0, 0.0, 1.0),
                        TransitionKind::Fade | TransitionKind::Dissolve => {
                            (1.0, p, p, 0.0, 0.0, 1.0)
                        }
                        TransitionKind::SlideLeft => (0.0, p, p.sqrt(), inv * scene_w, 0.0, 1.0),
                        TransitionKind::SlideRight => (0.0, p, p.sqrt(), -inv * scene_w, 0.0, 1.0),
                        TransitionKind::SlideUp => (0.0, p, p.sqrt(), 0.0, inv * scene_h, 1.0),
                        TransitionKind::SlideDown => (0.0, p, p.sqrt(), 0.0, -inv * scene_h, 1.0),
                        TransitionKind::ZoomIn => (1.0, p, p, 0.0, 0.0, 0.85 + 0.15 * p),
                        TransitionKind::ZoomOut => (1.0, p, p, 0.0, 0.0, 1.15 - 0.15 * p),
                        TransitionKind::WipeLeft => (2.0, p, 1.0, 0.0, 0.0, 1.0),
                        TransitionKind::WipeRight => (3.0, p, 1.0, 0.0, 0.0, 1.0),
                        TransitionKind::WipeUp => (4.0, p, 1.0, 0.0, 0.0, 1.0),
                        TransitionKind::WipeDown => (5.0, p, 1.0, 0.0, 0.0, 1.0),
                    }
                }
            };

        let mut gpu_layers: Vec<StageLayerGpu> = Vec::with_capacity(frame.primitives.len() + 1);
        let mut tex_keys: Vec<Option<String>> = Vec::with_capacity(frame.primitives.len() + 1);

        // When targeting a sub-viewport with `clear_background`, draw an opaque
        // backdrop layer spanning the scene so surrounding UI pixels stay intact.
        if viewport.is_some() && clear_background {
            gpu_layers.push(StageLayerGpu {
                bounds: [0.0, 0.0, scene_w, scene_h],
                transform: [0.5, 0.5, 1.0, 1.0],
                color_a: frame.background,
                color_b: [0.0; 4],
                style: [0.0, 0.0, 0.0, 0.0],
                extra: [1.0, 0.0, frame.time_sec as f32, 1.0], // extra.w=1.0 -> ignore transition
                shader_params: [0.0; 4],
                uv_rect: [0.0, 0.0, 1.0, 1.0],
            });
            tex_keys.push(None);
        }

        for prim in &frame.primitives {
            let mut bounds = prim.bounds;
            bounds[0] += offset_x;
            bounds[1] += offset_y;
            let scale = [prim.scale[0] * zoom_scale, prim.scale[1] * zoom_scale];

            match &prim.kind {
                EvaluatedPrimitiveKind::Rect {
                    color,
                    corner_radius,
                    border_color,
                    border_width,
                } => {
                    gpu_layers.push(StageLayerGpu {
                        bounds,
                        transform: [prim.anchor[0], prim.anchor[1], scale[0], scale[1]],
                        color_a: *color,
                        color_b: *border_color,
                        style: [0.0, *corner_radius, *border_width, prim.rotation_rad],
                        extra: [prim.opacity, 0.0, frame.time_sec as f32, 0.0],
                        shader_params: [0.0; 4],
                        uv_rect: [0.0, 0.0, 1.0, 1.0],
                    });
                    tex_keys.push(None);
                }
                EvaluatedPrimitiveKind::Circle {
                    color,
                    border_color,
                    border_width,
                } => {
                    gpu_layers.push(StageLayerGpu {
                        bounds,
                        transform: [prim.anchor[0], prim.anchor[1], scale[0], scale[1]],
                        color_a: *color,
                        color_b: *border_color,
                        style: [1.0, 0.0, *border_width, prim.rotation_rad],
                        extra: [prim.opacity, 0.0, frame.time_sec as f32, 0.0],
                        shader_params: [0.0; 4],
                        uv_rect: [0.0, 0.0, 1.0, 1.0],
                    });
                    tex_keys.push(None);
                }
                EvaluatedPrimitiveKind::Gradient {
                    start_color,
                    end_color,
                    angle_rad,
                    corner_radius,
                } => {
                    gpu_layers.push(StageLayerGpu {
                        bounds,
                        transform: [prim.anchor[0], prim.anchor[1], scale[0], scale[1]],
                        color_a: *start_color,
                        color_b: *end_color,
                        style: [2.0, *corner_radius, 0.0, prim.rotation_rad],
                        extra: [prim.opacity, *angle_rad, frame.time_sec as f32, 0.0],
                        shader_params: [0.0; 4],
                        uv_rect: [0.0, 0.0, 1.0, 1.0],
                    });
                    tex_keys.push(None);
                }
                EvaluatedPrimitiveKind::Image { path, corner_radius } => {
                    gpu_layers.push(StageLayerGpu {
                        bounds,
                        transform: [prim.anchor[0], prim.anchor[1], scale[0], scale[1]],
                        color_a: [1.0, 1.0, 1.0, 1.0],
                        color_b: [0.0; 4],
                        style: [3.0, *corner_radius, 0.0, prim.rotation_rad],
                        extra: [prim.opacity, 0.0, frame.time_sec as f32, 0.0],
                        shader_params: [0.0; 4],
                        uv_rect: [0.0, 0.0, 1.0, 1.0],
                    });
                    tex_keys.push(Some(path.clone()));
                }
                EvaluatedPrimitiveKind::Text { color, .. } => {
                    // If the caller uploaded a rasterized text texture for `layer_id`,
                    // sample it cleanly; otherwise skip raw box fill so `anakot-ui`
                    // can draw crisp cosmic-text glyphs directly over the stage.
                    if self.media_textures.contains_key(&prim.layer_id) {
                        gpu_layers.push(StageLayerGpu {
                            bounds,
                            transform: [prim.anchor[0], prim.anchor[1], scale[0], scale[1]],
                            color_a: *color,
                            color_b: [0.0; 4],
                            style: [3.0, 0.0, 0.0, prim.rotation_rad],
                            extra: [prim.opacity, 0.0, frame.time_sec as f32, 0.0],
                            shader_params: [0.0; 4],
                            uv_rect: [0.0, 0.0, 1.0, 1.0],
                        });
                        tex_keys.push(Some(prim.layer_id.clone()));
                    }
                }
                EvaluatedPrimitiveKind::ShaderQuad {
                    effect,
                    params,
                    color_a,
                    color_b,
                    time_sec,
                } => {
                    let effect_id = match effect.to_ascii_lowercase().as_str() {
                        "grid" => 1.0,
                        "vignette" => 2.0,
                        _ => 0.0,
                    };
                    gpu_layers.push(StageLayerGpu {
                        bounds,
                        transform: [prim.anchor[0], prim.anchor[1], scale[0], scale[1]],
                        color_a: *color_a,
                        color_b: *color_b,
                        style: [4.0, 0.0, 0.0, prim.rotation_rad],
                        extra: [prim.opacity, effect_id, *time_sec, 0.0],
                        shader_params: *params,
                        uv_rect: [0.0, 0.0, 1.0, 1.0],
                    });
                    tex_keys.push(None);
                }
            }
        }

        let globals_size = std::mem::size_of::<StageGlobalsGpu>() as u64;
        let mut rebuild_bg0 = false;
        if self.globals_cursor >= self.globals_capacity {
            let new_cap = (self.globals_capacity * 2).max(self.globals_cursor + 1);
            self.globals_buffer = Self::create_globals_buffer(ctx.device(), self.globals_stride, new_cap);
            self.globals_capacity = new_cap;
            self.globals_cursor = 0;
            rebuild_bg0 = true;
        }
        let layer_count = gpu_layers.len();
        if self.layers_cursor + layer_count > self.layers_capacity {
            let new_cap = (self.layers_cursor + layer_count).next_power_of_two().max(1024);
            self.layers_buffer = Self::create_layers_buffer(ctx.device(), new_cap);
            self.layers_capacity = new_cap;
            self.layers_cursor = 0;
            rebuild_bg0 = true;
        }
        if rebuild_bg0 {
            self.bg0 = Self::create_bg0(
                ctx.device(),
                &self.bg0_layout,
                &self.globals_buffer,
                globals_size,
                &self.layers_buffer,
            );
        }

        let globals_offset = self.globals_cursor as u64 * self.globals_stride;
        self.globals_cursor += 1;
        let layer_base = self.layers_cursor;
        self.layers_cursor += layer_count;

        let globals = StageGlobalsGpu {
            stage_info: [scene_w, scene_h, frame.time_sec as f32, scene_w / scene_h],
            transition: [trans_code, trans_p, trans_opacity, 0.0],
        };
        ctx.queue().write_buffer(
            &self.globals_buffer,
            globals_offset,
            bytemuck::bytes_of(&globals),
        );
        if !gpu_layers.is_empty() {
            let layer_byte_offset = (layer_base * std::mem::size_of::<StageLayerGpu>()) as u64;
            ctx.queue().write_buffer(
                &self.layers_buffer,
                layer_byte_offset,
                bytemuck::cast_slice(&gpu_layers),
            );
        }

        let bg = frame.background;
        let load = if viewport.is_none() && clear_background {
            wgpu::LoadOp::Clear(wgpu::Color {
                r: bg[0] as f64,
                g: bg[1] as f64,
                b: bg[2] as f64,
                a: bg[3] as f64,
            })
        } else {
            wgpu::LoadOp::Load
        };

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stage-compositor-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        if let Some(vp) = viewport {
            let x = vp.x.max(0.0);
            let y = vp.y.max(0.0);
            let w = vp.w.max(1.0);
            let h = vp.h.max(1.0);
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
            pass.set_scissor_rect(
                x.floor() as u32,
                y.floor() as u32,
                w.ceil() as u32,
                h.ceil() as u32,
            );
        }

        pass.set_pipeline(self.pipeline_for_blend(blend_mode));
        pass.set_bind_group(0, &self.bg0, &[globals_offset as u32]);

        for (idx, tex_key) in tex_keys.iter().enumerate() {
            let bg = tex_key
                .as_deref()
                .and_then(|k| self.media_textures.get(k))
                .map(|entry| &entry.bind_group)
                .unwrap_or(&self.fallback_tex.bind_group);
            pass.set_bind_group(1, bg, &[]);
            let inst = (layer_base + idx) as u32;
            pass.draw(0..6, inst..(inst + 1));
        }
    }

    /// Apply a stack of [`VisualModifier`]s to `src` and write the processed image
    /// into `dst_view` (`dst_size` in physical pixels). Returns the number of GPU passes run.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_visual_modifiers(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        src: &OffscreenTarget,
        dst_view: &wgpu::TextureView,
        dst_size: (u32, u32),
        modifiers: &[VisualModifier],
        time_sec: f32,
    ) -> usize {
        self.modifier_pipeline.apply(
            ctx,
            encoder,
            &src.view,
            dst_view,
            dst_size.0,
            dst_size.1,
            modifiers,
            time_sec,
        )
    }

    /// Evaluate and render a [`MotionScene`] into `target` while executing all enabled
    /// [`VisualModifier`] cards live on GPU via ping-pong `shaders/modifiers.slang`.
    ///
    /// When no modifiers are enabled, renders directly into `target.view` with zero extra passes.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_with_modifiers(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        scene: &MotionScene,
        time_sec: f64,
        transition: Option<ActiveTransition>,
        modifiers: &[VisualModifier],
    ) {
        let preset_tr = transition.map(ActiveTransitionPreset::from);
        self.render_scene_with_preset_and_modifiers(
            ctx,
            encoder,
            target,
            scene,
            time_sec,
            preset_tr,
            modifiers,
        );
    }

    /// Evaluate and render a [`MotionScene`] into `target` with full 29-preset
    /// [`ActiveTransitionPreset`] support, clip-level transform (`offset_xy`,
    /// `scale_xy`, `opacity`), and live GPU [`VisualModifier`] post-processing.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_with_transform_preset_and_modifiers(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        scene: &MotionScene,
        time_sec: f64,
        offset_xy: [f32; 2],
        scale_xy: [f32; 2],
        opacity: f32,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
        clear_background: bool,
    ) {
        self.render_scene_layer_with_blend(
            ctx,
            encoder,
            target,
            scene,
            time_sec,
            offset_xy,
            scale_xy,
            opacity,
            BlendMode::Normal,
            transition,
            modifiers,
            clear_background,
        );
    }

    /// Evaluate and render a [`MotionScene`] into `target` with full 29-preset
    /// [`ActiveTransitionPreset`] support, clip-level transform, [`BlendMode`],
    /// and non-destructive live GPU [`VisualModifier`] compositing.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_layer_with_blend(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        scene: &MotionScene,
        time_sec: f64,
        offset_xy: [f32; 2],
        scale_xy: [f32; 2],
        opacity: f32,
        blend_mode: BlendMode,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
        clear_background: bool,
    ) {
        let safe_time_sec = if time_sec.is_finite() { time_sec } else { 0.0 };
        let mut frame = evaluate_scene(scene, safe_time_sec);
        let safe_op = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let has_offset = offset_xy[0].abs() > 1e-4 || offset_xy[1].abs() > 1e-4;
        let has_scale = (scale_xy[0] - 1.0).abs() > 1e-4 || (scale_xy[1] - 1.0).abs() > 1e-4;
        if has_offset || has_scale || (safe_op - 1.0).abs() > 1e-4 {
            let cx = frame.width.max(1) as f32 * 0.5;
            let cy = frame.height.max(1) as f32 * 0.5;
            for prim in &mut frame.primitives {
                if has_scale {
                    let px = prim.bounds[0] + prim.bounds[2] * prim.anchor[0];
                    let py = prim.bounds[1] + prim.bounds[3] * prim.anchor[1];
                    let nx = cx + (px - cx) * scale_xy[0];
                    let ny = cy + (py - cy) * scale_xy[1];
                    prim.bounds[0] = nx - prim.bounds[2] * prim.anchor[0];
                    prim.bounds[1] = ny - prim.bounds[3] * prim.anchor[1];
                    prim.scale[0] *= scale_xy[0];
                    prim.scale[1] *= scale_xy[1];
                }
                prim.bounds[0] += offset_xy[0];
                prim.bounds[1] += offset_xy[1];
                prim.opacity *= safe_op;
            }
        }

        let mut combined_mods: Vec<VisualModifier> = modifiers
            .iter()
            .filter(|m| m.enabled)
            .cloned()
            .collect();

        // Append GPU post-process modifier for shader-driven transition presets.
        let legacy_tr = transition.map(|tr| {
            let p = if tr.progress.is_finite() {
                tr.progress.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let inv = 1.0 - p;
            if inv > 0.001 {
                if let Some(effect) = transition_preset_post_effect(tr.preset, p) {
                    combined_mods.push(VisualModifier::new("__transition_fx__", effect));
                }
            }
            ActiveTransition {
                kind: tr.preset.to_legacy_kind(),
                placement: tr.placement,
                progress: p,
            }
        });

        if combined_mods.is_empty() {
            self.render_evaluated_frame_in_viewport_with_blend(
                ctx,
                encoder,
                &target.view,
                &frame,
                legacy_tr,
                None,
                clear_background,
                blend_mode,
            );
            return;
        }

        let w = target.width.max(1);
        let h = target.height.max(1);
        self.ensure_scratch_targets(ctx, w, h);

        let scratch = self.scratch_target.take().unwrap();
        let mod_out = self.mod_out_target.take().unwrap();

        // Render layer isolated into `scratch` (transparent clear when layering, scene bg when base).
        if !clear_background {
            frame.background = [0.0, 0.0, 0.0, 0.0];
        }
        self.render_evaluated_frame_in_viewport_with_blend(
            ctx,
            encoder,
            &scratch.target.view,
            &frame,
            legacy_tr,
            None,
            true,
            BlendMode::Normal,
        );

        if clear_background {
            self.modifier_pipeline.apply(
                ctx,
                encoder,
                &scratch.target.view,
                &target.view,
                w,
                h,
                &combined_mods,
                safe_time_sec as f32,
            );
        } else {
            self.modifier_pipeline.apply(
                ctx,
                encoder,
                &scratch.target.view,
                &mod_out.target.view,
                w,
                h,
                &combined_mods,
                safe_time_sec as f32,
            );
            self.composite_scratch_quad(
                ctx,
                encoder,
                &mod_out.tex_bind_group,
                &target.view,
                w as f32,
                h as f32,
                [0.0, 0.0],
                [1.0, 1.0],
                0.0,
                1.0,
                None,
                blend_mode,
            );
        }

        self.scratch_target = Some(scratch);
        self.mod_out_target = Some(mod_out);
    }

    /// Composite a procedural [`ResolvedBackground`] layer onto `target` with full
    /// clip transform (`offset_xy`, `scale_xy`, `rotation_deg`, `opacity`), [`BlendMode`],
    /// transitions, and live GPU [`VisualModifier`] stack.
    #[allow(clippy::too_many_arguments)]
    pub fn render_background_layer(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        resolved: &ResolvedBackground,
        stage_width: u32,
        stage_height: u32,
        offset_xy: [f32; 2],
        scale_xy: [f32; 2],
        rotation_deg: f32,
        opacity: f32,
        blend_mode: BlendMode,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
    ) {
        let w = target.width.max(1);
        let h = target.height.max(1);
        let sw = stage_width.max(2) as f32;
        let sh = stage_height.max(2) as f32;
        let safe_op = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if safe_op <= 1e-4 {
            return;
        }

        let mut combined_mods: Vec<VisualModifier> = modifiers
            .iter()
            .filter(|m| m.enabled)
            .cloned()
            .collect();

        let legacy_tr = transition.map(|tr| {
            let p = if tr.progress.is_finite() {
                tr.progress.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let inv = 1.0 - p;
            if inv > 0.001 {
                if let Some(effect) = transition_preset_post_effect(tr.preset, p) {
                    combined_mods.push(VisualModifier::new("__transition_fx__", effect));
                }
            }
            ActiveTransition {
                kind: tr.preset.to_legacy_kind(),
                placement: tr.placement,
                progress: p,
            }
        });

        let has_transform = offset_xy[0].abs() > 1e-4
            || offset_xy[1].abs() > 1e-4
            || (scale_xy[0] - 1.0).abs() > 1e-4
            || (scale_xy[1] - 1.0).abs() > 1e-4
            || rotation_deg.abs() > 1e-4;

        // Fast path: full-canvas untransformed Normal/AlphaOver background with no modifiers/transition.
        if !has_transform
            && combined_mods.is_empty()
            && legacy_tr.is_none()
            && matches!(blend_mode, BlendMode::Normal | BlendMode::AlphaOver)
        {
            self.background_pipeline.render(
                ctx,
                encoder,
                &target.view,
                resolved,
                w,
                h,
                safe_op,
                false,
            );
            return;
        }

        self.ensure_scratch_targets(ctx, w, h);
        let scratch = self.scratch_target.take().unwrap();
        let mod_out = self.mod_out_target.take().unwrap();

        // 1. Render procedural background into isolated scratch texture at full opacity.
        self.background_pipeline.render(
            ctx,
            encoder,
            &scratch.target.view,
            resolved,
            w,
            h,
            1.0,
            true,
        );

        // 2. Apply visual modifiers / shader transitions if any.
        let src_bg = if combined_mods.is_empty() {
            &scratch.tex_bind_group
        } else {
            self.modifier_pipeline.apply(
                ctx,
                encoder,
                &scratch.target.view,
                &mod_out.target.view,
                w,
                h,
                &combined_mods,
                resolved.local_time,
            );
            &mod_out.tex_bind_group
        };

        // 3. Composite onto `target` with clip transform, opacity, transition, and blend mode.
        let scaled_offset = [
            offset_xy[0] * (w as f32 / sw),
            offset_xy[1] * (h as f32 / sh),
        ];
        self.composite_scratch_quad(
            ctx,
            encoder,
            src_bg,
            &target.view,
            w as f32,
            h as f32,
            scaled_offset,
            scale_xy,
            rotation_deg.to_radians(),
            safe_op,
            legacy_tr,
            blend_mode,
        );

        self.scratch_target = Some(scratch);
        self.mod_out_target = Some(mod_out);
    }

    #[allow(clippy::too_many_arguments)]
    fn composite_scratch_quad(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        src_tex_bg: &wgpu::BindGroup,
        dst_view: &wgpu::TextureView,
        width: f32,
        height: f32,
        offset_xy: [f32; 2],
        scale_xy: [f32; 2],
        rotation_rad: f32,
        opacity: f32,
        transition: Option<ActiveTransition>,
        blend_mode: BlendMode,
    ) {
        let (trans_code, trans_p, trans_opacity, tr_ox, tr_oy, zoom_scale) = match transition {
            None => (0.0_f32, 1.0_f32, 1.0_f32, 0.0_f32, 0.0_f32, 1.0_f32),
            Some(tr) => {
                let p = tr.progress.clamp(0.0, 1.0);
                let inv = 1.0 - p;
                match tr.kind {
                    TransitionKind::None => (0.0, 1.0, 1.0, 0.0, 0.0, 1.0),
                    TransitionKind::Fade | TransitionKind::Dissolve => (1.0, p, p, 0.0, 0.0, 1.0),
                    TransitionKind::SlideLeft => (0.0, p, p.sqrt(), inv * width, 0.0, 1.0),
                    TransitionKind::SlideRight => (0.0, p, p.sqrt(), -inv * width, 0.0, 1.0),
                    TransitionKind::SlideUp => (0.0, p, p.sqrt(), 0.0, inv * height, 1.0),
                    TransitionKind::SlideDown => (0.0, p, p.sqrt(), 0.0, -inv * height, 1.0),
                    TransitionKind::ZoomIn => (1.0, p, p, 0.0, 0.0, 0.85 + 0.15 * p),
                    TransitionKind::ZoomOut => (1.0, p, p, 0.0, 0.0, 1.15 - 0.15 * p),
                    TransitionKind::WipeLeft => (2.0, p, 1.0, 0.0, 0.0, 1.0),
                    TransitionKind::WipeRight => (3.0, p, 1.0, 0.0, 0.0, 1.0),
                    TransitionKind::WipeUp => (4.0, p, 1.0, 0.0, 0.0, 1.0),
                    TransitionKind::WipeDown => (5.0, p, 1.0, 0.0, 0.0, 1.0),
                }
            }
        };

        let globals_size = std::mem::size_of::<StageGlobalsGpu>() as u64;
        let mut rebuild_bg0 = false;
        if self.globals_cursor >= self.globals_capacity {
            let new_cap = (self.globals_capacity * 2).max(self.globals_cursor + 1);
            self.globals_buffer =
                Self::create_globals_buffer(ctx.device(), self.globals_stride, new_cap);
            self.globals_capacity = new_cap;
            self.globals_cursor = 0;
            rebuild_bg0 = true;
        }
        if self.layers_cursor + 1 > self.layers_capacity {
            let new_cap = (self.layers_cursor + 1).next_power_of_two().max(1024);
            self.layers_buffer = Self::create_layers_buffer(ctx.device(), new_cap);
            self.layers_capacity = new_cap;
            self.layers_cursor = 0;
            rebuild_bg0 = true;
        }
        if rebuild_bg0 {
            self.bg0 = Self::create_bg0(
                ctx.device(),
                &self.bg0_layout,
                &self.globals_buffer,
                globals_size,
                &self.layers_buffer,
            );
        }

        let globals_offset = self.globals_cursor as u64 * self.globals_stride;
        self.globals_cursor += 1;
        let layer_idx = self.layers_cursor;
        self.layers_cursor += 1;

        let globals = StageGlobalsGpu {
            stage_info: [width, height, 0.0, width / height.max(1.0)],
            transition: [trans_code, trans_p, trans_opacity, 0.0],
        };
        let layer = StageLayerGpu {
            bounds: [offset_xy[0] + tr_ox, offset_xy[1] + tr_oy, width, height],
            transform: [
                0.5,
                0.5,
                scale_xy[0] * zoom_scale,
                scale_xy[1] * zoom_scale,
            ],
            color_a: [1.0, 1.0, 1.0, 1.0],
            color_b: [0.0; 4],
            style: [3.0, 0.0, 0.0, rotation_rad],
            extra: [opacity.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            shader_params: [0.0; 4],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
        };

        ctx.queue().write_buffer(
            &self.globals_buffer,
            globals_offset,
            bytemuck::bytes_of(&globals),
        );
        ctx.queue().write_buffer(
            &self.layers_buffer,
            (layer_idx * std::mem::size_of::<StageLayerGpu>()) as u64,
            bytemuck::bytes_of(&layer),
        );

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stage-scratch-composite-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(self.pipeline_for_blend(blend_mode));
        pass.set_bind_group(0, &self.bg0, &[globals_offset as u32]);
        pass.set_bind_group(1, src_tex_bg, &[]);
        let inst = layer_idx as u32;
        pass.draw(0..6, inst..(inst + 1));
    }

    /// Headlessly render a [`ResolvedBackground`] to RGBA8 bytes (for GPU tests).
    pub fn render_background_to_rgba8(
        &mut self,
        ctx: &GpuContext,
        resolved: &ResolvedBackground,
        width: u32,
        height: u32,
        modifiers: &[VisualModifier],
    ) -> Result<Vec<u8>, GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidDimensions(width, height));
        }
        let target = ctx.create_offscreen_target_with_format(width, height, self.target_format);
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bg-offscreen-encoder"),
            });
        self.begin_frame();
        self.clear_stage(&mut encoder, &target, [0.0, 0.0, 0.0, 1.0]);
        self.render_background_layer(
            ctx,
            &mut encoder,
            &target,
            resolved,
            width,
            height,
            [0.0, 0.0],
            [1.0, 1.0],
            0.0,
            1.0,
            BlendMode::Normal,
            None,
            modifiers,
        );
        ctx.queue().submit(Some(encoder.finish()));
        ctx.readback_rgba8(&target)
    }

    /// Evaluate and render a [`MotionScene`] into `target` with full 29-preset
    /// [`ActiveTransitionPreset`] support and live GPU [`VisualModifier`] post-processing.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_with_preset_and_modifiers(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        scene: &MotionScene,
        time_sec: f64,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
    ) {
        self.render_scene_with_transform_preset_and_modifiers(
            ctx,
            encoder,
            target,
            scene,
            time_sec,
            [0.0, 0.0],
            [1.0, 1.0],
            1.0,
            transition,
            modifiers,
            true,
        );
    }

    /// Headlessly render a [`MotionScene`] frame to tightly-packed RGBA8 bytes
    /// (used by `anakot-export` FFmpeg pipe and integration tests).
    pub fn render_scene_to_rgba8(
        &mut self,
        ctx: &GpuContext,
        scene: &MotionScene,
        time_sec: f64,
        width: u32,
        height: u32,
        transition: Option<ActiveTransition>,
    ) -> Result<Vec<u8>, GpuError> {
        self.render_scene_with_modifiers_to_rgba8(
            ctx,
            scene,
            time_sec,
            width,
            height,
            transition,
            &[],
        )
    }

    /// Headlessly render a [`MotionScene`] with live GPU [`VisualModifier`]s to
    /// tightly-packed RGBA8 bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_with_modifiers_to_rgba8(
        &mut self,
        ctx: &GpuContext,
        scene: &MotionScene,
        time_sec: f64,
        width: u32,
        height: u32,
        transition: Option<ActiveTransition>,
        modifiers: &[VisualModifier],
    ) -> Result<Vec<u8>, GpuError> {
        self.render_scene_with_preset_and_modifiers_to_rgba8(
            ctx,
            scene,
            time_sec,
            width,
            height,
            transition.map(ActiveTransitionPreset::from),
            modifiers,
        )
    }

    /// Headlessly render a [`MotionScene`] with full [`ActiveTransitionPreset`] +
    /// [`VisualModifier`] support to tightly-packed RGBA8 bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_with_preset_and_modifiers_to_rgba8(
        &mut self,
        ctx: &GpuContext,
        scene: &MotionScene,
        time_sec: f64,
        width: u32,
        height: u32,
        transition: Option<ActiveTransitionPreset>,
        modifiers: &[VisualModifier],
    ) -> Result<Vec<u8>, GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidDimensions(width, height));
        }
        let target = ctx.create_offscreen_target_with_format(width, height, self.target_format);
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("stage-offscreen-encoder"),
            });
        self.render_scene_with_preset_and_modifiers(
            ctx,
            &mut encoder,
            &target,
            scene,
            time_sec,
            transition,
            modifiers,
        );
        ctx.queue().submit(Some(encoder.finish()));
        ctx.readback_rgba8(&target)
    }
}

fn transition_preset_post_effect(
    preset: TransitionPreset,
    progress: f32,
) -> Option<VisualModifierEffect> {
    let inv = (1.0 - progress.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    match preset {
        TransitionPreset::Blur => Some(VisualModifierEffect::GaussianBlur {
            radius: inv * 24.0,
        }),
        TransitionPreset::Pixelate | TransitionPreset::Grid => {
            Some(VisualModifierEffect::Pixelate {
                block_size: 1.0 + inv * 40.0,
            })
        }
        TransitionPreset::ZoomBlur | TransitionPreset::CrashZoom => {
            Some(VisualModifierEffect::RadialBlur {
                strength: inv * 0.65,
                center_x: 0.5,
                center_y: 0.5,
            })
        }
        TransitionPreset::Glitch => Some(VisualModifierEffect::Glitch {
            intensity: inv * 0.9,
            block_size: 14.0,
            rgb_split: inv * 16.0,
        }),
        TransitionPreset::Iris => Some(VisualModifierEffect::ShapeMask {
            shape: ShapeMaskKind::Ellipse,
            x: 0.5,
            y: 0.5,
            w: (progress * 1.45).clamp(0.01, 1.0),
            h: (progress * 1.45).clamp(0.01, 1.0),
            feather: 0.03,
            invert: false,
        }),
        TransitionPreset::TvOnOff => Some(VisualModifierEffect::Crop {
            top: (inv * 0.49).clamp(0.0, 0.49),
            bottom: (inv * 0.49).clamp(0.0, 0.49),
            left: 0.0,
            right: 0.0,
            feather: 0.02,
        }),
        TransitionPreset::WhipPan => Some(VisualModifierEffect::DirectionalBlur {
            radius: inv * 28.0,
            angle_deg: 0.0,
        }),
        _ => None,
    }
}
