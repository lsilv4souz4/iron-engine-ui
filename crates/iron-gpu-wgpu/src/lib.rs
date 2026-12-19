//! # iron-gpu-wgpu
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-core` (scene and text input), `iron-platform` (GPU memory budget contracts),
//! `iron-platform-detect` (current platform services), `md3-icons` (symbol font
//! styles).
//!
//! wgpu renderer of Iron Engine UI: WGSL shaders, primitive and text pipelines,
//! material compositor, ordered renderer, damage, upload ring, profiling and GPU
//! memory budget. The scene types without GPU
//! (`PaintCommand`, `Affine2`, `GpuPrimitiveInstance`, `MaterialStyle`,
//! counters) live in `iron_engine_core::scene` and are re-exported here.
//!
//! Depends only on `iron-engine-core` (scene), `md3-design` (corner geometry),
//! `iron-platform` (budget contracts) and `wgpu`; it does not depend on winit or
//! the widgets.
//!
//! Without the `wgpu` feature (on by default) only the parts any renderer
//! shares are left: frame admission, memory budget and the types of the
//! reports. The host is built that way for an app that draws with Direct3D 11
//! alone.
#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

/// Monotonic instant used by the GPU budget code: `std::time::Instant` on
/// native targets and the portable clock on wasm32, where `std` would panic.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type HostInstant = std::time::Instant;
/// See the native alias above.
#[cfg(target_arch = "wasm32")]
pub(crate) type HostInstant = iron_engine_core::time::Instant;

pub mod admission;
#[cfg(feature = "wgpu")]
mod damage;
#[cfg(feature = "wgpu")]
mod upload;
pub use admission::{
    GpuAdmissionError, GpuAdmissionStats, GpuFrameGovernor, GpuFramePermit, GpuFramePolicy,
};
pub use iron_engine_core::scene::instance;
pub use iron_engine_core::scene::material::{
    GlassOptics, GlassVariant, MaterialStyle, GLASS_CLEAR_DIM, GLASS_TEXT_CONTRAST,
};
pub use iron_engine_core::scene::paint as scene;
pub use iron_engine_core::scene::transform;
#[cfg(feature = "wgpu")]
/// Compositing of effect groups (filters, blend, mask) for any widget.
mod group_effects;
#[cfg(feature = "wgpu")]
pub mod material;
pub use transform::{Affine2, TransformClip};
#[cfg(feature = "wgpu")]
pub mod ordered;
#[cfg(feature = "wgpu")]
pub use material::{BlurPoolStats, MaterialComposer};
#[cfg(feature = "wgpu")]
mod render_error;
pub use iron_engine_core::scene::{
    CompositionStats, FlatDamageState, FlatWholeReason, GpuTimingSample,
};
#[cfg(feature = "wgpu")]
pub use ordered::{OrderedFrame, OrderedRenderer};
mod report;
#[cfg(feature = "wgpu")]
pub use render_error::RenderError;
pub use report::{GpuProfileCounters, IntermediatePrecision, PipelineTiming};
pub use scene::PaintCommand;
#[cfg(feature = "wgpu")]
pub mod pipeline;
#[cfg(feature = "wgpu")]
/// WGSL sources are an implementation detail of the renderers.
pub(crate) mod shaders;
pub mod shape;
pub use shape::CornerGeometry;
#[cfg(feature = "wgpu")]
pub mod text_pipeline;
#[cfg(feature = "wgpu")]
pub mod texture_pipeline;
#[cfg(feature = "wgpu")]
/// YUV 4:2:0 video frames (NV12, I420) converted to RGB on the GPU, planes
/// uploaded as they come from the decoder (formerly the crate
/// `iron-video-yuv`).
pub mod video_yuv;
/// Component box style (backgrounds, gradients, borders, shadows,
/// filters, blend modes and masks for any widget).
pub use iron_engine_core::scene::{
    Background, Border, BorderStyle, BoxFilter, BoxMask, BoxShadow, BoxStyle, ColorStop, Gradient,
    GroupEffects, RadialExtent, RadialShape,
};
/// Canvas 2D rasterized into an external texture.
pub use iron_engine_core::scene::{Canvas2D, CanvasColor, CanvasStats, Path2D};
pub use iron_engine_core::scene::{TextureFilter, TextureHandle};
#[cfg(feature = "wgpu")]
pub use texture_pipeline::TextureRenderer;
#[cfg(feature = "wgpu")]
pub mod app_texture;
#[cfg(feature = "wgpu")]
pub use app_texture::{app_texture_count, GpuContext, WgpuTextureExt};
#[cfg(feature = "wgpu")]
/// Canvas: GPU pixel readback as `ImageData`.
pub mod readback;
pub use iron_engine_core::scene::{
    Bitmap, BlendMode, CanvasFilter, CanvasFont, CanvasPaint, CanvasState, CanvasText, ColorMatrix,
    FillRule, ImageData, ImageFilter, LcdOrder, NineSlice, Pattern, Shadow, TextAlign,
    TextBaseline, TextMetrics, Wrap,
};
#[cfg(feature = "wgpu")]
pub use readback::{read_texture_rgba, read_texture_rgba_async, TextureReadbackError};
#[cfg(feature = "wgpu")]
/// Vector scenes (paths, strokes, instanced points/rects/segments) on the GPU.
pub mod vector_pipeline;
pub use iron_engine_core::scene::{
    canvas_backend, set_canvas_backend, CanvasBackend, GradientStop, ImageDraw, LayerEffects,
    LineCap, LineJoin, PointInstance, PointShape, RectInstance, SegmentInstance, StrokeStyle,
    VectorHandle, VectorItem, VectorPaint, VectorScene,
};
#[cfg(feature = "wgpu")]
/// CanvasGPU: WGSL of the 24 blend modes (port of `scene/blend.rs`).
mod effects_blend;
#[cfg(feature = "wgpu")]
pub use vector_pipeline::{EffectStats, VectorRenderer};

pub use instance::GpuPrimitiveInstance;
#[cfg(feature = "wgpu")]
pub use pipeline::{PassWork, PrimitiveRenderer, PrimitiveUniforms, RenderFrameParams};
#[cfg(feature = "wgpu")]
pub mod flat;
#[cfg(feature = "wgpu")]
pub use flat::{encode_flat_frame, encode_flat_frame_damaged, FlatDamage, FlatFrame};
#[cfg(feature = "wgpu")]
pub use text_pipeline::{GpuGlyphInstance, RenderTextParams, TextRenderer, TEXT_SHADER_WGSL};

#[cfg(feature = "wgpu")]
pub mod profiler;
#[cfg(feature = "wgpu")]
pub use profiler::{next_gpu_tag, GpuProfiler, GpuProfilerError};

// Without wgpu nothing is registered: the tracker stays at zero.
#[cfg_attr(not(feature = "wgpu"), allow(dead_code))]
pub mod memory;
pub use memory::{GpuMemoryKind, GpuMemorySnapshot, GpuMemoryTracker, UiGpuMemoryReport};

pub mod memory_probe;
pub use memory_probe::GpuMemoryObservation;
#[cfg(feature = "wgpu")]
pub use memory_probe::GpuMemoryProbe;

pub mod gpu_profile;
pub mod os_budget;
pub use os_budget::{MemoryBudgetError, OsBudgetSnapshot, OsBudgetStatus, OsMemoryBudgetPolicy};

#[cfg(feature = "wgpu")]
/// The pipeline cache every pipeline of this crate is compiled with,
/// for the device it belongs to (see `iron-gpu-cache`, which loads it from
/// disk). One per process: the host's device. The browser has no pipeline
/// cache (and its device cannot be shared between threads).
#[cfg(not(target_arch = "wasm32"))]
static PIPELINE_CACHE: std::sync::Mutex<Option<(wgpu::Device, wgpu::PipelineCache)>> =
    std::sync::Mutex::new(None);

#[cfg(feature = "wgpu")]
/// Compiles the pipelines of `device` with `cache` from now on
/// (`None` stops using it). Set it right after creating the device, before
/// the renderers, so their pipelines land in the cache.
pub fn set_pipeline_cache(device: &wgpu::Device, cache: Option<wgpu::PipelineCache>) {
    #[cfg(target_arch = "wasm32")]
    let _ = (device, cache);
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(mut slot) = PIPELINE_CACHE.lock() {
        *slot = cache.map(|c| (device.clone(), c));
    }
}

#[cfg(feature = "wgpu")]
/// Forgets the cache and the device it belongs to. The cache holds a
/// clone of its device (and the cache itself holds the device too): a host
/// that discards a GPU generation clears it, or the lost device stays alive
/// for the life of the process.
pub fn clear_pipeline_cache() {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(mut slot) = PIPELINE_CACHE.lock() {
        *slot = None;
    }
}

#[cfg(feature = "wgpu")]
/// The cache set for `device`, to save its data
/// ([`wgpu::PipelineCache::get_data`]).
pub fn pipeline_cache(device: &wgpu::Device) -> Option<wgpu::PipelineCache> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = device;
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let slot = PIPELINE_CACHE.lock().ok()?;
        slot.as_ref()
            .filter(|(owner, _)| owner == device)
            .map(|(_, cache)| cache.clone())
    }
}
