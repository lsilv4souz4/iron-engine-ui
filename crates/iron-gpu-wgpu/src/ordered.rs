#![allow(clippy::indexing_slicing)] // Hot per-frame path: indices come from the same loop over buffers built together.
//! Native scene executor. All passes share one encoder and one host submission.
use super::*;
pub use iron_engine_core::scene::{CompositionStats, FlatDamageState, FlatWholeReason};

/// Stack for building the executor's pipelines. The executor is created
/// lazily, deep inside a UI frame, the first time a scene needs it; shader
/// translation in a debug build needs more stack than that frame has left
/// (the gallery aborted with `'main' has overflowed its stack`).
#[cfg(not(target_arch = "wasm32"))]
const PIPELINE_BUILD_STACK: usize = 16 * 1024 * 1024;

/// Runs `build` on a short-lived thread with [`PIPELINE_BUILD_STACK`]
/// (inline on wasm32, or if the thread cannot be spawned). Only called when
/// an executor is (re)built, never per frame.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn with_pipeline_stack<T: Send>(build: impl FnOnce() -> T + Send) -> T {
    {
        let slot = std::sync::Mutex::new(Some(build));
        let take = || slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        // The conductor makes the thread (counted, named); a panic
        // in the build resumes here.
        let ran = iron_engine_core::core::conductor::run_on_stack(
            "iron-pipeline-build",
            PIPELINE_BUILD_STACK,
            || take().map(|f| f()),
        );
        // Not spawned (`Err`) or already taken: the closure is still in the slot.
        if let Ok(Some(value)) = ran {
            return value;
        }
        match take() {
            Some(f) => f(),
            None => unreachable_build(),
        }
    }
}

/// wasm32: no threads, and the WebGPU types are not `Send`; runs inline.
#[cfg(target_arch = "wasm32")]
pub(crate) fn with_pipeline_stack<T>(build: impl FnOnce() -> T) -> T {
    build()
}

/// The slot is emptied only by the thread whose result was returned above.
#[cfg(not(target_arch = "wasm32"))]
#[cold]
fn unreachable_build() -> ! {
    std::process::abort()
}

/// Composer and the renderers built for its intermediate format.
type Composed = (
    MaterialComposer,
    PrimitiveRenderer,
    TextRenderer,
    super::texture_pipeline::TextureRenderer,
);

#[derive(Debug)]
/// Native scene executor that encodes paint commands into one shared encoder.
pub struct OrderedRenderer {
    scene_cache: Option<SceneCache>,
    memory: GpuMemoryTracker,
    cache_enabled: bool,
    /// Decision 6: repaint only the damaged tiles (off by default).
    tiled_damage: bool,
    cache_budget: usize,
    stats: CompositionStats,
    composer: Option<MaterialComposer>,
    primitives: PrimitiveRenderer,
    text: TextRenderer,
    /// External textures, drawn in the scene (intermediate) format.
    textures: super::texture_pipeline::TextureRenderer,
    /// Vector scenes, created on the first `Vector` command (no
    /// pipeline cost for apps without vector charts).
    vectors: Option<super::vector_pipeline::VectorRenderer>,
    size: [u32; 2],
    profiler: Option<GpuProfiler>,
    /// Host output format, kept to rebuild the composer on resize.
    output_format: wgpu::TextureFormat,
    /// Persistent uniform/vertex upload slots.
    uploads: super::upload::UploadRing,
    /// Pipeline creation times not yet taken by the host.
    unreported_timings: Vec<super::pipeline::PipelineTiming>,
    /// Per-op glyph lists and vertex staging kept between frames, so a
    /// steady scene encodes without growing new vectors every frame.
    scratch: FrameScratch,
    /// Precision of the intermediates, and the budget asked for.
    precision: IntermediatePrecision,
    base_budget: u64,
}

/// Reusable per-frame vectors of [`OrderedRenderer`]; only their capacity
/// survives a frame, never their contents.
#[derive(Debug, Default)]
struct FrameScratch {
    glyph_batches: Vec<Vec<super::text_pipeline::GpuGlyphInstance>>,
    primitive_vertices: Vec<GpuPrimitiveInstance>,
    glyph_vertices: Vec<super::text_pipeline::GpuGlyphInstance>,
}

/// Creation times of a composed executor's pipelines.
fn composed_timings(
    composer: Option<&MaterialComposer>,
    primitives: &PrimitiveRenderer,
    text: &TextRenderer,
) -> Vec<super::pipeline::PipelineTiming> {
    let mut timings: Vec<_> = composer
        .map(|c| c.creation_timings().to_vec())
        .unwrap_or_default();
    timings.push(primitives.creation_timing().renamed("ordered_sdf"));
    timings.push(text.creation_timing().renamed("ordered_text"));
    timings
}
/// Per-frame layout of the shared upload, read while encoding draw runs.
struct DrawRun<'r> {
    primitive_ranges: &'r [std::ops::Range<u64>],
    glyph_ranges: &'r [std::ops::Range<u64>],
    /// Dynamic uniform offset of each op.
    uniform_slot: &'r [u64],
    primitive_offset: u64,
    glyph_offset: u64,
    upload: Option<&'r (
        super::memory::TrackedBuffer,
        wgpu::BindGroup,
        wgpu::BindGroup,
    )>,
    /// One rectangle, or the tiles of tiled damage; every run is drawn
    /// under each of them.
    scissors: &'r [[u32; 4]],
    /// Bounds of each op's draws (merged ops included), to skip ops outside
    /// a tile.
    draw_bounds: &'r [iron_engine_core::layout::LayoutRect],
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct SceneKey {
    size: [u32; 2],
    scale: f32,
    clear: wgpu::Color,
    font_revision: u64,
}
/// Digest of the last composed scene: structural
/// hashes and bounds, never a copy of user text, vectors or primitives.
struct SceneCache {
    key: SceneKey,
    hash: u64,
    ops: Vec<super::damage::OpDigest>,
    bounds: Vec<iron_engine_core::layout::LayoutRect>,
    bytes: usize,
}
impl std::fmt::Debug for SceneCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneCache")
            .field("key", &self.key)
            .field("ops", &self.ops.len())
            .field("bytes", &self.bytes)
            .finish()
    }
}
#[derive(Debug)]
/// Inputs for one ordered frame.
pub struct OrderedFrame<'a> {
    /// Device used to encode this frame.
    pub device: &'a wgpu::Device,
    /// Queue used to upload per-frame data.
    pub queue: &'a wgpu::Queue,
    /// Encoder that records all passes of the frame.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Target texture view the frame is drawn into.
    pub output: &'a wgpu::TextureView,
    /// Target size in physical pixels.
    pub size: [u32; 2],
    /// Scale factor applied to paint coordinates.
    pub scale: f32,
    /// Color used to clear the output before drawing.
    pub clear: wgpu::Color,
    /// Paint commands, drawn in order.
    pub commands: &'a [PaintCommand],
}
/// The precision of the ordered executor's intermediates (the scene,
/// blur and opacity targets that materials, blur and group opacity are
/// composed in).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum IntermediatePrecision {
    /// Half-float while the scene fits six times in the material budget (up
    /// to about 2560 x 1600 with the host's 256 MiB), 8-bit sRGB above it
    /// (4K): the same memory as before, with the dark tones of the screen.
    #[default]
    Compact,
    /// Half-float at every size: the budget grows to six half-float scenes
    /// when the viewport needs it (about 400 MB in 4K instead of 256 MiB).
    /// The smoothest blur and dark shadows on large screens.
    High,
}

impl IntermediatePrecision {
    /// The material budget for `size`: `budget`, or with `High` the six
    /// half-float scenes the viewport needs when that is more.
    fn budget(self, size: [u32; 2], budget: u64) -> u64 {
        match self {
            Self::Compact => budget,
            Self::High => budget.max(half_float_scenes(size)),
        }
    }
}

/// Six half-float scenes of `size`: the room `prefers_high_precision` asks.
fn half_float_scenes(size: [u32; 2]) -> u64 {
    (u64::from(size[0]) * u64::from(size[1]) * 8).saturating_mul(6)
}

/// A resize that rebuilds the composer refuses with the resize's own error:
/// the creation check's `SceneOverBudget` becomes `ResizeOverBudget`, so
/// every over-budget resize reports the same variant whatever path it took.
fn resize_error(error: RenderError) -> RenderError {
    match error {
        RenderError::SceneOverBudget { size, budget_bytes } => {
            RenderError::ResizeOverBudget { size, budget_bytes }
        }
        other => other,
    }
}

/// The compact intermediate format.
const COMPACT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

impl OrderedRenderer {
    /// Creates a composed executor for `format` with a scene target of `size` and a material budget in bytes.
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        budget: u64,
    ) -> Result<Self, RenderError> {
        Self::new_with_memory(device, format, size, budget, GpuMemoryTracker::default())
    }
    /// Intermediates are `Rgba16Float` when the device renders/blends it and
    /// the scene leaves room for scratch in `budget` (see
    /// [`OrderedRenderer::intermediate_format`]); otherwise `Rgba8Unorm`.
    pub fn new_with_memory(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        budget: u64,
        memory: GpuMemoryTracker,
    ) -> Result<Self, RenderError> {
        Self::new_with_precision(
            device,
            format,
            size,
            budget,
            memory,
            IntermediatePrecision::default(),
        )
    }
    /// [`new_with_memory`](Self::new_with_memory) with the precision
    /// of the intermediates.
    pub fn new_with_precision(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        budget: u64,
        memory: GpuMemoryTracker,
        precision: IntermediatePrecision,
    ) -> Result<Self, RenderError> {
        let (composer, primitives, text, textures) = Self::build_composed(
            device,
            format,
            size,
            precision.budget(size, budget),
            &memory,
            true,
        )?;
        let mut unreported_timings = composed_timings(Some(&composer), &primitives, &text);
        unreported_timings.push(textures.creation_timing());
        Ok(Self {
            textures,
            vectors: None,
            unreported_timings,
            output_format: format,
            memory,
            scene_cache: None,
            cache_enabled: true,
            tiled_damage: false,
            cache_budget: 8 * 1024 * 1024,
            stats: CompositionStats::default(),
            composer: Some(composer),
            primitives,
            text,
            size,
            profiler: None,
            uploads: Default::default(),
            scratch: FrameScratch::default(),
            precision,
            base_budget: budget,
        })
    }
    /// The precision of the intermediates.
    pub fn intermediate_precision(&self) -> IntermediatePrecision {
        self.precision
    }
    /// High precision only while the half-float scene fits six times in the
    /// budget: the damage-cache preflight (`can_cache_scene`) needs about
    /// 5.33 scenes for a blur chain plus one opacity pair, so half-float never
    /// costs partial repaint or effect scratch that 8-bit would have had.
    /// With the native host's 256 MiB budget this means up to ~2560x1600;
    /// larger viewports keep Rgba8Unorm.
    fn prefers_high_precision(size: [u32; 2], budget: u64) -> bool {
        let scene = u64::from(size[0]) * u64::from(size[1]) * 8;
        scene.saturating_mul(6) <= budget
    }
    /// Composer plus renderers targeting its intermediate format. Half-float
    /// creation runs in a validation scope; any failure retries with Rgba8Unorm.
    fn build_composed(
        device: &wgpu::Device,
        output: wgpu::TextureFormat,
        size: [u32; 2],
        budget: u64,
        memory: &GpuMemoryTracker,
        allow_high_precision: bool,
    ) -> Result<Composed, RenderError> {
        let build = |intermediate| -> Result<_, RenderError> {
            let composer = MaterialComposer::new_with_format(
                device,
                output,
                size,
                budget,
                memory.clone(),
                intermediate,
            )?;
            let (primitives, text) = material::validated(device, || {
                (
                    PrimitiveRenderer::new_with_memory(device, intermediate, memory.clone()),
                    TextRenderer::new_with_memory(device, intermediate, memory.clone()),
                )
            })?;
            let textures = super::texture_pipeline::TextureRenderer::new_with_memory(
                device,
                composer.scene_format(),
                memory.clone(),
            );
            Ok((composer, primitives, text, textures))
        };
        with_pipeline_stack(|| {
            if allow_high_precision && Self::prefers_high_precision(size, budget) {
                if let Ok(built) = build(wgpu::TextureFormat::Rgba16Float) {
                    return Ok(built);
                }
            }
            build(COMPACT_FORMAT)
        })
    }
    /// Scene/effect intermediate format; `None` for the direct executor.
    pub fn intermediate_format(&self) -> Option<wgpu::TextureFormat> {
        self.composer.as_ref().map(MaterialComposer::scene_format)
    }
    /// Direct surface fallback preserves affine geometry and painter order while
    /// replacing materials/group opacity with opaque output. No color targets.
    pub fn new_direct(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self::new_direct_with_memory(device, format, GpuMemoryTracker::default())
    }
    /// Creates a direct executor that draws straight to `format`, sharing `memory`.
    pub fn new_direct_with_memory(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        let (primitives, text, textures) = with_pipeline_stack(|| {
            (
                PrimitiveRenderer::new_with_memory(device, format, memory.clone()),
                TextRenderer::new_with_memory(device, format, memory.clone()),
                super::texture_pipeline::TextureRenderer::new_with_memory(
                    device,
                    format,
                    memory.clone(),
                ),
            )
        });
        let mut unreported_timings = composed_timings(None, &primitives, &text);
        unreported_timings.push(textures.creation_timing());
        Self {
            textures,
            vectors: None,
            unreported_timings,
            memory: memory.clone(),
            scene_cache: None,
            cache_enabled: true,
            tiled_damage: false,
            cache_budget: 8 * 1024 * 1024,
            stats: CompositionStats::default(),
            composer: None,
            output_format: format,
            primitives,
            text,
            size: [0, 0],
            profiler: None,
            uploads: Default::default(),
            scratch: FrameScratch::default(),
            precision: IntermediatePrecision::default(),
            base_budget: 0,
        }
    }
    /// Pipeline creation times since the last call: everything at first,
    /// then again after a rebuild (half-float → 8-bit on resize). Empty, and
    /// without allocating, when nothing was created.
    pub fn take_creation_timings(&mut self) -> Vec<super::pipeline::PipelineTiming> {
        std::mem::take(&mut self.unreported_timings)
    }
    /// Memory tracker shared with this executor's GPU resources.
    pub fn memory_tracker(&self) -> GpuMemoryTracker {
        self.memory.clone()
    }
    /// True when there is no material composer and frames draw straight to the surface.
    pub fn is_direct(&self) -> bool {
        self.composer.is_none()
    }
    /// Invalidate after external assets change or an encoded frame is discarded.
    /// Frames using this renderer must be submitted in encoding order.
    pub fn invalidate_cache(&mut self) {
        self.scene_cache = None;
        self.text.atlas.invalidate_upload();
    }
    /// Enables or disables the damage cache and invalidates the current scene digest.
    pub fn set_damage_cache_enabled(&mut self, enabled: bool) {
        self.cache_enabled = enabled;
        self.invalidate_cache();
    }
    /// Tiled damage (off by default): when several distant items change in a
    /// scene of plain draws (no materials, opacity groups, external textures
    /// or vectors), only the 64 px tiles they touch are repainted, in up to 8
    /// rectangles, instead of one rectangle around all of them. The rest of
    /// the frame comes from the retained scene; pixels are identical to the
    /// single-rectangle repaint. `last_frame_stats().damage_regions` reports
    /// the rectangles used; `damage_rect` stays their bounding rectangle.
    pub fn set_tiled_damage(&mut self, enabled: bool) {
        self.tiled_damage = enabled;
    }
    /// Whether [`Self::set_tiled_damage`] is on.
    pub fn tiled_damage(&self) -> bool {
        self.tiled_damage
    }
    /// Retained command metadata budget (default 8 MiB). Oversized scenes paint
    /// normally, without retaining an unbounded copy of user text/vectors.
    pub fn set_scene_cache_budget_bytes(&mut self, bytes: usize) {
        self.cache_budget = bytes;
        self.invalidate_cache();
    }
    /// Configure scratch retention; never caches backdrop pixels or changes quality.
    pub fn set_blur_pool_capacity(&mut self, capacity: usize) -> Result<(), RenderError> {
        if !(1..=16).contains(&capacity) {
            return Err(RenderError::BlurPoolCapacity { capacity });
        }
        if let Some(composer) = &mut self.composer {
            composer.set_blur_pool_capacity(capacity)?;
        }
        Ok(())
    }
    /// Counters from the most recently encoded frame.
    pub fn last_frame_stats(&self) -> CompositionStats {
        self.stats
    }
    /// CanvasGPU: counters of the GPU-native canvas effects (layers, filters,
    /// blend modes, images, AA clips): renders, cache hits, passes of the last
    /// frame and texture-pool allocations.
    pub fn vector_effect_stats(&self) -> super::vector_pipeline::EffectStats {
        self.vectors
            .as_ref()
            .map(super::vector_pipeline::VectorRenderer::effect_stats)
            .unwrap_or_default()
    }
    /// Format of the output the renderer draws into.
    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }
    /// A hidden window (minimized, occluded, Android in the
    /// background or rotating) keeps the compiled pipelines and gives back the
    /// window-sized targets and effect scratch; the next [`resize`](Self::resize)
    /// to the real size recreates the targets only. `false` when the targets
    /// could not shrink (drop the renderer then).
    pub fn park(&mut self, device: &wgpu::Device) -> bool {
        self.release_material_scratch();
        self.invalidate_cache();
        self.resize(device, [1, 1]).is_ok()
    }
    /// Current viewport size in physical pixels.
    pub fn viewport_size(&self) -> [u32; 2] {
        self.size
    }
    /// Resizes the viewport and its intermediate targets. A zero dimension is
    /// `InvalidViewportSize`; a size past the device limit or the budget is
    /// `ResizeOverBudget` and keeps the current size and targets.
    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) -> Result<(), RenderError> {
        if size.contains(&0) {
            return Err(RenderError::InvalidViewportSize { size });
        }
        if let Some(composer) = &mut self.composer {
            let high = composer.scene_format() == wgpu::TextureFormat::Rgba16Float;
            // With `High` the budget follows the viewport.
            let budget = self.precision.budget(size, self.base_budget);
            if self.precision == IntermediatePrecision::High && high && budget > composer.budget() {
                let (c, p, t, x) = Self::build_composed(
                    device,
                    self.output_format,
                    size,
                    budget,
                    &self.memory,
                    true,
                )
                .map_err(resize_error)?;
                self.unreported_timings
                    .extend(composed_timings(Some(&c), &p, &t));
                self.composer = Some(c);
                self.primitives = p;
                self.text = t;
                self.textures = x;
                self.vectors = None;
                self.uploads = super::upload::UploadRing::default();
            } else if high && !Self::prefers_high_precision(size, composer.budget()) {
                // Too large for half-float under this budget: rebuild 8-bit
                // (never upgrades back, so resize drags cannot oscillate).
                let (c, p, t, x) = Self::build_composed(
                    device,
                    self.output_format,
                    size,
                    composer.budget(),
                    &self.memory,
                    false,
                )
                .map_err(resize_error)?;
                self.unreported_timings
                    .extend(composed_timings(Some(&c), &p, &t));
                self.composer = Some(c);
                self.primitives = p;
                self.text = t;
                // The scene format changed: external textures are uploaded
                // again by the new renderer on their next draw.
                self.textures = x;
                self.vectors = None;
                // Slot bindings belong to the replaced renderers' layouts.
                self.uploads = super::upload::UploadRing::default();
            } else {
                composer.resize(device, size)?;
            }
        }
        if self.size != size {
            self.invalidate_cache();
        }
        self.size = size;
        Ok(())
    }
    /// Drop retained blur/opacity scratch, preserving the composed scene cache.
    /// The return value is retained texture payload released, not VRAM reclaimed:
    /// pending command buffers may still reference every evicted allocation.
    pub fn release_material_scratch(&mut self) -> u64 {
        let before = self.allocated_material_bytes();
        if let Some(composer) = &mut self.composer {
            composer.release_scratch();
        }
        before - self.allocated_material_bytes()
    }
    /// Call when the app goes idle: gives back the blur regions and opacity
    /// layers the last frame did not use (a closed dialog's window-sized
    /// targets) and the free canvas-effect textures. Returns the material
    /// bytes released; a second call without a frame in between does nothing.
    /// Like [`release_material_scratch`](Self::release_material_scratch), the
    /// bytes are payload released, not VRAM reclaimed yet.
    pub fn release_idle_scratch(&mut self) -> u64 {
        if let Some(vectors) = &mut self.vectors {
            vectors.release_free_effect_textures();
        }
        self.composer
            .as_mut()
            .map_or(0, MaterialComposer::release_unused_scratch)
    }
    /// Bytes allocated for material targets, or zero when there is no composer.
    pub fn allocated_material_bytes(&self) -> u64 {
        self.composer
            .as_ref()
            .map_or(0, MaterialComposer::allocated_bytes)
    }
    fn record_material_work(&mut self) {
        self.stats.material_target_bytes = self.allocated_material_bytes();
        if let Some(c) = &self.composer {
            let work = c.work();
            self.stats.material_uniform_upload_bytes = work.uniform_bytes;
            self.stats.material_texture_copy_bytes = work.texture_copy_bytes;
            self.stats.opacity_texture_allocations = work.texture_allocations;
            self.stats.material_bind_groups = work.bind_groups;
            self.stats.blur_pool_hits = work.blur_pool_hits;
            self.stats.blur_pool_misses = work.blur_pool_misses;
            self.stats.blur_pool_evictions = work.blur_pool_evictions;
            self.stats.blur_texture_allocations = work.blur_texture_allocations;
            self.stats.blur_pool_entries = c.blur_pool_entries();
            self.stats.blur_pool_bytes = c.blur_pool_bytes();
        }
    }
    /// Optional timestamp ring. Unsupported device features yield an inactive
    /// profiler; device creation must opt in to TIMESTAMP_QUERY explicitly.
    pub fn enable_gpu_profiling(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slots: usize,
    ) -> Result<(), RenderError> {
        self.profiler = Some(GpuProfiler::new_with_memory(
            device,
            queue,
            slots,
            self.memory.clone(),
        )?);
        Ok(())
    }
    /// Pending callbacks retain their own resources, but completed history is discarded.
    pub fn disable_gpu_profiling(&mut self) {
        self.profiler = None;
    }
    /// Whether the device supports GPU timestamp profiling; None when profiling is not enabled.
    pub fn gpu_profiling_supported(&self) -> Option<bool> {
        self.profiler.as_ref().map(GpuProfiler::is_supported)
    }
    /// Takes the GPU timing samples collected so far.
    pub fn drain_gpu_samples(&self) -> Vec<GpuTimingSample> {
        self.profiler
            .as_ref()
            .map_or_else(Vec::new, GpuProfiler::drain_samples)
    }
    /// Profiler counters, or None when profiling is not enabled.
    pub fn gpu_profile_counters(&self) -> Option<GpuProfileCounters> {
        self.profiler.as_ref().map(GpuProfiler::counters)
    }
    /// Encodes `frame.commands` into the shared encoder; failures are returned as a message.
    pub fn render(&mut self, frame: OrderedFrame<'_>) -> Result<(), RenderError> {
        let OrderedFrame {
            device,
            queue,
            encoder,
            output,
            size,
            scale,
            clear,
            commands,
        } = frame;
        // One scope and one completion callback for every resource this
        // encoding touches.
        let batched = self.memory.begin_batch(encoder);
        let result = self.render_scoped(OrderedFrame {
            device,
            queue,
            encoder: &mut *encoder,
            output,
            size,
            scale,
            clear,
            commands,
        });
        // The parameter slot belongs to this encoder only.
        if let Some(composer) = &self.composer {
            composer.end_encoding();
        }
        if batched {
            self.memory.end_batch(encoder);
        }
        self.stats.gpu_memory = self.memory.snapshot();
        result
    }
    fn render_scoped(&mut self, frame: OrderedFrame<'_>) -> Result<(), RenderError> {
        let Some(profiler) = self.profiler.take() else {
            return self.render_inner(frame);
        };
        if !profiler.is_supported() {
            let result = self.render_inner(frame);
            self.profiler = Some(profiler);
            return result;
        }
        let tag = super::profiler::next_gpu_tag();
        let OrderedFrame {
            device,
            queue,
            encoder,
            output,
            size,
            scale,
            clear,
            commands,
        } = frame;
        let render = |encoder: &mut wgpu::CommandEncoder| {
            self.render_inner(OrderedFrame {
                device,
                queue,
                encoder,
                output,
                size,
                scale,
                clear,
                commands,
            })
        };
        // Only a scope that was really encoded gets the tag: a saturated ring
        // would otherwise leave the frame waiting for a sample forever.
        let (result, measured) = profiler.try_measure(encoder, tag, render);
        if result.is_ok() && measured {
            self.stats.gpu_profile_tag = Some(tag);
        }
        self.profiler = Some(profiler);
        result
    }
    fn render_inner(&mut self, frame: OrderedFrame<'_>) -> Result<(), RenderError> {
        if frame.size.contains(&0) || !frame.scale.is_finite() || frame.scale <= 0.0 {
            return Err(RenderError::InvalidViewportGeometry {
                size: frame.size,
                scale: frame.scale,
            });
        }
        if self.size != frame.size {
            self.resize(frame.device, frame.size)?;
        }
        if ![frame.clear.r, frame.clear.g, frame.clear.b, frame.clear.a]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(RenderError::InvalidClearColor);
        }
        self.stats = CompositionStats {
            glyph_atlas_resets: self.text.atlas.stats().resets,
            glyph_atlas_dropped: self.text.atlas.stats().dropped_glyphs,
            ..CompositionStats::default()
        };
        if let Some(composer) = &self.composer {
            composer.begin_frame();
            composer.begin_encoding(frame.device, frame.queue, frame.encoder);
        }
        let previous = self.scene_cache.take();
        let key = SceneKey {
            size: frame.size,
            scale: frame.scale,
            clear: frame.clear,
            font_revision: iron_engine_core::text::layout::TextLayout::font_revision(),
        };
        // Recognize an unchanged scene by its structural hash.
        let hash = (self.cache_enabled && self.composer.is_some())
            .then(|| super::damage::scene_hash(frame.commands));
        if hash.is_some()
            && previous
                .as_ref()
                .is_some_and(|p| p.key == key && Some(p.hash) == hash)
        {
            self.present_cached(frame.device, frame.encoder, frame.output)?;
            self.stats.scene_reused = true;
            self.stats.scene_cache_bytes = previous.as_ref().map_or(0, |p| p.bytes);
            self.record_material_work();
            self.scene_cache = previous;
            return Ok(());
        }
        let mut commands = Vec::new();
        flatten(frame.commands, Affine2::IDENTITY, &[], &mut commands);
        let viewport = iron_engine_core::layout::LayoutRect::new(
            0.0,
            0.0,
            frame.size[0] as f32,
            frame.size[1] as f32,
        );
        let (digests, bounds) = super::damage::digest(&commands, viewport, frame.scale);
        let mut depth = 0usize;
        let mut max_depth = 0usize;
        let mut materials = false;
        let mut valid_materials = true;
        for op in &commands {
            match op {
                OrderedOp::BeginOpacity(_) | OrderedOp::BeginEffects(_) => {
                    depth += 1;
                    max_depth = max_depth.max(depth);
                }
                OrderedOp::EndOpacity | OrderedOp::EndEffects => depth = depth.saturating_sub(1),
                OrderedOp::Draw(PaintCommand::Material { rect, clip, style }, _, _) => {
                    materials = true;
                    valid_materials &= style.valid()
                        && rect
                            .to_array()
                            .iter()
                            .chain(clip.to_array().iter())
                            .all(|v| v.is_finite());
                }
                _ => {}
            }
        }
        let metadata = super::damage::metadata_bytes(frame.commands, self.cache_budget);
        // Prepare the entire scene before damage selection: atlas pressure must not
        // change which glyphs survive depending on the dirty rectangle.
        // A scene that fills the atlas is queued again after the atlas grew,
        // repacked or (last resort) reset: every batch of the retry
        // references the final atlas layout only.
        let mut glyph_batches = std::mem::take(&mut self.scratch.glyph_batches);
        glyph_batches.resize_with(commands.len(), Vec::new);
        for attempt in 0..3 {
            // `prepare_scene` makes room in an atlas that overflowed in the
            // previous attempt.
            self.text.begin_scene_at_scale(frame.scale);
            let overflows = self.text.atlas.stats().overflow_events;
            let epoch = self.text.atlas.cache_epoch();
            for (op, batch) in commands.iter().zip(glyph_batches.iter_mut()) {
                self.text.begin_frame();
                if let OrderedOp::Draw(
                    PaintCommand::Paint { text, .. } | PaintCommand::ScopedPaint { text, .. },
                    matrix,
                    _,
                ) = op
                {
                    self.text
                        .set_transform_raster_scale(frame.scale * matrix.max_scale());
                    self.text.queue_commands_once(text);
                }
                // Swap instead of take: the op keeps this frame's glyphs and
                // the queue gets back last frame's (cleared) capacity.
                std::mem::swap(batch, &mut self.text.glyph_instances);
            }
            let stable = self.text.atlas.stats().overflow_events == overflows
                && self.text.atlas.cache_epoch() == epoch;
            if attempt == 2 || stable {
                break;
            }
        }
        // The last swap left an earlier list in the queue; leave it empty as
        // `take` did.
        self.text.begin_frame();
        let atlas = self.text.atlas.stats();
        self.stats.glyph_atlas_resets = atlas.resets;
        self.stats.glyph_atlas_dropped = atlas.dropped_glyphs;
        self.stats.glyph_atlas_grows = atlas.grows;
        self.stats.glyph_atlas_compactions = atlas.compactions;
        self.stats.glyph_atlas_evicted = atlas.evicted_glyphs;
        let atlas_safe = !self.text.atlas.needs_scene_reset();
        let cacheable = atlas_safe
            && self.cache_enabled
            && valid_materials
            && metadata.is_some()
            && self
                .composer
                .as_ref()
                .is_some_and(|c| c.can_cache_scene(max_depth, materials));
        let mut region = viewport;
        let mut tiles: Option<Vec<iron_engine_core::layout::LayoutRect>> = None;
        if cacheable {
            // The previous frame's digest was computed when it was planned;
            // it is neither re-flattened nor re-bounded here.
            if let Some(old) = previous.as_ref().filter(|p| p.key == key) {
                region = super::damage::plan(
                    &old.ops,
                    &digests,
                    &old.bounds,
                    &bounds,
                    viewport,
                    frame.scale,
                );
                if self.tiled_damage {
                    tiles = super::damage::plan_tiles(
                        &old.ops,
                        &digests,
                        &old.bounds,
                        &bounds,
                        viewport,
                        region,
                    );
                }
            }
        }
        if let Some(tiles) = &tiles {
            // Draws are filtered by the bounding rectangle of the tiles; each
            // tile rectangle is then cleared and drawn under its own scissor.
            region = tiles
                .iter()
                .fold(iron_engine_core::layout::LayoutRect::default(), |a, b| {
                    super::damage::union(a, *b)
                });
        }
        let retained = SceneCache {
            key,
            hash: hash.unwrap_or_default(),
            ops: digests,
            bounds: Vec::new(),
            bytes: 0,
        };
        if region.is_empty() {
            self.scratch.glyph_batches = glyph_batches;
            self.present_cached(frame.device, frame.encoder, frame.output)?;
            self.stats.scene_reused = true;
            self.commit_scene(previous, retained, bounds, cacheable && hash.is_some());
            return Ok(());
        }
        let scissor = [
            region.x as u32,
            region.y as u32,
            region.width as u32,
            region.height as u32,
        ];
        let scissors: Vec<[u32; 4]> = match &tiles {
            Some(tiles) => tiles
                .iter()
                .map(|r| [r.x as u32, r.y as u32, r.width as u32, r.height as u32])
                .collect(),
            None => vec![scissor],
        };
        self.stats.damage_rect = Some(scissor);
        self.stats.damage_regions = scissors.len() as u32;
        self.stats.repainted_pixels = scissors.iter().map(|s| s[2] as u64 * s[3] as u64).sum();
        self.stats.partial_repaint = region != viewport;
        self.primitives.set_damage_scissors(&[scissor]);
        self.text.set_damage_scissors(&[scissor]);
        // One immutable vertex allocation per kind and encoding. All batches
        // bind slices; order stays intact across material and opacity barriers.
        let mut primitive_vertices = std::mem::take(&mut self.scratch.primitive_vertices);
        let mut glyph_vertices = std::mem::take(&mut self.scratch.glyph_vertices);
        primitive_vertices.clear();
        glyph_vertices.clear();
        let mut primitive_ranges = Vec::new();
        // Tiled damage: tight bounds of what each op really draws this frame.
        let mut tight = vec![
            iron_engine_core::layout::LayoutRect::default();
            if scissors.len() > 1 {
                commands.len()
            } else {
                0
            }
        ];
        let mut glyph_ranges = Vec::new();
        for (index, op) in commands.iter().enumerate() {
            let start = primitive_vertices.len();
            let glyph_start = glyph_vertices.len();
            if let OrderedOp::Draw(
                PaintCommand::Paint { primitives, .. }
                | PaintCommand::ScopedPaint { primitives, .. },
                matrix,
                clips,
            ) = op
            {
                // Bounds were computed once by the digest.
                let known = match retained.ops.get(index) {
                    Some(super::damage::OpDigest::Draw { primitives, .. }) => Some(primitives),
                    _ => None,
                };
                primitive_vertices.extend(
                    primitives
                        .iter()
                        .enumerate()
                        .filter(|(i, p)| {
                            let bound = known.and_then(|k| k.get(*i)).map_or_else(
                                || {
                                    super::damage::primitive_bounds(
                                        p,
                                        *matrix,
                                        clips,
                                        viewport,
                                        frame.scale,
                                    )
                                },
                                |k| k.1,
                            );
                            let keep = !bound.intersect(region).is_empty();
                            if keep {
                                if let Some(t) = tight.get_mut(index) {
                                    *t = super::damage::union(*t, bound);
                                }
                            }
                            keep
                        })
                        .map(|(_, p)| *p),
                );
                glyph_batches[index].retain(|g| {
                    let bound =
                        super::damage::glyph_bounds(g, *matrix, clips, viewport, frame.scale);
                    let keep = !bound.intersect(region).is_empty();
                    if keep {
                        if let Some(t) = tight.get_mut(index) {
                            *t = super::damage::union(*t, bound);
                        }
                    }
                    keep
                });
                if !bounds[index].intersect(region).is_empty() {
                    glyph_vertices.extend_from_slice(&glyph_batches[index]);
                }
            } else if let OrderedOp::Draw(PaintCommand::Material { rect, clip, style }, ..) = op {
                // A material's opaque surface, drawn if the material
                // cannot be applied, rides in this frame's upload like any
                // draw. Each fallback wrote the persistent instance buffer
                // instead, and every queue write lands before the submit:
                // all the fallbacks of a frame drew the last one.
                if !bounds[index].intersect(region).is_empty() {
                    primitive_vertices.push(style.fallback_instance(*rect, *clip));
                }
            }
            primitive_ranges.push(
                (start * std::mem::size_of::<GpuPrimitiveInstance>()) as u64
                    ..(primitive_vertices.len() * std::mem::size_of::<GpuPrimitiveInstance>())
                        as u64,
            );
            glyph_ranges.push(
                (glyph_start * std::mem::size_of::<super::text_pipeline::GpuGlyphInstance>()) as u64
                    ..(glyph_vertices.len()
                        * std::mem::size_of::<super::text_pipeline::GpuGlyphInstance>())
                        as u64,
            );
        }
        let mut merged = vec![false; commands.len()];
        // Bounds of what each op draws, including the ops merged into it.
        let mut draw_bounds = tight;
        for index in 0..commands.len() {
            if merged[index] || !glyph_batches[index].is_empty() {
                continue;
            }
            let OrderedOp::Draw(
                PaintCommand::Paint { .. } | PaintCommand::ScopedPaint { .. },
                matrix,
                clips,
            ) = &commands[index]
            else {
                continue;
            };
            for next in index + 1..commands.len() {
                let OrderedOp::Draw(
                    PaintCommand::Paint { .. } | PaintCommand::ScopedPaint { .. },
                    next_matrix,
                    next_clips,
                ) = &commands[next]
                else {
                    break;
                };
                if matrix != next_matrix || clips != next_clips || !glyph_batches[next].is_empty() {
                    break;
                }
                primitive_ranges[index].end = primitive_ranges[next].end;
                if let Some(&b) = draw_bounds.get(next) {
                    if let Some(a) = draw_bounds.get_mut(index) {
                        *a = super::damage::union(*a, b);
                    }
                }
                merged[next] = true;
            }
        }
        let primitive_bytes = std::mem::size_of_val(primitive_vertices.as_slice()) as u64;
        let glyph_bytes = std::mem::size_of_val(glyph_vertices.as_slice()) as u64;
        // One uniform slot per drawn Paint/ScopedPaint op, shared by its
        // primitive and glyph draws, deduplicated against the previous op.
        let alignment =
            u64::from(frame.device.limits().min_uniform_buffer_offset_alignment).max(16);
        let uniform_size = std::mem::size_of::<PrimitiveUniforms>() as u64;
        let uniform_stride = uniform_size.div_ceil(alignment) * alignment;
        let mut uniforms: Vec<PrimitiveUniforms> = Vec::new();
        let mut uniform_slot = vec![0u64; commands.len()];
        for (index, op) in commands.iter().enumerate() {
            if merged[index] {
                continue;
            }
            if let OrderedOp::Draw(
                PaintCommand::Paint { .. } | PaintCommand::ScopedPaint { .. },
                matrix,
                clips,
            ) = op
            {
                let value = PrimitiveUniforms::for_scene(
                    frame.size[0],
                    frame.size[1],
                    frame.scale,
                    *matrix,
                    clips,
                );
                if uniforms.last() != Some(&value) {
                    uniforms.push(value);
                }
                uniform_slot[index] = (uniforms.len() as u64 - 1) * uniform_stride;
            }
        }
        let primitive_offset = uniforms.len() as u64 * uniform_stride;
        let glyph_offset = (primitive_offset + primitive_bytes).div_ceil(16) * 16;
        let upload_bytes = glyph_offset + glyph_bytes;
        if upload_bytes > frame.device.limits().max_buffer_size
            || uniform_slot.iter().any(|o| *o > u64::from(u32::MAX))
        {
            return Err(RenderError::UploadOverLimit { upload_bytes });
        }
        self.stats.instance_upload_buffers =
            u64::from(primitive_bytes > 0) + u64::from(glyph_bytes > 0);
        self.stats.primitive_upload_bytes = primitive_bytes;
        self.stats.glyph_upload_bytes = glyph_bytes;
        // Atlas rows first: a replaced glyph page invalidates text bindings.
        let (uploads, bytes) = if glyph_vertices.is_empty() {
            (0, 0)
        } else {
            self.text.upload_atlas(frame.device, frame.encoder)
        };
        self.stats.atlas_uploads = uploads;
        self.stats.atlas_upload_bytes = bytes;
        // One persistent slot and one queue write per encoding instead
        // of two buffers per draw (uniforms) plus two per kind (vertices).
        let frame_upload = if primitive_bytes + glyph_bytes > 0 {
            let slot =
                self.uploads
                    .acquire(frame.device, &self.memory, frame.encoder, upload_bytes);
            if slot.primitive_bindings.is_none() {
                slot.primitive_bindings =
                    Some(self.primitives.uniform_bindings(frame.device, &slot.buffer));
            }
            let generation = self.text.page_generation();
            if slot
                .text_bindings
                .as_ref()
                .is_none_or(|(old, _)| *old != generation)
            {
                slot.text_bindings = Some((
                    generation,
                    self.text.frame_bindings(frame.device, &slot.buffer),
                ));
            }
            let buffer = slot.buffer.clone();
            let bindings = (
                slot.primitive_bindings.clone(),
                slot.text_bindings.as_ref().map(|(_, b)| b.clone()),
            );
            let Some(mut view) = wgpu::BufferSize::new(upload_bytes)
                .and_then(|size| frame.queue.write_buffer_with(&buffer, 0, size))
            else {
                return Err(RenderError::UploadRejected);
            };
            for (index, value) in uniforms.iter().enumerate() {
                let start = index * uniform_stride as usize;
                view.slice(start..start + uniform_size as usize)
                    .copy_from_slice(bytemuck::bytes_of(value));
            }
            let start = primitive_offset as usize;
            view.slice(start..start + primitive_bytes as usize)
                .copy_from_slice(bytemuck::cast_slice(&primitive_vertices));
            let start = glyph_offset as usize;
            view.slice(start..start + glyph_bytes as usize)
                .copy_from_slice(bytemuck::cast_slice(&glyph_vertices));
            drop(view);
            buffer.track(frame.encoder);
            if glyph_bytes > 0 {
                self.text.track_pages(frame.encoder);
            }
            self.stats.uniform_slots = uniforms.len();
            self.stats.uniform_upload_bytes = uniforms.len() as u64 * uniform_size;
            match bindings {
                (Some(primitive), Some(text)) => Some((buffer, primitive, text)),
                _ => None,
            }
        } else {
            None
        };
        self.scratch = FrameScratch {
            glyph_batches,
            primitive_vertices,
            glyph_vertices,
        };
        if let Some(composer) = &self.composer {
            for &rect in &scissors {
                composer.clear_region(frame.device, frame.encoder, rect, frame.clear);
            }
        } else {
            self.primitives.render(RenderFrameParams {
                device: frame.device,
                queue: frame.queue,
                encoder: frame.encoder,
                view: self
                    .composer
                    .as_ref()
                    .map_or(frame.output, MaterialComposer::scene_view),
                width: frame.size[0],
                height: frame.size[1],
                scale_factor: frame.scale,
                clear_color: frame.clear,
                clear: true,
                instances: &[],
            });
        }
        let texture_draws = commands
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    OrderedOp::Draw(PaintCommand::ExternalTexture { .. }, _, _)
                )
            })
            .count() as u64;
        self.textures.begin_frame(frame.device, texture_draws);
        let vector_draws: u64 = commands
            .iter()
            .map(|op| match op {
                OrderedOp::Draw(PaintCommand::Vector { scene, .. }, _, _) => {
                    scene.scene().draws().len() as u64
                }
                _ => 0,
            })
            .sum();
        if vector_draws > 0 && self.vectors.is_none() {
            let format = self
                .composer
                .as_ref()
                .map_or(self.output_format, MaterialComposer::scene_format);
            let v = super::vector_pipeline::VectorRenderer::new_with_memory(
                frame.device,
                format,
                self.memory.clone(),
            );
            self.unreported_timings.push(v.creation_timing());
            self.vectors = Some(v);
        }
        if let Some(v) = &mut self.vectors {
            v.begin_frame(frame.device, vector_draws);
        }
        // Open groups (opacity and effects share the composer's layer
        // stack); `None` is a group drawn plainly (no layer could be taken).
        let mut opacity_stack: Vec<Option<StackGroup<'_>>> = Vec::new();
        let mut skipped_scope = 0usize;
        let mut fallback = false;
        // Contiguous Paint/ScopedPaint draws share one render pass;
        // it closes only at opacity, material and end-of-scene barriers.
        let mut run: Vec<usize> = Vec::new();
        let run_data = DrawRun {
            primitive_ranges: &primitive_ranges,
            glyph_ranges: &glyph_ranges,
            uniform_slot: &uniform_slot,
            primitive_offset,
            glyph_offset,
            upload: frame_upload.as_ref(),
            scissors: &scissors,
            draw_bounds: &draw_bounds,
        };
        for (index, op) in commands.into_iter().enumerate() {
            if skipped_scope > 0 {
                match op {
                    OrderedOp::BeginOpacity(_) | OrderedOp::BeginEffects(_) => skipped_scope += 1,
                    OrderedOp::EndOpacity | OrderedOp::EndEffects => skipped_scope -= 1,
                    OrderedOp::Draw(..) => self.stats.commands_skipped += 1,
                }
                continue;
            }
            if !matches!(
                &op,
                OrderedOp::Draw(
                    PaintCommand::Paint { .. } | PaintCommand::ScopedPaint { .. },
                    _,
                    _
                )
            ) {
                self.encode_draw_run(frame.encoder, frame.output, &mut run, &run_data);
            }
            let (command, matrix, clips) = match op {
                OrderedOp::BeginOpacity(opacity) => {
                    if bounds[index].intersect(region).is_empty() {
                        skipped_scope = 1;
                        continue;
                    }
                    let depth = opacity_stack.iter().filter(|o| o.is_some()).count();
                    let captured = self.composer.as_mut().is_some_and(|c| {
                        let roi = bounds[index].intersect(region);
                        c.begin_opacity(
                            frame.device,
                            frame.encoder,
                            depth,
                            [
                                roi.x as u32,
                                roi.y as u32,
                                roi.width as u32,
                                roi.height as u32,
                            ],
                        )
                        .is_ok()
                    });
                    if captured {
                        self.stats.opacity_snapshots += 1;
                    } else {
                        fallback = true;
                    }
                    // An exhausted effect budget must retain usable content.
                    // Fallback is an opaque group, never an invisible hit target.
                    opacity_stack.push(captured.then_some(StackGroup::Opacity(opacity)));
                    continue;
                }
                OrderedOp::BeginEffects(group) => {
                    let roi = bounds[index].intersect(region);
                    if roi.is_empty() {
                        skipped_scope = 1;
                        continue;
                    }
                    let roi = [
                        roi.x as u32,
                        roi.y as u32,
                        roi.width as u32,
                        roi.height as u32,
                    ];
                    let depth = opacity_stack.iter().filter(|o| o.is_some()).count();
                    let captured = self.composer.as_mut().is_some_and(|c| {
                        c.begin_effects(frame.device, frame.encoder, depth, roi)
                            .is_ok()
                    });
                    if captured {
                        self.stats.opacity_snapshots += 1;
                    } else {
                        // Budget or direct executor: the subtree is drawn
                        // plainly, never dropped.
                        fallback = true;
                    }
                    opacity_stack.push(captured.then_some(StackGroup::Effects(group)));
                    continue;
                }
                OrderedOp::EndOpacity | OrderedOp::EndEffects => {
                    if let Some(Some(group)) = opacity_stack.pop() {
                        let depth = opacity_stack.iter().filter(|o| o.is_some()).count();
                        if let Some(composer) = &self.composer {
                            match group {
                                StackGroup::Opacity(opacity) => composer.end_opacity(
                                    frame.device,
                                    frame.encoder,
                                    depth,
                                    opacity,
                                ),
                                StackGroup::Effects(group) => composer.end_effects(
                                    frame.device,
                                    frame.encoder,
                                    depth,
                                    &group,
                                    frame.scale,
                                ),
                            }
                        }
                    }
                    continue;
                }
                OrderedOp::Draw(command, matrix, clips) => {
                    if merged[index] {
                        self.stats.commands_skipped += 1;
                        continue;
                    }
                    if bounds[index].intersect(region).is_empty()
                        && primitive_ranges[index].is_empty()
                    {
                        self.stats.commands_skipped += 1;
                        continue;
                    }
                    self.stats.commands_drawn += 1;
                    (command, matrix, clips)
                }
            };
            self.primitives.set_scene_state(matrix, &clips);
            self.text.set_scene_state(matrix, &clips);
            self.text
                .set_transform_raster_scale(frame.scale * matrix.max_scale());
            match command {
                // Transform and effect scopes are flattened before this pass;
                // nothing to draw.
                PaintCommand::Transform { .. } | PaintCommand::Effects { .. } => {}
                PaintCommand::Material { rect, clip, style } => {
                    let physical = |r: &iron_engine_core::layout::LayoutRect| {
                        r.to_array().map(|v| v * frame.scale)
                    };
                    let applied = self.composer.as_mut().is_some_and(|composer| {
                        composer
                            .apply_transformed(
                                frame.device,
                                frame.encoder,
                                physical(rect),
                                physical(clip),
                                frame.scale,
                                *style,
                                matrix,
                                &clips,
                            )
                            .is_ok()
                    });
                    if !applied {
                        fallback = true;
                        // Budget/style rejection never drops the component: use its opaque surface.
                        let fallback = style.fallback_instance(*rect, *clip);
                        // From this frame's upload (staged above),
                        // never from the shared instance buffer.
                        let staged = run_data.upload.and_then(|(buffer, ..)| {
                            let range = run_data.primitive_ranges.get(index)?;
                            (!range.is_empty()).then(|| {
                                buffer.slice(
                                    run_data.primitive_offset + range.start
                                        ..run_data.primitive_offset + range.end,
                                )
                            })
                        });
                        self.primitives.render_prepared(
                            RenderFrameParams {
                                device: frame.device,
                                queue: frame.queue,
                                encoder: frame.encoder,
                                view: self
                                    .composer
                                    .as_ref()
                                    .map_or(frame.output, MaterialComposer::scene_view),
                                width: frame.size[0],
                                height: frame.size[1],
                                scale_factor: frame.scale,
                                clear_color: frame.clear,
                                clear: false,
                                instances: &[fallback],
                            },
                            staged,
                        );
                        self.stats.primitive_batches += 1;
                        self.stats.primitive_instances += 1;
                        self.stats.primitive_upload_bytes +=
                            std::mem::size_of::<GpuPrimitiveInstance>() as u64;
                    } else {
                        self.stats.material_applications += 1;
                    }
                }
                PaintCommand::ExternalTexture { .. } => {
                    let scene = PrimitiveUniforms::for_scene(
                        frame.size[0],
                        frame.size[1],
                        frame.scale,
                        matrix,
                        &clips,
                    );
                    let view = self
                        .composer
                        .as_ref()
                        .map_or(frame.output, MaterialComposer::scene_view);
                    self.textures.draw(
                        frame.device,
                        frame.queue,
                        frame.encoder,
                        view,
                        scene,
                        command,
                        scissor,
                    );
                }
                PaintCommand::Vector { .. } => {
                    let view = self
                        .composer
                        .as_ref()
                        .map_or(frame.output, MaterialComposer::scene_view);
                    if let Some(v) = &mut self.vectors {
                        v.draw(
                            frame.device,
                            frame.queue,
                            frame.encoder,
                            view,
                            (frame.size, frame.scale),
                            matrix,
                            &clips,
                            command,
                            scissor,
                        );
                    }
                }
                PaintCommand::Paint {
                    primitives: _,
                    text: _,
                }
                | PaintCommand::ScopedPaint { .. } => run.push(index),
            }
        }
        self.encode_draw_run(frame.encoder, frame.output, &mut run, &run_data);
        let work = self.textures.work();
        self.stats.texture_draws = work.draws;
        self.stats.texture_uploads = work.uploads;
        self.stats.texture_upload_bytes = work.upload_bytes;
        self.stats.texture_allocations = work.allocations;
        self.stats.texture_app_draws = work.app_draws;
        (self.stats.texture_live, self.stats.texture_bytes) = self.textures.live_textures();
        if let Some(v) = &self.vectors {
            let work = v.work();
            self.stats.vector_commands = work.commands;
            self.stats.vector_draws = work.draws;
            self.stats.vector_instances = work.instances;
            self.stats.vector_uploads = work.uploads;
            self.stats.vector_upload_bytes = work.upload_bytes;
            (self.stats.vector_live, self.stats.vector_bytes) = v.live_scenes();
        }
        self.present_cached(frame.device, frame.encoder, frame.output)?;
        let keep = cacheable && hash.is_some() && !fallback && !self.text.atlas.needs_scene_reset();
        self.commit_scene(previous, retained, bounds, keep);
        Ok(())
    }
    /// Encode the pending Paint/ScopedPaint ops in ONE render pass, in painter
    /// order: each op draws its primitives then its glyphs, exactly as the
    /// former per-op primitive and text passes did.
    fn encode_draw_run(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
        run: &mut Vec<usize>,
        data: &DrawRun<'_>,
    ) {
        if run.is_empty() {
            return;
        }
        let Some((buffer, primitive_bindings, text_bindings)) = data.upload else {
            run.clear();
            return;
        };
        let primitive_stride = std::mem::size_of::<GpuPrimitiveInstance>() as u64;
        let glyph_stride = std::mem::size_of::<super::text_pipeline::GpuGlyphInstance>() as u64;
        let view = self
            .composer
            .as_ref()
            .map_or(output, MaterialComposer::scene_view);
        if run.iter().all(|&index| {
            data.primitive_ranges[index].is_empty() && data.glyph_ranges[index].is_empty()
        }) {
            run.clear();
            return;
        }
        self.stats.draw_passes += 1;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Ordered draw run"),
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
        // true: primitive pipeline bound; false: text pipeline bound.
        let mut bound: Option<bool> = None;
        for &[x, y, w, h] in data.scissors {
            pass.set_scissor_rect(x, y, w, h);
            for &index in run.iter() {
                let primitives = &data.primitive_ranges[index];
                let glyphs = &data.glyph_ranges[index];
                let primitive_count = (primitives.end - primitives.start) / primitive_stride;
                let glyph_count = (glyphs.end - glyphs.start) / glyph_stride;
                // Tiled damage: an op outside this tile draws nothing in it.
                let outside = data.scissors.len() > 1
                    && data.draw_bounds[index]
                        .intersect(iron_engine_core::layout::LayoutRect::new(
                            x as f32, y as f32, w as f32, h as f32,
                        ))
                        .is_empty();
                if outside || (primitive_count == 0 && glyph_count == 0) {
                    continue;
                }
                // Offsets were bounded to u32 when the upload was laid out.
                let offset = data.uniform_slot[index] as u32;
                if primitive_count > 0 {
                    if bound != Some(true) {
                        pass.set_pipeline(self.primitives.pipeline());
                        bound = Some(true);
                    }
                    pass.set_bind_group(0, primitive_bindings, &[offset]);
                    pass.set_vertex_buffer(
                        0,
                        buffer.slice(
                            data.primitive_offset + primitives.start
                                ..data.primitive_offset + primitives.end,
                        ),
                    );
                    pass.draw(0..6, 0..primitive_count as u32);
                    self.stats.primitive_batches += 1;
                    self.stats.primitive_instances += primitive_count as usize;
                }
                if glyph_count > 0 {
                    if bound != Some(false) {
                        pass.set_pipeline(self.text.pipeline());
                        bound = Some(false);
                    }
                    pass.set_bind_group(0, text_bindings, &[offset]);
                    pass.set_vertex_buffer(
                        0,
                        buffer.slice(
                            data.glyph_offset + glyphs.start..data.glyph_offset + glyphs.end,
                        ),
                    );
                    pass.draw(0..6, 0..glyph_count as u32);
                    self.stats.text_batches += 1;
                    self.stats.glyph_instances += glyph_count as usize;
                }
            }
        }
        run.clear();
    }
    fn present_cached(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
    ) -> Result<(), RenderError> {
        if let Some(composer) = &self.composer {
            composer.present(device, encoder, output)
        } else {
            Ok(())
        }
    }
    fn commit_scene(
        &mut self,
        previous: Option<SceneCache>,
        mut retained: SceneCache,
        bounds: Vec<iron_engine_core::layout::LayoutRect>,
        keep: bool,
    ) {
        drop(previous);
        if keep {
            retained.bytes = super::damage::digest_bytes(&retained.ops)
                + std::mem::size_of_val(bounds.as_slice());
            retained.bounds = bounds;
            self.stats.scene_cache_bytes = retained.bytes;
            self.scene_cache = Some(retained);
        }
        self.record_material_work();
    }
}

#[derive(PartialEq)]
pub(super) enum OrderedOp<'a> {
    Draw(&'a PaintCommand, Affine2, Vec<TransformClip>),
    BeginOpacity(f32),
    EndOpacity,
    /// An isolated effect group (see [`PaintCommand::Effects`]).
    BeginEffects(EffectGroup<'a>),
    EndEffects,
}

/// One [`PaintCommand::Effects`] as the executor sees it: the
/// effects, the owner's box (mask reference) and the matrix and clips in
/// force where it was opened.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EffectGroup<'a> {
    pub(super) effects: &'a iron_engine_core::scene::GroupEffects,
    pub(super) rect: iron_engine_core::layout::LayoutRect,
    pub(super) matrix: Affine2,
    pub(super) clips: Vec<TransformClip>,
}

/// An open group of the executor's layer stack.
enum StackGroup<'a> {
    Opacity(f32),
    Effects(EffectGroup<'a>),
}

/// Blur halo of a group in physical pixels (3σ of every blur, the
/// matrix's scale included), rounded up; the whole viewport when absurd.
pub(super) fn group_halo_px(group: &EffectGroup<'_>, scale: f32) -> f32 {
    let halo = group.effects.blur_extent() * scale * group.matrix.max_scale();
    if halo.is_finite() {
        halo.ceil().min(4096.0)
    } else {
        4096.0
    }
}
pub(super) fn flatten<'a>(
    commands: &'a [PaintCommand],
    matrix: Affine2,
    clips: &[TransformClip],
    out: &mut Vec<OrderedOp<'a>>,
) {
    for command in commands {
        if let PaintCommand::ScopedPaint {
            matrix: local,
            clips: local_clips,
            ..
        } = command
        {
            let next = local.then(matrix);
            if next.inverse().is_none() || clips.len() + local_clips.len() > 32 {
                continue;
            }
            let mut clips = clips.to_vec();
            clips.extend(local_clips.iter().map(|c| TransformClip {
                rect: c.rect,
                transform: c.transform.then(matrix),
            }));
            out.push(OrderedOp::Draw(command, next, clips));
            continue;
        }
        if let PaintCommand::Transform {
            matrix: local,
            clip,
            opacity,
            commands,
        } = command
        {
            let next = local.then(matrix);
            // Explicit bounded clip stack. Invalid/deeper scopes are neither
            // painted nor interactive; never leak unclipped content.
            if next.inverse().is_none() || clips.len() >= 32 {
                continue;
            }
            let mut clips = clips.to_vec();
            clips.push(TransformClip {
                rect: *clip,
                transform: matrix,
            });
            let opacity = if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                0.0
            };
            if opacity == 0.0 {
                continue;
            }
            if opacity < 1.0 {
                out.push(OrderedOp::BeginOpacity(opacity));
            }
            flatten(commands, next, &clips, out);
            if opacity < 1.0 {
                out.push(OrderedOp::EndOpacity);
            }
        } else if let PaintCommand::Effects {
            rect,
            effects,
            commands,
        } = command
        {
            let opacity = effects.clamped_opacity();
            if opacity == 0.0
                && effects.blend.code() == iron_engine_core::scene::BlendMode::SrcOver.code()
            {
                continue;
            }
            if effects.is_identity() {
                flatten(commands, matrix, clips, out);
                continue;
            }
            out.push(OrderedOp::BeginEffects(EffectGroup {
                effects,
                rect: *rect,
                matrix,
                clips: clips.to_vec(),
            }));
            flatten(commands, matrix, clips, out);
            out.push(OrderedOp::EndEffects);
        } else {
            out.push(OrderedOp::Draw(command, matrix, clips.to_vec()));
        }
    }
}
