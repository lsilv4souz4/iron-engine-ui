//! One window at the GPU: its swapchain and what is kept between its frames.

use super::device::{WgpuDevice, WgpuOpened};
use super::frame_turn::{wait_turn, FrameTurn};
use super::shown_frame::ShownFrame;
use super::surface_config::{
    choose_surface_format, configure_surface, surface_extent_for, surface_matches, takes_copies,
};
use super::*;
use crate::app::acquire_gate::{log_slow_acquire, AcquireGate, AcquireOutcome};
use iron_gpu_wgpu::{FlatDamage, GpuTimingSample, OrderedRenderer};

/// The surface of one window. It lives as long as the window, with or without
/// a device: a lost device, a hidden or a suspended window only empty it.
#[derive(Default)]
pub(crate) struct WgpuSurface {
    /// The next image, taken right after a present while frames keep coming
    /// (see `pre_acquire`). Declared before `surface`: fields drop in order,
    /// and the image must go first.
    held: Option<wgpu::SurfaceTexture>,
    surface: Option<wgpu::Surface<'static>>,
    pub(super) turn: FrameTurn,
    /// The frame in the swapchain.
    pub(super) shown: ShownFrame,
    /// Kept without a surface, to make it again the same.
    config: Option<wgpu::SurfaceConfiguration>,
    /// The system takes the alpha of the frames.
    see_through: bool,
    /// Executor of scenes with effects, made by the first one.
    pub(super) ordered: Option<OrderedRenderer>,
    /// Partial repaint of flat frames, when on.
    pub(super) damage: Option<FlatDamage>,
}

/// Partial repaint state, with the debug tint from `IRON_SHOW_DAMAGE`.
fn new_flat_damage() -> FlatDamage {
    let mut damage = FlatDamage::new().with_light_frames_direct(true);
    damage.set_show_damage(std::env::var_os("IRON_SHOW_DAMAGE").is_some_and(|v| v == "1"));
    damage
}

impl WgpuSurface {
    pub(crate) fn new(partial_repaint: bool) -> Self {
        Self {
            damage: partial_repaint.then(new_flat_damage),
            ..Self::default()
        }
    }

    /// The window has a swapchain.
    pub(crate) fn is_open(&self) -> bool {
        self.surface.is_some()
    }

    /// Size the frames are drawn at, in pixels.
    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        self.config.as_ref().map(|c| [c.width, c.height])
    }

    pub(super) fn format(&self) -> Option<wgpu::TextureFormat> {
        self.config.as_ref().map(|c| c.format)
    }

    pub(super) fn color_space(&self) -> Option<wgpu::SurfaceColorSpace> {
        self.config.as_ref().map(|c| c.color_space)
    }

    pub(crate) fn is_see_through(&self) -> bool {
        self.see_through
    }

    /// Bytes per pixel of a swapchain image (4, or 8 with EDR).
    pub(crate) fn bytes_per_pixel(&self) -> u32 {
        self.format()
            .and_then(|f| f.block_copy_size(None))
            .unwrap_or(4)
    }

    /// Frames can be copied through the GPU.
    pub(crate) fn copies_frames(&self) -> bool {
        self.config
            .as_ref()
            .is_some_and(|c| c.usage.contains(wgpu::TextureUsages::COPY_SRC))
    }

    /// The main window's first surface, made with the device. `false` when it
    /// could not be configured: such a surface must not be acquired.
    pub(crate) fn adopt(&mut self, opened: &mut WgpuOpened, request: &SurfaceRequest) -> bool {
        let Some(surface) = opened.surface.take() else {
            return false;
        };
        let cap = surface.get_capabilities(&opened.adapter);
        let format = choose_surface_format(&cap, request.extended_range);
        if request.extended_range {
            log_info!(
                "[iron-engine-ui] EDR requested; surface {:?} in {:?}",
                format.0,
                format.1
            );
        }
        self.configure_first(&opened.device, surface, &cap, format, request)
    }

    /// The surface of a window opened after the device, in the format the
    /// device's pipelines were made for. One that could not be configured is
    /// not kept: it comes back on the window's next resize or visibility
    /// change.
    pub(crate) fn open(
        &mut self,
        gpu: &WgpuDevice,
        window: Arc<Window>,
        request: &SurfaceRequest,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let surface = gpu.instance.create_surface(window)?;
        let cap = surface.get_capabilities(&gpu.adapter);
        let format = if supports(&cap, gpu.format, gpu.color_space) {
            (gpu.format, gpu.color_space)
        } else {
            choose_surface_format(&cap, false)
        };
        self.configure_first(&gpu.device, surface, &cap, format, request);
        Ok(())
    }

    fn configure_first(
        &mut self,
        device: &wgpu::Device,
        surface: wgpu::Surface<'static>,
        cap: &wgpu::SurfaceCapabilities,
        (format, color_space): (wgpu::TextureFormat, wgpu::SurfaceColorSpace),
        request: &SurfaceRequest,
    ) -> bool {
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        // Partial repaint copies its persistent frame to the window.
        if self.damage.is_some() && takes_copies(cap) {
            usage |= wgpu::TextureUsages::COPY_DST;
        }
        // Frames a test driver can copy.
        if request.copy_frames && cap.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let see_through = request
            .see_through
            .then(|| see_through_mode(&cap.alpha_modes))
            .flatten();
        self.see_through = see_through.is_some();
        let alpha_mode = see_through
            .or_else(|| cap.alpha_modes.first().copied())
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);
        let [width, height] = request.size;
        let (width, height) = surface_extent_for(device, width, height);
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: request.frames_in_flight.min(2),
            alpha_mode,
            view_formats: vec![],
            color_space,
        };
        let ready = !request.configure || configure_surface(device, &surface, &config).is_ok();
        self.held = None;
        self.shown.forget();
        self.surface = ready.then_some(surface);
        self.config = Some(config);
        ready
    }

    /// A new device was installed: the next surface uses its format.
    pub(crate) fn follow(&mut self, gpu: &WgpuDevice) {
        if let Some(config) = &mut self.config {
            config.format = gpu.format;
            config.color_space = gpu.color_space;
        }
    }

    /// Fits the swapchain to the window; `true` when it changed.
    pub(crate) fn resize(&mut self, gpu: &WgpuDevice, width: u32, height: u32) -> bool {
        let (Some(surface), Some(config)) = (&self.surface, &mut self.config) else {
            return false;
        };
        // A window over the device's texture limit gets the surface the
        // device can make.
        let (width, height) = surface_extent_for(&gpu.device, width, height);
        if config.width == width && config.height == height {
            return false;
        }
        // A held image belongs to the old size.
        self.held = None;
        self.shown.forget();
        config.width = width;
        config.height = height;
        // A failure is caught by the frame (`surface_matches`).
        let _ = configure_surface(&gpu.device, surface, config);
        true
    }

    /// Makes the swapchain of a window that had one again; `Ok(false)` when
    /// there is nothing to make.
    pub(crate) fn reopen(
        &mut self,
        gpu: &WgpuDevice,
        window: &Arc<Window>,
    ) -> Result<bool, String> {
        if self.surface.is_some() {
            return Ok(false);
        }
        let Some(config) = &mut self.config else {
            return Ok(false);
        };
        self.surface = Some(restore_surface(gpu, window, config)?);
        self.held = None;
        self.shown.forget();
        Ok(true)
    }

    /// Configures the surface again as it was (the display scale changed).
    pub(crate) fn reconfigure(&mut self, gpu: &WgpuDevice) {
        self.held = None;
        self.shown.forget();
        if let (Some(surface), Some(config)) = (&self.surface, &self.config) {
            // A failure is caught by the frame, which refuses an image the
            // configuration does not describe.
            let _ = configure_surface(&gpu.device, surface, config);
        }
    }

    /// Gives the swapchain back (hidden or suspended window).
    pub(crate) fn close(&mut self) {
        self.held = None;
        self.shown.forget();
        self.surface = None;
        self.turn = FrameTurn::default();
    }

    /// Drops everything made by the device, which is going away.
    pub(crate) fn release_device(&mut self) {
        self.close();
        self.ordered = None;
        // The persistent frame is a texture of the old device; the next
        // frame of the new one draws it again whole.
        self.invalidate_kept_frame();
    }

    /// A window going hidden (minimized, occluded, zero size, Android in the
    /// background or recreating its surface on rotation) keeps its executor's
    /// compiled pipelines and gives back the window-sized targets
    /// (`OrderedRenderer::park`); coming back only recreates the targets.
    /// Without a device, or if the targets cannot shrink, the executor is
    /// dropped.
    pub(crate) fn park(&mut self, gpu: Option<&WgpuDevice>) {
        let parked = match (self.ordered.as_mut(), gpu) {
            (Some(r), Some(gpu)) => r.park(&gpu.device),
            (None, _) => true,
            _ => false,
        };
        if !parked {
            self.ordered = None;
        }
    }

    /// Gives back scratch targets: all of them, or those the last frame did
    /// not use.
    pub(crate) fn release_scratch(&mut self, all: bool) {
        if let Some(renderer) = &mut self.ordered {
            if all {
                renderer.release_material_scratch();
            } else {
                renderer.release_idle_scratch();
            }
        }
    }

    /// Scratch targets of the effects, in bytes.
    pub(crate) fn effect_bytes(&self) -> u64 {
        self.ordered
            .as_ref()
            .map_or(0, OrderedRenderer::allocated_material_bytes)
    }

    /// The persistent frame of partial repaint, in bytes.
    pub(crate) fn kept_frame_bytes(&self) -> u64 {
        self.damage.as_ref().map_or(0, FlatDamage::retained_bytes)
    }

    /// Flat frames repaint only what changed.
    pub(crate) fn partial_repaint(&self) -> bool {
        self.damage.is_some()
    }

    /// Tints the region each flat frame repainted (debug).
    pub(crate) fn set_show_damage(&mut self, show: bool) {
        if let Some(damage) = &mut self.damage {
            damage.set_show_damage(show);
        }
    }

    /// The image has more than the scene: the tint of what was repainted.
    pub(super) fn shows_damage(&self) -> bool {
        self.damage.as_ref().is_some_and(FlatDamage::shows_damage)
    }

    /// Turns partial repaint on or off; the next frame is drawn whole.
    pub(crate) fn set_partial_repaint(&mut self, on: bool, gpu: Option<&WgpuDevice>) {
        self.damage = on.then(new_flat_damage);
        let (true, Some(gpu), Some(surface), Some(config)) =
            (on, gpu, &self.surface, &mut self.config)
        else {
            return;
        };
        if config.usage.contains(wgpu::TextureUsages::COPY_DST)
            || !takes_copies(&surface.get_capabilities(&gpu.adapter))
        {
            return;
        }
        // An image held from the surface is let go before the surface is
        // configured again (as on resize): configuring with it still held
        // stopped every later frame on DX12.
        self.held = None;
        self.shown.forget();
        // Kept in the config even when the configure fails: the frame then
        // refuses the image without copies and configures again.
        config.usage |= wgpu::TextureUsages::COPY_DST;
        let _ = configure_surface(&gpu.device, surface, config);
    }

    /// Gives the persistent frame back: the next flat frame is drawn whole.
    pub(crate) fn invalidate_kept_frame(&mut self) {
        if let Some(damage) = &mut self.damage {
            damage.invalidate();
        }
    }

    /// The next image was taken ahead of its frame.
    pub(crate) fn holds_image(&self) -> bool {
        self.held.is_some()
    }

    /// Takes the next image now, for the frame to come; the time it blocked.
    pub(crate) fn hold_next(&mut self, gate: &mut AcquireGate) -> Option<std::time::Duration> {
        let surface = self.surface.as_ref()?;
        // The event loop waits for the turn of the window instead.
        if iron_gpu_d3d11::wgpu_frame_signal(surface).is_some() {
            return None;
        }
        let (acquired, wait) = take_image(surface, gate, "pre-acquire");
        if let wgpu::CurrentSurfaceTexture::Success(t)
        | wgpu::CurrentSurfaceTexture::Suboptimal(t) = acquired
        {
            self.held = Some(t);
        }
        Some(wait)
    }

    /// Signaled when the window takes another frame (Direct3D 12).
    pub(super) fn frame_signal(&self) -> Option<isize> {
        self.surface
            .as_ref()
            .and_then(iron_gpu_d3d11::wgpu_frame_signal)
    }

    /// The image of this frame (the held one, if it still fits) and the time
    /// the swapchain blocked.
    pub(super) fn acquire(
        &mut self,
        gpu: &WgpuDevice,
        gate: &mut AcquireGate,
        site: &str,
    ) -> (FrameStart, std::time::Duration) {
        let (Some(surface), Some(config)) = (&self.surface, &self.config) else {
            return (FrameStart::Unavailable, Default::default());
        };
        let held = self
            .held
            .take()
            .filter(|t| t.texture.width() == config.width && t.texture.height() == config.height);
        let (acquired, wait) = match held {
            Some(t) => {
                gate.note(AcquireOutcome::Acquired, crate::HostInstant::now());
                (wgpu::CurrentSurfaceTexture::Success(t), Default::default())
            }
            None => {
                let signal = iron_gpu_d3d11::wgpu_frame_signal(surface);
                let turn = self.turn.spend();
                let waited = match signal.filter(|_| !turn) {
                    Some(signal) => wait_turn(signal, gate, site),
                    None => (true, Default::default()),
                };
                if !waited.0 {
                    return (FrameStart::Unavailable, waited.1);
                }
                let (acquired, wait) = take_image(surface, gate, site);
                (acquired, wait + waited.1)
            }
        };
        let reason = match acquired {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                if surface_matches(&t.texture, config) {
                    return (FrameStart::Ready(FrameImage::Screen(t)), wait);
                }
                // The image of a configure that failed (or of the size
                // before it) is not drawn: configured again, the frame
                // starts over.
                drop(t);
                "mismatch"
            }
            wgpu::CurrentSurfaceTexture::Lost => "lost",
            wgpu::CurrentSurfaceTexture::Outdated => "outdated",
            _ => return (FrameStart::Unavailable, wait),
        };
        let configured = configure_surface(&gpu.device, surface, config).is_ok();
        self.invalidate_kept_frame();
        // After a mismatch, only a configure that worked is worth a frame.
        let redraw = configured || reason != "mismatch";
        (FrameStart::Reconfigured { reason, redraw }, wait)
    }

    /// Creation times of the pipelines made since the last call.
    pub(crate) fn take_creation_timings(&mut self) -> Vec<iron_gpu_wgpu::PipelineTiming> {
        self.ordered
            .as_mut()
            .map(OrderedRenderer::take_creation_timings)
            .unwrap_or_default()
    }

    /// GPU times of this window's effect frames that completed.
    pub(crate) fn drain_gpu_samples(&self) -> Vec<GpuTimingSample> {
        self.ordered
            .as_ref()
            .map(OrderedRenderer::drain_gpu_samples)
            .unwrap_or_default()
    }

    pub(crate) fn gpu_profile_counters(&self) -> Option<iron_gpu_wgpu::GpuProfileCounters> {
        self.ordered
            .as_ref()
            .and_then(OrderedRenderer::gpu_profile_counters)
    }

    /// The executor of effects exists.
    pub(super) fn has_executor(&self) -> bool {
        self.ordered.is_some()
    }

    /// The configuration, as the telemetry reports it.
    pub(crate) fn describe(
        &self,
        gpu: &WgpuDevice,
        max_frames_in_flight: u32,
    ) -> Option<iron_engine_core::core::telemetry::TelemetrySurface> {
        let (surface, config) = (self.surface.as_ref()?, self.config.as_ref()?);
        Some(iron_engine_core::core::telemetry::TelemetrySurface {
            format: format!("{:?}", config.format),
            present_mode: format!("{:?}", config.present_mode),
            alpha_mode: format!("{:?}", config.alpha_mode),
            desired_maximum_frame_latency: config.desired_maximum_frame_latency,
            max_frames_in_flight,
            present_modes_available: surface
                .get_capabilities(&gpu.adapter)
                .present_modes
                .iter()
                .map(|mode| format!("{mode:?}"))
                .collect(),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_kept_frame(damage: FlatDamage) -> Self {
        Self {
            damage: Some(damage),
            ..Self::default()
        }
    }
}

/// Takes the next image of `surface`, records the attempt in `gate` and logs
/// it when it was slow.
fn take_image(
    surface: &wgpu::Surface<'static>,
    gate: &mut AcquireGate,
    site: &str,
) -> (wgpu::CurrentSurfaceTexture, std::time::Duration) {
    let (acquired, wait) = crate::app::telemetry::timed(|| surface.get_current_texture());
    let (status, outcome) = status_of(&acquired);
    log_slow_acquire(site, wait, status);
    if let Some(outcome) = outcome {
        gate.note(outcome, crate::HostInstant::now());
    }
    (acquired, wait)
}

/// The log name of a status and what the gate makes of it.
fn status_of(acquired: &wgpu::CurrentSurfaceTexture) -> (&'static str, Option<AcquireOutcome>) {
    use wgpu::CurrentSurfaceTexture as Status;
    match acquired {
        Status::Success(_) => ("success", Some(AcquireOutcome::Acquired)),
        Status::Suboptimal(_) => ("suboptimal", Some(AcquireOutcome::Acquired)),
        Status::Timeout => ("timeout", Some(AcquireOutcome::Failed)),
        Status::Occluded => ("occluded", Some(AcquireOutcome::Failed)),
        Status::Validation => ("validation", Some(AcquireOutcome::Failed)),
        // These two configure the surface again and redraw at once.
        Status::Outdated => ("outdated", None),
        Status::Lost => ("lost", None),
    }
}

/// How a surface that can show what is behind its window takes the alpha
/// (Metal names its premultiplied layers "post multiplied").
fn see_through_mode(offered: &[wgpu::CompositeAlphaMode]) -> Option<wgpu::CompositeAlphaMode> {
    [
        wgpu::CompositeAlphaMode::PreMultiplied,
        wgpu::CompositeAlphaMode::PostMultiplied,
    ]
    .into_iter()
    .find(|mode| offered.contains(mode))
}

/// The surface can be configured with this format and color space.
pub(super) fn supports(
    cap: &wgpu::SurfaceCapabilities,
    format: wgpu::TextureFormat,
    color_space: wgpu::SurfaceColorSpace,
) -> bool {
    match color_space.to_color_spaces() {
        Some(spaces) => cap.color_spaces(format).contains(spaces),
        None => cap.formats.contains(&format),
    }
}

fn restore_surface(
    gpu: &WgpuDevice,
    window: &Arc<Window>,
    config: &mut wgpu::SurfaceConfiguration,
) -> Result<wgpu::Surface<'static>, String> {
    let surface = gpu
        .instance
        .create_surface(window.clone())
        .map_err(|e| e.to_string())?;
    let cap = surface.get_capabilities(&gpu.adapter);
    // The format and, with EDR, the color space must stay the same: the
    // pipelines were already created for them.
    if !supports(&cap, config.format, config.color_space) {
        return Err("Surface format or color space incompatible with the existing pipeline".into());
    }
    let size = surface_size(window);
    (config.width, config.height) = surface_extent_for(&gpu.device, size.width, size.height);
    if !cap.alpha_modes.contains(&config.alpha_mode) {
        config.alpha_mode = *cap.alpha_modes.first().ok_or("no alpha mode")?;
    }
    configure_surface(&gpu.device, &surface, config)?;
    Ok(surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window opened after the device takes the format the pipelines were
    /// made for (with EDR it is not the first one its display lists).
    #[test]
    fn a_later_window_can_take_the_format_of_the_device() {
        let float = wgpu::TextureFormat::Rgba16Float;
        let cap = wgpu::SurfaceCapabilities {
            formats: vec![wgpu::TextureFormat::Bgra8UnormSrgb, float],
            format_capabilities: vec![wgpu::SurfaceFormatCapabilities {
                format: float,
                color_spaces: wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
            }],
            present_modes: vec![],
            alpha_modes: vec![wgpu::CompositeAlphaMode::Opaque],
            usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
        };
        let edr = wgpu::SurfaceColorSpace::ExtendedSrgbLinear;
        assert!(supports(&cap, float, edr));
        let srgb = wgpu::TextureFormat::Bgra8UnormSrgb;
        assert!(supports(&cap, srgb, wgpu::SurfaceColorSpace::Auto));
        assert!(!supports(&cap, srgb, edr));
    }

    /// A window without a device: nothing to draw into and nothing held.
    #[test]
    fn a_window_without_a_device_has_no_surface() {
        let mut surface = WgpuSurface::new(true);
        assert!(surface.partial_repaint());
        surface.park(None);
        surface.release_scratch(true);
        surface.release_device();
        surface.set_partial_repaint(false, None);
        assert!(!surface.partial_repaint());
        assert!(!surface.is_open() && !surface.holds_image());
        assert_eq!(surface.size(), None);
        assert_eq!(surface.effect_bytes() + surface.kept_frame_bytes(), 0);
    }
}
