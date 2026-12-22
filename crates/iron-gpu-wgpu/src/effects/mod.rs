//! # CanvasGPU: native canvas effects on the GPU
//!
//! A [`VectorScene`] with layers, AA clips, images or patterns
//! ([`VectorScene::has_effects`]) does not go straight to the target: it is drawn
//! into an **off-screen texture** the size of the scene in pixels and only then
//! composited onto the target (the `present` pass). Pass graph:
//!
//! ```text
//! root (Rgba8Unorm, transparent)
//!  ├─ vector items ........... vector pipelines in sRGB bytes (no decoding)
//!  ├─ PushLayer .............. new transparent layer (pool)
//!  │   └─ PopLayer ........... filters → mask → shadow (composited) → compositing
//!  │        filters: separable blur (exact kernel σ<2, three boxes σ≥2, in
//!  │                 Rgba16Float; downscales 2×/4×/8× for large σ) and color matrix
//!  ├─ PushClip ............... copy of the layer below + coverage mask
//!  │   └─ PopClip ............ blend(below, above, coverage) — works for any mode
//!  ├─ Image .................. quad with manual sampling (nearest/bilinear/
//!  │                           bicubic Catmull-Rom, trilinear mipmaps)
//!  └─ Fill/StrokePattern ..... white coverage → pattern pass
//! present ..................... root → target (bytes → linear, opacity, clips)
//! ```
//!
//! **Color space.** The layers hold the same bytes as the CPU canvas
//! (premultiplied RGBA8, sRGB-encoded) and blending happens in that
//! space, as in `scene/blend.rs` (and in the browsers' Canvas 2D). Because of this,
//! the 24 modes and `SrcOver` match the CPU reference; only the
//! `present` pass decodes to linear, like the CPU's external texture.
//!
//! **Cache.** The result (root texture) is kept per scene; while the
//! generation and the size in pixels do not change, the frame only redoes `present`
//! (translation, rotation, opacity and clips do not redraw the layers). At
//! rest there is no work: the renderer only acts when there is a frame.
//!
//! **Pool.** Layers and temporaries come from a pool per `(size, format)`;
//! after warm-up no frame allocates a texture.
mod blend;
mod blur;
mod clip;
mod color_matrix;
mod image;
mod mask;
mod pass;
mod pool;
mod shader;
mod shadow;
mod uniforms;

use blur::*;
use clip::*;
use image::*;
use mask::*;
use pass::*;
use pool::*;
use shader::*;
use shadow::*;
use uniforms::*;

use super::{RunTarget, VectorRenderer};
use crate::memory::{Allocation, GpuMemoryKind, GpuMemoryTracker, TrackedBuffer};
use crate::pipeline::PrimitiveUniforms;
use crate::{Affine2, TransformClip};
use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::vector::{ImageDraw, LayerEffects, VectorItem};
use iron_engine_core::scene::{
    Bitmap, BlendMode, CanvasFilter, ColorMatrix, ImageFilter, Pattern, Shadow, VectorHandle, Wrap,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

/// Format of the layers: premultiplied sRGB bytes (like the CPU canvas).
const LAYER: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// GPU effect counters (accumulated since creation, except
/// `last_passes`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EffectStats {
    /// Effect scenes redrawn (cache empty or invalid).
    pub renders: u64,
    /// Frames in which the scene came from the cache (only `present`).
    pub cache_hits: u64,
    /// Effect passes encoded in the last frame.
    pub last_passes: u64,
    /// Textures created by the pool (does not grow after warm-up).
    pub pool_allocations: u64,
    /// Free textures in the pool now.
    pub pool_free: usize,
    /// Scenes with a cached result now.
    pub cached_scenes: usize,
    /// Bitmaps uploaded to the GPU (images, patterns, masks).
    pub bitmap_uploads: u64,
}

#[derive(Debug)]
struct Cached {
    generation: u64,
    size: [u32; 2],
    tex: PoolTex,
}

enum FrameKind {
    Root,
    Layer(Box<LayerEffects>, Option<LayoutRect>),
    Clip(PoolTex),
}

struct Frame {
    tex: PoolTex,
    kind: FrameKind,
}

/// GPU resources of a frame.
struct Gfx<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    encoder: &'a mut wgpu::CommandEncoder,
}

/// Effects state of a [`VectorRenderer`].
#[derive(Debug)]
pub(crate) struct Effects {
    memory: GpuMemoryTracker,
    layout: wgpu::BindGroupLayout,
    pipelines: Vec<(Pass, wgpu::RenderPipeline)>,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    dummy: wgpu::TextureView,
    uniforms: Option<(TrackedBuffer, u64)>,
    stride: u64,
    slot: u64,
    pool: Pool,
    bitmaps: HashMap<usize, GpuBitmap>,
    cache: HashMap<u64, Cached>,
    frame: u64,
    stats: EffectStats,
}

impl Effects {
    pub(crate) fn new(
        device: &wgpu::Device,
        target: wgpu::TextureFormat,
        memory: GpuMemoryTracker,
    ) -> Self {
        let source = format!("{FX_WGSL}\n{}", crate::effects_blend::BLEND_WGSL);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Canvas Effects Shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Owned(source)),
        });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let samp = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Canvas Effects"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<FxUniforms>() as u64
                        ),
                    },
                    count: None,
                },
                tex(1),
                tex(2),
                tex(3),
                samp(4),
                samp(5),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Canvas Effects Layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = PASSES
            .iter()
            .map(|&pass| {
                let (vs, fs, wide, blend) = pass.spec();
                let format = match pass {
                    Pass::Present => target,
                    _ if wide => WIDE,
                    _ => LAYER,
                };
                let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(fs),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(vs),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: blend.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: crate::cache_for_new_pipeline(device).as_ref(),
                });
                (pass, pipeline)
            })
            .collect();
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Canvas Effects Sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let dummy = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Canvas Effects Dummy"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: LAYER,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let size = std::mem::size_of::<FxUniforms>() as u64;
        Self {
            memory,
            layout,
            pipelines,
            linear: sampler(wgpu::FilterMode::Linear),
            nearest: sampler(wgpu::FilterMode::Nearest),
            dummy,
            uniforms: None,
            stride: size.div_ceil(alignment) * alignment,
            slot: 0,
            pool: Pool::default(),
            bitmaps: HashMap::new(),
            cache: HashMap::new(),
            frame: 0,
            stats: EffectStats::default(),
        }
    }

    /// Starts a frame: drops caches of scenes and bitmaps that disappeared and the
    /// free textures idle for a long time.
    pub(crate) fn begin_frame(&mut self, live: impl Fn(u64) -> bool) {
        self.frame += 1;
        self.slot = 0;
        self.stats.last_passes = 0;
        let frame = self.frame;
        let dead: Vec<u64> = self.cache.keys().copied().filter(|id| !live(*id)).collect();
        for id in dead {
            if let Some(c) = self.cache.remove(&id) {
                self.pool.release(c.tex, frame);
            }
        }
        self.bitmaps.retain(|_, b| b.bitmap.strong_count() > 0);
        self.pool.trim(frame);
    }

    /// Drops the pool's free textures (in use ones stay with their scenes).
    pub(crate) fn release_free(&mut self) {
        self.pool.free.clear();
    }

    pub(crate) fn stats(&self) -> EffectStats {
        EffectStats {
            pool_allocations: self.pool.allocations,
            pool_free: self.pool.free.len(),
            cached_scenes: self.cache.len(),
            ..self.stats
        }
    }
}

impl VectorRenderer {
    /// GPU effect statistics (zeroed before first use).
    pub fn effect_stats(&self) -> EffectStats {
        self.effects
            .as_ref()
            .map(Effects::stats)
            .unwrap_or_default()
    }

    /// CanvasGPU: draws a scene with effects (see the module docs).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_effects(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        frame: ([u32; 2], f32),
        matrix: Affine2,
        clips: &[TransformClip],
        command: (&VectorHandle, Affine2, LayoutRect, f32),
        scissor: [u32; 4],
    ) -> bool {
        let (handle, transform, clip, opacity) = command;
        let (size, fs) = frame;
        let scene = handle.scene();
        let local = transform.then(matrix);
        let [a, b, c, d, tx, ty] = local.0;
        let (kx, ky) = ((a * a + b * b).sqrt(), (c * c + d * d).sqrt());
        let (w, h) = scene.size();
        let max = device.limits().max_texture_dimension_2d.min(8192) as f32;
        let pw = (w * kx * fs).ceil().clamp(0.0, max);
        let ph = (h * ky * fs).ceil().clamp(0.0, max);
        if !(pw >= 1.0 && ph >= 1.0 && w > 0.0 && h > 0.0) {
            return false;
        }
        let space = Space {
            sx: pw / w,
            sy: ph / h,
            size: [pw as u32, ph as u32],
        };
        if self.byte_pipelines.is_none() {
            self.byte_pipelines = Some(super::build_pipelines(
                device,
                &self.shader,
                &self.layout,
                LAYER,
            ));
        }
        let mut fx = match self.effects.take() {
            Some(fx) => fx,
            None => Effects::new(device, self.target_format, self.memory.clone()),
        };
        let mut g = Gfx {
            device,
            queue,
            encoder,
        };
        let fresh = fx
            .cache
            .get(&handle.id())
            .is_some_and(|c| c.generation == handle.generation() && c.size == space.size);
        if fresh {
            fx.stats.cache_hits += 1;
        } else {
            if let Some(old) = fx.cache.remove(&handle.id()) {
                fx.release(old.tex);
            }
            let root = self.render_scene(&mut fx, &mut g, handle, space);
            fx.stats.renders += 1;
            fx.cache.insert(
                handle.id(),
                Cached {
                    generation: handle.generation(),
                    size: space.size,
                    tex: root,
                },
            );
        }
        // Present: the root stretched over the scene area, with the frame matrix.
        let mut base: Vec<TransformClip> = clips.to_vec();
        base.push(TransformClip {
            rect: clip,
            transform: matrix,
        });
        base.push(TransformClip {
            rect: scene.bounds(),
            transform: local,
        });
        let drew = base.len() <= 32
            && match fx.cache.get(&handle.id()) {
                Some(cached) => {
                    let mut u = FxUniforms::new(size);
                    u.scene = PrimitiveUniforms::for_scene(size[0], size[1], fs, local, &base);
                    let aligned = b == 0.0
                        && c == 0.0
                        && (a * w * fs - pw).abs() < 1e-3
                        && (d * h * fs - ph).abs() < 1e-3
                        && ((tx * fs) - (tx * fs).round()).abs() < 1e-3
                        && ((ty * fs) - (ty * fs).round()).abs() < 1e-3;
                    u.p[0] = [w, h, opacity.min(1.0), if aligned { 1.0 } else { 0.0 }];
                    let view_root = cached.tex.view.clone();
                    fx.run(
                        &mut g,
                        Pass::Present,
                        view,
                        false,
                        &u,
                        [Some(&view_root), None, None],
                        Some(scissor),
                    );
                    true
                }
                None => false,
            };
        self.effects = Some(fx);
        if drew {
            self.work.commands += 1;
        }
        drew
    }

    /// Draws the whole scene into the root texture (the module's graph).
    fn render_scene(
        &mut self,
        fx: &mut Effects,
        g: &mut Gfx<'_>,
        handle: &VectorHandle,
        space: Space,
    ) -> PoolTex {
        let scene = handle.scene();
        let root = fx.acquire(g, space.size, LAYER);
        Effects::clear(g, &root.view);
        let mut stack = vec![Frame {
            tex: root,
            kind: FrameKind::Root,
        }];
        let s_matrix = Affine2::scale(space.sx, space.sy);
        let base = [TransformClip {
            rect: scene.bounds(),
            transform: s_matrix,
        }];
        let mut run: Vec<usize> = Vec::new();
        for (i, d) in scene.draws().iter().enumerate() {
            if !d.item.is_effect() {
                run.push(i);
                continue;
            }
            self.flush(fx, g, &stack, &mut run, handle.id(), space, &base);
            match &d.item {
                VectorItem::PushLayer(effects) => {
                    let t = fx.acquire(g, space.size, LAYER);
                    Effects::clear(g, &t.view);
                    stack.push(Frame {
                        tex: t,
                        kind: FrameKind::Layer(effects.clone(), d.clip),
                    });
                }
                VectorItem::PushClip { .. } => {
                    let Some(top) = stack.last() else {
                        continue;
                    };
                    let copy = fx.acquire(g, space.size, LAYER);
                    g.encoder.copy_texture_to_texture(
                        top.tex.texture.as_image_copy(),
                        copy.texture.as_image_copy(),
                        wgpu::Extent3d {
                            width: space.size[0],
                            height: space.size[1],
                            depth_or_array_layers: 1,
                        },
                    );
                    let mask = fx.acquire(g, space.size, LAYER);
                    Effects::clear(g, &mask.view);
                    self.coverage(g, &mask, i, handle.id(), space, &base);
                    stack.push(Frame {
                        tex: copy,
                        kind: FrameKind::Clip(mask),
                    });
                }
                VectorItem::PopLayer | VectorItem::PopClip => close(fx, g, &mut stack, space),
                VectorItem::Image(img) => {
                    if let Some(top) = stack.last() {
                        let clip_px = d.clip.map_or(space.full(), |r| space.rect_px(r));
                        draw_image(fx, g, &top.tex, img, space, clip_px);
                    }
                }
                VectorItem::FillPattern { pattern, .. }
                | VectorItem::StrokePattern { pattern, .. } => {
                    let cov = fx.acquire(g, space.size, LAYER);
                    Effects::clear(g, &cov.view);
                    self.coverage(g, &cov, i, handle.id(), space, &base);
                    if let Some(top) = stack.last() {
                        let clip_px = d.clip.map_or(space.full(), |r| space.rect_px(r));
                        draw_pattern(fx, g, &top.tex, &cov, pattern, space, clip_px);
                    }
                    fx.release(cov);
                }
                _ => {}
            }
        }
        self.flush(fx, g, &stack, &mut run, handle.id(), space, &base);
        while stack.len() > 1 {
            close(fx, g, &mut stack, space);
        }
        match stack.pop() {
            Some(f) => f.tex,
            None => fx.acquire(g, space.size, LAYER),
        }
    }

    /// Draws the pending vector items onto the top layer.
    #[allow(clippy::too_many_arguments)]
    fn flush(
        &mut self,
        fx: &mut Effects,
        g: &mut Gfx<'_>,
        stack: &[Frame],
        run: &mut Vec<usize>,
        scene_id: u64,
        space: Space,
        base: &[TransformClip],
    ) {
        if run.is_empty() {
            return;
        }
        if let Some(top) = stack.last() {
            self.encode_run(
                g.device,
                g.queue,
                g.encoder,
                RunTarget {
                    view: &top.tex.view,
                    size: space.size,
                    scale: 1.0,
                    scissor: [0, 0, space.size[0], space.size[1]],
                    bytes: true,
                },
                Affine2::scale(space.sx, space.sy),
                base,
                scene_id,
                run,
                1.0,
            );
            fx.stats.last_passes += 1;
        }
        run.clear();
    }

    /// White coverage of item `index` (AA clip or pattern) in `target`.
    fn coverage(
        &mut self,
        g: &mut Gfx<'_>,
        target: &PoolTex,
        index: usize,
        scene_id: u64,
        space: Space,
        base: &[TransformClip],
    ) {
        self.encode_run(
            g.device,
            g.queue,
            g.encoder,
            RunTarget {
                view: &target.view,
                size: space.size,
                scale: 1.0,
                scissor: [0, 0, space.size[0], space.size[1]],
                bytes: true,
            },
            Affine2::scale(space.sx, space.sy),
            base,
            scene_id,
            &[index],
            1.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_plan_matches_cpu_shapes() {
        let (k, b) = blur_plan(1.0);
        assert!(k.is_some_and(|k| k.len() == 7) && b.is_empty());
        let (k, b) = blur_plan(8.0);
        // d = floor(8 * 3 * sqrt(2π) / 4 + 0.5) = 15 (odd): three boxes of 7.
        assert!(k.is_none());
        assert_eq!(b, vec![(7, 7); 3]);
    }

    #[test]
    fn uniforms_are_aligned() {
        assert_eq!(std::mem::size_of::<FxUniforms>() % 16, 0);
    }
}
