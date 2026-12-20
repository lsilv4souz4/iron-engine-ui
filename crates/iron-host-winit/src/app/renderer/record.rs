//! The commands of one frame with wgpu.

use super::frame::uses_ordered_executor;
use super::*;
use iron_engine_core::core::telemetry::RenderPath;
use iron_gpu_wgpu::{CompositionStats, GpuMemoryTracker};

impl WgpuSurface {
    /// Records `scene` into `image`.
    pub(super) fn record(
        &mut self,
        gpu: &mut WgpuDevice,
        memory: &GpuMemoryTracker,
        image: &FrameImage,
        scene: &FrameScene<'_>,
        profiling: bool,
    ) -> (FrameCommands, RenderPath, CompositionStats) {
        let (target, on_screen) = match image {
            FrameImage::Screen(image) => (&image.texture, true),
            FrameImage::Offscreen(texture) => (texture, false),
            FrameImage::Direct3d11(_) => {
                return (FrameCommands::Done, RenderPath::Flat, Default::default())
            }
        };
        let size = [target.width(), target.height()];
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Window Command Encoder"),
            });
        let color = |[r, g, b, a]: [f32; 4]| {
            let [r, g, b, a] = [r, g, b, a].map(f64::from);
            wgpu::Color { r, g, b, a }
        };
        let clear = color(scene.background);

        self.set_tiled_damage(scene.tiled);
        let ordered = render_ordered_scene(
            &mut self.ordered,
            target.format(),
            profiling,
            scene.all_scenes || scene.tiled,
            scene.precision,
            memory,
            iron_gpu_wgpu::OrderedFrame {
                device: &gpu.device,
                queue: &gpu.queue,
                encoder: &mut encoder,
                output: &view,
                size,
                scale: scene.scale,
                clear,
                commands: scene.commands,
            },
        );
        // An executor created by this frame gets the switch for the next one.
        self.set_tiled_damage(scene.tiled);
        if let (true, Some(renderer)) = (ordered, &self.ordered) {
            let stats = renderer.last_frame_stats();
            return (FrameCommands::Wgpu(encoder), RenderPath::Ordered, stats);
        }
        // Base primitives, base text, overlay primitives and overlay text,
        // each in its own pass; with a timestamp scope around them when the
        // device measures.
        let flat = iron_gpu_wgpu::FlatFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            view: &view,
            width: target.width(),
            height: target.height(),
            scale_factor: scene.scale,
            clear_color: color(iron_engine_core::scene::blend::window_clear(
                scene.background,
            )),
            instances: scene.instances,
            text: scene.text,
            overlay_instances: scene.overlay_instances,
            overlay_text: scene.overlay_text,
        };
        // A see-through background cannot be painted over the old pixels.
        let partial = on_screen && !self.is_see_through();
        let profiler = gpu.flat_profiler.as_ref().filter(|_| scene.profile_flat);
        // Only the changed region, when partial repaint is on; an offscreen
        // frame paints everything.
        let stats = match self.damage.as_mut().filter(|_| partial) {
            Some(damage) => iron_gpu_wgpu::encode_flat_frame_damaged(
                flat,
                target,
                damage,
                &mut gpu.primitives,
                Some(&mut gpu.text),
                profiler,
            ),
            None => {
                let mut stats = iron_gpu_wgpu::encode_flat_frame(
                    flat,
                    &mut gpu.primitives,
                    Some(&mut gpu.text),
                    profiler,
                );
                // The report says partial repaint is off.
                stats.flat_damage = iron_gpu_wgpu::FlatDamageState::Off;
                stats
            }
        };
        (FrameCommands::Wgpu(encoder), RenderPath::Flat, stats)
    }

    fn set_tiled_damage(&mut self, tiled: bool) {
        if let Some(r) = &mut self.ordered {
            if r.tiled_damage() != tiled {
                r.set_tiled_damage(tiled);
            }
        }
    }
}

pub(crate) fn render_ordered_scene(
    renderer: &mut Option<iron_gpu_wgpu::OrderedRenderer>,
    format: wgpu::TextureFormat,
    profiling: bool,
    all_scenes: bool,
    precision: iron_gpu_wgpu::IntermediatePrecision,
    memory: &iron_gpu_wgpu::GpuMemoryTracker,
    frame: iron_gpu_wgpu::OrderedFrame<'_>,
) -> bool {
    if !uses_ordered_executor(frame.commands, all_scenes) {
        // Keep the executor (pipelines, glyph atlas, scene digest)
        // for the next effect scene instead of rebuilding it. Effect scratch
        // is released; the composed scene still matches its digest because
        // the direct path never writes it.
        if let Some(renderer) = renderer {
            renderer.release_material_scratch();
        }
        return false;
    }
    if renderer
        .as_ref()
        // A parked executor comes back through `resize`; only a
        // new surface format needs a new one.
        .is_none_or(|r| {
            (r.is_direct() && r.viewport_size() != frame.size)
                || r.output_format() != format
                // The app chose another precision.
                || (!r.is_direct() && r.intermediate_precision() != precision)
        })
    {
        match iron_gpu_wgpu::OrderedRenderer::new_with_precision(
            frame.device,
            format,
            frame.size,
            256 * 1024 * 1024,
            memory.clone(),
            precision,
        ) {
            Ok(value) => *renderer = Some(value),
            Err(error) => {
                log_warn!("[iron-engine-ui] Material fallback: {error}");
                *renderer = Some(iron_gpu_wgpu::OrderedRenderer::new_direct_with_memory(
                    frame.device,
                    format,
                    memory.clone(),
                ));
            }
        }
    }
    if let Some(renderer) = renderer {
        if let Err(error) = renderer.resize(frame.device, frame.size) {
            log_warn!("[iron-engine-ui] Viewport material fallback: {error}");
            *renderer = iron_gpu_wgpu::OrderedRenderer::new_direct_with_memory(
                frame.device,
                format,
                memory.clone(),
            );
        }
        if profiling && renderer.gpu_profiling_supported().is_none() {
            // Eight query slots: with two frames in flight and the readback
            // one or more frames later, three slots skipped frames (etapa 13).
            if let Err(error) = renderer.enable_gpu_profiling(frame.device, frame.queue, 8) {
                log_warn!("[iron-engine-ui] GPU profiling unavailable: {error}");
            }
        }
        if let Err(error) = renderer.render(frame) {
            log_warn!("[iron-engine-ui] Ordered scene fallback: {error}");
            return false;
        }
    }
    true
}
