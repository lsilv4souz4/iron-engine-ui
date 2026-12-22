//! One frame of one window, from its paint commands to the screen.

use super::shown_frame::Look;
use super::*;
use crate::app::acquire_gate::AcquireGate;
use crate::app::frame_capture::FrameCapture;
use crate::app::telemetry::{timed, FrameWaits};
use iron_engine_core::core::telemetry::RenderPath;
use iron_gpu_wgpu::{CompositionStats, GpuFramePermit, GpuMemoryTracker, PaintCommand};

/// What a window wants drawn.
pub(crate) struct FrameScene<'a> {
    pub scale: f32,
    /// Linear RGB behind everything.
    pub background: [f32; 4],
    /// Every layer in order, for a scene with effects.
    pub commands: &'a [PaintCommand],
    pub instances: &'a [GpuPrimitiveInstance],
    pub text: &'a [TextDrawCommand],
    pub overlay_instances: &'a [GpuPrimitiveInstance],
    pub overlay_text: &'a [TextDrawCommand],
    /// Draw plain scenes through the ordered executor too.
    pub all_scenes: bool,
    /// Damage by tiles in the ordered executor.
    pub tiled: bool,
    pub precision: iron_gpu_wgpu::IntermediatePrecision,
    /// Measure flat frames on the GPU (the main window).
    pub profile_flat: bool,
}

/// What a frame that was drawn reports.
pub(crate) struct DrawnFrame {
    pub path: RenderPath,
    pub stats: CompositionStats,
    /// Its submission is followed to the end.
    pub submitted: bool,
    /// The executor of effects existed before this frame.
    pub had_executor: bool,
}

/// What came of [`WindowFrame::present`].
#[derive(Default)]
pub(crate) struct FrameReport {
    pub waits: FrameWaits,
    /// The surface was configured again instead of drawn, and why.
    pub reconfigured: Option<&'static str>,
    /// The frame must start over.
    pub redraw: bool,
    /// The window already shows this frame: nothing was drawn.
    pub unchanged: bool,
    pub drawn: Option<DrawnFrame>,
}

/// One frame of a window that is already laid out: the same steps for the
/// main window and the secondary ones.
pub(crate) struct WindowFrame<'a> {
    pub gpu: &'a mut RenderDevice,
    pub surface: &'a mut WindowSurface,
    pub capture: &'a mut FrameCapture,
    pub memory: &'a GpuMemoryTracker,
    pub diagnostics: &'a Option<UiDiagnostics>,
    pub window: WindowId,
    /// The host reads the GPU times of the window's frames.
    pub timed: bool,
}

impl WindowFrame<'_> {
    /// Takes the window's image, draws `scene` into it and presents it. The
    /// wait for the image (vsync, frame latency) is reported apart: it is not
    /// CPU work of the frame.
    pub(crate) fn present(
        mut self,
        permit: GpuFramePermit,
        gate: &mut AcquireGate,
        site: &str,
        scene: &FrameScene<'_>,
    ) -> FrameReport {
        let mut report = FrameReport::default();
        let known = self.shows_only(scene);
        let size = self.surface.size().unwrap_or_default();
        let look = || known.then(|| digest(scene, size));
        let Look::Draw(digest) = self.surface.shown().look(look) else {
            if let Some(d) = self.diagnostics {
                d.frame_unchanged(host_id(self.window));
            }
            self.surface.keep_turn();
            report.unchanged = true;
            return report;
        };
        // Without windows on the screen, a texture of the window's size
        // stands for its next image, and nothing is presented.
        let headless = crate::app::is_headless();
        let (start, wait) = if headless {
            let image = self.gpu.offscreen_image(size);
            let start = image.map_or(FrameStart::Unavailable, FrameStart::Ready);
            (start, std::time::Duration::ZERO)
        } else {
            self.surface.acquire(self.gpu, gate, site)
        };
        report.waits.acquire = wait;
        if let Some(d) = self.diagnostics {
            d.acquire_waited(host_id(self.window), wait);
        }
        let mut image = match start {
            FrameStart::Ready(image) => image,
            FrameStart::Reconfigured { reason, redraw } => {
                report.reconfigured = Some(reason);
                report.redraw = redraw;
                return report;
            }
            FrameStart::Unavailable => return report,
        };
        if headless {
            // A new texture holds nothing of the last frame: drawn whole.
            self.surface.invalidate_kept_frame();
        }
        report.drawn = Some(self.draw(permit, &mut image, scene));
        if !headless {
            let ((), wait) = timed(|| self.surface.present(self.gpu, image));
            report.waits.present = wait;
        }
        self.follow(&mut report.drawn);
        // A glyph that did not fit the atlas is missing: the next frame,
        // though the same, draws it.
        if report.drawn.as_ref().is_some_and(|d| d.submitted) && self.gpu.drew_all_text() {
            self.surface.shown().drawn(digest);
        }
        self.capture.after_present();
        if let Some(d) = self.diagnostics {
            d.present_called(host_id(self.window));
        }
        report
    }

    /// The frame is known from `scene` alone, so an equal one need not be
    /// drawn. Effects read textures that change by themselves, the debug tint
    /// is drawn over the scene, and a capture wants its frame.
    fn shows_only(&self, scene: &FrameScene<'_>) -> bool {
        !self.capture.waiting()
            && !self.surface.shows_damage()
            && !uses_ordered_executor(scene.commands, scene.all_scenes || scene.tiled)
    }

    /// Draws `scene` into a texture of `size` that is never presented, for a
    /// capture of a window that draws no frames.
    pub(crate) fn draw_offscreen(
        mut self,
        permit: GpuFramePermit,
        size: [u32; 2],
        scene: &FrameScene<'_>,
    ) {
        let Some(mut image) = self.gpu.offscreen_image(size) else {
            return;
        };
        let mut drawn = Some(self.draw(permit, &mut image, scene));
        self.follow(&mut drawn);
        // The swapchain image no longer holds the last frame painted.
        self.surface.invalidate_kept_frame();
    }

    fn draw(
        &mut self,
        permit: GpuFramePermit,
        image: &mut FrameImage,
        scene: &FrameScene<'_>,
    ) -> DrawnFrame {
        let had_executor = self.surface.has_executor();
        let profiling = self.diagnostics.is_some();
        let (mut commands, path, stats) =
            self.surface
                .record(self.gpu, self.memory, image, scene, profiling);
        if let Some(d) = self.diagnostics {
            d.composition(host_id(self.window), stats);
        }
        // The frame as drawn, before it is presented.
        self.capture.encode(self.gpu, &mut commands, image);
        self.gpu.submit(permit, commands);
        self.capture.after_submit();
        if let Some(d) = self.diagnostics {
            d.submitted(host_id(self.window));
        }
        DrawnFrame {
            path,
            stats,
            submitted: true,
            had_executor,
        }
    }

    /// The completion of the frame is looked at only once it was presented.
    fn follow(&self, drawn: &mut Option<DrawnFrame>) {
        let announce = self.timed
            || self.diagnostics.is_some()
            || self.capture.copying()
            || iron_engine_runtime::observe::global().is_enabled();
        let followed = self.gpu.follow_frames(announce);
        if let Some(drawn) = drawn {
            drawn.submitted = followed;
        }
    }
}

/// Hash of what a window of `size` shows of `scene`.
fn digest(scene: &FrameScene<'_>, size: [u32; 2]) -> u64 {
    iron_engine_core::scene::digest::FlatScene {
        layers: [
            (scene.instances, scene.text),
            (scene.overlay_instances, scene.overlay_text),
        ],
        background: scene.background,
        size,
        scale: scene.scale,
    }
    .digest()
}

impl WindowSurface {
    /// Draws `scene` into `image`: recorded for the submission with wgpu, at
    /// once with Direct3D 11.
    fn record(
        &mut self,
        gpu: &mut RenderDevice,
        memory: &GpuMemoryTracker,
        image: &mut FrameImage,
        scene: &FrameScene<'_>,
        profiling: bool,
    ) -> (FrameCommands, RenderPath, CompositionStats) {
        let recorded = match (self, gpu, image) {
            (Self::Wgpu(surface), RenderDevice::Wgpu(gpu), image) => {
                surface.record(gpu, memory, image, scene, profiling)
            }
            (_, RenderDevice::Direct3d11(gpu), FrameImage::Direct3d11(target)) => {
                let (path, stats) = gpu.draw(target, scene);
                (FrameCommands::Done, path, stats)
            }
            // The window's surface and image always come from the device.
            _ => (FrameCommands::Done, RenderPath::Flat, Default::default()),
        };
        for why in iron_engine_core::scene::shader_effect::take_refused_shaders() {
            log_warn!("[iron-engine-ui] {why}");
        }
        recorded
    }
}

/// Scenes with materials, transforms, effect groups or scoped paint need the ordered
/// executor; with `all_scenes` every non-empty scene uses it.
pub(crate) fn uses_ordered_executor(
    commands: &[iron_gpu_wgpu::PaintCommand],
    all_scenes: bool,
) -> bool {
    (all_scenes && !commands.is_empty())
        || commands.iter().any(|c| {
            matches!(
                c,
                iron_gpu_wgpu::PaintCommand::Material { .. }
                    | iron_gpu_wgpu::PaintCommand::ExternalTexture { .. }
                    | iron_gpu_wgpu::PaintCommand::Vector { .. }
                    | iron_gpu_wgpu::PaintCommand::Transform { .. }
                    | iron_gpu_wgpu::PaintCommand::Effects { .. }
                    | iron_gpu_wgpu::PaintCommand::ScopedPaint { .. }
            )
        })
}
