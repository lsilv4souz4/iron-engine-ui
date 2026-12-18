//! Host GPU lifecycle: initialization, profile, admission, recovery and disposal of generations.

use super::*;

/// Floating-point surface with extended linear sRGB (EDR) when requested and
/// offered; otherwise, the usual preferred format. The UI shaders already write linear
/// light, so the UI does not change, and the app's Rgba16Float textures keep values above 1.0.
/// Comes from the earlier iOS port.
pub(super) fn choose_surface_format(
    cap: &wgpu::SurfaceCapabilities,
    requested: bool,
) -> (wgpu::TextureFormat, wgpu::SurfaceColorSpace) {
    let edr = requested
        && cap.format_capabilities.iter().any(|f| {
            f.format == wgpu::TextureFormat::Rgba16Float
                && f.color_spaces
                    .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR)
        });
    if edr {
        (
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
        )
    } else {
        (
            cap.formats
                .first()
                .copied()
                .unwrap_or(wgpu::TextureFormat::Bgra8UnormSrgb),
            wgpu::SurfaceColorSpace::Auto,
        )
    }
}

/// The surface extent for a window of `width` x `height` pixels on
/// a device whose largest 2D texture is `max` pixels a side. A window larger
/// than that (4200 CSS px at a device pixel ratio of 2 is 8400 px against the
/// 8192 that WebGPU guarantees) made `configure` fail validation, which the
/// host takes as a GPU failure. Both sides are scaled by the same factor, so
/// the aspect ratio stays; the system stretches the smaller surface over the
/// window. Never below 1 px; a window that fits is returned as it is.
pub(super) fn fit_surface_extent(width: u32, height: u32, max: u32) -> (u32, u32) {
    let (width, height, max) = (width.max(1), height.max(1), max.max(1));
    if width <= max && height <= max {
        return (width, height);
    }
    let scale = f64::from(max) / f64::from(width.max(height));
    let side = |side: u32| ((f64::from(side) * scale).floor() as u32).clamp(1, max);
    (side(width), side(height))
}

/// Set once the process has warned about a window over the texture limit.
static SURFACE_CLAMP_WARNED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// [`fit_surface_extent`] for `device`'s limit; warns once when it clamps.
pub(super) fn surface_extent_for(device: &wgpu::Device, width: u32, height: u32) -> (u32, u32) {
    let max = device.limits().max_texture_dimension_2d;
    let fitted = fit_surface_extent(width, height, max);
    if fitted != (width.max(1), height.max(1))
        && !SURFACE_CLAMP_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        log_warn!(
            "[iron-engine-ui] Window of {width}x{height} px is over the device's texture limit ({max} px a side); drawing at {}x{} and letting the system stretch it",
            fitted.0,
            fitted.1
        );
    }
    fitted
}

pub(super) fn restore_surface(
    instance: &wgpu::Instance,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    window: &Arc<Window>,
    config: &mut wgpu::SurfaceConfiguration,
) -> Result<wgpu::Surface<'static>, String> {
    let surface = instance
        .create_surface(window.clone())
        .map_err(|e| e.to_string())?;
    let cap = surface.get_capabilities(adapter);
    // The format and, with EDR, the color space must stay the same: the pipelines were
    // already created for them.
    let supported = match config.color_space.to_color_spaces() {
        Some(spaces) => cap.color_spaces(config.format).contains(spaces),
        None => cap.formats.contains(&config.format),
    };
    if !supported {
        return Err("Surface format or color space incompatible with the existing pipeline".into());
    }
    let size = surface_size(window);
    (config.width, config.height) = surface_extent_for(device, size.width, size.height);
    if !cap.alpha_modes.contains(&config.alpha_mode) {
        config.alpha_mode = *cap.alpha_modes.first().ok_or("no alpha mode")?;
    }
    super::surface_config::configure_surface(device, &surface, config)?;
    Ok(surface)
}

/// Native flavour: runs the asynchronous initialization to completion on a
/// worker thread (`block_on` parks instead of spinning). The instance and the
/// surface arrive already created: winit only hands out the window handle on
/// the event-loop thread, so [`create_gpu_surface`] runs there first.
#[cfg(not(target_arch = "wasm32"))]
// One argument per worker input; grouping them would only rename the list.
#[allow(clippy::too_many_arguments)]
pub(super) fn initialize_gpu_backend(
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    profiling: bool,
    memory_hints: wgpu::MemoryHints,
    recovery: crate::GpuRecovery,
    generation: u64,
    wake: MainHandle,
    token: &CancellationToken,
    telemetry: Option<iron_engine_core::core::telemetry::TelemetryRecorder>,
) -> Result<NativeGpuBackend, String> {
    iron_engine_runtime::conductor::block_on(initialize_gpu_backend_async(
        instance,
        surface,
        profiling,
        memory_hints,
        recovery,
        generation,
        wake,
        token.clone(),
        telemetry,
    ))
}

/// Instance and surface for a window. Must run on the event-loop thread: on
/// Windows winit refuses the window handle anywhere else ("the underlying
/// handle is not available"), which left the native window empty.
pub(super) fn create_gpu_surface(
    window: Arc<Window>,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>), String> {
    let instance = host_instance();
    super::shared_gpu::note_host_instance();
    let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
    Ok((instance, surface))
}

/// Backends of the host instance. `WGPU_BACKEND` wins; on Windows,
/// DX12 alone when it has an adapter. `Backends::all()` also loads the Vulkan
/// and OpenGL drivers just to enumerate them, and `request_adapter` tends to
/// pick Vulkan; the NVIDIA OpenGL/Vulkan driver (`nvoglv64.dll`) crashed an
/// idle app over Remote Desktop. On Android, Vulkan alone when it has an
/// adapter, else OpenGL ES alone: with both in one instance, wgpu creates a
/// surface on each for the same `ANativeWindow`, and the second one fails with
/// `EGL_BAD_ALLOC` (the window is already connected to another API), which left
/// the screen black. Other platforms keep every backend.
pub(super) fn host_backends(from_env: Option<wgpu::Backends>, preferred: bool) -> wgpu::Backends {
    host_backends_for(iron_platform_detect::detect_family(), from_env, preferred)
}

/// [`host_backends`] for a given system family (the choice reads the
/// family at run time instead of `cfg!`, so it is testable for every system).
pub(super) fn host_backends_for(
    family: crate::platform::OsFamily,
    from_env: Option<wgpu::Backends>,
    preferred: bool,
) -> wgpu::Backends {
    use crate::platform::OsFamily;
    match (from_env, family) {
        (Some(backends), _) => backends,
        (None, OsFamily::Windows) if preferred => wgpu::Backends::DX12,
        (None, OsFamily::Android) if preferred => wgpu::Backends::VULKAN,
        (None, OsFamily::Android) => wgpu::Backends::GL,
        (None, _) => wgpu::Backends::all(),
    }
}

/// The drawable size of a window, in physical pixels. On iOS winit's
/// `inner_size` is only the safe area, while the view, the `Resized` events
/// and the Metal layer cover the whole screen (the host lays the root out
/// clear of the safe area itself); there the full size is `outer_size`.
pub(crate) fn surface_size(window: &winit::window::Window) -> winit::dpi::PhysicalSize<u32> {
    if crate::platform::is_ios() {
        window.outer_size()
    } else {
        window.inner_size()
    }
}

/// The default limits, lowered to what the adapter offers. The Metal
/// of the iOS simulator reports 15 inter-stage shader variables against the
/// default 16, and asking for the default made the device request fail.
/// Adapters that meet the defaults get exactly the defaults.
pub(super) fn device_limits(adapter: &wgpu::Limits) -> wgpu::Limits {
    wgpu::Limits::default().or_worse_values_from(adapter)
}

fn host_instance() -> wgpu::Instance {
    let instance_for = |backends| {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        desc.backends = backends;
        wgpu::Instance::new(desc)
    };
    let from_env = wgpu::Backends::from_env();
    // The system backend (DX12 / Vulkan) when it has an adapter; otherwise the fallback.
    let family = iron_platform_detect::detect_family();
    let has_preferred = matches!(
        family,
        crate::platform::OsFamily::Windows | crate::platform::OsFamily::Android
    );
    if from_env.is_none() && has_preferred {
        let preferred = host_backends(None, true);
        let instance = instance_for(preferred);
        let found =
            iron_engine_runtime::conductor::block_on(instance.enumerate_adapters(preferred));
        if !found.is_empty() {
            return instance;
        }
    }
    instance_for(host_backends(from_env, false))
}

/// GPU initialization without threads or waiting: every await is a point where
/// the host event loop keeps running. On the web it is driven
/// by `iron_engine_runtime::conductor::spawn_local`. The surface was created on the event-loop
/// thread by [`create_gpu_surface`].
#[allow(clippy::too_many_arguments)]
pub(super) async fn initialize_gpu_backend_async(
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    profiling: bool,
    memory_hints: wgpu::MemoryHints,
    recovery: crate::GpuRecovery,
    generation: u64,
    wake: MainHandle,
    token: CancellationToken,
    telemetry: Option<iron_engine_core::core::telemetry::TelemetryRecorder>,
) -> Result<NativeGpuBackend, String> {
    const CANCELLED: &str = "GPU initialization cancelled";
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await
        .map_err(|e| e.to_string())?;
    // A suspended or discarded generation stops between the steps.
    if let Some(t) = &telemetry {
        t.mark(iron_engine_core::core::telemetry::Milestone::GpuAdapter);
    }
    if token.is_cancelled() {
        return Err(CANCELLED.into());
    }
    let profiling_features = if profiling {
        adapter.features() & wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };
    // Vulkan keeps compiled pipelines between runs.
    let features = profiling_features | iron_gpu_cache::feature(adapter.features());
    let limits = device_limits(&adapter.limits());
    let mut result = iron_video::request_device(
        &adapter,
        &wgpu::DeviceDescriptor {
            required_features: features,
            required_limits: limits.clone(),
            memory_hints: memory_hints.clone(),
            ..Default::default()
        },
    )
    .await;
    if result.is_err() && !features.is_empty() && !token.is_cancelled() {
        result = iron_video::request_device(
            &adapter,
            &wgpu::DeviceDescriptor {
                required_limits: limits,
                memory_hints,
                ..Default::default()
            },
        )
        .await;
    }
    let (device, queue) = result.map_err(|e| e.to_string())?;
    super::pipeline_cache::load_pipeline_cache(&device, &adapter.get_info());
    // With a wgpu device, chart canvases go to the GPU
    // (unless the app chooses otherwise).
    iron_engine_core::scene::vector::request_gpu_canvas();
    if let Some(t) = &telemetry {
        t.mark(iron_engine_core::core::telemetry::Milestone::GpuDevice);
    }
    if token.is_cancelled() {
        return Err(CANCELLED.into());
    }
    let lost = recovery.clone();
    let lost_wake = wake.clone();
    // Device events reach the telemetry from the callbacks'
    // threads (the recorder is a shared handle); messages come from wgpu.
    let lost_telemetry = telemetry.clone();
    let error_telemetry = telemetry.clone();
    device.set_device_lost_callback(move |reason, message| {
        if reason == wgpu::DeviceLostReason::Destroyed {
            return;
        }
        let message = format!("{reason:?}: {message}");
        if let Some(t) = &lost_telemetry {
            t.gpu_device_event(
                iron_engine_core::core::telemetry::GpuDeviceEventKind::Lost,
                generation,
                &message,
            );
        }
        if lost.report_fault_with_detail(
            generation,
            crate::GpuFault::DeviceLost,
            &message,
            iron_engine_core::time::Instant::now(),
        ) {
            log_warn!("[iron-engine-ui] GPU device lost in generation {generation}: {message}");
            lost_wake.wake();
        }
    });
    device.on_uncaptured_error(Arc::new(move |error| {
        let fault = match error {
            wgpu::Error::OutOfMemory { .. } => crate::GpuFault::OutOfMemory,
            wgpu::Error::Validation { .. } => crate::GpuFault::Validation,
            _ => crate::GpuFault::Internal,
        };
        let message = error.to_string();
        if let Some(t) = &error_telemetry {
            t.gpu_device_event(gpu_event_kind(fault), generation, &message);
        }
        if recovery.report_fault_with_detail(
            generation,
            fault,
            &message,
            iron_engine_core::time::Instant::now(),
        ) {
            // Once per generation: later errors of a faulted generation are
            // stale and go to telemetry only.
            log_warn!("[iron-engine-ui] GPU fault {fault:?} in generation {generation}: {message}");
            wake.wake();
        }
    }));
    Ok(NativeGpuBackend {
        instance,
        adapter,
        surface,
        device,
        queue,
    })
}

/// The telemetry kind of an uncaptured wgpu error.
fn gpu_event_kind(fault: crate::GpuFault) -> iron_engine_core::core::telemetry::GpuDeviceEventKind {
    use iron_engine_core::core::telemetry::GpuDeviceEventKind as Kind;
    match fault {
        crate::GpuFault::OutOfMemory => Kind::OutOfMemory,
        crate::GpuFault::Validation => Kind::Validation,
        _ => Kind::Internal,
    }
}

impl WinitApp {
    /// Enables bounded event-to-submit diagnostics. No synchronous logging or input content.
    /// Optional device-wide logical memory tracing, independent of timestamp queries.
    pub fn with_gpu_memory_tracker(mut self, memory: iron_gpu_wgpu::GpuMemoryTracker) -> Self {
        self.gpu_memory = memory;
        self
    }

    /// Device-wide admission for the primary and all detached native windows.
    /// Memory watermarks limit estimated payload pressure, not physical VRAM.
    pub fn with_gpu_frame_policy(
        mut self,
        policy: iron_gpu_wgpu::GpuFramePolicy,
    ) -> Result<Self, iron_gpu_wgpu::GpuAdmissionError> {
        self.gpu_governor = iron_gpu_wgpu::GpuFrameGovernor::new(policy)?;
        self.gpu_frame_policy_explicit = true;
        Ok(self)
    }

    /// How the GPU device sizes its memory blocks. The default,
    /// `MemoryHints::MemoryUsage`, allocates small blocks on demand: on
    /// Windows/DX12 the gallery idles at ~180 MB private instead of ~340 MB,
    /// with the same frame time. `MemoryHints::Performance` restores wgpu's
    /// large preallocated blocks. Set before run(); applies to the next
    /// device the host creates.
    pub fn with_gpu_memory_hints(mut self, hints: wgpu::MemoryHints) -> Self {
        self.gpu_memory_hints = hints;
        self
    }

    /// Opens the GPU device (Vulkan) with what
    /// `iron_video::VideoFrames` needs to show decoder frames without
    /// copy: the YCbCr sampler and, on Android, the `AHardwareBuffer`
    /// import. Off by default; where the device lacks them it opens as
    /// before. Set before run(); applies to the next device the host creates.
    pub fn with_zero_copy_video(self, on: bool) -> Self {
        iron_video::set_enabled(on);
        self
    }

    /// Configure asynchronous OS video-memory budget sampling. None keeps the
    /// logical budget/frame limit and disables OS sampling. Without this call
    /// the policy comes from the adapter's `GpuProfile` (class budgets) and is
    /// off where the platform has no OS budget. Set before run().
    pub fn with_os_memory_policy(
        mut self,
        policy: Option<iron_gpu_wgpu::OsMemoryBudgetPolicy>,
    ) -> Result<Self, iron_gpu_wgpu::MemoryBudgetError> {
        self.os_memory_policy = policy
            .map(iron_gpu_wgpu::OsMemoryBudgetPolicy::validate)
            .transpose()?;
        self.os_memory_policy_explicit = true;
        Ok(self)
    }

    /// Returns GPU admission statistics.
    pub fn gpu_admission_stats(&self) -> iron_gpu_wgpu::GpuAdmissionStats {
        self.gpu_governor.stats()
    }

    pub(super) fn retry_gpu_waiter(&self) {
        while let Some(client) = self.gpu_governor.next_waiter() {
            let id = WindowId::from(client);
            let window = self
                .secondary_windows
                .get(&id)
                .filter(|s| s.lifecycle.is_active() && s.surface.is_some())
                .map(|s| &s.window)
                .or_else(|| {
                    self.window.as_ref().filter(|w| {
                        w.id() == id && self.lifecycle.is_active() && self.surface.is_some()
                    })
                });
            if let Some(window) = window {
                request_redraw(window, &self.diagnostics);
                break;
            }
            self.gpu_governor.cancel_waiter(client);
        }
    }

    /// Going idle gives back scratch the last frame did not use (a closed
    /// dialog's targets); `all` (memory warning) drops every scratch target.
    pub(super) fn release_gpu_scratch(&mut self, all: bool) {
        let release = |renderer: &mut iron_gpu_wgpu::OrderedRenderer| {
            if all {
                renderer.release_material_scratch();
            } else {
                renderer.release_idle_scratch();
            }
        };
        if let Some(renderer) = &mut self.ordered_renderer {
            release(renderer);
        }
        for window in self.secondary_windows.values_mut() {
            if let Some(renderer) = &mut window.ordered_renderer {
                release(renderer);
            }
        }
    }

    pub(super) fn trim_gpu_pressure(&mut self, width: u32, height: u32) {
        if matches!(
            self.gpu_governor.stats().os_budget.status,
            iron_gpu_wgpu::OsBudgetStatus::Pending
                | iron_gpu_wgpu::OsBudgetStatus::Stale
                | iron_gpu_wgpu::OsBudgetStatus::Invalid
        ) {
            if let Some(service) = &self.gpu_completion {
                service.refresh_memory_budget();
            }
        }
        if self.gpu_governor.memory_pressure(
            self.gpu_memory.snapshot().live_bytes,
            estimate_frame_bytes(width, height),
        ) {
            if let Some(renderer) = &mut self.ordered_renderer {
                renderer.release_material_scratch();
            }
            for window in self.secondary_windows.values_mut() {
                if let Some(renderer) = &mut window.ordered_renderer {
                    renderer.release_material_scratch();
                }
            }
        }
    }

    /// Sets the GPU recovery policy; Err if the policy is invalid.
    pub fn with_gpu_recovery_policy(
        mut self,
        policy: crate::GpuRecoveryPolicy,
    ) -> Result<Self, crate::GpuRecoveryPolicyError> {
        self.gpu_recovery = crate::GpuRecovery::new(policy)?;
        Ok(self)
    }

    /// Returns a snapshot of the GPU recovery state.
    pub fn gpu_recovery_snapshot(&self) -> crate::GpuRecoverySnapshot {
        self.gpu_recovery.snapshot()
    }

    /// Explicit retry after exhausted attempts. Content/IDs remain owned by the app.
    pub fn retry_gpu_recovery(&mut self) -> bool {
        let retry = self.gpu_recovery.retry();
        if retry {
            self.main_handle.wake();
        }
        retry
    }

    /// Returns a handle to the GPU memory tracker.
    pub fn gpu_memory_tracker(&self) -> iron_gpu_wgpu::GpuMemoryTracker {
        self.gpu_memory.clone()
    }

    pub(super) fn discard_gpu_generation(&mut self) {
        self.telemetry_issue(
            iron_engine_core::core::telemetry::Severity::Warn,
            "gpu_generation_discarded",
            &format!("{:?}", self.gpu_recovery.snapshot().status),
        );
        self.cancel_native_panel_drag();
        self.touch_router.clear();
        self.pre_acquired = None;
        self.surface = None;
        self.ordered_renderer = None;
        self.renderer = None;
        self.text_renderer = None;
        self.flat_profiler = None;
        // The persistent frame of partial repaint is a texture of
        // the old device; the next frame of the new one draws it again whole.
        if let Some(damage) = &mut self.flat_damage {
            damage.invalidate();
        }
        self.gpu_completion = None;
        self.gpu_initializing = None;
        // The process-wide pipeline cache holds the old device.
        iron_gpu_wgpu::clear_pipeline_cache();
        self.queue = None;
        self.device = None;
        self.adapter = None;
        self.instance = None;
        self.config = None;
        self.scene_commands.clear();
        self.scene_overlays.clear();
        if let Some(root) = &mut self.root_widget {
            self.interaction_manager.pause_input(root, &self.box_map);
        }
        self.hit_boxes.clear();
        self.box_map.clear();
        self.lifecycle.reset_clock();
        let policy = self.gpu_governor.policy();
        let wake = self.main_handle.clone();
        if let Ok(governor) =
            iron_gpu_wgpu::GpuFrameGovernor::with_wakeup(policy, move || wake.wake())
        {
            self.gpu_governor = governor;
        }
        self.gpu_memory = if self.gpu_memory.snapshot().tracking_enabled {
            iron_gpu_wgpu::GpuMemoryTracker::new()
        } else {
            Default::default()
        };
        for sec in self.secondary_windows.values_mut() {
            sec.touch_router.clear();
            sec.surface = None;
            sec.ordered_renderer = None;
            if let Some(damage) = &mut sec.flat_damage {
                damage.invalidate();
            }
            sec.gpu_completion = None;
            sec.gpu_memory = self.gpu_memory.clone();
            sec.gpu_governor = self.gpu_governor.clone();
            sec.scene_commands.clear();
            sec.scene_overlays.clear();
            sec.interaction_manager
                .pause_input(&mut sec.root_widget, &sec.box_map);
            sec.hit_boxes.clear();
            sec.box_map.clear();
            sec.lifecycle.reset_clock();
        }
        self.last_frame_instant = crate::HostInstant::now();
        self.was_animating = false;
    }

    pub(super) fn start_gpu_initialization(&mut self) {
        if self.lifecycle.is_suspended() || self.gpu_initializing.is_some() {
            return;
        }
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(generation) = self
            .gpu_recovery
            .begin_attempt(iron_engine_core::time::Instant::now())
        else {
            return;
        };
        if generation > 1 {
            self.telemetry_issue(
                iron_engine_core::core::telemetry::Severity::Warn,
                "gpu_init_retry",
                &format!("attempt {generation}"),
            );
        }
        // A blocking worker answers through a Reply and wakes the
        // host's MainHandle; the scope cancels it with its generation. It
        // runs on its own thread, not on the shared iron-io worker: the GPU
        // must never wait behind a layout write to disk.
        // The window handle is only available on this (event-loop) thread.
        let (instance, surface) = match create_gpu_surface(window) {
            Ok(created) => {
                self.telemetry_mark(iron_engine_core::core::telemetry::Milestone::GpuSurface);
                created
            }
            Err(error) => {
                self.telemetry_issue(
                    iron_engine_core::core::telemetry::Severity::Critical,
                    "gpu_surface_failed",
                    &error,
                );
                log_warn!("[iron-engine-ui] GPU surface unavailable: {error}");
                self.gpu_recovery.initialization_failed(
                    generation,
                    crate::GpuFault::Initialization,
                    iron_engine_core::time::Instant::now(),
                );
                return;
            }
        };
        let scope = TaskScope::new();
        let token = scope.token();
        let wake = self.main_handle.clone();
        let done = self.main_handle.clone();
        let recovery = self.gpu_recovery.clone();
        // TIMESTAMP_QUERY is requested whenever telemetry or
        // diagnostics are on and the adapter offers it, in the browser too
        // (WebGPU `timestamp-query`; quantized by the browser, read back
        // without waiting). Without it the device is created as before.
        let profiling = self.diagnostics.is_some() || self.telemetry.is_some();
        let telemetry = self.telemetry.clone();
        let memory_hints = self.gpu_memory_hints.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let worker = iron_engine_runtime::conductor::spawn_blocking_thread(
            "iron-gpu-initialization",
            move || {
                initialize_gpu_backend(
                    instance,
                    surface,
                    profiling,
                    memory_hints,
                    recovery,
                    generation,
                    wake,
                    &token,
                    telemetry,
                )
            },
            move || done.wake(),
        );
        // The browser has no threads: the same steps run as a future on the
        // page's event loop and wake the host when they finish.
        #[cfg(target_arch = "wasm32")]
        let worker = iron_engine_runtime::conductor::spawn_local(
            initialize_gpu_backend_async(
                instance,
                surface,
                profiling,
                memory_hints,
                recovery,
                generation,
                wake,
                token,
                telemetry,
            ),
            move || done.wake(),
        );
        if let Ok(reply) = worker {
            self.gpu_initializing = Some(GpuInitialization {
                generation,
                reply,
                _scope: scope,
            });
        } else {
            self.gpu_recovery.initialization_failed(
                generation,
                crate::GpuFault::Initialization,
                iron_engine_core::time::Instant::now(),
            );
        }
    }

    pub(super) fn service_gpu_recovery(&mut self) {
        if self.lifecycle.is_suspended() {
            return;
        }
        let now = iron_engine_core::time::Instant::now();
        let epoch = self.gpu_recovery.snapshot().generation;
        if self.gpu_completion.as_ref().is_some_and(|s| s.is_failed()) {
            self.gpu_recovery
                .report_fault(epoch, crate::GpuFault::DeviceLost, now);
        }
        if self.gpu_recovery.expire_initialization(now) {
            self.gpu_initializing = None;
        }
        let status = self.gpu_recovery.snapshot().status;
        if matches!(
            status,
            crate::GpuRecoveryStatus::Faulted | crate::GpuRecoveryStatus::Exhausted
        ) && (self.device.is_some() || self.gpu_initializing.is_some())
        {
            self.discard_gpu_generation();
        }
        if let Some(init) = &self.gpu_initializing {
            let generation = init.generation;
            match init.reply.try_take() {
                Some(Ok(Ok(backend))) => {
                    self.gpu_initializing = None;
                    if self.gpu_recovery.snapshot().status == crate::GpuRecoveryStatus::Initializing
                    {
                        self.install_gpu_backend(backend);
                        if self.device.is_some() {
                            self.gpu_recovery.mark_ready(generation, now);
                            if let Some(t) = &self.telemetry {
                                t.gpu_generation_ready(generation);
                            }
                        } else {
                            self.gpu_recovery.initialization_failed(
                                generation,
                                crate::GpuFault::Initialization,
                                now,
                            );
                        }
                    }
                }
                Some(Ok(Err(error))) => {
                    self.telemetry_issue(
                        iron_engine_core::core::telemetry::Severity::Critical,
                        "gpu_init_failed",
                        &error,
                    );
                    log_warn!("[iron-engine-ui] GPU initialization failed: {error}");
                    self.gpu_initializing = None;
                    self.gpu_recovery.initialization_failed(
                        generation,
                        crate::GpuFault::Initialization,
                        now,
                    );
                }
                Some(Err(_)) => {
                    self.telemetry_issue(
                        iron_engine_core::core::telemetry::Severity::Critical,
                        "gpu_init_no_reply",
                        "GPU initialization ended without a reply",
                    );
                    log_warn!("[iron-engine-ui] GPU initialization ended without a reply");
                    self.gpu_initializing = None;
                    self.gpu_recovery.initialization_failed(
                        generation,
                        crate::GpuFault::Initialization,
                        now,
                    );
                }
                None => {}
            }
        }
        self.start_gpu_initialization();
    }

    /// Derives class budgets from the adapter (device type, PCI vendor, limits
    /// and downlevel capabilities; never a machine name) for every policy the
    /// application did not set explicitly.
    pub(super) fn apply_gpu_profile(&mut self, adapter: &wgpu::Adapter) {
        let profile = iron_gpu_wgpu::gpu_profile::profile_for_adapter(adapter);
        let budget = profile.budget();
        self.gpu_profile = Some(profile);
        if !self.os_memory_policy_explicit && self.os_memory_policy.is_some() {
            self.os_memory_policy = budget.os_policy;
        }
        if !self.gpu_frame_policy_explicit {
            let policy = iron_gpu_wgpu::gpu_profile::frame_policy_for(&budget);
            if policy != self.gpu_governor.policy() {
                let wake = self.main_handle.clone();
                if let Ok(governor) =
                    iron_gpu_wgpu::GpuFrameGovernor::with_wakeup(policy, move || wake.wake())
                {
                    self.gpu_governor = governor;
                }
            }
        }
    }

    /// Class of the adapter in use, once the GPU backend is installed.
    pub fn gpu_profile(&self) -> Option<iron_platform::GpuProfile> {
        self.gpu_profile
    }

    pub(super) fn install_gpu_backend(&mut self, backend: NativeGpuBackend) {
        let NativeGpuBackend {
            instance,
            adapter,
            surface,
            device,
            queue,
        } = backend;
        let Some(win) = self.window.clone() else {
            return;
        };
        self.apply_gpu_profile(&adapter);
        self.telemetry_gpu(&adapter, &device);
        let size = surface_size(&win);
        self.width = size.width;
        self.height = size.height;
        self.lifecycle.resize(size.width, size.height);
        let (width, height) = surface_extent_for(&device, size.width, size.height);

        let cap = surface.get_capabilities(&adapter);
        let (format, color_space) = choose_surface_format(&cap, self.extended_dynamic_range);
        if self.extended_dynamic_range {
            log_info!("[iron-engine-ui] EDR requested; surface {format:?} in {color_space:?}");
        }

        // Partial repaint copies its persistent frame to the window.
        let mut usage = if self.flat_damage.is_some() && super::scene::takes_copies(&cap) {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };
        // Frames a test driver can copy.
        if self.frame_capture.enabled && cap.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: self.gpu_governor.policy().max_frames_in_flight.min(2),
            alpha_mode: cap
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            color_space,
        };
        if self.lifecycle.is_active()
            && super::surface_config::configure_surface(&device, &surface, &config).is_err()
        {
            // Not installed: this generation's initialization failed, and
            // recovery starts another after its backoff. A surface never
            // configured must not be acquired.
            return;
        }

        log_info!("[WinitApp::resumed] Compiling SDF and text render pipelines...");
        let renderer = PrimitiveRenderer::new_with_memory(&device, format, self.gpu_memory.clone());
        let text_renderer = TextRenderer::new_with_memory(&device, format, self.gpu_memory.clone());
        self.telemetry_mark(iron_engine_core::core::telemetry::Milestone::Pipelines);
        // Flat-path timestamps whenever telemetry or diagnostics
        // asked for TIMESTAMP_QUERY (inactive without the feature).
        self.flat_profiler = if self.telemetry.is_some() || self.diagnostics.is_some() {
            iron_gpu_wgpu::GpuProfiler::new_with_memory(&device, &queue, 8, self.gpu_memory.clone())
                .ok()
        } else {
            None
        };
        self.telemetry_gpu_install(
            &adapter,
            &device,
            &config,
            &cap,
            [renderer.creation_timing(), text_renderer.creation_timing()],
        );

        // The adapter the OS charges this process's GPU memory to.
        let info = adapter.get_info();
        self.gpu_adapter = Some(crate::platform::GpuAdapterId {
            vendor: info.vendor,
            device: info.device,
        });
        self.gpu_adapter_info = Some(info);
        self.pipeline_cache_saved = false;
        // Completions wake the host through its MainHandle: coalesced with
        // every other wake-up into one event-loop user event.
        let handle = self.main_handle.clone();
        let wake = move || handle.wake();
        let service = match self.os_memory_policy {
            Some(policy) => crate::gpu_completion::GpuCompletionService::new_with_os_memory_budget(
                device.clone(),
                adapter.get_info(),
                self.gpu_governor.clone(),
                policy,
                wake,
            ),
            None => crate::gpu_completion::GpuCompletionService::new(device.clone(), wake),
        };
        match service {
            Ok(service) => self.gpu_completion = Some(service),
            Err(error) => {
                log_warn!("[iron-engine-ui] Cannot start GPU completion service: {error}");
                return;
            }
        }
        self.instance = Some(instance);
        self.adapter = Some(adapter);
        self.pre_acquired = None;
        self.surface = Some(surface);
        self.device = Some(device);
        self.queue = Some(queue);
        self.config = Some(config);
        self.renderer = Some(renderer);
        self.text_renderer = Some(text_renderer);

        log_info!("[WinitApp::resumed] Initialization complete. Requesting first RedrawRequested!");
        for sec in self.secondary_windows.values_mut() {
            sec.config.format = format;
            sec.gpu_completion = self.gpu_completion.clone();
            sec.gpu_governor = self.gpu_governor.clone();
            sec.gpu_memory = self.gpu_memory.clone();
        }
        self.restore_native_surfaces();
        self.notify_gpu_ready();
        request_redraw(win.as_ref(), &self.diagnostics);
    }
}

#[cfg(test)]
mod backend_tests {
    use super::{
        choose_surface_format, device_limits, fit_surface_extent, host_backends, host_backends_for,
    };

    #[test]
    fn a_window_over_the_texture_limit_is_fitted_keeping_its_shape() {
        // 4200 CSS px at a ratio of 2, against the 8192 of WebGPU.
        assert_eq!(fit_surface_extent(8400, 240, 8192), (8192, 234));
        assert_eq!(fit_surface_extent(8400, 4200, 8192), (8192, 4096));
        assert_eq!(fit_surface_extent(240, 9000, 8192), (218, 8192));
        // A window that fits is untouched, even exactly at the limit.
        assert_eq!(fit_surface_extent(1920, 1080, 8192), (1920, 1080));
        assert_eq!(fit_surface_extent(8192, 8192, 8192), (8192, 8192));
        // Never an empty surface, and never over the limit.
        assert_eq!(fit_surface_extent(0, 0, 8192), (1, 1));
        assert_eq!(fit_surface_extent(100_000, 1, 8192), (8192, 1));
        for (w, h) in [(8193, 8193), (u32::MAX, u32::MAX), (16_384, 3)] {
            let (fw, fh) = fit_surface_extent(w, h, 8192);
            assert!((1..=8192).contains(&fw) && (1..=8192).contains(&fh));
        }
    }

    fn capabilities(
        format: wgpu::TextureFormat,
        spaces: wgpu::SurfaceColorSpaces,
    ) -> wgpu::SurfaceCapabilities {
        wgpu::SurfaceCapabilities {
            formats: vec![wgpu::TextureFormat::Bgra8UnormSrgb],
            format_capabilities: vec![wgpu::SurfaceFormatCapabilities {
                format,
                color_spaces: spaces,
            }],
            present_modes: vec![],
            alpha_modes: vec![wgpu::CompositeAlphaMode::Opaque],
            usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
        }
    }

    #[test]
    fn edr_off_keeps_the_preferred_sdr_format() {
        let cap = capabilities(
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
        );
        assert_eq!(
            choose_surface_format(&cap, false),
            (
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::SurfaceColorSpace::Auto
            )
        );
    }

    #[test]
    fn edr_on_picks_the_float_extended_linear_surface() {
        let cap = capabilities(
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
        );
        assert_eq!(
            choose_surface_format(&cap, true),
            (
                wgpu::TextureFormat::Rgba16Float,
                wgpu::SurfaceColorSpace::ExtendedSrgbLinear
            )
        );
    }

    #[test]
    fn edr_on_falls_back_without_float_or_the_color_space() {
        for cap in [
            capabilities(
                wgpu::TextureFormat::Rgba16Float,
                wgpu::SurfaceColorSpaces::empty(),
            ),
            capabilities(
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
            ),
        ] {
            assert_eq!(
                choose_surface_format(&cap, true),
                (
                    wgpu::TextureFormat::Bgra8UnormSrgb,
                    wgpu::SurfaceColorSpace::Auto
                )
            );
        }
    }

    #[test]
    fn device_limits_follow_a_weaker_adapter_and_keep_the_defaults_otherwise() {
        let defaults = wgpu::Limits::default();
        assert_eq!(device_limits(&defaults), defaults);
        let better = wgpu::Limits {
            max_inter_stage_shader_variables: 31,
            ..wgpu::Limits::default()
        };
        assert_eq!(device_limits(&better), defaults);
        let simulator = wgpu::Limits {
            max_inter_stage_shader_variables: 15,
            ..wgpu::Limits::default()
        };
        assert_eq!(
            device_limits(&simulator).max_inter_stage_shader_variables,
            15
        );
        assert_eq!(
            device_limits(&simulator).max_texture_dimension_2d,
            defaults.max_texture_dimension_2d
        );
    }

    #[test]
    fn wgpu_backend_from_the_environment_wins() {
        assert_eq!(
            host_backends(Some(wgpu::Backends::VULKAN), true),
            wgpu::Backends::VULKAN
        );
    }

    #[test]
    fn windows_uses_dx12_alone_when_it_has_an_adapter() {
        use crate::platform::OsFamily;
        let pick = |family, preferred| host_backends_for(family, None, preferred);
        assert_eq!(pick(OsFamily::Windows, true), wgpu::Backends::DX12);
        assert_eq!(pick(OsFamily::Windows, false), wgpu::Backends::all());
        assert_eq!(pick(OsFamily::Android, true), wgpu::Backends::VULKAN);
        assert_eq!(pick(OsFamily::Android, false), wgpu::Backends::GL);
        for family in [
            OsFamily::MacOs,
            OsFamily::Linux,
            OsFamily::Web,
            OsFamily::Ios,
        ] {
            assert_eq!(pick(family, true), wgpu::Backends::all());
        }
        // The running system goes through the same table.
        assert_eq!(
            host_backends(None, true),
            pick(iron_platform_detect::detect_family(), true)
        );
    }
}
