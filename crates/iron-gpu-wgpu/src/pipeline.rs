//! # GPU Rendering Pipeline of iron_engine_ui
//!
//! Manages WGSL shaders, the SDF instance pipeline, uniform buffers and draw call emission.

use super::{memory::TrackedBuffer, GpuMemoryTracker};
use bytemuck::{Pod, Zeroable};
use std::borrow::Cow;

use crate::instance::GpuPrimitiveInstance;
pub use crate::report::PipelineTiming;
use crate::shaders::PRIMITIVE_SHADER_WGSL;

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
/// Per-draw uniform block for the primitive shader.
pub struct PrimitiveUniforms {
    /// Target size in pixels.
    pub screen_size: [f32; 2],
    /// Scale factor applied to primitives.
    pub scale_factor: f32,
    /// Padding to keep the layout aligned.
    pub _pad: f32,
    /// Scene affine transform coefficients (a, c, x).
    pub matrix_x: [f32; 4],
    /// Scene affine transform coefficients (b, d, y).
    pub matrix_y: [f32; 4],
    /// Number of active transform clips in the first component.
    pub clip_info: [f32; 4],
    /// Up to 32 transform clips, each as inverse transform rows and a clip rect.
    pub clips: [[[f32; 4]; 3]; 32],
}
impl PrimitiveUniforms {
    pub(crate) fn for_scene(
        width: u32,
        height: u32,
        scale: f32,
        matrix: super::Affine2,
        clips: &[super::TransformClip],
    ) -> Self {
        let [a, b, c, d, x, y] = matrix.0;
        let mut result = Self {
            screen_size: [width as f32, height as f32],
            scale_factor: scale,
            _pad: 0.0,
            matrix_x: [a, c, x, 0.0],
            matrix_y: [b, d, y, 0.0],
            clip_info: [clips.len() as f32, 0.0, 0.0, 0.0],
            clips: [[[0.0; 4]; 3]; 32],
        };
        for (dst, clip) in result.clips.iter_mut().zip(clips) {
            let [a, b, c, d, x, y] = clip
                .transform
                .inverse()
                .unwrap_or(super::Affine2::IDENTITY)
                .0;
            *dst = [[a, c, x, 0.0], [b, d, y, 0.0], clip.rect.to_array()];
        }
        result
    }
}

/// Instances each primitive buffer starts with room for.
const INITIAL_INSTANCES: usize = 256;

/// The capacity an instance buffer shrinks to at rest, when a past peak left
/// it at least four times larger than the last frame needed. Two doublings
/// of slack: a list that hovers around a power of two never makes the buffer
/// shrink and grow in turns.
pub(crate) fn idle_capacity(capacity: usize, drawn: usize, initial: usize) -> Option<usize> {
    let target = drawn.next_power_of_two().max(initial);
    (capacity >= target.saturating_mul(4)).then_some(target)
}

/// Hardware-accelerated 2D SDF primitive renderer via WGPU.
pub struct PrimitiveRenderer {
    memory: GpuMemoryTracker,
    /// The regions of a partial frame; every draw is repeated under
    /// each of them in the same pass (empty: one draw, no scissor).
    damage_scissors: Vec<[u32; 4]>,
    /// The base pass keeps the target (partial repaint of a
    /// persistent frame) instead of clearing it.
    keep_target: bool,
    /// What the base and overlay buffers hold, kept while the
    /// persistent frame is in use so only the changed range is uploaded.
    uploaded: Option<[Vec<GpuPrimitiveInstance>; 2]>,
    scene_matrix: super::Affine2,
    scene_clips: Vec<super::TransformClip>,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: TrackedBuffer,
    uniform_uploads: Vec<(PrimitiveUniforms, TrackedBuffer)>,
    bind_group: wgpu::BindGroup,
    base_instance_buffer: TrackedBuffer,
    base_instance_capacity: usize,
    overlay_instance_buffer: TrackedBuffer,
    overlay_instance_capacity: usize,
    /// Instances the last base and overlay passes drew.
    drawn: [usize; 2],
    timing: PipelineTiming,
}

impl std::fmt::Debug for PrimitiveRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrimitiveRenderer")
            .field("base_instance_capacity", &self.base_instance_capacity)
            .field("overlay_instance_capacity", &self.overlay_instance_capacity)
            .finish()
    }
}

impl PrimitiveRenderer {
    /// Creates a renderer for `format` without GPU memory tracking.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self::new_with_memory(device, format, GpuMemoryTracker::default())
    }
    /// Creates a renderer for `format` that reports its buffers to `memory`.
    pub fn new_with_memory(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        let shader_started = crate::HostInstant::now();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Primitive Shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(PRIMITIVE_SHADER_WGSL)),
        });
        let shader_ms = elapsed_ms(shader_started);

        // 1. Layout and uniform buffer
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Uniform Bind Group Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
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
            }],
        });

        let uniform_buffer = memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Uniform Buffer"),
                size: std::mem::size_of::<PrimitiveUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Uniform Bind Group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // 2. Pipeline layout
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Primitive Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        // 3. Primitive instance attributes
        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuPrimitiveInstance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                // 0: bounds: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                },
                // 1: clip_bounds: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 1,
                },
                // 2: corner_radii: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 32,
                    shader_location: 2,
                },
                // 3: bg_color: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 48,
                    shader_location: 3,
                },
                // 4: state_color: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 64,
                    shader_location: 4,
                },
                // 5: border_color: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 80,
                    shader_location: 5,
                },
                // 6: ripple_data: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 96,
                    shader_location: 6,
                },
                // 7: shadow_data: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 112,
                    shader_location: 7,
                },
                // 8: notch_data: vec4<f32>
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 128,
                    shader_location: 8,
                },
                // 9: shadow_key: vec4<f32> (second shadow layer)
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 144,
                    shader_location: 9,
                },
            ],
        };

        let pipeline_started = crate::HostInstant::now();
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Primitive Render Pipeline"),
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
                    // The shader emits premultiplied color with edge coverage
                    // applied exactly once.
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
            cache: crate::cache_for_new_pipeline(device).as_ref(),
        });
        let timing = PipelineTiming {
            name: "sdf",
            shader_ms,
            pipeline_ms: elapsed_ms(pipeline_started),
        };

        // Initial instance buffer
        let initial_capacity = INITIAL_INSTANCES;
        let base_instance_buffer = memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Base Primitive Instance Buffer"),
                size: (initial_capacity * std::mem::size_of::<GpuPrimitiveInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );

        let overlay_instance_buffer = memory.create_buffer(
            device,
            &wgpu::BufferDescriptor {
                label: Some("Overlay Primitive Instance Buffer"),
                size: (initial_capacity * std::mem::size_of::<GpuPrimitiveInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );

        Self {
            memory: memory.clone(),
            damage_scissors: Vec::new(),
            keep_target: false,
            uploaded: None,
            scene_matrix: super::Affine2::IDENTITY,
            scene_clips: Vec::new(),
            pipeline,
            bind_group_layout,
            uniform_buffer,
            uniform_uploads: Vec::new(),
            bind_group,
            base_instance_buffer,
            base_instance_capacity: initial_capacity,
            overlay_instance_buffer,
            overlay_instance_capacity: initial_capacity,
            drawn: [0; 2],
            timing,
        }
    }
    /// How long creating the shader module and the pipeline took.
    pub fn creation_timing(&self) -> PipelineTiming {
        self.timing
    }
}

pub(crate) fn elapsed_ms(started: crate::HostInstant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// Work of one direct (flat) pass: what
/// [`PrimitiveRenderer::render`] or [`TextRenderer::render`](crate::TextRenderer::render)
/// encoded, for the frame's [`CompositionStats`](crate::CompositionStats).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PassWork {
    /// Render passes opened (0 or 1).
    pub render_passes: usize,
    /// Draw calls.
    pub batches: usize,
    /// Instances drawn.
    pub instances: usize,
    /// Instance bytes written to the persistent vertex buffer.
    pub instance_upload_bytes: u64,
    /// New immutable uniform payloads (a cache miss).
    pub uniform_upload_bytes: u64,
    /// Glyph atlas page uploads and their bytes (text passes).
    pub atlas_uploads: u64,
    /// Bytes uploaded for glyph atlas pages.
    pub atlas_upload_bytes: u64,
}

impl PassWork {
    /// Adds this pass to `stats`; `text` selects the glyph counters.
    pub fn add_to(self, stats: &mut crate::CompositionStats, text: bool) {
        stats.draw_passes += self.render_passes;
        stats.commands_drawn += self.batches;
        if text {
            stats.text_batches += self.batches;
            stats.glyph_instances += self.instances;
            stats.glyph_upload_bytes += self.instance_upload_bytes;
        } else {
            stats.primitive_batches += self.batches;
            stats.primitive_instances += self.instances;
            stats.primitive_upload_bytes += self.instance_upload_bytes;
        }
        stats.instance_upload_buffers += u64::from(self.instance_upload_bytes > 0);
        stats.uniform_upload_bytes += self.uniform_upload_bytes;
        stats.atlas_uploads += self.atlas_uploads;
        stats.atlas_upload_bytes += self.atlas_upload_bytes;
    }
}

/// Context parameters and buffers for submitting a graphics frame.
pub struct RenderFrameParams<'a> {
    /// Device used to record the frame.
    pub device: &'a wgpu::Device,
    /// Queue used for uploads.
    pub queue: &'a wgpu::Queue,
    /// Encoder that records the passes.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Target texture view.
    pub view: &'a wgpu::TextureView,
    /// Target width in pixels.
    pub width: u32,
    /// Target height in pixels.
    pub height: u32,
    /// Scale factor applied to primitives.
    pub scale_factor: f32,
    /// Color used when clearing the target.
    pub clear_color: wgpu::Color,
    /// Whether the target is cleared before drawing.
    pub clear: bool,
    /// Primitive instances to draw.
    pub instances: &'a [GpuPrimitiveInstance],
}

impl<'a> std::fmt::Debug for RenderFrameParams<'a> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderFrameParams")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("scale_factor", &self.scale_factor)
            .field("clear", &self.clear)
            .field("instances_count", &self.instances.len())
            .finish()
    }
}

impl PrimitiveRenderer {
    /// The GPU memory tracker this renderer reports to.
    pub(crate) fn memory(&self) -> &GpuMemoryTracker {
        &self.memory
    }
    pub(crate) fn set_damage_scissors(&mut self, scissors: &[[u32; 4]]) {
        self.damage_scissors.clear();
        self.damage_scissors.extend_from_slice(scissors);
    }
    pub(crate) fn set_keep_target(&mut self, keep: bool) {
        self.keep_target = keep;
    }
    /// Gives back the room a past peak left in the instance buffers: one at
    /// least four times larger than its last pass needed shrinks to fit that
    /// pass. For when the app is at rest. Returns the bytes given back.
    pub fn release_idle_capacity(&mut self, device: &wgpu::Device) -> u64 {
        let size = std::mem::size_of::<GpuPrimitiveInstance>();
        let mut released = 0;
        for index in 0..2 {
            let (buffer, capacity, label) = if index == 0 {
                (
                    &mut self.base_instance_buffer,
                    &mut self.base_instance_capacity,
                    "Base Primitive Instance Buffer",
                )
            } else {
                (
                    &mut self.overlay_instance_buffer,
                    &mut self.overlay_instance_capacity,
                    "Overlay Primitive Instance Buffer",
                )
            };
            let Some(target) = idle_capacity(
                *capacity,
                self.drawn.get(index).copied().unwrap_or(0),
                INITIAL_INSTANCES,
            ) else {
                continue;
            };
            released += ((*capacity - target) * size) as u64;
            *capacity = target;
            *buffer = self.memory.create_buffer(
                device,
                &wgpu::BufferDescriptor {
                    label: Some(label),
                    size: (target * size) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            );
            // The new buffer holds nothing yet.
            if let Some(shadow) = self.uploaded.as_mut().and_then(|u| u.get_mut(index)) {
                shadow.clear();
            }
        }
        released
    }
    /// Remembers the uploaded instances and sends only the range that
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
    pub(crate) fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }
    /// Bind group reading one `PrimitiveUniforms` slot of `buffer` at a
    /// dynamic offset.
    pub(crate) fn uniform_bindings(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Ordered primitive uniforms"),
            layout: &self.bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<PrimitiveUniforms>() as u64),
                }),
            }],
        })
    }
    /// Renders the instances into the given texture view inside a render pass.
    ///
    /// Uses independent GPU buffers for the Base pass (clear = true) and the Overlay pass (clear = false),
    /// ensuring that batched submissions in the same frame do not overwrite earlier instance data.
    ///
    /// Each of the two buffers holds one list per submit: the instances are
    /// written with `queue.write_buffer`, which lands before the commands of
    /// the submit run, so two Overlay passes with different instances in one
    /// encoder both draw the second list. Several draws in one
    /// encoding go through one upload (the ordered executor's frame slot).
    ///
    /// Returns what the pass encoded: callers that do not need it
    /// can ignore the value.
    pub fn render(&mut self, params: RenderFrameParams<'_>) -> PassWork {
        self.render_prepared(params, None)
    }
    pub(crate) fn render_prepared(
        &mut self,
        mut params: RenderFrameParams<'_>,
        vertices: Option<wgpu::BufferSlice<'_>>,
    ) -> PassWork {
        let mut work = self.prepare(&mut params, vertices.is_some());
        work.render_passes = 1;
        let mut rpass = params
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: if params.clear {
                    Some("Base Primitive Render Pass")
                } else {
                    Some("Overlay Primitive Render Pass")
                },
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: params.view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: self.target_operations(params.clear, params.clear_color),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        self.draw(
            &mut rpass,
            params.clear,
            params.instances.len(),
            vertices,
            &mut work,
        );
        work
    }

    /// What a pass does with the target before the first draw.
    pub(crate) fn target_operations(
        &self,
        clear: bool,
        color: wgpu::Color,
    ) -> wgpu::Operations<wgpu::Color> {
        wgpu::Operations {
            load: if clear && !self.keep_target {
                wgpu::LoadOp::Clear(color)
            } else {
                wgpu::LoadOp::Load
            },
            store: wgpu::StoreOp::Store,
        }
    }

    /// Uploads what [`draw`](Self::draw) needs, before the pass opens.
    /// `staged`: the instances already are in a buffer of the caller.
    pub(crate) fn prepare(&mut self, params: &mut RenderFrameParams<'_>, staged: bool) -> PassWork {
        let mut work = PassWork::default();
        // Update uniforms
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

        // Pick the right buffer (Base vs Overlay) to avoid conflicts in the GPU queue
        let is_base = params.clear;
        let (buf, cap) = if is_base {
            (
                &mut self.base_instance_buffer,
                &mut self.base_instance_capacity,
            )
        } else {
            (
                &mut self.overlay_instance_buffer,
                &mut self.overlay_instance_capacity,
            )
        };

        if !staged {
            if let Some(drawn) = self.drawn.get_mut(usize::from(!is_base)) {
                *drawn = params.instances.len();
            }
        }
        let mut shadow = self
            .uploaded
            .as_mut()
            .and_then(|u| u.get_mut(usize::from(!is_base)));
        if !staged && params.instances.len() > *cap {
            *cap = params.instances.len().next_power_of_two();
            *buf = self.memory.create_buffer(
                params.device,
                &wgpu::BufferDescriptor {
                    label: if is_base {
                        Some("Expanded Base Instance Buffer")
                    } else {
                        Some("Expanded Overlay Instance Buffer")
                    },
                    size: (*cap * std::mem::size_of::<GpuPrimitiveInstance>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            );
            if let Some(shadow) = shadow.as_deref_mut() {
                // The new buffer holds nothing yet.
                shadow.clear();
            }
        }

        if !staged && !params.instances.is_empty() {
            // The instances go straight into the persistent GPU buffer
            // (the queue stages them); no per-frame upload buffer is created.
            let range = match shadow {
                Some(shadow) => {
                    let range = changed_range(shadow, params.instances);
                    shadow.clear();
                    shadow.extend_from_slice(params.instances);
                    range
                }
                None => Some(0..params.instances.len()),
            };
            if let Some(range) = range {
                let size = std::mem::size_of::<GpuPrimitiveInstance>();
                let changed = params.instances.get(range.clone()).unwrap_or_default();
                params.queue.write_buffer(
                    buf,
                    (range.start * size) as u64,
                    bytemuck::cast_slice(changed),
                );
                work.instance_upload_bytes = std::mem::size_of_val(changed) as u64;
            }
            self.uniform_buffer.track(params.encoder);
        }

        if !staged && !params.instances.is_empty() {
            buf.track(params.encoder);
        }
        work
    }

    /// Records the draws of a list [`prepare`](Self::prepare) uploaded.
    pub(crate) fn draw(
        &self,
        rpass: &mut wgpu::RenderPass<'_>,
        is_base: bool,
        instances: usize,
        vertices: Option<wgpu::BufferSlice<'_>>,
        work: &mut PassWork,
    ) {
        if instances == 0 {
            return;
        }
        let buffer = if is_base {
            &self.base_instance_buffer
        } else {
            &self.overlay_instance_buffer
        };
        rpass.set_pipeline(&self.pipeline);
        rpass.set_bind_group(0, &self.bind_group, &[0]);
        rpass.set_vertex_buffer(0, vertices.unwrap_or_else(|| buffer.slice(..)));
        let count = instances as u32;
        if self.damage_scissors.is_empty() {
            rpass.draw(0..6, 0..count);
        }
        for &[x, y, w, h] in &self.damage_scissors {
            rpass.set_scissor_rect(x, y, w, h);
            rpass.draw(0..6, 0..count);
        }
        work.batches = self.damage_scissors.len().max(1);
        work.instances = instances * work.batches;
    }
}

/// The smallest range of `new` that differs from what the buffer
/// holds (`old`), or `None` when nothing does. A longer list counts its tail
/// as changed; a shorter one only draws fewer.
pub(crate) fn changed_range<T: Pod>(old: &[T], new: &[T]) -> Option<std::ops::Range<usize>> {
    let same = |(a, b): (&T, &T)| bytemuck::bytes_of(a) == bytemuck::bytes_of(b);
    let common = old.len().min(new.len());
    let first = old
        .iter()
        .zip(new)
        .position(|pair| !same(pair))
        .unwrap_or(common);
    if first == new.len() {
        return None;
    }
    let last = if new.len() > common {
        new.len()
    } else {
        common
            - old
                .iter()
                .take(common)
                .zip(new)
                .rev()
                .position(|pair| !same(pair))
                .unwrap_or(0)
    };
    Some(first..last)
}

#[cfg(test)]
mod upload_tests {
    /// A buffer shrinks only when it is at least four times what the last
    /// frame needed, to that frame rounded up to a power of two, and never
    /// under its starting size.
    #[test]
    fn an_idle_buffer_shrinks_only_past_four_times_its_use() {
        assert_eq!(super::idle_capacity(8192, 10, 256), Some(256));
        assert_eq!(super::idle_capacity(8192, 2000, 256), Some(2048));
        assert_eq!(super::idle_capacity(8192, 2049, 256), None);
        assert_eq!(super::idle_capacity(512, 0, 256), None);
        assert_eq!(super::idle_capacity(256, 0, 256), None);
        assert_eq!(super::idle_capacity(1024, 0, 256), Some(256));
    }

    use super::*;

    fn at(x: f32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bg_color: [x, 0.0, 0.0, 1.0],
            ..bytemuck::Zeroable::zeroed()
        }
    }

    #[test]
    fn only_the_changed_span_is_sent() {
        let old: Vec<_> = (0..10).map(|i| at(i as f32)).collect();
        let mut new = old.clone();
        assert_eq!(changed_range(&old, &new), None);
        new[3] = at(30.0);
        new[6] = at(60.0);
        assert_eq!(changed_range(&old, &new), Some(3..7));
        new.push(at(99.0));
        assert_eq!(changed_range(&old, &new), Some(3..11));
        assert_eq!(changed_range(&old, &old[..8]), None);
        assert_eq!(changed_range(&[], &old), Some(0..10));
    }
}
