//! # Render module of iron_engine_ui
//!
//! Facade over `iron_gpu_wgpu`: WGSL shaders, pipelines, materials, text
//! on the GPU, ordered renderer, admission and memory budget. The public
//! paths are the same as before (`render::pipeline`, `render::ordered`…).
//! The GPU-free scene types live in `iron_engine_core::scene` and the renderer
//! re-exports them.

// Explicit list: the same names `iron_gpu_wgpu::*` exposed.
pub use iron_gpu_wgpu::{
    admission, canvas_backend, gpu_profile, instance, memory, memory_probe, os_budget, scene,
    set_canvas_backend, shape, transform, Affine2, Background, Bitmap, BlendMode, Border,
    BorderStyle, BoxFilter, BoxMask, BoxShadow, BoxStyle, Canvas2D, CanvasBackend, CanvasColor,
    CanvasFilter, CanvasFont, CanvasPaint, CanvasState, CanvasStats, CanvasText, ColorMatrix,
    ColorStop, CompositionStats, CornerGeometry, FillRule, FlatDamageState, FlatWholeReason,
    GlassOptics, GlassShadow, GlassVariant, GpuAdmissionError, GpuAdmissionStats, GpuFrameGovernor,
    GpuFramePermit, GpuFramePolicy, GpuMemoryKind, GpuMemoryObservation, GpuMemorySnapshot,
    GpuMemoryTracker, GpuPrimitiveInstance, GpuProfileCounters, GpuTimingSample, Gradient,
    GradientStop, GroupEffects, ImageData, ImageDraw, ImageFilter, IntermediatePrecision,
    LayerEffects, LcdOrder, LineCap, LineJoin, MaterialStyle, MemoryBudgetError, NineSlice,
    OsBudgetSnapshot, OsBudgetStatus, OsMemoryBudgetPolicy, PaintCommand, Path2D, Pattern,
    PipelineTiming, PointInstance, PointShape, RadialExtent, RadialShape, RectInstance,
    SegmentInstance, Shadow, StrokeStyle, TextAlign, TextBaseline, TextMetrics, TextureFilter,
    TextureHandle, TransformClip, UiGpuMemoryReport, VectorHandle, VectorItem, VectorPaint,
    VectorScene, Wrap, GLASS_CLEAR_DIM, GLASS_TEXT_CONTRAST,
};
// The renderer itself.
#[cfg(feature = "wgpu")]
pub use iron_gpu_wgpu::{
    app_texture, app_texture_count, clear_pipeline_cache, encode_flat_frame,
    encode_flat_frame_damaged, flat, material, next_gpu_tag, ordered, pipeline, pipeline_cache,
    profiler, read_texture_rgba, read_texture_rgba_async, readback, set_pipeline_cache,
    text_pipeline, texture_pipeline, vector_pipeline, video_yuv, BlurPoolStats, EffectStats,
    FlatDamage, FlatFrame, GpuContext, GpuGlyphInstance, GpuMemoryProbe, GpuProfiler,
    GpuProfilerError, MaterialComposer, OrderedFrame, OrderedRenderer, PassWork, PrimitiveRenderer,
    PrimitiveUniforms, RenderError, RenderFrameParams, RenderTextParams, TextRenderer,
    TextureReadbackError, TextureRenderer, VectorRenderer, WgpuTextureExt, TEXT_SHADER_WGSL,
};
