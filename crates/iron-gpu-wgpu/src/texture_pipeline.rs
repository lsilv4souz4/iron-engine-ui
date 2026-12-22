#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! # External textures in the ordered renderer
//!
//! One `Rgba8UnormSrgb` texture per live [`TextureHandle`]. The store's bytes
//! (`iron_engine_core::scene::texture`) are premultiplied RGBA8 in linear light and
//! sRGB-encoded; sRGB sampling returns premultiplied linear color,
//! the color contract of the rest of the scene, and the bilinear filter blends
//! values that are already premultiplied (no halos). Blending is
//! `PREMULTIPLIED_ALPHA_BLENDING`.
//!
//! Update: when the generation changes and the size is the same, `write_texture`
//! rewrites the **same** texture (no allocation, no new bind group).
//! Only a new size recreates it. Textures released in the store are dropped on the
//! next frame. The memory enters the tracker as
//! [`GpuMemoryKind::ImageTexture`].
//!
//! Drawing uses the same scene state as the primitives (matrix and stack of
//! transformed clips) and clips by the rounded shape in the fragment,
//! with edge coverage applied once.
use super::memory::{Allocation, GpuMemoryKind, GpuMemoryTracker, TrackedBuffer};
use super::pipeline::{elapsed_ms, PipelineTiming, PrimitiveUniforms};
use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::{TextureFilter, TextureHandle};
use std::borrow::Cow;
use std::collections::HashMap;

/// Per-draw uniforms: the scene state plus the quad, source and shape.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct TextureUniforms {
    scene: PrimitiveUniforms,
    /// Quad to draw (local logical coordinates).
    quad: [f32; 4],
    /// Destination of the whole source rectangle.
    rect: [f32; 4],
    /// Normalized source rectangle `[u, v, w, h]`.
    uv: [f32; 4],
    /// Rounded clip shape.
    shape: [f32; 4],
    radii: [f32; 4],
    /// `[opacity, 0, 0, 0]`.
    params: [f32; 4],
}

pub(crate) const TEXTURE_SHADER_WGSL: &str = r#"
struct SceneClip { inverse_x:vec4<f32>, inverse_y:vec4<f32>, rect:vec4<f32> }
struct Uniforms {
    screen_size: vec2<f32>,
    scale_factor: f32,
    _pad: f32,
    matrix_x: vec4<f32>,
    matrix_y: vec4<f32>,
    clip_info: vec4<f32>,
    clips: array<SceneClip,32>,
    quad: vec4<f32>,
    rect: vec4<f32>,
    uv: vec4<f32>,
    shape: vec4<f32>,
    radii: vec4<f32>,
    params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VertexOutput {
    // Two pixels of fringe for the anti-aliased rounded edge.
    let m = 2.0 / max(u.scale_factor, 1e-3);
    let x0 = u.quad.x - m;
    let y0 = u.quad.y - m;
    let x1 = u.quad.x + u.quad.z + m;
    let y1 = u.quad.y + u.quad.w + m;
    var pos: vec2<f32>;
    switch (i) {
        case 0u: { pos = vec2<f32>(x0, y0); }
        case 1u: { pos = vec2<f32>(x1, y0); }
        case 2u: { pos = vec2<f32>(x0, y1); }
        case 3u: { pos = vec2<f32>(x1, y0); }
        case 4u: { pos = vec2<f32>(x1, y1); }
        default: { pos = vec2<f32>(x0, y1); }
    }
    let v = vec3<f32>(pos, 1.0);
    let world = vec2<f32>(dot(u.matrix_x.xyz, v), dot(u.matrix_y.xyz, v));
    var out: VertexOutput;
    out.clip_position = vec4<f32>(
        (world.x * u.scale_factor / u.screen_size.x) * 2.0 - 1.0,
        1.0 - (world.y * u.scale_factor / u.screen_size.y) * 2.0,
        0.0,
        1.0,
    );
    out.local = pos;
    return out;
}

fn sd_rounded(p: vec2<f32>, b: vec2<f32>, r: vec4<f32>) -> f32 {
    var radius: f32;
    if (p.x > 0.0) {
        if (p.y > 0.0) { radius = r.z; } else { radius = r.y; }
    } else {
        if (p.y > 0.0) { radius = r.w; } else { radius = r.x; }
    }
    radius = clamp(radius, 0.0, max(0.0, min(b.x, b.y)));
    let q = abs(p) - b + vec2<f32>(radius, radius);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - radius;
}

// Width of one pixel across the edge of a box `b` at `p` (from its center),
// with `d` the distance there. Along a straight side it comes from the
// position: at a sharp corner the two sides meet inside one block of four
// pixels, where the derivative of the distance doubles on some drivers and
// the corner loses a quarter of its coverage.
fn edge_width(p: vec2<f32>, b: vec2<f32>, d: f32) -> f32 {
    let smooth_width = fwidth(d);
    let w = fwidth(p);
    let e = abs(p) - b;
    let straight = select(w.y, w.x, e.x > e.y);
    return max(select(smooth_width, straight, d <= max(e.x, e.y) + 1e-3), 1e-4);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let world = vec3<f32>(in.clip_position.xy / u.scale_factor, 1.0);
    for (var i = 0u; i < u32(u.clip_info.x); i = i + 1u) {
        let c = u.clips[i];
        let p = vec2<f32>(dot(c.inverse_x.xyz, world), dot(c.inverse_y.xyz, world));
        if (c.rect.z <= 0.0 || c.rect.w <= 0.0 || any(p < c.rect.xy) || any(p >= c.rect.xy + c.rect.zw)) { discard; }
    }
    let half = u.shape.zw * 0.5;
    let p = in.local - (u.shape.xy + half);
    let d = sd_rounded(p, half, u.radii);
    let fw = edge_width(p, half, d);
    // Hard edges of the quad (rect ∩ clip) and the soft rounded shape.
    let inside = all(in.local >= u.quad.xy) && all(in.local < u.quad.xy + u.quad.zw);
    let coverage = select(0.0, clamp(0.5 - d / fw, 0.0, 1.0), inside);
    let t = (in.local - u.rect.xy) / max(u.rect.zw, vec2<f32>(1e-6, 1e-6));
    let color = textureSampleLevel(image, image_sampler, u.uv.xy + t * u.uv.zw, 0.0);
    if (coverage <= 0.0) { discard; }
    return color * (coverage * u.params.x);
}
"#;

#[derive(Debug)]
struct GpuTexture {
    /// UI-owned texture (uploaded) or the app view (never uploaded).
    image: Image,
    size: [u32; 2],
    generation: u64,
    /// Bind groups for (linear, nearest), created on first use.
    bindings: [Option<wgpu::BindGroup>; 2],
    allocation: Allocation,
}

#[derive(Debug)]
enum Image {
    Owned(wgpu::Texture),
    App(wgpu::TextureView),
}

/// Work of the external textures in one encoding.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextureWork {
    pub draws: usize,
    pub uploads: u64,
    pub upload_bytes: u64,
    pub allocations: u64,
    /// Draws that sampled an app-owned texture.
    pub app_draws: usize,
}

/// Draws [`PaintCommand::ExternalTexture`](crate::PaintCommand::ExternalTexture).
#[derive(Debug)]
pub struct TextureRenderer {
    memory: GpuMemoryTracker,
    pipeline: wgpu::RenderPipeline,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    samplers: [wgpu::Sampler; 2],
    uniforms: Option<(TrackedBuffer, wgpu::BindGroup, u64)>,
    textures: HashMap<TextureHandle, GpuTexture>,
    /// Uniform slots written this encoding.
    slots: u64,
    work: TextureWork,
    timing: PipelineTiming,
}

/// Uniform slots of the first buffer; it doubles when a frame needs more.
const INITIAL_SLOTS: u64 = 16;

impl TextureRenderer {
    /// Creates a texture renderer for `format` that reports its buffers to `memory`.
    pub fn new_with_memory(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        crate::note_lazy_renderer("external_texture");
        Self::create(device, format, memory)
    }

    /// Compiles the shaders of this renderer on `device` and drops it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn warm(device: &wgpu::Device) {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        drop(Self::create(device, format, GpuMemoryTracker::default()));
    }

    fn create(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        let shader_started = crate::HostInstant::now();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("External Texture Shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(TEXTURE_SHADER_WGSL)),
        });
        let shader_ms = elapsed_ms(shader_started);
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("External Texture Uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<TextureUniforms>() as u64
                    ),
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("External Texture Image"),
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
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("External Texture Pipeline Layout"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let pipeline_started = crate::HostInstant::now();
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("External Texture Pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: crate::cache_for_new_pipeline(device).as_ref(),
        });
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("External Texture Sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        Self {
            memory,
            pipeline,
            uniform_layout,
            texture_layout,
            samplers: [
                sampler(wgpu::FilterMode::Linear),
                sampler(wgpu::FilterMode::Nearest),
            ],
            uniforms: None,
            textures: HashMap::new(),
            slots: 0,
            work: TextureWork::default(),
            timing: PipelineTiming {
                name: "external_texture",
                shader_ms,
                pipeline_ms: elapsed_ms(pipeline_started),
            },
        }
    }

    /// Timing of this renderer's pipeline creation.
    pub fn creation_timing(&self) -> PipelineTiming {
        self.timing
    }

    /// Starts an encoding of at most `draws` texture draws: drops GPU copies
    /// of released textures and grows the uniform buffer (power of two, never
    /// mid-frame, so earlier draws never lose their binding).
    pub(crate) fn begin_frame(&mut self, device: &wgpu::Device, draws: u64) {
        self.slots = 0;
        self.work = TextureWork::default();
        self.textures.retain(|handle, _| handle.is_live());
        crate::app_texture::prune_app_textures();
        if draws == 0 || self.uniforms.as_ref().is_some_and(|u| u.2 >= draws) {
            return;
        }
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let size = std::mem::size_of::<TextureUniforms>() as u64;
        let stride = size.div_ceil(alignment) * alignment;
        let capacity = draws.next_power_of_two().max(INITIAL_SLOTS);
        if capacity * stride > device.limits().max_buffer_size {
            self.uniforms = None;
            return;
        }
        let buffer = self.memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("External Texture Uniforms"),
                size: capacity * stride,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("External Texture Uniforms"),
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(size),
                }),
            }],
        });
        self.uniforms = Some((buffer, bind, capacity));
    }

    pub(crate) fn work(&self) -> TextureWork {
        self.work
    }

    /// Retained GPU textures and their bytes.
    pub fn live_textures(&self) -> (usize, u64) {
        (
            self.textures.len(),
            self.textures
                .values()
                .filter(|t| matches!(t.image, Image::Owned(_)))
                .map(|t| u64::from(t.size[0]) * u64::from(t.size[1]) * 4)
                .sum(),
        )
    }

    /// Brings the GPU copy of `handle` up to date. `false` when the texture is
    /// gone or too large for the device.
    pub(crate) fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        handle: TextureHandle,
    ) -> bool {
        if let Some(t) = self.textures.get_mut(&handle) {
            if handle.generation() == Some(t.generation) {
                return true;
            }
        }
        if handle.is_gpu_backed() {
            return self.sync_app(handle);
        }
        let Some(contents) = handle.frame() else {
            self.textures.remove(&handle);
            return false;
        };
        let size = [contents.width, contents.height];
        let max = device.limits().max_texture_dimension_2d;
        if size[0] > max || size[1] > max {
            return false;
        }
        let reuse = self
            .textures
            .get(&handle)
            .is_some_and(|t| t.size == size && matches!(t.image, Image::Owned(_)));
        if !reuse {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("External Texture"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let allocation = self.memory.allocate(
                u64::from(size[0]) * u64::from(size[1]) * 4,
                GpuMemoryKind::ImageTexture,
            );
            self.textures.insert(
                handle,
                GpuTexture {
                    image: Image::Owned(texture),
                    size,
                    generation: 0,
                    bindings: [None, None],
                    allocation,
                },
            );
            self.work.allocations += 1;
        }
        let Some(t) = self.textures.get_mut(&handle) else {
            return false;
        };
        let Image::Owned(texture) = &t.image else {
            return false;
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &contents.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: Some(size[1]),
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        t.generation = contents.generation;
        self.work.uploads += 1;
        self.work.upload_bytes += contents.pixels.len() as u64;
        true
    }

    /// Binds the app's view of `handle`. No upload, no allocation: a new
    /// generation (the app touched or replaced it) only rebinds when the view
    /// itself changed.
    fn sync_app(&mut self, handle: TextureHandle) -> bool {
        let Some(app) = crate::app_texture::app_texture(handle) else {
            self.textures.remove(&handle);
            return false;
        };
        let generation = handle.generation().unwrap_or(0);
        if let Some(t) = self.textures.get_mut(&handle) {
            if let Image::App(view) = &t.image {
                if *view == app.view {
                    t.generation = generation;
                    t.size = app.size;
                    return true;
                }
            }
        }
        self.textures.insert(
            handle,
            GpuTexture {
                image: Image::App(app.view),
                size: app.size,
                generation,
                bindings: [None, None],
                allocation: Allocation::default(),
            },
        );
        true
    }

    /// Encodes one draw of `handle` into `view` (its own render pass).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        scene: PrimitiveUniforms,
        command: &crate::PaintCommand,
        scissor: [u32; 4],
    ) -> bool {
        let crate::PaintCommand::ExternalTexture {
            texture,
            rect,
            uv,
            shape,
            radii,
            opacity,
            filter,
            ..
        } = command
        else {
            return false;
        };
        let quad = command.texture_area();
        let finite = |r: &LayoutRect| r.to_array().iter().all(|v| v.is_finite());
        if quad.is_empty()
            || !finite(rect)
            || !finite(shape)
            || !uv.iter().chain(radii.iter()).all(|v| v.is_finite())
            || !opacity.is_finite()
            || *opacity <= 0.0
        {
            return false;
        }
        if !self.sync(device, queue, *texture) {
            return false;
        }
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let size = std::mem::size_of::<TextureUniforms>() as u64;
        let stride = size.div_ceil(alignment) * alignment;
        // Capacity was reserved for every draw of the encoding in `begin_frame`.
        let Some((buffer, uniform_bind, capacity)) = &self.uniforms else {
            return false;
        };
        if self.slots >= *capacity {
            return false;
        }
        let value = TextureUniforms {
            scene,
            quad: quad.to_array(),
            rect: rect.to_array(),
            uv: *uv,
            shape: shape.to_array(),
            radii: *radii,
            params: [opacity.min(1.0), 0.0, 0.0, 0.0],
        };
        let offset = self.slots * stride;
        queue.write_buffer(buffer, offset, bytemuck::bytes_of(&value));
        buffer.track(encoder);
        self.slots += 1;
        let Some(t) = self.textures.get_mut(texture) else {
            return false;
        };
        let which = usize::from(*filter == TextureFilter::Nearest);
        if matches!(t.image, Image::App(_)) {
            self.work.app_draws += 1;
        }
        if t.bindings[which].is_none() {
            let view = match &t.image {
                Image::Owned(texture) => texture.create_view(&Default::default()),
                Image::App(view) => view.clone(),
            };
            t.bindings[which] = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("External Texture Image"),
                layout: &self.texture_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.samplers[which]),
                    },
                ],
            }));
        }
        let Some(image_bind) = &t.bindings[which] else {
            return false;
        };
        t.allocation.track(encoder);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("External texture"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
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
        let [x, y, w, h] = scissor;
        pass.set_scissor_rect(x, y, w, h);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, uniform_bind, &[offset as u32]);
        pass.set_bind_group(1, image_bind, &[]);
        pass.draw(0..6, 0..1);
        self.work.draws += 1;
        true
    }
}
