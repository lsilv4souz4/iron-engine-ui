//! Neutral scene description: transforms, primitive instances, materials,
//! ordered paint commands and renderer counters. Plain data, no GPU types, so
//! any backend (wgpu, a test recorder, a future web host) can consume it.

pub mod backend_contract;
pub mod bitmap;
pub mod blend;
pub mod box_style;
pub mod canvas;
#[cfg(feature = "gpu-pod")]
pub mod digest;
pub mod filter;
pub mod instance;
pub mod material;
pub mod mesh_gradient;
pub mod paint;
pub mod particles;
pub mod path_motion;
pub mod shader_effect;
pub mod stats;
pub mod surface;
pub mod texture;
pub mod transform;
pub mod vector;

pub use bitmap::{Bitmap, ImageData, ImageFilter, Wrap};
pub use blend::BlendMode;
pub use box_style::{
    Background, Border, BorderStyle, BoxFilter, BoxMask, BoxShadow, BoxStyle, ColorStop, Gradient,
    GradientSampler, GroupEffects, RadialExtent, RadialShape,
};
pub use canvas::{
    Canvas2D, CanvasColor, CanvasFont, CanvasPaint, CanvasState, CanvasStats, CanvasText, FillRule,
    LcdOrder, NineSlice, Path2D, Pattern, Shadow, TextAlign, TextBaseline, TextMetrics,
};
pub use filter::{CanvasFilter, ColorMatrix};
pub use instance::GpuPrimitiveInstance;
pub use material::{
    GlassOptics, GlassShadow, GlassTuning, GlassVariant, MaterialStyle, GLASS_CLEAR_DIM,
    GLASS_TEXT_CONTRAST,
};
pub use mesh_gradient::{MeshGradient, MeshPoint, MAX_MESH_SIDE};
pub use paint::{PaintCommand, TextureFilter};
pub use path_motion::{MotionPath, MotionPathPose, PathMeasure, PathMorph, PathTrim};
pub use shader_effect::{EffectShader, ShaderEffect};
pub use stats::{
    CompositionStats, FlatDamageState, FlatWholeReason, GpuMemorySnapshot, GpuTimingSample,
    GPU_MEMORY_KINDS, GPU_MEMORY_KIND_NAMES,
};
pub use texture::{TextureError, TextureFrame, TextureHandle};
pub use transform::{Affine2, Projective2, Tilt, TransformClip};
pub use vector::{
    canvas_backend, set_canvas_backend, CanvasBackend, GradientStop, ImageDraw, LayerEffects,
    LineCap, LineJoin, MeshVertex, PointInstance, PointShape, RectInstance, SegmentInstance,
    StrokeStyle, VectorDraw, VectorHandle, VectorItem, VectorPaint, VectorScene,
};
