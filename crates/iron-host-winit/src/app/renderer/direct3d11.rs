//! The Direct3D 11 side of the boundary ([`GraphicsApi::Direct3d11`]). Nothing
//! of wgpu is opened with it.

use super::frame_turn::{wait_turn, FrameTurn};
use super::shown_frame::ShownFrame;
use super::*;
use crate::app::acquire_gate::{AcquireGate, AcquireOutcome};
use iron_engine_core::core::telemetry::{Milestone, RenderPath, TelemetryGpu, TelemetrySurface};
use iron_gpu_d3d11::{extended_white, Adapter, Content, Frame, Gpu, Layer, Target};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A device was opened in this process.
static OPENED: AtomicBool = AtomicBool::new(false);
/// The first device could not be opened: the next attempts use wgpu.
static UNUSABLE: AtomicBool = AtomicBool::new(false);

/// The API to open a device with when the app asked for `wanted`. One that
/// worked stays, so that a lost device comes back on the same API.
pub(crate) fn usable(wanted: GraphicsApi) -> GraphicsApi {
    // Without wgpu there is no other API to try.
    if !cfg!(feature = "wgpu") {
        return GraphicsApi::Direct3d11;
    }
    let usable = iron_gpu_d3d11::AVAILABLE && !UNUSABLE.load(Ordering::Relaxed);
    match wanted {
        GraphicsApi::Direct3d11 if usable => GraphicsApi::Direct3d11,
        _ => GraphicsApi::Wgpu,
    }
}

/// Opens the device and makes its pipelines.
pub(super) fn open(
    token: &CancellationToken,
    telemetry: Option<&iron_engine_core::core::telemetry::TelemetryRecorder>,
) -> Result<DirectDevice, String> {
    let gpu = Gpu::new().map_err(|error| {
        if !OPENED.load(Ordering::Relaxed) {
            UNUSABLE.store(true, Ordering::Relaxed);
        }
        error.to_string()
    })?;
    OPENED.store(true, Ordering::Relaxed);
    if let Some(t) = telemetry {
        t.mark(Milestone::GpuAdapter);
        t.mark(Milestone::GpuDevice);
    }
    if token.is_cancelled() {
        return Err("GPU initialization cancelled".into());
    }
    Ok(DirectDevice {
        gpu,
        failed: Cell::new(false),
        warned: Cell::new(false),
    })
}

/// The device every window draws with.
#[derive(Debug)]
pub(crate) struct DirectDevice {
    gpu: Gpu,
    /// A call failed: the recovery opens another device.
    failed: Cell<bool>,
    /// The warning about what is not drawn was given.
    warned: Cell<bool>,
}

impl DirectDevice {
    fn check<T>(&self, what: &str, result: Result<T, iron_gpu_d3d11::Error>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                if !self.failed.replace(true) {
                    log_warn!("[iron-engine-ui] {what}: {error}");
                }
                None
            }
        }
    }

    pub(super) fn is_failed(&self) -> bool {
        self.failed.get()
    }

    pub(super) fn adapter(&self) -> &Adapter {
        self.gpu.adapter()
    }

    pub(super) fn profile(&self) -> iron_platform::GpuProfile {
        use iron_platform::{GpuAdapterDescriptor, GpuBackendKind, GpuDeviceType};
        let adapter = self.adapter();
        iron_platform::GpuProfile::classify(&GpuAdapterDescriptor {
            vendor_id: adapter.vendor,
            device_id: adapter.device,
            device_type: match adapter {
                a if a.software => GpuDeviceType::Cpu,
                a if a.discrete => GpuDeviceType::Discrete,
                _ => GpuDeviceType::Integrated,
            },
            backend: GpuBackendKind::Other,
            // What feature level 11.0 guarantees.
            max_texture_dimension_2d: 16_384,
            max_buffer_size: 128 << 20,
            webgpu_compliant: true,
        })
    }

    pub(super) fn describe(&self, class: String) -> TelemetryGpu {
        let adapter = self.adapter();
        let kind = match adapter {
            a if a.software => "Cpu",
            a if a.discrete => "DiscreteGpu",
            _ => "IntegratedGpu",
        };
        TelemetryGpu {
            limits: vec![("max_texture_dimension_2d".into(), 16_384)],
            adapter_features: Vec::new(),
            features: Vec::new(),
            refuses: refusal_names(&iron_gpu_d3d11::CAPABILITIES),
            adapter: adapter.name.clone(),
            vendor_id: adapter.vendor,
            device_id: adapter.device,
            backend: "Direct3D 11".into(),
            device_type: kind.into(),
            driver: self.gpu.driver_version().to_owned(),
            class,
        }
    }

    pub(super) fn offscreen(&self, size: [u32; 2]) -> Option<Target> {
        self.check("Offscreen frame", self.gpu.offscreen(size))
    }

    pub(super) fn release_idle_capacity(&mut self) {
        self.gpu.release_idle_capacity();
    }

    pub(super) fn collect_freed(&self) {
        self.gpu.collect_freed();
    }

    /// The frame as tightly packed RGBA.
    pub(super) fn read(&self, target: &Target) -> Option<(u32, u32, Vec<u8>)> {
        let mut pixels = self.check("Frame capture", self.gpu.read_pixels(target))?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let [width, height] = target.size();
        Some((width, height, pixels))
    }

    /// Draws `scene` into `target`.
    pub(super) fn drew_all_text(&self) -> bool {
        self.gpu.drew_all_text()
    }

    pub(super) fn draw(
        &mut self,
        target: &mut Target,
        scene: &FrameScene<'_>,
    ) -> (RenderPath, iron_gpu_wgpu::CompositionStats) {
        let ordered =
            super::frame::uses_ordered_executor(scene.commands, scene.all_scenes || scene.tiled);
        let content = if ordered {
            Content::Commands(scene.commands)
        } else {
            Content::Layers([
                Layer {
                    primitives: scene.instances,
                    text: scene.text,
                },
                Layer {
                    primitives: scene.overlay_instances,
                    text: scene.overlay_text,
                },
            ])
        };
        let drawn = self.gpu.draw(
            target,
            &Frame {
                content,
                clear: scene.background,
                scale: scene.scale,
                composed: false,
            },
        );
        let drawn = self.check("Frame", drawn).unwrap_or_default();
        if drawn.skipped > 0 && !self.warned.replace(true) {
            log_warn!(
                "[iron-engine-ui] Direct3D 11 does not draw {} command(s) of this scene (GPU \
                 canvas layers or app textures of a wgpu device); \
                 .with_graphics_api(GraphicsApi::Wgpu) on the WinitApp draws them",
                drawn.skipped
            );
        }
        let stats = iron_gpu_wgpu::CompositionStats {
            flat_damage: iron_gpu_wgpu::FlatDamageState::Off,
            ..Default::default()
        };
        let path = if ordered {
            RenderPath::Ordered
        } else {
            RenderPath::Flat
        };
        (path, stats)
    }
}

/// One window: its swapchain, or what to make it again with.
#[derive(Debug, Default)]
pub(crate) struct DirectSurface {
    target: Option<Target>,
    /// Pixels of the swapchain, kept while there is none.
    size: Option<[u32; 2]>,
    latency: u32,
    /// Frames carry alpha; `false` too when the system refused it.
    see_through: bool,
    /// The app asked for extended range, for displays that show it.
    extended: bool,
    /// The display last looked at for it.
    display: Option<winit::monitor::MonitorHandle>,
    pub(super) turn: FrameTurn,
    /// The frame in the swapchain.
    pub(super) shown: ShownFrame,
}

/// The `HWND` of `window`; only known on the event-loop thread.
fn native_handle(window: &Window) -> Result<isize, String> {
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Ok(handle.hwnd.get()),
        Ok(_) => Err("not a window of Windows".into()),
        Err(error) => Err(error.to_string()),
    }
}

impl DirectSurface {
    /// The window's first swapchain.
    pub(super) fn open(
        &mut self,
        device: &DirectDevice,
        window: &Window,
        request: &SurfaceRequest,
    ) -> Result<(), String> {
        self.close();
        self.size = Some(request.size.map(|v| v.max(1)));
        self.latency = request.frames_in_flight.clamp(1, 2);
        self.see_through = request.see_through;
        self.extended = request.extended_range;
        if request.configure {
            self.make(device, window)?;
        }
        Ok(())
    }

    fn make(&mut self, device: &DirectDevice, window: &Window) -> Result<(), String> {
        let size = self.size.unwrap_or([1, 1]);
        let handle = native_handle(window)?;
        let white = self.extended.then(|| extended_white(handle)).flatten();
        let target = |see_through| match (white, see_through) {
            (Some(white), _) => {
                let gpu = &device.gpu;
                gpu.extended_target(handle, size, self.latency, see_through, white)
            }
            (None, true) => device.gpu.see_through_target(handle, size, self.latency),
            (None, false) => device.gpu.target(handle, size, self.latency),
        };
        if self.see_through {
            match target(true) {
                Ok(target) => {
                    self.target = Some(target);
                    self.shown.forget();
                    return Ok(());
                }
                Err(error) => {
                    log_warn!("[iron-engine-ui] Window drawn solid: {error}");
                    self.see_through = false;
                }
            }
        }
        let made = target(false).map_err(|e| e.to_string())?;
        self.target = Some(made);
        self.shown.forget();
        Ok(())
    }

    /// Follows the range and the white of the display the window is on now;
    /// `true` when the window has to be drawn again.
    pub(super) fn follow_display(&mut self, window: &Window, moved: bool) -> bool {
        let Some(target) = self.target.as_mut().filter(|_| self.extended) else {
            return false;
        };
        let display = window.current_monitor();
        if moved && display == self.display {
            return false;
        }
        self.display = display;
        let white = native_handle(window).ok().and_then(extended_white);
        if white == target.white() {
            return false;
        }
        match (white, target.white()) {
            (Some(white), Some(_)) => {
                target.set_white(white);
                self.shown.forget();
            }
            // The next frame makes it again, with the same size.
            _ => self.close(),
        }
        true
    }

    /// Half float takes twice the memory.
    pub(super) fn bytes_per_pixel(&self) -> u32 {
        match &self.target {
            Some(target) if target.white().is_some() => 8,
            _ => 4,
        }
    }

    pub(super) fn reopen(
        &mut self,
        device: &DirectDevice,
        window: &Window,
    ) -> Result<bool, String> {
        if self.target.is_some() || self.size.is_none() {
            return Ok(false);
        }
        let size = surface_size(window);
        self.size = Some([size.width.max(1), size.height.max(1)]);
        self.make(device, window)?;
        Ok(true)
    }

    pub(super) fn resize(&mut self, device: &DirectDevice, size: [u32; 2]) -> bool {
        let size = size.map(|v| v.max(1));
        let Some(target) = self.target.as_mut().filter(|t| t.size() != size) else {
            return false;
        };
        let resized = device.gpu.resize(target, size);
        self.shown.forget();
        if device.check("Window resize", resized).is_none() {
            return false;
        }
        self.size = Some(size);
        true
    }

    pub(super) fn is_open(&self) -> bool {
        self.target.is_some()
    }

    pub(super) fn size(&self) -> Option<[u32; 2]> {
        self.size
    }

    pub(super) fn is_see_through(&self) -> bool {
        self.see_through
    }

    pub(super) fn holds_image(&self) -> bool {
        self.turn.is_taken()
    }

    pub(super) fn close(&mut self) {
        self.target = None;
        self.turn = Default::default();
        self.shown.forget();
    }

    pub(super) fn release_surfaces(&mut self, all: bool) {
        if let Some(target) = &mut self.target {
            target.release_surfaces(all);
        }
    }

    pub(super) fn effect_bytes(&self) -> u64 {
        self.target.as_ref().map_or(0, Target::surface_bytes)
    }

    /// Signaled when the window takes another frame.
    pub(super) fn frame_signal(&self) -> Option<isize> {
        self.target.as_ref().and_then(Target::frame_signal)
    }

    /// The swapchain, lent to the frame until [`present`](Self::present).
    pub(super) fn acquire(
        &mut self,
        gate: &mut AcquireGate,
        site: &str,
    ) -> (Option<Target>, Duration) {
        let Some(target) = self.target.take() else {
            return (None, Duration::ZERO);
        };
        let (ready, wait) = if self.turn.spend() {
            gate.note(AcquireOutcome::Acquired, crate::HostInstant::now());
            (true, Duration::ZERO)
        } else {
            match target.frame_signal() {
                Some(signal) => wait_turn(signal, gate, site),
                None => (true, Duration::ZERO),
            }
        };
        if ready {
            return (Some(target), wait);
        }
        self.target = Some(target);
        (None, wait)
    }

    pub(super) fn present(&mut self, device: &DirectDevice, target: Target) {
        device.check("Present", device.gpu.present(&target));
        self.target = Some(target);
    }

    pub(super) fn describe(&self, max_frames_in_flight: u32) -> Option<TelemetrySurface> {
        let target = self.target.as_ref()?;
        Some(TelemetrySurface {
            format: match target.white() {
                Some(_) => "Rgba16Float".into(),
                None => "Bgra8UnormSrgb".into(),
            },
            present_mode: "Fifo".into(),
            alpha_mode: if self.see_through {
                "PreMultiplied".into()
            } else {
                "Opaque".into()
            },
            desired_maximum_frame_latency: self.latency,
            max_frames_in_flight,
            present_modes_available: vec!["Fifo".into()],
        })
    }
}
