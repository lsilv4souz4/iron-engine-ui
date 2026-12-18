//! # Render module of iron_engine_ui
//!
//! Facade over `iron_gpu_wgpu`: WGSL shaders, pipelines, materials, text
//! on the GPU, ordered renderer, admission and memory budget. The public
//! paths are the same as before (`render::pipeline`, `render::ordered`…).
//! The GPU-free scene types live in `iron_engine_core::scene` and the renderer
//! re-exports them.

// Explicit list: the same names `iron_gpu_wgpu::*` exposed.
pub use iron_gpu_wgpu::{
    admission, app_texture, app_texture_count, canvas_backend, clear_pipeline_cache,
    encode_flat_frame, encode_flat_frame_damaged, flat, gpu_profile, instance, material, memory,
    memory_probe, next_gpu_tag, ordered, os_budget, pipeline, pipeline_cache, profiler,
    read_texture_rgba, read_texture_rgba_async, readback, scene, set_canvas_backend,
    set_pipeline_cache, shape, text_pipeline, texture_pipeline, transform, vector_pipeline,
    video_yuv, Affine2, Background, Bitmap, BlendMode, BlurPoolStats, Border, BorderStyle,
    BoxFilter, BoxMask, BoxShadow, BoxStyle, Canvas2D, CanvasBackend, CanvasColor, CanvasFilter,
    CanvasFont, CanvasPaint, CanvasState, CanvasStats, CanvasText, ColorMatrix, ColorStop,
    CompositionStats, CornerGeometry, EffectStats, FillRule, FlatDamage, FlatDamageState,
    FlatFrame, FlatWholeReason, GlassOptics, GlassVariant, GpuAdmissionError, GpuAdmissionStats,
    GpuContext, GpuFrameGovernor, GpuFramePermit, GpuFramePolicy, GpuGlyphInstance, GpuMemoryKind,
    GpuMemoryObservation, GpuMemoryProbe, GpuMemorySnapshot, GpuMemoryTracker,
    GpuPrimitiveInstance, GpuProfileCounters, GpuProfiler, GpuProfilerError, GpuTimingSample,
    Gradient, GradientStop, GroupEffects, ImageData, ImageDraw, ImageFilter, IntermediatePrecision,
    LayerEffects, LcdOrder, LineCap, LineJoin, MaterialComposer, MaterialStyle, MemoryBudgetError,
    NineSlice, OrderedFrame, OrderedRenderer, OsBudgetSnapshot, OsBudgetStatus,
    OsMemoryBudgetPolicy, PaintCommand, PassWork, Path2D, Pattern, PipelineTiming, PointInstance,
    PointShape, PrimitiveRenderer, PrimitiveUniforms, RadialExtent, RadialShape, RectInstance,
    RenderError, RenderFrameParams, RenderTextParams, SegmentInstance, Shadow, StrokeStyle,
    TextAlign, TextBaseline, TextMetrics, TextRenderer, TextureFilter, TextureHandle,
    TextureReadbackError, TextureRenderer, TransformClip, UiGpuMemoryReport, VectorHandle,
    VectorItem, VectorPaint, VectorRenderer, VectorScene, WgpuTextureExt, Wrap, GLASS_CLEAR_DIM,
    GLASS_TEXT_CONTRAST, TEXT_SHADER_WGSL,
};
