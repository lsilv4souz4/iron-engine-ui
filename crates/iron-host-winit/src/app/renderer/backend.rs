//! The one renderer in use behind the types the host knows. Only the chosen
//! one is opened: the other costs no device, shader or system library.

use super::direct3d11::{self, DirectDevice, DirectSurface};
use super::*;
use crate::app::acquire_gate::AcquireGate;
use iron_engine_core::core::telemetry::{TelemetryGpu, TelemetrySurface};
use iron_gpu_wgpu::{
    GpuFrameGovernor, GpuMemoryTracker, GpuProfileCounters, GpuTimingSample, OsMemoryBudgetPolicy,
    PipelineTiming,
};
use std::time::Duration;

/// What the event-loop thread prepares for the worker that opens the device.
#[derive(Debug)]
pub(crate) enum DeviceSeed {
    Wgpu(Box<WgpuSeed>),
    Direct3d11,
}

impl DeviceSeed {
    /// Must run on the event-loop thread. `None` while `api` needs a window
    /// and there is none: wgpu chooses the adapter by what it can show.
    /// `see_through`: windows may have a system material behind them.
    pub(crate) fn new(
        window: Option<Arc<Window>>,
        api: GraphicsApi,
        see_through: bool,
    ) -> Option<Result<Self, String>> {
        match direct3d11::usable(api) {
            GraphicsApi::Direct3d11 => Some(Ok(Self::Direct3d11)),
            GraphicsApi::Wgpu => {
                Some(WgpuSeed::new(window?, see_through).map(|seed| Self::Wgpu(Box::new(seed))))
            }
        }
    }

    /// The device opens before there is a window.
    pub(crate) fn needs_no_window(api: GraphicsApi) -> bool {
        direct3d11::usable(api) == GraphicsApi::Direct3d11
    }
}

/// An open device not installed in the host yet.
#[derive(Debug)]
pub(crate) enum OpenedDevice {
    Wgpu(Box<WgpuOpened>),
    Direct3d11(Box<DirectDevice>),
}

impl OpenedDevice {
    /// Class of the adapter; never a machine name.
    pub(crate) fn profile(&self) -> iron_platform::GpuProfile {
        match self {
            Self::Wgpu(opened) => opened.profile(),
            Self::Direct3d11(device) => device.profile(),
        }
    }

    /// The adapter and the device, as the telemetry reports them.
    pub(crate) fn describe(&self, class: String) -> TelemetryGpu {
        match self {
            Self::Wgpu(opened) => opened.describe(class),
            Self::Direct3d11(device) => device.describe(class),
        }
    }

    /// Makes what every frame needs (see [`WgpuOpened::install`]). Direct3D 11
    /// comes ready from the worker, and its swapchain bounds the frames, so
    /// nothing follows its submissions.
    pub(crate) fn install(
        self,
        surface: &WindowSurface,
        memory: &GpuMemoryTracker,
        profiling: bool,
        pipelines_ready: impl FnOnce(),
        budget: Option<(GpuFrameGovernor, OsMemoryBudgetPolicy)>,
        wake: impl Fn() + Send + 'static,
    ) -> Result<RenderDevice, String> {
        match (self, surface) {
            (Self::Wgpu(opened), WindowSurface::Wgpu(surface)) => opened
                .install(surface, memory, profiling, pipelines_ready, budget, wake)
                .map(|device| RenderDevice::Wgpu(Box::new(device))),
            (Self::Direct3d11(device), _) => {
                pipelines_ready();
                Ok(RenderDevice::Direct3d11(device))
            }
            (Self::Wgpu(_), _) => Err("the main window has no surface".into()),
        }
    }
}

/// The device every window draws with.
pub(crate) enum RenderDevice {
    Wgpu(Box<WgpuDevice>),
    Direct3d11(Box<DirectDevice>),
}

impl RenderDevice {
    pub(crate) fn api(&self) -> GraphicsApi {
        match self {
            Self::Wgpu(_) => GraphicsApi::Wgpu,
            Self::Direct3d11(_) => GraphicsApi::Direct3d11,
        }
    }

    fn wgpu(&self) -> Option<&WgpuDevice> {
        match self {
            Self::Wgpu(device) => Some(device),
            Self::Direct3d11(_) => None,
        }
    }

    #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
    /// The device to compile shaders ahead on, where that pays off.
    pub(crate) fn shader_warm_up(&self) -> Option<wgpu::Device> {
        self.wgpu().and_then(WgpuDevice::shader_warm_up)
    }

    #[cfg(feature = "wgpu")]
    /// The device itself, for an app that draws on it: only wgpu's.
    pub(crate) fn context(&self) -> Option<iron_gpu_wgpu::GpuContext> {
        self.wgpu().map(WgpuDevice::context)
    }

    /// The adapter the system charges this process's GPU memory to.
    pub(crate) fn adapter_id(&self) -> crate::platform::GpuAdapterId {
        match self {
            Self::Wgpu(device) => device.adapter_id(),
            Self::Direct3d11(device) => crate::platform::GpuAdapterId {
                vendor: device.adapter().vendor,
                device: device.adapter().device,
            },
        }
    }

    /// The device stopped working and must be opened again.
    pub(crate) fn is_failed(&self) -> bool {
        match self {
            Self::Wgpu(device) => device.is_failed(),
            Self::Direct3d11(device) => device.is_failed(),
        }
    }

    pub(crate) fn refresh_memory_budget(&self) {
        if let Some(device) = self.wgpu() {
            device.refresh_memory_budget();
        }
    }

    /// Submits one admitted frame. Direct3D 11 already has its commands.
    pub(super) fn submit(&self, permit: iron_gpu_wgpu::GpuFramePermit, commands: FrameCommands) {
        if let (Self::Wgpu(device), FrameCommands::Wgpu(encoder)) = (self, commands) {
            device.submit(permit, encoder);
        }
    }

    /// After the frame was presented: follows it until the GPU finished it;
    /// `false` when that cannot be done. `announce` wakes the host then.
    pub(super) fn follow_frames(&self, announce: bool) -> bool {
        match self {
            Self::Wgpu(device) => device.follow_frames(announce),
            Self::Direct3d11(device) => !device.is_failed(),
        }
    }

    /// `None` when the texture could not be made.
    pub(super) fn offscreen_image(&self, size: [u32; 2]) -> Option<FrameImage> {
        match self {
            Self::Wgpu(device) => Some(device.offscreen_image(size)),
            Self::Direct3d11(device) => device
                .offscreen(size)
                .map(|target| FrameImage::Direct3d11(Box::new(target))),
        }
    }

    /// Every glyph of the last frame fit the atlas.
    pub(super) fn drew_all_text(&self) -> bool {
        match self {
            Self::Wgpu(device) => device.drew_all_text(),
            Self::Direct3d11(device) => device.drew_all_text(),
        }
    }

    /// Buffers a past peak left oversized shrink to the last frame.
    pub(crate) fn release_idle_capacity(&mut self) {
        match self {
            Self::Wgpu(device) => device.release_idle_capacity(),
            Self::Direct3d11(device) => device.release_idle_capacity(),
        }
    }

    /// Gives back to the system what was freed. No wait.
    pub(crate) fn collect_freed(&self) {
        match self {
            Self::Wgpu(device) => device.collect_freed(),
            Self::Direct3d11(device) => device.collect_freed(),
        }
    }

    /// The compiled pipelines to keep for the next run, under their key.
    pub(crate) fn pipeline_cache(&self) -> Option<(String, Vec<u8>)> {
        self.wgpu()?.pipeline_cache()
    }

    /// Creation times of the pipelines every frame needs. The shaders of
    /// Direct3D 11 come compiled.
    pub(crate) fn creation_timings(&self) -> Vec<PipelineTiming> {
        self.wgpu()
            .map(|device| device.creation_timings().into())
            .unwrap_or_default()
    }

    /// Whether GPU time can be measured.
    pub(crate) fn timing_support(&self) -> TimingSupport {
        match self {
            Self::Wgpu(device) => device.timing_support(),
            Self::Direct3d11(_) => TimingSupport {
                supported: false,
                reason: Some("the Direct3D 11 renderer does not time its passes".into()),
            },
        }
    }

    /// GPU times of flat frames that completed.
    pub(crate) fn drain_gpu_samples(&self) -> Vec<GpuTimingSample> {
        self.wgpu()
            .map(WgpuDevice::drain_gpu_samples)
            .unwrap_or_default()
    }

    pub(crate) fn gpu_profile_counters(&self) -> Option<GpuProfileCounters> {
        self.wgpu()?.gpu_profile_counters()
    }
}

/// The surface of one window. It lives as long as the window, with or without
/// a device: a lost device, a hidden or a suspended window only empty it.
pub(crate) enum WindowSurface {
    Wgpu(Box<WgpuSurface>),
    /// `partial_repaint` is what the app asked for: Direct3D 11 draws every
    /// frame whole.
    Direct3d11 {
        surface: Box<DirectSurface>,
        partial_repaint: bool,
    },
}

impl WindowSurface {
    #[cfg(feature = "wgpu")]
    pub(crate) fn new(partial_repaint: bool) -> Self {
        Self::Wgpu(Box::new(WgpuSurface::new(partial_repaint)))
    }

    #[cfg(not(feature = "wgpu"))]
    pub(crate) fn new(partial_repaint: bool) -> Self {
        Self::Direct3d11 {
            surface: Box::default(),
            partial_repaint,
        }
    }

    /// Becomes a surface of `api`, empty when it was of the other one.
    fn turn_into(&mut self, api: GraphicsApi) {
        let partial_repaint = self.partial_repaint();
        match (&self, api) {
            (Self::Wgpu(_), GraphicsApi::Direct3d11) => {
                *self = Self::Direct3d11 {
                    surface: Box::default(),
                    partial_repaint,
                }
            }
            (Self::Direct3d11 { .. }, GraphicsApi::Wgpu) => *self = Self::new(partial_repaint),
            _ => {}
        }
    }

    /// The window has a swapchain.
    pub(crate) fn is_open(&self) -> bool {
        match self {
            Self::Wgpu(surface) => surface.is_open(),
            Self::Direct3d11 { surface, .. } => surface.is_open(),
        }
    }

    /// Size the frames are drawn at, in pixels.
    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        match self {
            Self::Wgpu(surface) => surface.size(),
            Self::Direct3d11 { surface, .. } => surface.size(),
        }
    }

    /// The frame the window shows.
    pub(super) fn shown(&mut self) -> &mut super::shown_frame::ShownFrame {
        match self {
            Self::Wgpu(surface) => &mut surface.shown,
            Self::Direct3d11 { surface, .. } => &mut surface.shown,
        }
    }

    /// Bytes per pixel of a swapchain image (4, or 8 with EDR).
    pub(crate) fn bytes_per_pixel(&self) -> u32 {
        match self {
            Self::Wgpu(surface) => surface.bytes_per_pixel(),
            Self::Direct3d11 { surface, .. } => surface.bytes_per_pixel(),
        }
    }

    /// The window may be on another display, or its range may have changed;
    /// `true` when it has to be drawn again. A wgpu surface keeps the range it
    /// was made with. After a `moved` window that stayed on its display there
    /// is nothing to look at.
    pub(crate) fn follow_display(&mut self, window: &Window, moved: bool) -> bool {
        match self {
            Self::Wgpu(_) => false,
            Self::Direct3d11 { surface, .. } => surface.follow_display(window, moved),
        }
    }

    /// The system shows what is behind the window where a frame's alpha says.
    pub(crate) fn is_see_through(&self) -> bool {
        match self {
            Self::Wgpu(surface) => surface.is_see_through(),
            Self::Direct3d11 { surface, .. } => surface.is_see_through(),
        }
    }

    /// Frames can be copied through the GPU.
    pub(crate) fn copies_frames(&self) -> bool {
        match self {
            Self::Wgpu(surface) => surface.copies_frames(),
            Self::Direct3d11 { surface, .. } => surface.is_open(),
        }
    }

    /// The main window's first surface, made with the device. `false` when it
    /// could not be configured: such a surface must not be acquired.
    pub(crate) fn adopt(
        &mut self,
        opened: &mut OpenedDevice,
        window: &Arc<Window>,
        request: &SurfaceRequest,
    ) -> bool {
        match opened {
            OpenedDevice::Wgpu(opened) => {
                self.turn_into(GraphicsApi::Wgpu);
                match self {
                    Self::Wgpu(surface) => surface.adopt(opened, request),
                    Self::Direct3d11 { .. } => false,
                }
            }
            OpenedDevice::Direct3d11(device) => {
                self.turn_into(GraphicsApi::Direct3d11);
                let Self::Direct3d11 { surface, .. } = self else {
                    return false;
                };
                let made = surface.open(device, window, request);
                if let Err(error) = &made {
                    log_warn!("[iron-engine-ui] Window surface: {error}");
                }
                made.is_ok()
            }
        }
    }

    /// The surface of a window opened after the device. One that could not be
    /// configured is not kept: it comes back on the window's next resize or
    /// visibility change.
    pub(crate) fn open(
        &mut self,
        gpu: &RenderDevice,
        window: Arc<Window>,
        request: &SurfaceRequest,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.turn_into(gpu.api());
        match (self, gpu) {
            (Self::Wgpu(surface), RenderDevice::Wgpu(gpu)) => surface.open(gpu, window, request),
            (Self::Direct3d11 { surface, .. }, RenderDevice::Direct3d11(gpu)) => {
                Ok(surface.open(gpu, &window, request)?)
            }
            _ => Ok(()),
        }
    }

    /// A new device was installed: the next surface is made for it.
    pub(crate) fn follow(&mut self, gpu: &RenderDevice) {
        self.turn_into(gpu.api());
        if let (Self::Wgpu(surface), RenderDevice::Wgpu(gpu)) = (self, gpu) {
            surface.follow(gpu);
        }
    }

    /// Fits the swapchain to the window; `true` when it changed.
    pub(crate) fn resize(&mut self, gpu: &RenderDevice, width: u32, height: u32) -> bool {
        match (self, gpu) {
            (Self::Wgpu(surface), RenderDevice::Wgpu(gpu)) => surface.resize(gpu, width, height),
            (Self::Direct3d11 { surface, .. }, RenderDevice::Direct3d11(gpu)) => {
                surface.resize(gpu, [width, height])
            }
            _ => false,
        }
    }

    /// Makes the swapchain of a window that had one again; `Ok(false)` when
    /// there is nothing to make.
    pub(crate) fn reopen(
        &mut self,
        gpu: &RenderDevice,
        window: &Arc<Window>,
    ) -> Result<bool, String> {
        match (self, gpu) {
            (Self::Wgpu(surface), RenderDevice::Wgpu(gpu)) => surface.reopen(gpu, window),
            (Self::Direct3d11 { surface, .. }, RenderDevice::Direct3d11(gpu)) => {
                surface.reopen(gpu, window)
            }
            _ => Ok(false),
        }
    }

    /// Configures the surface again as it was (the display scale changed).
    /// Direct3D 11 only depends on the size, which `resize` follows.
    pub(crate) fn reconfigure(&mut self, gpu: &RenderDevice) {
        if let (Self::Wgpu(surface), RenderDevice::Wgpu(gpu)) = (self, gpu) {
            surface.reconfigure(gpu);
        }
    }

    /// Gives the swapchain back (hidden or suspended window).
    pub(crate) fn close(&mut self) {
        match self {
            Self::Wgpu(surface) => surface.close(),
            Self::Direct3d11 { surface, .. } => surface.close(),
        }
    }

    /// Drops everything made by the device, which is going away.
    pub(crate) fn release_device(&mut self) {
        match self {
            Self::Wgpu(surface) => surface.release_device(),
            Self::Direct3d11 { surface, .. } => surface.close(),
        }
    }

    /// A window going hidden gives back the window-sized targets and keeps
    /// what is slow to make again.
    pub(crate) fn park(&mut self, gpu: Option<&RenderDevice>) {
        match self {
            Self::Wgpu(surface) => surface.park(gpu.and_then(RenderDevice::wgpu)),
            Self::Direct3d11 { surface, .. } => surface.release_surfaces(true),
        }
    }

    /// Gives back scratch targets: all of them, or those the last frame did
    /// not use.
    pub(crate) fn release_scratch(&mut self, all: bool) {
        match self {
            Self::Wgpu(surface) => surface.release_scratch(all),
            Self::Direct3d11 { surface, .. } => surface.release_surfaces(all),
        }
    }

    /// Scratch targets of the effects, in bytes.
    pub(crate) fn effect_bytes(&self) -> u64 {
        match self {
            Self::Wgpu(surface) => surface.effect_bytes(),
            Self::Direct3d11 { surface, .. } => surface.effect_bytes(),
        }
    }

    /// The persistent frame of partial repaint, in bytes.
    pub(crate) fn kept_frame_bytes(&self) -> u64 {
        match self {
            Self::Wgpu(surface) => surface.kept_frame_bytes(),
            Self::Direct3d11 { .. } => 0,
        }
    }

    /// Flat frames repaint only what changed, where the renderer can.
    pub(crate) fn partial_repaint(&self) -> bool {
        match self {
            Self::Wgpu(surface) => surface.partial_repaint(),
            Self::Direct3d11 {
                partial_repaint, ..
            } => *partial_repaint,
        }
    }

    /// Tints the region each flat frame repainted (debug).
    pub(crate) fn set_show_damage(&mut self, show: bool) {
        if let Self::Wgpu(surface) = self {
            surface.set_show_damage(show);
        }
    }

    pub(super) fn shows_damage(&self) -> bool {
        matches!(self, Self::Wgpu(surface) if surface.shows_damage())
    }

    /// Turns partial repaint on or off; the next frame is drawn whole.
    pub(crate) fn set_partial_repaint(&mut self, on: bool, gpu: Option<&RenderDevice>) {
        match self {
            Self::Wgpu(surface) => {
                surface.set_partial_repaint(on, gpu.and_then(RenderDevice::wgpu));
            }
            Self::Direct3d11 {
                partial_repaint, ..
            } => *partial_repaint = on,
        }
    }

    /// Gives the persistent frame back: the next flat frame is drawn whole.
    pub(crate) fn invalidate_kept_frame(&mut self) {
        if let Self::Wgpu(surface) = self {
            surface.invalidate_kept_frame();
        }
    }

    /// The next image was taken ahead of its frame.
    pub(crate) fn holds_image(&self) -> bool {
        match self {
            Self::Wgpu(surface) => surface.holds_image(),
            Self::Direct3d11 { surface, .. } => surface.holds_image(),
        }
    }

    /// Takes the next image now, for the frame to come; the time it blocked.
    pub(crate) fn hold_next(&mut self, gate: &mut AcquireGate) -> Option<Duration> {
        match self {
            Self::Wgpu(surface) => surface.hold_next(gate),
            // The event loop waits for the turn of the window instead.
            Self::Direct3d11 { .. } => None,
        }
    }

    /// Signaled when the window takes another frame, where the system says it.
    pub(crate) fn frame_signal(&self) -> Option<isize> {
        match self {
            Self::Wgpu(surface) => surface.frame_signal(),
            Self::Direct3d11 { surface, .. } => surface.frame_signal(),
        }
    }

    /// The frame may be drawn now; otherwise it is put aside until the
    /// window's turn comes.
    pub(crate) fn ask_turn(&mut self, now: crate::HostInstant) -> bool {
        // Never presented, a window waits for no display.
        if crate::app::is_headless() {
            return true;
        }
        let signal = self.frame_signal();
        self.turn_mut().ask(signal, now)
    }

    /// What became of the frame put aside.
    pub(crate) fn look_turn(&mut self, now: crate::HostInstant) -> TurnState {
        let signal = self.frame_signal();
        self.turn_mut().look(signal, now)
    }

    /// The event loop took the window's signal.
    pub(crate) fn note_turn(&mut self) {
        self.turn_mut().note_came(crate::HostInstant::now());
    }

    /// The frame of this turn was not drawn.
    pub(super) fn keep_turn(&mut self) {
        self.turn_mut().keep(crate::HostInstant::now());
    }

    pub(crate) fn forget_turn(&mut self) {
        self.turn_mut().forget();
    }

    pub(crate) fn waits_turn(&self) -> bool {
        match self {
            Self::Wgpu(surface) => surface.turn.is_waiting(),
            Self::Direct3d11 { surface, .. } => surface.turn.is_waiting(),
        }
    }

    fn turn_mut(&mut self) -> &mut super::frame_turn::FrameTurn {
        match self {
            Self::Wgpu(surface) => &mut surface.turn,
            Self::Direct3d11 { surface, .. } => &mut surface.turn,
        }
    }

    /// The image of this frame and the time the swapchain blocked.
    pub(super) fn acquire(
        &mut self,
        gpu: &RenderDevice,
        gate: &mut AcquireGate,
        site: &str,
    ) -> (FrameStart, Duration) {
        match (self, gpu) {
            (Self::Wgpu(surface), RenderDevice::Wgpu(gpu)) => surface.acquire(gpu, gate, site),
            (Self::Direct3d11 { surface, .. }, RenderDevice::Direct3d11(_)) => {
                let (target, wait) = surface.acquire(gate, site);
                let start = target.map_or(FrameStart::Unavailable, |target| {
                    FrameStart::Ready(FrameImage::Direct3d11(Box::new(target)))
                });
                (start, wait)
            }
            _ => (FrameStart::Unavailable, Duration::ZERO),
        }
    }

    /// Shows the image [`acquire`](Self::acquire) gave.
    pub(super) fn present(&mut self, gpu: &RenderDevice, image: FrameImage) {
        match (self, gpu, image) {
            (_, RenderDevice::Wgpu(gpu), image) => gpu.present(image),
            (
                Self::Direct3d11 { surface, .. },
                RenderDevice::Direct3d11(gpu),
                FrameImage::Direct3d11(target),
            ) => surface.present(gpu, *target),
            _ => {}
        }
    }

    pub(super) fn has_executor(&self) -> bool {
        match self {
            Self::Wgpu(surface) => surface.has_executor(),
            Self::Direct3d11 { .. } => true,
        }
    }

    /// Creation times of the pipelines made since the last call.
    pub(crate) fn take_creation_timings(&mut self) -> Vec<PipelineTiming> {
        match self {
            Self::Wgpu(surface) => surface.take_creation_timings(),
            Self::Direct3d11 { .. } => Vec::new(),
        }
    }

    /// GPU times of this window's effect frames that completed.
    pub(crate) fn drain_gpu_samples(&self) -> Vec<GpuTimingSample> {
        match self {
            Self::Wgpu(surface) => surface.drain_gpu_samples(),
            Self::Direct3d11 { .. } => Vec::new(),
        }
    }

    pub(crate) fn gpu_profile_counters(&self) -> Option<GpuProfileCounters> {
        match self {
            Self::Wgpu(surface) => surface.gpu_profile_counters(),
            Self::Direct3d11 { .. } => None,
        }
    }

    /// The configuration, as the telemetry reports it.
    pub(crate) fn describe(
        &self,
        gpu: &RenderDevice,
        max_frames_in_flight: u32,
    ) -> Option<TelemetrySurface> {
        match (self, gpu) {
            (Self::Wgpu(surface), RenderDevice::Wgpu(gpu)) => {
                surface.describe(gpu, max_frames_in_flight)
            }
            (Self::Direct3d11 { surface, .. }, _) => surface.describe(max_frames_in_flight),
            _ => None,
        }
    }

    #[cfg(all(test, feature = "wgpu"))]
    pub(crate) fn with_kept_frame(damage: iron_gpu_wgpu::FlatDamage) -> Self {
        Self::Wgpu(Box::new(WgpuSurface::with_kept_frame(damage)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two kinds of surface keep what the app asked for.
    #[test]
    #[cfg(feature = "wgpu")]
    fn a_surface_follows_the_api_and_keeps_the_choice_of_partial_repaint() {
        let mut surface = WindowSurface::new(true);
        surface.turn_into(GraphicsApi::Direct3d11);
        assert!(matches!(surface, WindowSurface::Direct3d11 { .. }));
        assert!(surface.partial_repaint() && !surface.is_open());
        surface.set_partial_repaint(false, None);
        surface.park(None);
        surface.release_scratch(true);
        surface.release_device();
        assert_eq!(surface.size(), None);
        assert_eq!(surface.effect_bytes() + surface.kept_frame_bytes(), 0);
        surface.turn_into(GraphicsApi::Wgpu);
        assert!(matches!(surface, WindowSurface::Wgpu(_)));
        assert!(!surface.partial_repaint());
    }

    /// An app built without wgpu draws with the one API it has.
    #[test]
    #[cfg(not(feature = "wgpu"))]
    fn every_choice_is_direct3d_11_without_wgpu() {
        for api in [GraphicsApi::Wgpu, GraphicsApi::Direct3d11] {
            assert!(matches!(
                DeviceSeed::new(None, api, false),
                Some(Ok(DeviceSeed::Direct3d11))
            ));
        }
        let surface = WindowSurface::new(true);
        assert!(matches!(surface, WindowSurface::Direct3d11 { .. }));
        assert!(surface.partial_repaint());
    }

    #[test]
    #[cfg(feature = "wgpu")]
    fn direct3d_11_is_only_used_where_it_exists() {
        assert_eq!(direct3d11::usable(GraphicsApi::Wgpu), GraphicsApi::Wgpu);
        let windows = iron_platform_detect::detect_family() == crate::platform::OsFamily::Windows;
        assert_eq!(
            direct3d11::usable(GraphicsApi::Direct3d11) == GraphicsApi::Direct3d11,
            windows
        );
    }
}
