#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! # Typography and Text Rendering Pipeline on the GPU
//!
//! Samples the R8Unorm texture of the GlyphAtlas (Swash) and renders glyph quads with alpha blending.

use super::{memory::TrackedBuffer, GpuMemoryTracker};
use bytemuck::{Pod, Zeroable};
use std::borrow::Cow;

use crate::pipeline::PrimitiveUniforms;
use iron_engine_core::text::atlas::GlyphAtlas;

/// WGSL source of the glyph (text) shader.
pub const TEXT_SHADER_WGSL: &str = r#"
struct SceneClip { inverse_x:vec4<f32>, inverse_y:vec4<f32>, rect:vec4<f32> }
struct Uniforms {
    screen_size: vec2<f32>,
    scale_factor: f32,
    _pad: f32,
    matrix_x:vec4<f32>,
    matrix_y:vec4<f32>,
    clip_info:vec4<f32>,
    clips:array<SceneClip,32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var t_atlas: texture_2d<f32>;
@group(0) @binding(2) var s_atlas: sampler;
@group(0) @binding(3) var t_color: texture_2d<f32>;

struct VertexInput {
    @builtin(vertex_index) v_idx: u32,
    @location(0) bounds: vec4<f32>,
    @location(1) uv_bounds: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) clip_bounds: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) pixel_pos: vec2<f32>,
    @location(3) clip_bounds: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let x0 = in.bounds.x;
    let y0 = in.bounds.y;
    let x1 = in.bounds.x + in.bounds.z;
    let y1 = in.bounds.y + in.bounds.w;

    let u0 = in.uv_bounds.x;
    let v0 = in.uv_bounds.y;
    let u1 = in.uv_bounds.z;
    let v1 = in.uv_bounds.w;

    var pos: vec2<f32>;
    var uv: vec2<f32>;
    switch (in.v_idx) {
        case 0u: { pos = vec2<f32>(x0, y0); uv = vec2<f32>(u0, v0); }
        case 1u: { pos = vec2<f32>(x1, y0); uv = vec2<f32>(u1, v0); }
        case 2u: { pos = vec2<f32>(x0, y1); uv = vec2<f32>(u0, v1); }
        case 3u: { pos = vec2<f32>(x1, y0); uv = vec2<f32>(u1, v0); }
        case 4u: { pos = vec2<f32>(x1, y1); uv = vec2<f32>(u1, v1); }
        default: { pos = vec2<f32>(x0, y1); uv = vec2<f32>(u0, v1); }
    }

    let v=vec3<f32>(pos,1.0);
    let world=vec2<f32>(dot(u.matrix_x.xyz,v),dot(u.matrix_y.xyz,v));
    let clip_x = (world.x * u.scale_factor / u.screen_size.x) * 2.0 - 1.0;
    let clip_y = 1.0 - (world.y * u.scale_factor / u.screen_size.y) * 2.0;

    out.clip_pos = vec4<f32>(clip_x, clip_y, 0.0, 1.0);
    out.uv = uv;
    out.color = in.color;
    out.pixel_pos = pos;
    out.clip_bounds = in.clip_bounds;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let world=vec3<f32>(in.clip_pos.xy/u.scale_factor,1.0);
    for (var i=0u;i<u32(u.clip_info.x);i=i+1u) {
        let c=u.clips[i];
        let p=vec2<f32>(dot(c.inverse_x.xyz,world),dot(c.inverse_y.xyz,world));
        if (c.rect.z<=0.0 || c.rect.w<=0.0 || any(p<c.rect.xy) || any(p>=c.rect.xy+c.rect.zw)) {discard;}
    }
    if (in.clip_bounds.z <= 0.0 || in.clip_bounds.w <= 0.0 ||
        in.pixel_pos.x < in.clip_bounds.x || in.pixel_pos.x >= in.clip_bounds.x + in.clip_bounds.z ||
        in.pixel_pos.y < in.clip_bounds.y || in.pixel_pos.y >= in.clip_bounds.y + in.clip_bounds.w) {
        discard;
    }
    // Color glyphs (emoji) carry u + 2.0 and sample the RGBA color page; both
    // textures are sampled unconditionally to keep uniform control flow.
    let is_color = in.uv.x >= 1.5;
    let mask = textureSample(t_atlas, s_atlas, in.uv).r;
    let rgba = textureSample(t_color, s_atlas, in.uv - vec2<f32>(2.0, 0.0));
    let alpha = select(mask, rgba.a, is_color);
    if (alpha < 0.02) {
        discard;
    }
    // Premultiplied output, coverage applied once. Mask glyphs take
    // the text color; color glyphs keep their own color, which the
    // RGBA page stores straight, and only inherit the text's transparency.
    let a = select(in.color.a * mask, rgba.a * in.color.a, is_color);
    let rgb = select(in.color.rgb, rgba.rgb, is_color);
    return vec4<f32>(rgb * a, a);
}
"#;

/// Offset added to `u` of color glyph instances: `u >= 1.5` samples the RGBA page.
pub const COLOR_GLYPH_U_OFFSET: f32 = 2.0;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
/// One glyph quad: destination, atlas coordinates, color and clip rectangle.
pub struct GpuGlyphInstance {
    /// Destination rectangle (x, y, width, height).
    pub bounds: [f32; 4],
    /// Glyph rectangle in atlas UV space.
    pub uv_bounds: [f32; 4],
    /// Glyph tint color (RGBA).
    pub color: [f32; 4],
    /// Clip rectangle the glyph is restricted to.
    pub clip_bounds: [f32; 4],
}

/// Upper bound of cached runs; past it the cache restarts at the next scene.
const RUN_CACHE_MAX_RUNS: usize = 8192;

/// One shaped glyph of a cached run and its atlas lookup (`None` = no bitmap).
#[derive(Clone, Copy)]
struct RunGlyph {
    x_offset: f32,
    y_offset: f32,
    advance: f32,
    glyph: Option<iron_engine_core::text::CachedGlyph>,
}

/// Places a run's glyphs at the pen position, snapped to the physical pixel grid.
fn emit_run(
    out: &mut Vec<GpuGlyphInstance>,
    run: &[RunGlyph],
    start_x: f32,
    baseline_y: f32,
    scale: f32,
    color: [f32; 4],
    clip_bounds: [f32; 4],
) {
    let snap = |v: f32| (v * scale).round() / scale;
    let mut pen_x = start_x;
    for g in run {
        if let Some(glyph) = g.glyph {
            if glyph.width > 0.0 && glyph.height > 0.0 {
                let gx = snap(pen_x + g.x_offset) + glyph.left / scale;
                let gy = snap(baseline_y - g.y_offset) - glyph.top / scale;
                let mut uv_bounds = glyph.uv_bounds;
                if glyph.color {
                    uv_bounds[0] += COLOR_GLYPH_U_OFFSET;
                    uv_bounds[2] += COLOR_GLYPH_U_OFFSET;
                }
                out.push(GpuGlyphInstance {
                    bounds: [gx, gy, glyph.width / scale, glyph.height / scale],
                    uv_bounds,
                    color,
                    clip_bounds,
                });
            }
        }
        pen_x += g.advance;
    }
}

/// Cached runs: (size, weight, raster px bits) -> text -> glyphs.
type RunCache = std::collections::HashMap<
    (u32, u16, u32),
    std::collections::HashMap<Box<str>, Box<[RunGlyph]>>,
>;

/// Renderer for glyph text, backed by a glyph atlas.
pub struct TextRenderer {
    memory: GpuMemoryTracker,
    /// The regions of a partial frame (see `PrimitiveRenderer`).
    damage_scissors: Vec<[u32; 4]>,
    scene_matrix: super::Affine2,
    scene_clips: Vec<super::TransformClip>,
    raster_scale: f32,
    reset_this_scene: bool,
    /// Atlas lookups of already shaped runs, by (size, weight, raster px bits)
    /// and text. Valid only for `run_cache_epoch` and `run_cache_revision`.
    run_cache: RunCache,
    run_cache_len: usize,
    run_cache_epoch: u64,
    run_cache_revision: u64,
    /// Runs with effects (italic, word spacing, decoration, shadows), same
    /// validity as `run_cache`.
    styled_cache: super::text_effects::StyledCache,
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: TrackedBuffer,
    uniform_uploads: Vec<(PrimitiveUniforms, TrackedBuffer)>,
    bind_group_layout: wgpu::BindGroupLayout,
    bind_group: Option<wgpu::BindGroup>,
    /// Bumped whenever a glyph page texture is replaced; ordered bindings key on it.
    page_generation: u64,
    atlas_texture: wgpu::Texture,
    atlas_allocation: super::memory::Allocation,
    atlas_sampler: wgpu::Sampler,
    color_texture: wgpu::Texture,
    color_allocation: super::memory::Allocation,
    base_instance_buffer: TrackedBuffer,
    base_instance_capacity: usize,
    overlay_instance_buffer: TrackedBuffer,
    overlay_instance_capacity: usize,
    /// Glyph atlas used to rasterize and cache glyphs.
    pub atlas: GlyphAtlas,
    /// Glyph instances queued for the current frame.
    pub glyph_instances: Vec<GpuGlyphInstance>,
    /// What the base and overlay buffers hold, kept while the
    /// persistent frame is in use so only the changed range is uploaded.
    uploaded: Option<[Vec<GpuGlyphInstance>; 2]>,
    timing: super::pipeline::PipelineTiming,
}

impl std::fmt::Debug for TextRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextRenderer")
            .field("base_instance_capacity", &self.base_instance_capacity)
            .field("overlay_instance_capacity", &self.overlay_instance_capacity)
            .field("glyph_instances_len", &self.glyph_instances.len())
            .finish()
    }
}

impl TextRenderer {
    pub(crate) fn set_damage_scissors(&mut self, scissors: &[[u32; 4]]) {
        self.damage_scissors.clear();
        self.damage_scissors.extend_from_slice(scissors);
    }
    /// Remembers the uploaded glyphs and sends only the range that
    /// differs from them; off drops the copies.
    pub(crate) fn set_upload_diff(&mut self, on: bool) {
        match (on, self.uploaded.is_some()) {
            (true, false) => self.uploaded = Some(Default::default()),
            (false, true) => self.uploaded = None,
            _ => {}
        }
    }
    pub(crate) fn set_scene_state(
        &mut self,
        matrix: super::Affine2,
        clips: &[super::TransformClip],
    ) {
        self.scene_matrix = matrix;
        self.scene_clips.clear();
        self.scene_clips.extend_from_slice(clips);
    }
    /// R8 mask page; replaced when the atlas grows (the old page is copied
    /// into it on the GPU, hence `COPY_SRC`).
    fn mask_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Glyph Atlas Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }
    /// RGBA page for color glyphs; a 1×1 placeholder until the first emoji.
    fn color_texture(device: &wgpu::Device, size: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Color Glyph Page"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }
    /// Creates a text renderer for `format` without GPU memory tracking.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self::new_with_memory(device, format, GpuMemoryTracker::default())
    }
    /// Creates a text renderer for `format` that reports its buffers to `memory`.
    pub fn new_with_memory(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        // 1024 at first (1 MiB, not 4): it doubles when it fills, and the
        // GPU copies the old page instead of the CPU sending it again.
        let mut atlas = GlyphAtlas::new(1024);
        // The atlas grows instead of resetting, up to what the device allows.
        atlas.set_max_size(
            device
                .limits()
                .max_texture_dimension_2d
                .min(iron_engine_core::text::atlas::DEFAULT_ATLAS_MAX_SIZE),
        );

        let shader_started = crate::HostInstant::now();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Text Shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(TEXT_SHADER_WGSL)),
        });
        let shader_ms = super::pipeline::elapsed_ms(shader_started);

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Text Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        // Ordered frames bind one slot of a shared upload.
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<PrimitiveUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let uniform_buffer = memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Text Uniform Buffer"),
                size: std::mem::size_of::<PrimitiveUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );

        let atlas_texture = Self::mask_texture(device, atlas.width, atlas.height);

        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Glyph Atlas Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Text Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuGlyphInstance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 32,
                    shader_location: 2,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 48,
                    shader_location: 3,
                },
            ],
        };

        let pipeline_started = crate::HostInstant::now();
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Text Render Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(instance_layout)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Premultiplied end to end, like the primitive pipeline.
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: crate::pipeline_cache(device).as_ref(),
        });
        let timing = super::pipeline::PipelineTiming {
            name: "text",
            shader_ms,
            pipeline_ms: super::pipeline::elapsed_ms(pipeline_started),
        };

        let initial_capacity = 1024;
        let base_instance_buffer = memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Base Text Glyph Instance Buffer"),
                size: (initial_capacity * std::mem::size_of::<GpuGlyphInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );

        let overlay_instance_buffer = memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Overlay Text Glyph Instance Buffer"),
                size: (initial_capacity * std::mem::size_of::<GpuGlyphInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );

        let atlas_allocation = memory.allocate(
            u64::from(atlas_texture.width()) * u64::from(atlas_texture.height()),
            super::GpuMemoryKind::GlyphAtlas,
        );
        Self {
            atlas_allocation,
            memory: memory.clone(),
            damage_scissors: Vec::new(),
            scene_matrix: super::Affine2::IDENTITY,
            scene_clips: Vec::new(),
            pipeline,
            uniform_buffer,
            uniform_uploads: Vec::new(),
            bind_group_layout,
            bind_group: None,
            page_generation: 0,
            atlas_texture,
            atlas_sampler,
            color_texture: Self::color_texture(device, 1),
            color_allocation: super::memory::Allocation::default(),
            base_instance_buffer,
            base_instance_capacity: initial_capacity,
            overlay_instance_buffer,
            overlay_instance_capacity: initial_capacity,
            atlas,
            glyph_instances: Vec::with_capacity(512),
            uploaded: None,
            raster_scale: 1.0,
            reset_this_scene: false,
            run_cache: std::collections::HashMap::new(),
            run_cache_len: 0,
            run_cache_epoch: 0,
            run_cache_revision: 0,
            styled_cache: std::collections::HashMap::new(),
            timing,
        }
    }
    /// How long creating the shader module and the pipeline took.
    pub fn creation_timing(&self) -> super::pipeline::PipelineTiming {
        self.timing
    }

    /// Clears the list of glyphs to be drawn in this frame.
    pub fn begin_scene(&mut self) {
        self.begin_scene_at_scale(1.0);
    }

    /// Rasterize at physical resolution while all queued geometry stays logical.
    /// The selected scale is preserved across the overlay pass (begin_frame).
    pub fn begin_scene_at_scale(&mut self, scale: f32) {
        self.raster_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self.atlas.prepare_scene();
        let revision = iron_engine_core::text::layout::TextLayout::synced_font_revision();
        if revision != self.run_cache_revision || self.run_cache_len > RUN_CACHE_MAX_RUNS {
            self.clear_run_cache();
            self.run_cache_revision = revision;
        }
        self.reset_this_scene = false;
        self.begin_frame();
    }

    /// Clears the queued glyph instances for a new frame.
    pub fn begin_frame(&mut self) {
        self.glyph_instances.clear();
    }
    pub(crate) fn set_transform_raster_scale(&mut self, scale: f32) {
        self.raster_scale = if scale.is_finite() {
            scale.clamp(0.125, 16.0)
        } else {
            1.0
        };
    }

    /// Queues formatted text to be drawn on screen with clipping,
    /// using the full real typographic shaping of Swash to position
    /// glyphs, combining diacritical marks, ligatures and ZWJ sequences.
    ///
    /// Glyphs are rasterized at the exact physical size `size_pt * scale`
    /// and their origin is snapped to the physical pixel grid, so hinted stems stay
    /// crisp and bitmaps match the logical advances at fractional DPI.
    pub fn queue_text(
        &mut self,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        size_pt: u32,
        color: [f32; 4],
        clip_bounds: [f32; 4],
    ) {
        self.queue_text_weighted(text, start_x, baseline_y, size_pt, 0, color, clip_bounds);
    }
    /// [`Self::queue_text`] with a type style weight (`0` = theme weight).
    #[allow(clippy::too_many_arguments)]
    pub fn queue_text_weighted(
        &mut self,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        size_pt: u32,
        weight: u16,
        color: [f32; 4],
        clip_bounds: [f32; 4],
    ) {
        if text.is_empty() || clip_bounds[2] <= 0.0 || clip_bounds[3] <= 0.0 {
            return;
        }
        let scale = self.raster_scale;
        let px = size_pt as f32 * scale;
        let epoch = self.atlas.cache_epoch();
        if epoch != self.run_cache_epoch {
            self.clear_run_cache();
            self.run_cache_epoch = epoch;
        }
        let key = (size_pt, weight, px.to_bits());
        if let Some(run) = self.run_cache.get(&key).and_then(|runs| runs.get(text)) {
            emit_run(
                &mut self.glyph_instances,
                run,
                start_x,
                baseline_y,
                scale,
                color,
                clip_bounds,
            );
            return;
        }
        let layout =
            iron_engine_core::text::layout::TextLayout::shape_weighted(text, size_pt, weight);
        let overflows = self.atlas.stats().overflow_events;
        let run: Box<[RunGlyph]> = layout
            .glyphs
            .iter()
            .map(|g| RunGlyph {
                x_offset: g.x_offset,
                y_offset: g.y_offset,
                advance: g.advance,
                glyph: self.atlas.get_or_rasterize_shaped_px(g, px),
            })
            .collect();
        emit_run(
            &mut self.glyph_instances,
            &run,
            start_x,
            baseline_y,
            scale,
            color,
            clip_bounds,
        );
        // A run that hit a full atlas is retried next time instead of keeping
        // its dropped glyphs; the atlas epoch covers resets.
        if self.atlas.stats().overflow_events == overflows && self.atlas.cache_epoch() == epoch {
            self.run_cache
                .entry(key)
                .or_default()
                .insert(Box::from(text), run);
            self.run_cache_len += 1;
        }
    }
    fn clear_run_cache(&mut self) {
        self.run_cache.clear();
        self.styled_cache.clear();
        self.run_cache_len = 0;
    }

    /// Queues widget text commands (text, Material Symbols and vector icons).
    ///
    /// If the atlas fills up while queuing, it grows (or, at its
    /// maximum size, evicts the least recently used rasters) and the whole
    /// list is queued again so every instance uses the new UVs; a full reset
    /// is the last resort, once per frame, so no glyph of this frame is lost.
    /// Glyphs already queued earlier in the same frame keep this method from
    /// moving rasters (their UVs would be invalidated); the next scene then
    /// makes room. Glyphs that still do not fit are counted in
    /// `atlas.stats().dropped_glyphs`.
    pub fn queue_commands(&mut self, commands: &[iron_engine_core::core::widget::TextDrawCommand]) {
        let fresh_frame = self.glyph_instances.is_empty();
        let before = self.atlas.stats().overflow_events;
        let epoch = self.atlas.cache_epoch();
        self.atlas.set_moves_allowed(fresh_frame);
        self.queue_commands_once(commands);
        self.atlas.set_moves_allowed(true);
        if !fresh_frame {
            return;
        }
        if self.atlas.cache_epoch() != epoch && self.atlas.stats().overflow_events == before {
            // Rasters moved (grow or repack) but all fit: queue with new UVs.
            self.glyph_instances.clear();
            self.queue_commands_once(commands);
        } else if !self.reset_this_scene && self.atlas.stats().overflow_events != before {
            self.atlas.reset();
            self.reset_this_scene = true;
            self.glyph_instances.clear();
            self.queue_commands_once(commands);
        }
    }
    pub(crate) fn queue_commands_once(
        &mut self,
        commands: &[iron_engine_core::core::widget::TextDrawCommand],
    ) {
        for cmd in commands {
            if let Some(symbol) = cmd.material_symbol {
                self.queue_symbol(
                    symbol,
                    cmd.x,
                    cmd.baseline_y,
                    cmd.size_pt,
                    cmd.color,
                    cmd.clip_bounds,
                );
            } else if let Some(path) = cmd.vector_data() {
                self.queue_icon(
                    path,
                    cmd.x,
                    cmd.baseline_y,
                    cmd.size_pt,
                    cmd.color,
                    cmd.clip_bounds,
                );
            } else if !cmd.effects.is_none() {
                let epoch = self.atlas.cache_epoch();
                if epoch != self.run_cache_epoch {
                    self.clear_run_cache();
                    self.run_cache_epoch = epoch;
                }
                super::text_effects::queue_styled(
                    &mut self.atlas,
                    &mut self.styled_cache,
                    &mut self.glyph_instances,
                    cmd,
                    self.raster_scale,
                );
            } else {
                self.queue_text_weighted(
                    &cmd.text,
                    cmd.x,
                    cmd.baseline_y,
                    cmd.size_pt,
                    cmd.weight,
                    cmd.color,
                    cmd.clip_bounds,
                );
            }
        }
    }

    /// Queues an SVG vector icon to be drawn on screen with clipping.
    pub fn queue_symbol(
        &mut self,
        symbol: (char, md3_icons::MaterialSymbolStyle),
        x: f32,
        y: f32,
        size: u32,
        color: [f32; 4],
        clip_bounds: [f32; 4],
    ) {
        let (codepoint, style) = symbol;
        if clip_bounds[2] <= 0.0 || clip_bounds[3] <= 0.0 {
            return;
        }
        let scale = self.raster_scale;
        if let Some(glyph) =
            self.atlas
                .get_or_rasterize_symbol_px(codepoint, style, size as f32 * scale)
        {
            self.glyph_instances.push(GpuGlyphInstance {
                bounds: [
                    x + (size as f32 - glyph.width / scale) * 0.5,
                    y + (size as f32 - glyph.height / scale) * 0.5,
                    glyph.width / scale,
                    glyph.height / scale,
                ],
                uv_bounds: glyph.uv_bounds,
                color,
                clip_bounds,
            });
        }
    }
    /// Queues an icon rasterized from `path_data` at `size_dp` scaled to pixels; skipped when the clip is empty.
    pub fn queue_icon(
        &mut self,
        path_data: &str,
        x: f32,
        y: f32,
        size_dp: u32,
        color: [f32; 4],
        clip_bounds: [f32; 4],
    ) {
        if clip_bounds[2] <= 0.0 || clip_bounds[3] <= 0.0 {
            return;
        }
        let scale = self.raster_scale;
        if let Some(glyph) = self
            .atlas
            .get_or_rasterize_icon_px(path_data, size_dp as f32 * scale)
        {
            self.glyph_instances.push(GpuGlyphInstance {
                bounds: [x, y, glyph.width / scale, glyph.height / scale],
                uv_bounds: glyph.uv_bounds,
                color,
                clip_bounds,
            });
        }
    }
}

/// Context parameters for the typography render pass.
pub struct RenderTextParams<'a> {
    /// Device used to record the pass.
    pub device: &'a wgpu::Device,
    /// Queue used for uploads.
    pub queue: &'a wgpu::Queue,
    /// Encoder that records the pass.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Target texture view.
    pub view: &'a wgpu::TextureView,
    /// Target width in pixels.
    pub width: u32,
    /// Target height in pixels.
    pub height: u32,
    /// Scale factor applied to glyphs.
    pub scale_factor: f32,
    /// Whether this is the overlay text pass.
    pub is_overlay: bool,
}

impl<'a> std::fmt::Debug for RenderTextParams<'a> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderTextParams")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("scale_factor", &self.scale_factor)
            .field("is_overlay", &self.is_overlay)
            .finish()
    }
}

impl TextRenderer {
    /// Encode immutable atlas rows in the same command stream as their draws.
    /// Repeated scenes encoded before submission cannot overwrite earlier glyphs.
    pub(crate) fn upload_atlas(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> (u64, u64) {
        let (a, b) = self.upload_mask_rows(device, encoder);
        let (c, d) = self.upload_color_rows(device, encoder);
        (a + c, b + d)
    }
    fn upload_color_rows(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> (u64, u64) {
        let size = iron_engine_core::text::atlas::COLOR_PAGE_SIZE;
        let Some(pixels) = self.atlas.color_pixels() else {
            return (0, 0);
        };
        let mut rows = self.atlas.pending_color_rows();
        if self.color_texture.width() != size {
            self.color_texture = Self::color_texture(device, size);
            self.color_allocation = self.memory.allocate(
                u64::from(size) * u64::from(size) * 4,
                super::GpuMemoryKind::GlyphAtlas,
            );
            self.bind_group = None;
            self.page_generation += 1;
            rows = Some((0, size));
        }
        let Some((start, end)) = rows else {
            return (0, 0);
        };
        let pitch = size * 4; // 4096: already COPY_BYTES_PER_ROW_ALIGNMENT aligned.
        let bytes = &pixels[(start * pitch) as usize..(end * pitch) as usize];
        let staging = self.memory.create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Immutable color glyph rows"),
                contents: bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
            },
        );
        let uploaded = bytes.len() as u64;
        staging.track(encoder);
        self.color_allocation.track(encoder);
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(end - start),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: &self.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: start,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: size,
                height: end - start,
                depth_or_array_layers: 1,
            },
        );
        self.atlas.color_uploaded();
        (1, uploaded)
    }
    fn upload_mask_rows(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> (u64, u64) {
        let rows = self.atlas.pending_upload_rows();
        if self.atlas_texture.width() != self.atlas.width
            || self.atlas_texture.height() != self.atlas.height
        {
            // The atlas grew, every raster at its pixel position: a new page,
            // and the old one copied into it on the GPU. The rows the
            // CPU changed since the last upload follow as usual.
            let old = std::mem::replace(
                &mut self.atlas_texture,
                Self::mask_texture(device, self.atlas.width, self.atlas.height),
            );
            let old_allocation = std::mem::replace(
                &mut self.atlas_allocation,
                self.memory.allocate(
                    u64::from(self.atlas.width) * u64::from(self.atlas.height),
                    super::GpuMemoryKind::GlyphAtlas,
                ),
            );
            old_allocation.track(encoder);
            self.atlas_allocation.track(encoder);
            encoder.copy_texture_to_texture(
                old.as_image_copy(),
                self.atlas_texture.as_image_copy(),
                wgpu::Extent3d {
                    width: old.width().min(self.atlas.width),
                    height: old.height().min(self.atlas.height),
                    depth_or_array_layers: 1,
                },
            );
            self.bind_group = None;
            self.page_generation += 1;
        }
        let Some((start, end)) = rows else {
            return (0, 0);
        };
        let pitch = self
            .atlas
            .width
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let width = self.atlas.width as usize;
        let padded;
        // Aligned widths (the 2048 atlas) upload straight from the pixel rows.
        let bytes: &[u8] = if pitch == self.atlas.width {
            &self.atlas.pixels[start as usize * width..end as usize * width]
        } else {
            let mut rows = vec![0; (pitch * (end - start)) as usize];
            for y in start..end {
                let src = y as usize * width;
                let dst = ((y - start) * pitch) as usize;
                rows[dst..dst + width].copy_from_slice(&self.atlas.pixels[src..src + width]);
            }
            padded = rows;
            &padded
        };
        let staging = self.memory.create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Immutable atlas dirty rows"),
                contents: bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
            },
        );
        let uploaded_bytes = bytes.len() as u64;
        staging.track(encoder);
        self.atlas_allocation.track(encoder);
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(end - start),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: &self.atlas_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: start,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: self.atlas.width,
                height: end - start,
                depth_or_array_layers: 1,
            },
        );
        self.atlas.uploaded();
        (1, uploaded_bytes)
    }
    /// Renders the accumulated glyphs into the target texture preserving the earlier primitives.
    ///
    /// Uses independent GPU buffers for the Base and Overlay passes, avoiding data conflicts
    /// in the WGPU submission queue.
    pub(crate) fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }
    pub(crate) fn page_generation(&self) -> u64 {
        self.page_generation
    }
    /// Track the glyph pages against an encoding that samples them.
    pub(crate) fn track_pages(&self, encoder: &mut wgpu::CommandEncoder) {
        self.atlas_allocation.track(encoder);
        self.color_allocation.track(encoder);
    }
    /// Bindings for ordered frames: one `PrimitiveUniforms` slot of `buffer`
    /// at a dynamic offset plus the current glyph pages.
    pub(crate) fn frame_bindings(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let atlas_view = self
            .atlas_texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let color_view = self
            .color_texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Ordered text bindings"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(
                            std::mem::size_of::<PrimitiveUniforms>() as u64
                        ),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
            ],
        })
    }
    /// Returns what the pass encoded; nothing without glyphs.
    pub fn render(&mut self, params: RenderTextParams<'_>) -> super::pipeline::PassWork {
        self.render_prepared(params, None)
    }
    pub(crate) fn render_prepared(
        &mut self,
        params: RenderTextParams<'_>,
        vertices: Option<wgpu::BufferSlice<'_>>,
    ) -> super::pipeline::PassWork {
        let mut work = super::pipeline::PassWork::default();
        if self.glyph_instances.is_empty() {
            return work;
        }
        work.render_passes = 1;

        (work.atlas_uploads, work.atlas_upload_bytes) =
            self.upload_atlas(params.device, params.encoder);

        // 2. Create or update the bind group
        if self.bind_group.is_none() {
            let atlas_view = self
                .atlas_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let color_view = self
                .color_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let bg = params.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Text Bind Group"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&atlas_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.atlas_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&color_view),
                    },
                ],
            });
            self.bind_group = Some(bg);
        }

        // 3. Update uniforms
        let uniforms = PrimitiveUniforms::for_scene(
            params.width,
            params.height,
            params.scale_factor,
            self.scene_matrix,
            &self.scene_clips,
        );
        let upload = if let Some((_, buffer)) = self
            .uniform_uploads
            .iter()
            .find(|(old, _)| *old == uniforms)
        {
            buffer.clone()
        } else {
            let buffer = self.memory.create_buffer_init(
                params.device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("Immutable scene uniforms"),
                    contents: bytemuck::bytes_of(&uniforms),
                    usage: wgpu::BufferUsages::COPY_SRC,
                },
            );
            if self.uniform_uploads.len() == 32 {
                self.uniform_uploads.remove(0);
            }
            self.uniform_uploads.push((uniforms, buffer.clone()));
            work.uniform_upload_bytes = std::mem::size_of::<PrimitiveUniforms>() as u64;
            buffer
        };
        upload.track(params.encoder);
        self.uniform_buffer.track(params.encoder);
        params
            .encoder
            .copy_buffer_to_buffer(&upload, 0, &self.uniform_buffer, 0, upload.size());

        // 4. Select the dedicated buffer (Base vs Overlay)
        let is_overlay = params.is_overlay;
        let (buf, cap) = if is_overlay {
            (
                &mut self.overlay_instance_buffer,
                &mut self.overlay_instance_capacity,
            )
        } else {
            (
                &mut self.base_instance_buffer,
                &mut self.base_instance_capacity,
            )
        };

        let mut shadow = self
            .uploaded
            .as_mut()
            .and_then(|u| u.get_mut(usize::from(is_overlay)));
        if vertices.is_none() && self.glyph_instances.len() > *cap {
            *cap = self.glyph_instances.len().next_power_of_two();
            *buf = self.memory.create_buffer(
                params.device,
                &wgpu::BufferDescriptor {
                    label: if is_overlay {
                        Some("Expanded Overlay Text Glyph Buffer")
                    } else {
                        Some("Expanded Base Text Glyph Buffer")
                    },
                    size: (*cap * std::mem::size_of::<GpuGlyphInstance>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            );
            if let Some(shadow) = shadow.as_deref_mut() {
                // The new buffer holds nothing yet.
                shadow.clear();
            }
        }

        // 5. Write glyph instances into the selected buffer
        if vertices.is_none() {
            // Straight into the persistent buffer, no per-frame upload buffer.
            let glyphs = self.glyph_instances.as_slice();
            let range = match shadow {
                Some(shadow) => {
                    let range = crate::pipeline::changed_range(shadow, glyphs);
                    shadow.clear();
                    shadow.extend_from_slice(glyphs);
                    range
                }
                None => Some(0..glyphs.len()),
            };
            if let Some(range) = range.filter(|r| !r.is_empty()) {
                let size = std::mem::size_of::<GpuGlyphInstance>();
                let changed = glyphs.get(range.clone()).unwrap_or_default();
                params.queue.write_buffer(
                    buf,
                    (range.start * size) as u64,
                    bytemuck::cast_slice(changed),
                );
                work.instance_upload_bytes = std::mem::size_of_val(changed) as u64;
            }
        }
        if vertices.is_none() {
            buf.track(params.encoder);
        }
        self.atlas_allocation.track(params.encoder);
        self.color_allocation.track(params.encoder);
        // 6. Submit the render pass with LoadOp::Load to preserve background surfaces
        let mut rpass = params
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: if is_overlay {
                    Some("Overlay Text Render Pass")
                } else {
                    Some("Base Text Render Pass")
                },
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: params.view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

        if let Some(bg) = &self.bind_group {
            rpass.set_pipeline(&self.pipeline);
            rpass.set_bind_group(0, bg, &[0]);
            rpass.set_vertex_buffer(0, vertices.unwrap_or_else(|| buf.slice(..)));
            let count = self.glyph_instances.len() as u32;
            if self.damage_scissors.is_empty() {
                rpass.draw(0..6, 0..count);
            }
            for &[x, y, w, h] in &self.damage_scissors {
                rpass.set_scissor_rect(x, y, w, h);
                rpass.draw(0..6, 0..count);
            }
            work.batches = self.damage_scissors.len().max(1);
            work.instances = self.glyph_instances.len() * work.batches;
        }
        work
    }
}
