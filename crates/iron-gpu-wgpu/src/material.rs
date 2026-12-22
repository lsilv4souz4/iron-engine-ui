#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Explicit, ordered backdrop composition for native/custom hosts.
//! Render background content into `scene_view()`, call `apply`, then render the
//! material's foreground. Only the application's own scene is sampled.
//! Linear premultiplied intermediates (Rgba16Float in the ordered executor,
//! Rgba8Unorm by default for custom hosts); not an OS acrylic/desktop capture.
use super::memory::TrackedBuffer;
use super::{GpuMemoryKind, GpuMemoryTracker, RenderError};
use iron_engine_core::scene::material::DETAIL_ROWS;
pub use iron_engine_core::scene::material::{MaterialStyle, MaterialUnion};
use std::cell::{Cell, OnceCell, RefCell};

/// Formats accepted for the linear scene/blur/opacity intermediates.
/// `Rgba16Float` (8 bytes/pixel) removes the dark-gradient banding of 8-bit
/// linear storage. `Rgba8UnormSrgb` is the compact one of
/// the ordered executor: 4 bytes per pixel, stored with the sRGB curve (the
/// GPU decodes on read and blend, encodes on write), so the dark tones keep
/// the steps of the screen instead of the few linear 8-bit ones.
/// `Rgba8Unorm` stays for custom hosts.
pub const INTERMEDIATE_FORMATS: [wgpu::TextureFormat; 3] = [
    wgpu::TextureFormat::Rgba16Float,
    wgpu::TextureFormat::Rgba8UnormSrgb,
    wgpu::TextureFormat::Rgba8Unorm,
];

/// Bytes per pixel of an intermediate format, as charged to the budget.
pub(crate) fn bytes_per_pixel(format: wgpu::TextureFormat) -> u64 {
    match format {
        wgpu::TextureFormat::Rgba16Float => 8,
        _ => 4,
    }
}

/// Run `f` inside a validation error scope. wgpu-core validates synchronously,
/// so the scope resolves on the first poll; a still-pending scope (browser
/// WebGPU, where Rgba16Float rendering is core) counts as success.
pub(crate) fn validated<T>(device: &wgpu::Device, f: impl FnOnce() -> T) -> Result<T, RenderError> {
    use std::future::Future;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let value = f();
    let mut future = Box::pin(scope.pop());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(Some(error)) => Err(RenderError::Gpu(error)),
        _ => Ok(value),
    }
}

#[derive(Debug)]
struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    allocation: super::memory::Allocation,
}
impl Target {
    fn new(
        device: &wgpu::Device,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        memory: &GpuMemoryTracker,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Material linear target"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Self {
            texture,
            view,
            size,
            format,
            allocation: memory.allocate(Self::bytes(size, format), GpuMemoryKind::MaterialTexture),
        }
    }
    fn bytes(size: [u32; 2], format: wgpu::TextureFormat) -> u64 {
        size[0] as u64 * size[1] as u64 * bytes_per_pixel(format)
    }
}

/// Bounded per-viewport storage. Callers own invalidation: no timer or submit is
/// performed here. A failed budget/geometry validation leaves the scene intact.
#[derive(Debug)]
pub struct MaterialComposer {
    timings: [super::pipeline::PipelineTiming; 3],
    memory: GpuMemoryTracker,
    work: Cell<MaterialWork>,
    parameters: RefCell<Vec<(Params, TrackedBuffer)>>,
    /// The parameters of this encoding's passes, written into one
    /// slot of a ring at a dynamic offset each. Parameters that change every
    /// frame (a fade, a moving glass panel) built a new uniform buffer and a
    /// new bind group per pass per frame; the ring's few slots keep their
    /// bind groups. `None` outside an encoding of the ordered executor
    /// (a direct `apply`), which keeps the immutable buffers.
    params_ring: RefCell<super::upload::UploadRing>,
    params_slot: RefCell<Option<ParamSlot>>,
    present_bindings: RefCell<Option<MaterialBindings>>,
    /// Bind groups of blur/opacity passes keyed by (source, original, params)
    ///. Cleared whenever a retained target is evicted or replaced.
    pass_bindings: RefCell<Vec<PassBindingKey>>,
    clear_bindings: RefCell<Option<([f32; 4], MaterialBindings)>>,
    /// The transparent clear that isolates an effect group, cached
    /// apart from the frame's clear color so neither is rebuilt per frame.
    transparent_bindings: RefCell<Option<MaterialBindings>>,
    /// Effect group passes, built on the first group.
    groups: OnceCell<super::group_effects::GroupCompositor>,
    clear_layout: wgpu::BindGroupLayout,
    clear_pipeline: wgpu::RenderPipeline,
    opacity_layers: Vec<OpacityLayer>,
    scene: Target,
    blur_pool: Vec<BlurRegion>,
    blur_pool_capacity: usize,
    /// Counts `begin_frame` calls; scratch remembers the last frame using it.
    frame: Cell<u64>,
    /// `frame` at the last `release_unused_scratch`, so a repeat rest does nothing.
    released_at: u64,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    /// The passes that blur the backdrop.
    blur: wgpu::RenderPipeline,
    present: wgpu::RenderPipeline,
    budget: u64,
    /// Scene, blur and opacity storage format (one of INTERMEDIATE_FORMATS).
    format: wgpu::TextureFormat,
}
type PassBindingKey = (
    wgpu::TextureView,
    wgpu::TextureView,
    wgpu::Buffer,
    MaterialBindings,
);
/// Bounded like the parameter cache; a blur chain uses at most 13 passes.
const PASS_BINDING_CAPACITY: usize = 48;
/// Which shader a pass runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PassKind {
    Blur,
    Glass,
    Present,
}

#[derive(Debug, Clone)]
struct MaterialBindings {
    bindings: wgpu::BindGroup,
    buffer: TrackedBuffer,
}

/// The parameter slot of the encoding being recorded.
#[derive(Debug)]
struct ParamSlot {
    buffer: TrackedBuffer,
    queue: wgpu::Queue,
    capacity: u64,
    stride: u64,
    cursor: u64,
}

/// Passes of one encoding that fit in a parameter slot; more fall back to
/// immutable buffers. A blur chain uses at most 13.
const PARAM_SLOT_PASSES: u64 = 64;
#[derive(Debug)]
struct BlurRegion {
    snapshot: Target,
    levels: Vec<Target>,
    /// `MaterialComposer::frame` of the last frame that used it.
    used: u64,
}
impl BlurRegion {
    fn bytes(&self) -> u64 {
        Target::bytes(self.snapshot.size, self.snapshot.format)
            + self
                .levels
                .iter()
                .map(|t| Target::bytes(t.size, t.format))
                .sum::<u64>()
    }
}
#[derive(Debug)]
struct OpacityLayer {
    before: Target,
    after: Target,
    region: [u32; 4],
    /// `MaterialComposer::frame` of the last frame that used it.
    used: u64,
}
/// Per-frame scratch reuse counters plus current retained storage. Call
/// MaterialComposer::begin_frame before encoding a custom-host frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BlurPoolStats {
    /// Scratch requests served from the pool this frame.
    pub hits: u64,
    /// Scratch requests that had to allocate this frame.
    pub misses: u64,
    /// Pool regions evicted this frame.
    pub evictions: u64,
    /// Textures allocated for blur scratch this frame.
    pub texture_allocations: u64,
    /// Regions currently retained in the pool.
    pub entries: usize,
    /// Bytes of blur scratch currently retained.
    pub retained_bytes: u64,
}
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct MaterialWork {
    pub uniform_bytes: u64,
    pub texture_copy_bytes: u64,
    pub texture_allocations: u64,
    pub bind_groups: u64,
    pub blur_pool_hits: u64,
    pub blur_pool_misses: u64,
    pub blur_pool_evictions: u64,
    pub blur_texture_allocations: u64,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    bounds: [f32; 4],
    crop: [f32; 4],
    tint: [f32; 4],
    settings: [f32; 4],
    extra: [f32; 4],
    /// Glass: lens (px), specular, light angle (rad), adaptive.
    glass_a: [f32; 4],
    /// Glass: dim, glow, glow centre (same units as `bounds`).
    glass_b: [f32; 4],
    /// Glass: unused, luminance low, luminance high, scale (same units as
    /// the corner radius).
    glass_c: [f32; 4],
    /// Border: linear RGBA (its width in pixels is `extra.y`).
    border: [f32; 4],
    /// `MaterialStyle::detail_uniforms`: ramp, grain, mirror, joined shapes, optics.
    detail: [[f32; 4]; DETAIL_ROWS],
    inverse_x: [f32; 4],
    inverse_y: [f32; 4],
    local_clip: [f32; 4],
    clip_info: [f32; 4],
    clips: [[[f32; 4]; 3]; 32],
}
impl MaterialComposer {
    /// Creates a composer with a scene target of `size` and a texture budget in bytes.
    pub fn new(
        device: &wgpu::Device,
        output: wgpu::TextureFormat,
        size: [u32; 2],
        budget_bytes: u64,
    ) -> Result<Self, RenderError> {
        Self::new_with_memory(
            device,
            output,
            size,
            budget_bytes,
            GpuMemoryTracker::default(),
        )
    }
    /// Rgba8Unorm intermediates, compatible with custom hosts that render into
    /// `scene_view()` with renderers created for `Rgba8Unorm`.
    pub fn new_with_memory(
        device: &wgpu::Device,
        output: wgpu::TextureFormat,
        size: [u32; 2],
        budget_bytes: u64,
        memory: GpuMemoryTracker,
    ) -> Result<Self, RenderError> {
        Self::new_with_format(
            device,
            output,
            size,
            budget_bytes,
            memory,
            wgpu::TextureFormat::Rgba8Unorm,
        )
    }
    /// Explicit intermediate format, one of [`INTERMEDIATE_FORMATS`]. Content
    /// rendered into `scene_view()` must use renderers created for
    /// [`MaterialComposer::scene_format`]. Budget accounting charges the real
    /// bytes per pixel (8 for `Rgba16Float`). An unsupported format (for example
    /// half-float rendering on some GLES devices) is reported as `Err` instead
    /// of an uncaptured device error, so the caller can retry with `Rgba8Unorm`.
    pub fn new_with_format(
        device: &wgpu::Device,
        output: wgpu::TextureFormat,
        size: [u32; 2],
        budget_bytes: u64,
        memory: GpuMemoryTracker,
        intermediate: wgpu::TextureFormat,
    ) -> Result<Self, RenderError> {
        if !INTERMEDIATE_FORMATS.contains(&intermediate) {
            return Err(RenderError::UnsupportedIntermediateFormat {
                format: intermediate,
            });
        }
        crate::note_lazy_renderer("material_blur");
        validated(device, || {
            Self::create(device, output, size, budget_bytes, memory, intermediate)
        })?
    }

    /// Compiles the shaders of the composer on `device` and drops it: a
    /// composer of one pixel, whose textures are gone with it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn warm(device: &wgpu::Device) {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let memory = GpuMemoryTracker::default();
        let made = validated(device, || {
            Self::create(device, format, [1, 1], u64::MAX, memory, format)
        });
        drop(made);
    }
    fn create(
        device: &wgpu::Device,
        output: wgpu::TextureFormat,
        size: [u32; 2],
        budget_bytes: u64,
        memory: GpuMemoryTracker,
        intermediate: wgpu::TextureFormat,
    ) -> Result<Self, RenderError> {
        if size.contains(&0)
            || size
                .iter()
                .any(|v| *v > device.limits().max_texture_dimension_2d)
            || Target::bytes(size, intermediate) > budget_bytes
        {
            return Err(RenderError::SceneOverBudget { size, budget_bytes });
        }
        let started = crate::HostInstant::now();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Dual Kawase/material shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let material_shader_ms = super::pipeline::elapsed_ms(started);
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Material resources"),
            entries: &[
                texture(0),
                texture(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        // One ring slot holds the parameters of every
                        // pass of an encoding.
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<Params>() as u64
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Material pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |shader: &wgpu::ShaderModule, entry, format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Material pass"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: crate::cache_for_new_pipeline(device).as_ref(),
            })
        };
        let started = crate::HostInstant::now();
        let pipeline = make(&shader, "fs", intermediate);
        let blur = make(&shader, "fs_blur", intermediate);
        let material_ms = super::pipeline::elapsed_ms(started);
        let started = crate::HostInstant::now();
        // The present is a plain per-pixel copy. Running it through the
        // material shader (filtered sample, large uniform, branches) cost
        // ~50 ms a frame on the software adapter (WARP: Remote Desktop, VMs).
        let present_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Material present shader"),
            source: wgpu::ShaderSource::Wgsl(PRESENT_SHADER.into()),
        });
        let present = make(&present_shader, "fs", output);
        let present_ms = super::pipeline::elapsed_ms(started);
        let started = crate::HostInstant::now();
        let clear_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Damage clear shader"),
            source: wgpu::ShaderSource::Wgsl(CLEAR_SHADER.into()),
        });
        let clear_shader_ms = super::pipeline::elapsed_ms(started);
        let clear_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Damage clear layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let clear_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Damage clear pipeline layout"),
                bind_group_layouts: &[Some(&clear_layout)],
                immediate_size: 0,
            });
        let started = crate::HostInstant::now();
        let clear_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Damage clear pipeline"),
            layout: Some(&clear_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &clear_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &clear_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: intermediate,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: crate::cache_for_new_pipeline(device).as_ref(),
        });
        let clear_ms = super::pipeline::elapsed_ms(started);
        let timing = |name, shader_ms, pipeline_ms| super::pipeline::PipelineTiming {
            name,
            shader_ms,
            pipeline_ms,
        };
        let timings = [
            timing("material_blur", material_shader_ms, material_ms),
            timing("composite", 0.0, present_ms),
            timing("damage_clear", clear_shader_ms, clear_ms),
        ];
        Ok(Self {
            timings,
            memory: memory.clone(),
            work: Cell::default(),
            parameters: RefCell::default(),
            params_ring: RefCell::default(),
            params_slot: RefCell::default(),
            present_bindings: RefCell::default(),
            pass_bindings: RefCell::default(),
            clear_bindings: RefCell::default(),
            transparent_bindings: RefCell::default(),
            groups: OnceCell::new(),
            clear_layout,
            clear_pipeline,
            opacity_layers: Vec::new(),
            scene: Target::new(device, size, intermediate, &memory),
            format: intermediate,
            blur_pool: Vec::new(),
            blur_pool_capacity: 4,
            frame: Cell::new(0),
            released_at: 0,
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Material clamp sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            pipeline,
            blur,
            present,
            budget: budget_bytes,
        })
    }
    /// Memory tracker shared by this composer's GPU allocations.
    pub fn memory_tracker(&self) -> GpuMemoryTracker {
        self.memory.clone()
    }
    /// Creation time of the composer's pipelines: `material_blur` (material
    /// and Dual Kawase passes, with the shared shader module), `composite`
    /// (presentation into the surface format) and `damage_clear`.
    pub fn creation_timings(&self) -> &[super::pipeline::PipelineTiming] {
        &self.timings
    }
    /// Format of `scene_view()` and of every blur/opacity intermediate.
    pub fn scene_format(&self) -> wgpu::TextureFormat {
        self.format
    }
    pub(crate) fn budget(&self) -> u64 {
        self.budget
    }
    /// Call when custom GPU code uses a borrowed scene view/texture outside apply/present.
    pub fn track_scene_usage(&self, encoder: &mut wgpu::CommandEncoder) {
        self.scene.allocation.track(encoder);
    }
    /// View of the scene target that content is drawn into.
    pub fn scene_view(&self) -> &wgpu::TextureView {
        &self.scene.view
    }
    /// Borrow for readback/export; scene remains owned by this compositor.
    pub fn scene_texture(&self) -> &wgpu::Texture {
        &self.scene.texture
    }
    /// Total bytes of the scene, opacity and blur scratch targets.
    pub fn allocated_bytes(&self) -> u64 {
        Target::bytes(self.scene.size, self.format)
            + self.opacity_bytes()
            + self.blur_pool.iter().map(BlurRegion::bytes).sum::<u64>()
    }
    /// Exact-size scratch regions retained LRU, bounded by both count and the
    /// compositor texture budget. One entry restores the previous single-region policy.
    pub fn set_blur_pool_capacity(&mut self, capacity: usize) -> Result<(), RenderError> {
        if !(1..=16).contains(&capacity) {
            return Err(RenderError::BlurPoolCapacity { capacity });
        }
        self.blur_pool_capacity = capacity;
        while self.blur_pool.len() > capacity {
            self.evict_blur_region();
        }
        Ok(())
    }
    /// Per-frame pool counters together with the currently retained storage.
    pub fn blur_pool_stats(&self) -> BlurPoolStats {
        let work = self.work.get();
        BlurPoolStats {
            hits: work.blur_pool_hits,
            misses: work.blur_pool_misses,
            evictions: work.blur_pool_evictions,
            texture_allocations: work.blur_texture_allocations,
            entries: self.blur_pool.len(),
            retained_bytes: self.blur_pool_bytes(),
        }
    }
    /// Number of blur regions retained in the pool.
    pub fn blur_pool_entries(&self) -> usize {
        self.blur_pool.len()
    }
    /// Bytes retained by pooled blur regions.
    pub fn blur_pool_bytes(&self) -> u64 {
        self.blur_pool.iter().map(BlurRegion::bytes).sum()
    }
    fn evict_blur_region(&mut self) {
        self.blur_pool.remove(0);
        // Cached bindings hold views; dropping them lets the texture go.
        self.prune_pass_bindings();
        self.record_work(|w| w.blur_pool_evictions += 1);
    }
    /// Reserve retained texture storage; old scratch can always be evicted.
    fn reserve_texture_bytes(&mut self, replaced: u64, requested: u64) -> bool {
        let base = Target::bytes(self.scene.size, self.format) + self.opacity_bytes() - replaced;
        if base + requested > self.budget {
            return false;
        }
        while self.allocated_bytes() - replaced + requested > self.budget {
            self.evict_blur_region();
        }
        true
    }
    fn acquire_blur_region(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        sizes: &[[u32; 2]],
    ) -> Result<usize, RenderError> {
        if let Some(index) = self
            .blur_pool
            .iter()
            .position(|r| r.snapshot.size == size && r.levels.len() == sizes.len())
        {
            let mut region = self.blur_pool.remove(index);
            region.used = self.frame.get();
            self.blur_pool.push(region);
            self.record_work(|w| w.blur_pool_hits += 1);
            return Ok(self.blur_pool.len() - 1);
        }
        self.record_work(|w| w.blur_pool_misses += 1);
        let requested = Target::bytes(size, self.format)
            + sizes
                .iter()
                .map(|s| Target::bytes(*s, self.format))
                .sum::<u64>();
        if !self.reserve_texture_bytes(0, requested) {
            return Err(RenderError::BlurRegionOverBudget {
                requested_bytes: requested,
            });
        }
        while self.blur_pool.len() >= self.blur_pool_capacity {
            self.evict_blur_region();
        }
        self.blur_pool.push(BlurRegion {
            snapshot: Target::new(device, size, self.format, &self.memory),
            levels: sizes
                .iter()
                .map(|s| Target::new(device, *s, self.format, &self.memory))
                .collect(),
            used: self.frame.get(),
        });
        self.record_work(|w| w.blur_texture_allocations += 1 + sizes.len() as u64);
        Ok(self.blur_pool.len() - 1)
    }

    /// Conservative preflight: partial reconstruction is enabled only when every
    /// blur/opacity pass is guaranteed to fit, independently of scratch history.
    pub(crate) fn can_cache_scene(&self, max_opacity_depth: usize, materials: bool) -> bool {
        let scene = Target::bytes(self.scene.size, self.format);
        let mut scratch = 0;
        if materials {
            let mut size = self.scene.size;
            let mut worst = scene * 2;
            for _ in 0..6 {
                size = [size[0].div_ceil(2), size[1].div_ceil(2)];
                worst += Target::bytes(size, self.format);
            }
            scratch = worst;
        }
        scene + scene * 2 * self.opacity_layers.len().max(max_opacity_depth) as u64 + scratch
            <= self.budget
    }
    /// Replace (not alpha-blend) a physical dirty rectangle, including alpha=0.
    pub(crate) fn clear_region(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        region: [u32; 4],
        color: wgpu::Color,
    ) {
        let value = [
            color.r as f32,
            color.g as f32,
            color.b as f32,
            color.a as f32,
        ];
        let mut cached = self.clear_bindings.borrow_mut();
        if cached.as_ref().is_none_or(|(old, _)| *old != value) {
            *cached = Some((value, self.clear_bindings_for(device, value)));
        }
        if let Some((_, bindings)) = cached.as_ref() {
            self.encode_clear(encoder, bindings, region);
        }
    }
    /// Clears a region to transparent (an effect group's layer).
    fn clear_transparent(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        region: [u32; 4],
    ) {
        let mut cached = self.transparent_bindings.borrow_mut();
        let bindings = cached.get_or_insert_with(|| self.clear_bindings_for(device, [0.0; 4]));
        self.encode_clear(encoder, bindings, region);
    }
    fn clear_bindings_for(&self, device: &wgpu::Device, value: [f32; 4]) -> MaterialBindings {
        let buffer = self.memory.create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("Damage clear color"),
                contents: bytemuck::bytes_of(&value),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Damage clear bindings"),
            layout: &self.clear_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        self.record_work(|w| {
            w.uniform_bytes += 16;
            w.bind_groups += 1;
        });
        MaterialBindings { bindings, buffer }
    }
    fn encode_clear(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        bindings: &MaterialBindings,
        region: [u32; 4],
    ) {
        self.track_scene_usage(encoder);
        bindings.buffer.track(encoder);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Damage replacement clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.scene.view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.clear_pipeline);
        pass.set_bind_group(0, &bindings.bindings, &[]);
        pass.set_scissor_rect(region[0], region[1], region[2], region[3]);
        pass.draw(0..3, 0..1);
    }
    /// Drops opacity layers and blur scratch, keeping the scene target.
    pub fn release_scratch(&mut self) {
        self.opacity_layers.clear();
        self.release_blur_scratch();
    }
    fn release_blur_scratch(&mut self) {
        self.clear_pass_bindings();
        self.blur_pool.clear();
    }
    /// Drops the blur regions and opacity layers the last frame did not use
    /// and returns their bytes. Meant for when the app goes idle: a closed
    /// modal's window-sized targets go back instead of waiting for eviction.
    /// A second call without a frame in between does nothing.
    pub fn release_unused_scratch(&mut self) -> u64 {
        let frame = self.frame.get();
        if frame == self.released_at {
            return 0;
        }
        self.released_at = frame;
        let before = self.allocated_bytes();
        let blur = self.blur_pool.len();
        self.blur_pool.retain(|r| r.used == frame);
        // Depths stack: only the unused tail can go.
        let layers = self.opacity_layers.len();
        while self.opacity_layers.last().is_some_and(|l| l.used != frame) {
            self.opacity_layers.pop();
        }
        if blur != self.blur_pool.len() || layers != self.opacity_layers.len() {
            self.prune_pass_bindings();
        }
        before - self.allocated_bytes()
    }
    /// Reset work counters without touching pixels or retained resources.
    pub fn begin_frame(&self) {
        self.work.set(MaterialWork::default());
        self.frame.set(self.frame.get() + 1);
    }
    /// The passes recorded into `encoder` until
    /// [`end_encoding`](Self::end_encoding) take their parameters from one
    /// ring slot, reserved for `encoder` until its work completes.
    pub(crate) fn begin_encoding(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let stride = (std::mem::size_of::<Params>() as u64).div_ceil(alignment) * alignment;
        let capacity = stride * PARAM_SLOT_PASSES;
        let mut ring = self.params_ring.borrow_mut();
        let slot = ring.acquire(device, &self.memory, encoder, capacity);
        slot.buffer.track(encoder);
        self.params_slot.replace(Some(ParamSlot {
            buffer: slot.buffer.clone(),
            queue: queue.clone(),
            capacity,
            stride,
            cursor: 0,
        }));
    }
    /// Ends the encoding started by `begin_encoding`.
    pub(crate) fn end_encoding(&self) {
        self.params_slot.replace(None);
    }
    pub(crate) fn work(&self) -> MaterialWork {
        self.work.get()
    }
    fn record_work(&self, f: impl FnOnce(&mut MaterialWork)) {
        let mut work = self.work.get();
        f(&mut work);
        self.work.set(work);
    }
    /// Drops the cached pass bindings that read a target no longer
    /// kept (its views keep the texture alive), and keeps the rest. Releasing
    /// one unused blur region cleared every binding: a glass panel moving
    /// between two rounded region sizes rebuilt all its bind groups every
    /// other frame.
    fn prune_pass_bindings(&self) {
        let kept = |view: &wgpu::TextureView| {
            *view == self.scene.view
                || self
                    .blur_pool
                    .iter()
                    .any(|r| r.snapshot.view == *view || r.levels.iter().any(|l| l.view == *view))
                || self
                    .opacity_layers
                    .iter()
                    .any(|l| l.before.view == *view || l.after.view == *view)
        };
        self.pass_bindings
            .borrow_mut()
            .retain(|(source, original, _, _)| kept(source) && kept(original));
        if let Some(groups) = self.groups.get() {
            groups.clear_bindings();
        }
    }
    fn clear_pass_bindings(&self) {
        self.pass_bindings.borrow_mut().clear();
        if let Some(groups) = self.groups.get() {
            groups.clear_bindings();
        }
    }
    /// Opens an effect group over the physical `region`: the scene
    /// there is kept as the backdrop and cleared to transparent, so the
    /// subtree draws into an isolated layer in place.
    pub(crate) fn begin_effects(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: usize,
        region: [u32; 4],
    ) -> Result<(), RenderError> {
        self.begin_opacity(device, encoder, depth, region)?;
        self.clear_transparent(device, encoder, region);
        Ok(())
    }
    /// Closes the effect group opened at `depth`: filters, mask,
    /// opacity and blend onto the backdrop (see `group_effects`).
    pub(crate) fn end_effects(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: usize,
        group: &super::ordered::EffectGroup<'_>,
        scale: f32,
    ) {
        use super::group_effects::{EffectParams, GroupCompositor};
        let Some(layer) = self.opacity_layers.get(depth) else {
            return;
        };
        let format = self.format;
        let compositor = self.groups.get_or_init(|| {
            crate::ordered::with_pipeline_stack(move || GroupCompositor::new(device, format))
        });
        self.track_scene_usage(encoder);
        layer.before.allocation.track(encoder);
        layer.after.allocation.track(encoder);
        let region = layer.region;
        let [x, y, w, h] = region;
        let bytes = u64::from(w) * u64::from(h) * bytes_per_pixel(self.format);
        let copy_out = |encoder: &mut wgpu::CommandEncoder| {
            let mut source = self.scene.texture.as_image_copy();
            source.origin = wgpu::Origin3d { x, y, z: 0 };
            encoder.copy_texture_to_texture(
                source,
                layer.after.texture.as_image_copy(),
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            self.record_work(|stats| stats.texture_copy_bytes += bytes);
        };
        let run = |encoder: &mut wgpu::CommandEncoder,
                   params: &EffectParams,
                   shader: Option<&wgpu::RenderPipeline>| {
            let (uniform, bind_groups) = compositor.pass(
                device,
                encoder,
                &self.memory,
                &layer.after.view,
                &layer.before.view,
                &self.scene.view,
                params,
                shader,
            );
            self.record_work(|stats| {
                stats.uniform_bytes += uniform;
                stats.bind_groups += bind_groups;
            });
        };
        copy_out(encoder);
        let px = scale * group.matrix.max_scale();
        for filter in &group.effects.filters {
            if let Some(matrix) = filter.color_matrix() {
                run(encoder, &EffectParams::color(region, &matrix), None);
                copy_out(encoder);
                continue;
            }
            let sigma = filter.blur_sigma() * px;
            if sigma.is_finite() && sigma >= 0.1 {
                for vertical in [false, true] {
                    run(encoder, &EffectParams::blur(region, sigma, vertical), None);
                    copy_out(encoder);
                }
            }
        }
        // Physical pixel -> box-local mask space.
        let to_box = iron_engine_core::scene::Affine2::translation(group.rect.x, group.rect.y)
            .then(group.matrix)
            .then(iron_engine_core::scene::Affine2::scale(scale, scale));
        let size = [group.rect.width, group.rect.height];
        if let (Some(effect), Some(inverse)) = (&group.effects.shader, to_box.inverse()) {
            if let Some(shader) = compositor.shader(device, effect) {
                let params = EffectParams::shader(region, effect, size, inverse, to_box);
                run(encoder, &params, Some(&shader));
                copy_out(encoder);
            }
        }
        let mask = group.effects.mask.as_ref().and_then(|mask| {
            let inverse = to_box.inverse()?;
            Some((mask, size, inverse, 1.0 / px.max(1e-3)))
        });
        run(
            encoder,
            &EffectParams::composite(
                region,
                group.effects.blend,
                group.effects.clamped_opacity(),
                mask,
            )
            .projected(group.effects.pixel_projection(group.matrix, scale)),
            None,
        );
    }
    fn opacity_bytes(&self) -> u64 {
        self.opacity_layers
            .iter()
            .map(|l| Target::bytes(l.before.size, self.format) * 2)
            .sum()
    }
    pub(crate) fn begin_opacity(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: usize,
        region: [u32; 4],
    ) -> Result<(), RenderError> {
        let [x, y, w, h] = region;
        if w == 0
            || h == 0
            || x.saturating_add(w) > self.scene.size[0]
            || y.saturating_add(h) > self.scene.size[1]
            || depth > self.opacity_layers.len()
        {
            return Err(RenderError::InvalidOpacityRegion { region, depth });
        }
        let old = self.opacity_layers.get(depth);
        let old_bytes = old.map_or(0, |l| Target::bytes(l.before.size, self.format) * 2);
        if old.is_none_or(|l| l.before.size[0] < w || l.before.size[1] < h) {
            let mut size = old.map_or([w, h], |l| {
                [w.max(l.before.size[0]), h.max(l.before.size[1])]
            });
            if !self.reserve_texture_bytes(old_bytes, Target::bytes(size, self.format) * 2) {
                size = [w, h];
            }
            if !self.reserve_texture_bytes(old_bytes, Target::bytes(size, self.format) * 2) {
                return Err(RenderError::OpacityLayerOverBudget { size });
            }
            let layer = OpacityLayer {
                before: Target::new(device, size, self.format, &self.memory),
                after: Target::new(device, size, self.format, &self.memory),
                region,
                used: 0,
            };
            if depth == self.opacity_layers.len() {
                self.opacity_layers.push(layer);
            } else {
                self.clear_pass_bindings();
                self.opacity_layers[depth] = layer;
            }
            self.record_work(|stats| stats.texture_allocations += 2);
        }
        self.track_scene_usage(encoder);
        self.opacity_layers[depth].before.allocation.track(encoder);
        self.opacity_layers[depth].region = region;
        self.opacity_layers[depth].used = self.frame.get();
        let mut source = self.scene.texture.as_image_copy();
        source.origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            source,
            self.opacity_layers[depth].before.texture.as_image_copy(),
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.record_work(|stats| {
            stats.texture_copy_bytes += u64::from(w) * u64::from(h) * bytes_per_pixel(self.format)
        });
        Ok(())
    }
    pub(crate) fn end_opacity(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: usize,
        opacity: f32,
    ) {
        self.track_scene_usage(encoder);
        let layer = &self.opacity_layers[depth];
        layer.before.allocation.track(encoder);
        layer.after.allocation.track(encoder);
        let [x, y, w, h] = layer.region;
        let mut source = self.scene.texture.as_image_copy();
        source.origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            source,
            layer.after.texture.as_image_copy(),
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.record_work(|stats| {
            stats.texture_copy_bytes += u64::from(w) * u64::from(h) * bytes_per_pixel(self.format)
        });
        self.pass(
            device,
            encoder,
            [&layer.after.view, &layer.before.view, &self.scene.view],
            Params {
                bounds: [0.0; 4],
                crop: layer.region.map(|v| v as f32),
                tint: [0.0; 4],
                settings: [4.0, opacity, 0.0, 0.0],
                extra: [0.0; 4],
                glass_a: [0.0; 4],
                glass_b: [0.0; 4],
                glass_c: [0.0; 4],
                border: [0.0; 4],
                detail: [[0.0; 4]; DETAIL_ROWS],
                inverse_x: [1.0, 0.0, 0.0, 0.0],
                inverse_y: [0.0, 1.0, 0.0, 0.0],
                local_clip: [0.0; 4],
                clip_info: [0.0; 4],
                clips: [[[0.0; 4]; 3]; 32],
            },
            Some(layer.region),
            PassKind::Glass,
        );
    }
    /// Replace viewport storage on resize; zero-size/suspended windows should
    /// defer allocation. Pipelines and sampler are retained.
    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) -> Result<(), RenderError> {
        if size == self.scene.size {
            return Ok(());
        }
        if size.contains(&0)
            || size
                .iter()
                .any(|v| *v > device.limits().max_texture_dimension_2d)
            || Target::bytes(size, self.format) > self.budget
        {
            return Err(RenderError::ResizeOverBudget {
                size,
                budget_bytes: self.budget,
            });
        }
        self.release_scratch();
        self.present_bindings.replace(None);
        self.clear_pass_bindings();
        self.scene = Target::new(device, size, self.format, &self.memory);
        Ok(())
    }
    fn pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        views: [&wgpu::TextureView; 3],
        params: Params,
        scissor: Option<[u32; 4]>,
        kind: PassKind,
    ) {
        let present = kind == PassKind::Present;
        let [source, original, destination] = views;
        // Immutable bounded parameter cache: safe even before earlier encoders submit.
        let cached = if present {
            self.present_bindings.borrow().clone()
        } else {
            None
        };
        // Inside an encoding, the parameters go into its ring slot.
        if !present {
            let ring = self.params_slot.borrow_mut().as_mut().and_then(|slot| {
                (slot.cursor + slot.stride <= slot.capacity).then(|| {
                    let offset = slot.cursor;
                    slot.cursor += slot.stride;
                    slot.queue
                        .write_buffer(&slot.buffer, offset, bytemuck::bytes_of(&params));
                    (slot.buffer.clone(), offset)
                })
            });
            if let Some((buffer, offset)) = ring {
                self.record_work(|stats| {
                    stats.uniform_bytes += std::mem::size_of::<Params>() as u64
                });
                let cached = self.pass_bindings.borrow().iter().find_map(|(s, o, b, g)| {
                    (s == source && o == original && *b == *buffer).then(|| g.clone())
                });
                let bindings = match cached {
                    Some(bindings) => bindings,
                    None => {
                        let bindings = self.create_bindings(device, source, original, &buffer);
                        self.cache_pass_bindings(source, original, &bindings);
                        bindings
                    }
                };
                bindings.buffer.track(encoder);
                return self.encode_pass(encoder, destination, &bindings, offset, scissor, kind);
            }
        }
        let bindings = if let Some(bindings) = cached {
            bindings
        } else {
            let mut parameters = self.parameters.borrow_mut();
            let buffer =
                if let Some((_, buffer)) = parameters.iter().find(|(old, _)| *old == params) {
                    buffer.clone()
                } else {
                    let buffer = self.memory.create_buffer_init(
                        device,
                        &wgpu::util::BufferInitDescriptor {
                            label: Some("Material pass parameters"),
                            contents: bytemuck::bytes_of(&params),
                            usage: wgpu::BufferUsages::UNIFORM,
                        },
                    );
                    if parameters.len() == 32 {
                        parameters.remove(0);
                    }
                    parameters.push((params, buffer.clone()));
                    self.record_work(|stats| {
                        stats.uniform_bytes += std::mem::size_of::<Params>() as u64
                    });
                    buffer
                };
            drop(parameters);
            if !present {
                let cached = self.pass_bindings.borrow().iter().find_map(|(s, o, b, g)| {
                    (s == source && o == original && *b == *buffer).then(|| g.clone())
                });
                if let Some(bindings) = cached {
                    bindings.buffer.track(encoder);
                    return self.encode_pass(encoder, destination, &bindings, 0, scissor, kind);
                }
            }
            let bindings = self.create_bindings(device, source, original, &buffer);
            if present {
                self.present_bindings.replace(Some(bindings.clone()));
            } else {
                self.cache_pass_bindings(source, original, &bindings);
            }
            bindings
        };
        bindings.buffer.track(encoder);
        self.encode_pass(encoder, destination, &bindings, 0, scissor, kind);
    }
    /// A bind group of a material pass over `buffer`'s first parameters
    /// (offset by the pass's dynamic offset).
    fn create_bindings(
        &self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        original: &wgpu::TextureView,
        buffer: &TrackedBuffer,
    ) -> MaterialBindings {
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Material pass bindings"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(original),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
                    }),
                },
            ],
        });
        self.record_work(|stats| stats.bind_groups += 1);
        MaterialBindings {
            bindings,
            buffer: buffer.clone(),
        }
    }
    fn cache_pass_bindings(
        &self,
        source: &wgpu::TextureView,
        original: &wgpu::TextureView,
        bindings: &MaterialBindings,
    ) {
        let mut cache = self.pass_bindings.borrow_mut();
        if cache.len() == PASS_BINDING_CAPACITY {
            cache.remove(0);
        }
        cache.push((
            source.clone(),
            original.clone(),
            (*bindings.buffer).clone(),
            bindings.clone(),
        ));
    }
    fn encode_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::TextureView,
        bindings: &MaterialBindings,
        offset: u64,
        scissor: Option<[u32; 4]>,
        kind: PassKind,
    ) {
        let present = kind == PassKind::Present;
        // An unscissored present overwrites every output pixel with
        // blending off, so the swapchain's undefined contents are not loaded.
        let load = if present && scissor.is_none() {
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        } else {
            wgpu::LoadOp::Load
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Material ordered pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: destination,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(match kind {
            PassKind::Present => &self.present,
            PassKind::Blur => &self.blur,
            PassKind::Glass => &self.pipeline,
        });
        // Offsets fit u32: a slot holds PARAM_SLOT_PASSES strides.
        pass.set_bind_group(0, &bindings.bindings, &[offset as u32]);
        if let Some([x, y, w, h]) = scissor {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.draw(0..3, 0..1);
    }
    /// Physical scene rectangle plus logical style/scale. Background must already
    /// have been rendered. Foreground is rendered after this method returns.
    /// Budget rejection is explicit; the host can paint the opaque fallback.
    pub fn apply(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        rect: [f32; 4],
        scale: f32,
        style: MaterialStyle,
    ) -> Result<(), RenderError> {
        self.apply_clipped(
            device,
            encoder,
            rect,
            [
                0.0,
                0.0,
                self.scene.size[0] as f32,
                self.scene.size[1] as f32,
            ],
            scale,
            style,
        )
    }
    /// Preserve the original contour when an ancestor clips only part of a panel.
    pub fn apply_clipped(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        rect: [f32; 4],
        clip: [f32; 4],
        scale: f32,
        style: MaterialStyle,
    ) -> Result<(), RenderError> {
        self.apply_transformed(
            device,
            encoder,
            rect,
            clip,
            scale,
            (style, None),
            super::Affine2::IDENTITY,
            &[],
        )
    }
    /// Affine transform is logical; rect/clip are physical. Blur radius stays in
    /// screen dp while the surface contour follows the affine scope.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_transformed(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        rect: [f32; 4],
        clip: [f32; 4],
        scale: f32,
        (style, union): (MaterialStyle, Option<&MaterialUnion>),
        matrix: super::Affine2,
        clips: &[super::TransformClip],
    ) -> Result<(), RenderError> {
        if !style.valid()
            || !scale.is_finite()
            || scale <= 0.0
            || !rect.iter().all(|v| v.is_finite())
            || !clip.iter().all(|v| v.is_finite())
            || rect[2] <= 0.0
            || rect[3] <= 0.0
            || matrix.inverse().is_none()
            || clips.len() > 32
        {
            return Err(RenderError::InvalidMaterial);
        }
        let [width, height] = self.scene.size;
        if clip[2] <= 0.0 || clip[3] <= 0.0 {
            return Ok(());
        }
        let physical = |mut m: super::Affine2| {
            m.0[4] *= scale;
            m.0[5] *= scale;
            m
        };
        let matrix = physical(matrix);
        let to_rect =
            |r: [f32; 4]| iron_engine_core::layout::LayoutRect::new(r[0], r[1], r[2], r[3]);
        let mut region = matrix
            .bounds(style.painted_rect(to_rect(rect), scale))
            .intersect(matrix.bounds(to_rect(clip)));
        for c in clips {
            region = region.intersect(
                physical(c.transform).bounds(to_rect(c.rect.to_array().map(|v| v * scale))),
            );
        }
        let left = region.x.floor().clamp(0.0, width as f32) as u32;
        let top = region.y.floor().clamp(0.0, height as f32) as u32;
        let right = (region.x + region.width).ceil().clamp(0.0, width as f32) as u32;
        let bottom = (region.y + region.height).ceil().clamp(0.0, height as f32) as u32;
        if left >= right || top >= bottom {
            return Ok(());
        }
        let radius = if style.reduced_transparency {
            0.0
        } else {
            (style.radius * scale).min(512.0)
        };
        let count = if radius < 0.5 {
            0
        } else {
            ((radius + 1.0).log2().ceil() as usize).clamp(1, 6)
        };
        // Generous filter support includes up/down footprint and refraction.
        let write = [left, top, right - left, bottom - top];
        let [x, y, across, down] =
            style.backdrop_area(matrix.bounds(to_rect(rect)), write, [width, height], scale);
        let (origin, size) = ([x, y], [across, down]);
        let mut sizes = vec![size];
        let mut previous = size;
        for _ in 0..count {
            previous = [previous[0].div_ceil(2), previous[1].div_ceil(2)];
            sizes.push(previous);
        }
        if count == 0 {
            sizes.clear();
        }
        let index = self.acquire_blur_region(device, size, &sizes)?;
        self.track_scene_usage(encoder);
        let region = &self.blur_pool[index];
        region.snapshot.allocation.track(encoder);
        for level in &region.levels {
            level.allocation.track(encoder);
        }
        let snapshot = &region.snapshot;
        let levels = &region.levels;
        self.record_work(|stats| stats.texture_copy_bytes += Target::bytes(size, self.format));
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.scene.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: origin[0],
                    y: origin[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            snapshot.texture.as_image_copy(),
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        let [a, b, c, d, x, y] = matrix.inverse().ok_or(RenderError::SingularTransform)?.0;
        let physical_clips: Vec<_> = clips
            .iter()
            .map(|c| super::TransformClip {
                rect: to_rect(c.rect.to_array().map(|v| v * scale)),
                transform: physical(c.transform),
            })
            .collect();
        let clip_uniforms = super::pipeline::PrimitiveUniforms::for_scene(
            width,
            height,
            1.0,
            super::Affine2::IDENTITY,
            &physical_clips,
        );
        let mut params = Params {
            inverse_x: [a, c, x, 0.0],
            inverse_y: [b, d, y, 0.0],
            local_clip: clip,
            clip_info: clip_uniforms.clip_info,
            clips: clip_uniforms.clips,
            bounds: rect,
            crop: [
                origin[0] as f32,
                origin[1] as f32,
                size[0] as f32,
                size[1] as f32,
            ],
            tint: style.tint,
            settings: [
                0.0,
                style.corner_radius * scale,
                style.corner_flag(to_rect(rect), scale),
                style.saturation,
            ],
            extra: [
                (style.refraction * scale).min(64.0),
                (style.border_width * scale).min(64.0),
                0.0,
                0.0,
            ],
            border: style.border_color,
            detail: style.detail_uniforms(to_rect(rect), scale, union),
            glass_a: [
                (style.glass.lens * scale).min(256.0),
                style.glass.specular,
                style.glass.light_angle.to_radians(),
                style.glass.adaptive,
            ],
            glass_b: [
                style.glass.dim,
                style.glass.glow,
                rect[0] + style.glass.glow_center[0] * scale,
                rect[1] + style.glass.glow_center[1] * scale,
            ],
            glass_c: [
                0.0,
                style.glass.luminance_range[0],
                style.glass.luminance_range[1],
                scale,
            ],
        };
        for index in 1..levels.len() {
            let source = if index == 1 {
                &snapshot.view
            } else {
                &levels[index - 1].view
            };
            self.pass(
                device,
                encoder,
                [source, &snapshot.view, &levels[index].view],
                params,
                None,
                PassKind::Blur,
            );
        }
        params.settings[0] = 1.0;
        for index in (0..count).rev() {
            self.pass(
                device,
                encoder,
                [&levels[index + 1].view, &snapshot.view, &levels[index].view],
                params,
                None,
                PassKind::Blur,
            );
        }
        params.settings[0] = 2.0;
        if style.reduced_transparency {
            params.tint = [style.fallback[0], style.fallback[1], style.fallback[2], 1.0];
            params.extra[0] = 0.0;
            params.glass_a = [0.0; 4];
            params.glass_b = [0.0; 4];
        }
        let blur = if count == 0 {
            &snapshot.view
        } else {
            &levels[0].view
        };
        self.pass(
            device,
            encoder,
            [blur, &snapshot.view, &self.scene.view],
            params,
            Some(write),
            PassKind::Glass,
        );
        Ok(())
    }
    /// Copy the composed scene to the host's output view. This pass performs the
    /// output format's normal linear/sRGB conversion, no blur or hidden submit.
    pub fn present(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
    ) -> Result<(), RenderError> {
        if output.texture() == &self.scene.texture {
            return Err(RenderError::OutputAliasesSource);
        }
        self.track_scene_usage(encoder);
        self.pass(
            device,
            encoder,
            [&self.scene.view, &self.scene.view, output],
            Params {
                bounds: [0.0; 4],
                crop: [0.0; 4],
                tint: [0.0; 4],
                settings: [3.0, 0.0, 0.0, 0.0],
                extra: [0.0; 4],
                glass_a: [0.0; 4],
                glass_b: [0.0; 4],
                glass_c: [0.0; 4],
                border: [0.0; 4],
                detail: [[0.0; 4]; DETAIL_ROWS],
                inverse_x: [1.0, 0.0, 0.0, 0.0],
                inverse_y: [0.0, 1.0, 0.0, 0.0],
                local_clip: [0.0; 4],
                clip_info: [0.0; 4],
                clips: [[[0.0; 4]; 3]; 32],
            },
            None,
            PassKind::Present,
        );
        Ok(())
    }
}

/// Present: the scene pixel under each output pixel, clamped to the scene
/// edge (as the filtered sample at pixel centres was). Same bindings as the
/// material pass; only the source is read.
///
/// The system blends a see-through window over the desktop in sRGB, so its
/// pixels leave the linear premultiplication of the scene for one in sRGB.
const PRESENT_SHADER: &str = r#"
@group(0) @binding(0) var source:texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) index:u32)->@builtin(position) vec4<f32> {
    let xy=vec2<f32>(f32((index<<1u)&2u),f32(index&2u));
    return vec4<f32>(xy*vec2<f32>(2.0,-2.0)+vec2<f32>(-1.0,1.0),0.0,1.0);
}
@fragment fn fs(@builtin(position) position:vec4<f32>)->@location(0) vec4<f32> {
    let last=vec2<i32>(textureDimensions(source))-vec2<i32>(1);
    let at=clamp(vec2<i32>(position.xy),vec2<i32>(0),last);
    let pixel=textureLoad(source,at,0);
    if pixel.a>=0.999 { return pixel; }
    let color=max(pixel.rgb,vec3<f32>(0.0))/max(pixel.a,1e-6);
    let shown=pixel.a*select(1.055*pow(color,vec3<f32>(1.0/2.4))-0.055,color*12.92,color<=vec3<f32>(0.0031308));
    return vec4<f32>(select(pow((shown+0.055)/1.055,vec3<f32>(2.4)),shown/12.92,shown<=vec3<f32>(0.04045)),pixel.a);
}
"#;

const CLEAR_SHADER: &str = r#"
@group(0) @binding(0) var<uniform> color:vec4<f32>;
@vertex fn vs(@builtin(vertex_index) index:u32)->@builtin(position) vec4<f32> {
    let xy=vec2<f32>(f32((index<<1u)&2u),f32(index&2u));
    return vec4<f32>(xy*vec2<f32>(2.0,-2.0)+vec2<f32>(-1.0,1.0),0.0,1.0);
}
@fragment fn fs()->@location(0) vec4<f32> {return color;}
"#;
const SHADER: &str = r#"
struct SceneClip { inverse_x:vec4<f32>, inverse_y:vec4<f32>, rect:vec4<f32> }
struct Params { bounds:vec4<f32>,crop:vec4<f32>,tint:vec4<f32>,settings:vec4<f32>,extra:vec4<f32>,
glass_a:vec4<f32>,glass_b:vec4<f32>,glass_c:vec4<f32>,border:vec4<f32>,
ramp:vec4<f32>,detail:vec4<f32>,mirror:vec4<f32>,shapes:array<vec4<f32>,8>,radii:array<vec4<f32>,2>,
bend:vec4<f32>,edge_light:vec4<f32>,shadow:vec4<f32>,body:vec4<f32>,
inverse_x:vec4<f32>,inverse_y:vec4<f32>,local_clip:vec4<f32>,clip_info:vec4<f32>,clips:array<SceneClip,32> }
@group(0) @binding(0) var source:texture_2d<f32>;
@group(0) @binding(1) var original:texture_2d<f32>;
@group(0) @binding(2) var linear_sampler:sampler;
@group(0) @binding(3) var<uniform> u:Params;
struct Vertex { @builtin(position) position:vec4<f32>, @location(0) uv:vec2<f32> }
@vertex fn vs(@builtin(vertex_index) index:u32)->Vertex {
    var vertex:Vertex;
    let xy=vec2<f32>(f32((index<<1u)&2u),f32(index&2u));
    vertex.position=vec4<f32>(xy*vec2<f32>(2.0,-2.0)+vec2<f32>(-1.0,1.0),0.0,1.0);vertex.uv=xy;return vertex;
}
fn sample_at(uv:vec2<f32>)->vec4<f32> {return textureSampleLevel(source,linear_sampler,clamp(uv,vec2<f32>(0.0),vec2<f32>(1.0)),0.0);}
// Distance to a rounded box (x) and the way out of it (yz).
fn corner_field(point:vec2<f32>,rect:vec4<f32>,corner:f32)->vec3<f32> {
    let half_size=rect.zw*0.5;
    let r=clamp(corner,0.0,min(half_size.x,half_size.y));
    let from_center=point-rect.xy-half_size;
    let side=select(vec2<f32>(-1.0),vec2<f32>(1.0),from_center>=vec2<f32>(0.0));
    let q=abs(from_center)-half_size+vec2<f32>(r);
    let v=max(q,vec2<f32>(0.0));
    let scale=max(v.x,v.y);
    if (scale<1e-6) {
        let out=select(vec2<f32>(0.0,side.y),vec2<f32>(side.x,0.0),q.x>q.y);
        return vec3<f32>(min(max(q.x,q.y),0.0)-r,out);
    }
    if (u.settings.z<0.01) {let l=length(v);return vec3<f32>(l-r,side*v/l);}
    let n=v/scale;let n2=n*n;
    if (u.settings.z>0.99) {
        let norm=sqrt(sqrt(dot(n2,n2)));let slope=n2*n;let steep=max(length(slope),1e-6);
        return vec3<f32>((scale*norm-r)/max(steep/(norm*norm*norm),1e-6),side*slope/steep);
    }
    // Between a continuous corner and a circle.
    let e=2.0+2.0*u.settings.z;
    let norm=pow(pow(n.x,e)+pow(n.y,e),1.0/e);
    let slope=vec2<f32>(pow(n.x,e-1.0),pow(n.y,e-1.0));let steep=max(length(slope),1e-6);
    return vec3<f32>((scale*norm-r)/max(steep/pow(norm,e-1.0),1e-6),side*slope/steep);
}
// Joined shapes: a smooth minimum makes the neck between close ones, and the
// box around them all keeps the sum from swelling past their own sides.
fn shape_field(point:vec2<f32>)->vec3<f32> {
    let box=corner_field(point,u.bounds,u.settings.y);
    let count=u32(u.detail.z);
    if (count==0u) {return box;}
    var joined=corner_field(point,u.shapes[0],u.radii[0].x);
    for (var i=1u;i<count;i=i+1u) {
        let next=corner_field(point,u.shapes[i],u.radii[i/4u][i%4u]);
        let apart=joined.x-next.x;
        let h=max(u.detail.w-abs(apart),0.0)/u.detail.w;
        let share=0.5+0.5*clamp(apart/u.detail.w,-1.0,1.0);
        joined=vec3<f32>(min(joined.x,next.x)-h*h*u.detail.w*0.25,mix(joined.yz,next.yz,share));
    }
    if (box.x>joined.x) {return box;}
    return joined;
}
// How far in the backdrop is read at a depth under the outline: the profile
// of a round bevel, full at the edge and nothing where the body is flat.
fn lens_at(depth:f32)->f32 {
    let t=clamp(depth/max(u.bend.x,1e-3),0.0,1.0);
    return u.glass_a.x*(1.0-sqrt(max(1.0-(1.0-t)*(1.0-t),0.0)));
}
fn bell(x:f32)->f32 {return exp(-x*x);}
// The sharp backdrop over a wide disc, for light with no detail of its own.
fn wide_light(position:vec2<f32>,reach:f32)->vec3<f32> {
    var sum=vec4<f32>(0.0);
    for (var i=0u;i<12u;i=i+1u) {
        let angle=f32(i)*2.3999632;
        let at=position+vec2<f32>(cos(angle),sin(angle))*sqrt((f32(i)+0.5)/12.0)*reach;
        sum=sum+textureSampleLevel(original,linear_sampler,clamp((at-u.crop.xy)/u.crop.zw,vec2<f32>(0.0),vec2<f32>(1.0)),0.0);
    }
    return sum.rgb/max(sum.a,1e-6);
}
fn vivid(color:vec3<f32>,amount:f32)->vec3<f32> {
    return clamp(mix(vec3<f32>(dot(color,vec3<f32>(0.2126,0.7152,0.0722))),color,amount),vec3<f32>(0.0),vec3<f32>(1.0));
}
// The curved rim: sixteen reads along the bend, each with its share of red,
// green and blue, spread over the width a pixel covers there and over a small
// disc, so the colors part and nothing steps.
fn curved_rim(uv:vec2<f32>,out:vec2<f32>,depth:f32,soft:f32)->vec4<f32> {
    var sum=vec3<f32>(0.0);var share=vec3<f32>(0.0);var alpha=0.0;
    for (var i=0u;i<16u;i=i+1u) {
        let t=(f32(i)+0.5)/16.0;
        let within=(f32((i*5u+2u)%16u)+0.5)/16.0-0.5;
        let weight=max(vec3<f32>(1.0)-abs(vec3<f32>(t)-vec3<f32>(0.0,0.5,1.0))*1.9,vec3<f32>(0.0));
        let along=lens_at(max(depth+within,0.0))*(1.0+u.bend.y*(1.0-2.0*t))+within;
        let angle=f32((i*7u)%16u)*2.3999632;
        let disc=vec2<f32>(cos(angle),sin(angle))*sqrt((f32((i*11u)%16u)+0.5)/16.0)*soft;
        let read=textureSampleLevel(original,linear_sampler,clamp(uv+(disc-out*along)/u.crop.zw,vec2<f32>(0.0),vec2<f32>(1.0)),0.0);
        sum=sum+read.rgb*weight;share=share+weight;alpha=alpha+read.a/16.0;
    }
    return vec4<f32>(sum/share,alpha);
}
// Strength of a progressive material at a point: 1 where it starts, 0 where
// it ends.
fn ramp_at(point:vec2<f32>)->f32 {
    if (u.detail.x<=0.0) {return 1.0;}
    let along=u.ramp.zw-u.ramp.xy;
    return 1.0-smoothstep(0.0,1.0,dot(point-u.ramp.xy,along)/max(dot(along,along),1e-6));
}
// The backdrop under a partial strength: a small disc blur read from the
// sharp copy, which then gives way to the full blur. A plain mix of sharp
// and blurred would show both at once.
fn progressive(uv:vec2<f32>,strength:f32)->vec4<f32> {
    let reach=u.detail.x*min(strength*2.0,1.0)/u.crop.zw;
    var sum=vec4<f32>(0.0);
    for (var i=0u;i<16u;i=i+1u) {
        let angle=f32(i)*2.3999632;
        let at=uv+vec2<f32>(cos(angle),sin(angle))*sqrt((f32(i)+0.5)/16.0)*reach;
        sum=sum+textureSampleLevel(original,linear_sampler,clamp(at,vec2<f32>(0.0),vec2<f32>(1.0)),0.0);
    }
    return mix(sum/16.0,sample_at(uv),clamp(strength*2.0-1.0,0.0,1.0));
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

// The blur, halving (0) and doubling (1). Apart from the glass: it covers the
// most pixels and needs none of its registers.
@fragment fn fs_blur(vertex:Vertex)->@location(0) vec4<f32> {
    let mode=u.settings.x;
    let pixel=1.0/vec2<f32>(textureDimensions(source));
    let uv=vertex.uv;
    if (mode<0.5) {
        return (sample_at(uv)*4.0+sample_at(uv+pixel*vec2<f32>(-1.0,-1.0))+sample_at(uv+pixel*vec2<f32>(1.0,-1.0))+sample_at(uv+pixel*vec2<f32>(-1.0,1.0))+sample_at(uv+pixel*vec2<f32>(1.0,1.0)))/8.0;
    }
    return (sample_at(uv+pixel*vec2<f32>(-2.0,0.0))+sample_at(uv+pixel*vec2<f32>(2.0,0.0))+sample_at(uv+pixel*vec2<f32>(0.0,-2.0))+sample_at(uv+pixel*vec2<f32>(0.0,2.0))+2.0*(sample_at(uv+pixel*vec2<f32>(-1.0,-1.0))+sample_at(uv+pixel*vec2<f32>(1.0,-1.0))+sample_at(uv+pixel*vec2<f32>(-1.0,1.0))+sample_at(uv+pixel*vec2<f32>(1.0,1.0))))/12.0;
}
@fragment fn fs(vertex:Vertex)->@location(0) vec4<f32> {
    let mode=u.settings.x;
    let uv=vertex.uv;
    if (mode>3.5) {let at=vec2<i32>(vertex.position.xy-u.crop.xy);return mix(textureLoad(original,at,0),textureLoad(source,at,0),u.settings.y);}
    if (mode>2.5) {return sample_at(uv);}
    let position=vertex.position.xy;
    let world=vec3<f32>(position,1.0);
    let local=vec2<f32>(dot(u.inverse_x.xyz,world),dot(u.inverse_y.xyz,world));
    if (any(local<u.local_clip.xy) || any(local>=u.local_clip.xy+u.local_clip.zw)) {discard;}
    for (var i=0u;i<u32(u.clip_info.x);i=i+1u) {
        let c=u.clips[i];
        let p=vec2<f32>(dot(c.inverse_x.xyz,world),dot(c.inverse_y.xyz,world));
        if (c.rect.z<=0.0 || c.rect.w<=0.0 || any(p<c.rect.xy) || any(p>=c.rect.xy+c.rect.zw)) {discard;}
    }
    let local_uv=(position-u.crop.xy)/u.crop.zw;
    let field=shape_field(local);
    let distance=field.x;
    let half_box=u.bounds.zw*0.5;
    let edge=edge_width(local-u.bounds.xy-half_box,half_box,distance);
    let coverage=clamp(0.5-distance/edge,0.0,1.0);
    // The way out of the shape, on the screen.
    let turned=field.y*u.inverse_x.xy+field.z*u.inverse_y.xy;
    let normal=turned/max(length(turned),1e-6);
    var before=textureSampleLevel(original,linear_sampler,local_uv,0.0);
    if (coverage<1.0 && u.shadow.x>0.0) {
        // The shadow, in the color of the light that crossed the glass.
        let away=shape_field(local-vec2<f32>(0.0,u.shadow.z)).x;
        let reach=max(u.shadow.y,1e-3);
        let dark=u.shadow.x*(1.0-smoothstep(1.1*reach,1.5*reach,away))/(1.0+exp(away/(reach*0.38)));
        if (dark>0.002) {
            var light=vec3<f32>(0.0);
            if (u.shadow.w>0.0) {
                let through=vivid(wide_light(position-normal*(max(distance,0.0)+u.body.y*0.9),u.body.y),2.0);
                light=through*through*u.shadow.w;
            }
            before=vec4<f32>(mix(before.rgb,light,dark),before.a+dark*(1.0-before.a));
        }
    }
    if (coverage<=0.0) {return before;}
    var offset=normal*u.extra.x*exp(-abs(distance)/max(u.settings.y,1.0))/u.crop.zw;
    // Glass lens: inside a rim band twice the lens depth, the backdrop is read
    // further in, with a circular bevel profile (full bend at the edge).
    let inside=max(-distance,0.0);
    let bend=select(0.0,lens_at(inside),u.glass_a.x>0.0);
    offset=offset-normal*bend/u.crop.zw;
    if (u.bend.w>0.0 && u.bend.w!=1.0) {
        let middle=u.bounds.xy+u.bounds.zw*0.5-local;
        let grow=(1.0-1.0/u.bend.w)/max(dot(u.inverse_x.xy,u.inverse_x.xy),1e-12);
        offset=offset+(middle.x*u.inverse_x.xy+middle.y*u.inverse_y.xy)*grow/u.crop.zw;
    }
    let strength=ramp_at(local);
    var tint=vec4<f32>(u.tint.rgb,u.tint.a*strength);
    offset=offset*strength;
    let grown=2.0/max(length(u.inverse_x.xy),1e-6);
    if (u.mirror.x>1.5) {offset.y=offset.y+grown*(u.mirror.y-local.y)/u.crop.w;}
    else if (u.mirror.x>0.5) {offset.x=offset.x+grown*(u.mirror.y-local.x)/u.crop.z;}
    var blurred:vec4<f32>;
    if (u.detail.x>0.0 && strength<1.0) {blurred=progressive(local_uv+offset,strength);}
    else {
        blurred=sample_at(local_uv+offset);
        let curved=1.0-smoothstep(0.8*u.bend.x,u.bend.x,inside);
        if (bend>0.0 && curved>0.0 && strength>=1.0 && u.bend.y+u.bend.z>0.0) {
            let part=normal*bend*u.bend.y/u.crop.zw;
            blurred.r=sample_at(local_uv+offset-part).r;
            blurred.b=sample_at(local_uv+offset+part).b;
            // Without blur the whole rim is read sharp; with it, only the
            // edge, which gives way to the body.
            let sharp=select(curved,u.bend.z*(1.0-smoothstep(0.1*u.bend.x,0.9*u.bend.x,inside)),u.body.z>0.0);
            if (sharp>0.0) {
                let flat=local_uv+offset+normal*bend/u.crop.zw;
                blurred=mix(blurred,curved_rim(flat,normal,inside,u.body.z),sharp);
            }
        }
    }
    let rgb=blurred.rgb/max(blurred.a,1e-6);
    let gray=dot(rgb,vec3<f32>(0.2126,0.7152,0.0722));
    let vibrant=clamp(mix(vec3<f32>(gray),rgb,mix(1.0,u.settings.w,strength)),vec3<f32>(0.0),vec3<f32>(1.0));
    let alpha=tint.a+blurred.a*(1.0-tint.a);
    var result=vec4<f32>(tint.rgb*tint.a+vibrant*blurred.a*(1.0-tint.a),alpha);
    if (any(u.edge_light>vec4<f32>(0.0)) || u.glass_a.y>0.0 || u.glass_a.w>0.0 || u.glass_b.x>0.0 || u.glass_b.y>0.0 || (u.extra.y>0.0 && u.border.a>0.0)) {
        var color=result.rgb/max(result.a,1e-6);
        // Adaptation: keep the luminance inside the theme range (legible text).
        if (u.glass_a.w>0.0) {
            let y=dot(color,vec3<f32>(0.2126,0.7152,0.0722));
            let wanted=clamp(y,u.glass_c.y,u.glass_c.z);
            var adapted=vec3<f32>(wanted);
            if (y>1e-4) {adapted=clamp(color*(wanted/y),vec3<f32>(0.0),vec3<f32>(1.0));}
            adapted=mix(adapted,vec3<f32>(u.glass_c.y)+clamp(color,vec3<f32>(0.0),vec3<f32>(1.0))*(u.glass_c.z-u.glass_c.y),u.body.x);
            color=mix(color,adapted,u.glass_a.w*strength);
        }
        color=color*(1.0-u.glass_b.x*strength);
        // Own border: a thin line inside the shape, under the edge light and
        // the interaction light so both reach it.
        if (u.extra.y>0.0 && u.border.a>0.0) {
            let line=u.border.a*clamp(0.5+(distance+u.extra.y)/edge,0.0,1.0);
            color=mix(color,u.border.rgb,line);
            result.a=result.a+line*(1.0-result.a);
        }
        // The light in the body and on its edge: one window-wide light.
        let light=vec2<f32>(cos(u.glass_a.z),sin(u.glass_a.z));
        let facing=max(dot(normal,light),0.0);
        let opposite=max(dot(normal,-light),0.0);
        let dp=max(u.glass_c.w,1.0);
        if (u.edge_light.w>0.0) {
            let near=1.0-smoothstep(0.0,max(min(u.body.y*0.95,34.0*dp),1.0),inside);
            color=color*(1.0-0.25*u.edge_light.w*near*near*facing);
            color=mix(color,vec3<f32>(1.0),0.22*u.edge_light.w*near*near*opposite);
        }
        if (u.edge_light.z>0.0) {
            let spill=u.edge_light.z*exp(-inside/max(u.bend.x*0.8,1.0));
            if (spill>0.008) {
                color=mix(color,vivid(wide_light(position+normal*(u.bend.x*0.8+6.0*dp),14.0*dp),1.4),spill);
            }
        }
        if (u.edge_light.y>0.0) {
            let line=bell(max(inside-0.18*dp,0.0)/max(0.4*dp,0.7))*(1.0-0.92*smoothstep(0.1,0.8,opposite));
            if (line>0.01) {
                let body=vivid(wide_light(position-normal*u.body.y,u.body.y*0.8),2.0);
                color=mix(color,body*0.2,u.edge_light.y*line);
            }
        }
        // A fine bright line that fades softly into the body: strong where
        // the light arrives, weaker where it leaves, and a part all around.
        if (u.glass_a.y>0.0) {
            let width=max(0.8*dp,0.9);
            let line=0.55*bell((inside-width*0.55)/(width*0.68))+0.45*exp(-inside/(width*2.6));
            let turn=min(pow(facing,1.6)+0.5*pow(opposite,1.2),1.0);
            let shine=u.glass_a.y*line*mix(turn,1.0,u.edge_light.x);
            color=color+(vec3<f32>(1.0)-color)*clamp(shine,0.0,1.0);
        }
        // Interaction light: soft radial glow around the press point.
        if (u.glass_b.y>0.0) {
            let sigma=max(min(u.bounds.z,u.bounds.w)*0.5,8.0);
            let d=local-u.glass_b.zw;
            let g=u.glass_b.y*0.35*exp(-dot(d,d)/(2.0*sigma*sigma));
            color=color+(vec3<f32>(1.0)-color)*g;
        }
        result=vec4<f32>(color*result.a,result.a);
    }
    if (u.detail.y>0.0) {
        let cell=fract(floor(position)*vec2<f32>(0.1031,0.1030));
        let mixed=cell+vec2<f32>(dot(cell,cell.yx+vec2<f32>(33.33)));
        let noise=fract((mixed.x+mixed.y)*mixed.x)-0.5;
        result=vec4<f32>(clamp(result.rgb+vec3<f32>(noise*u.detail.y*0.12*strength*result.a),vec3<f32>(0.0),vec3<f32>(result.a)),result.a);
    }
    return mix(before,result,coverage);
}
"#;
