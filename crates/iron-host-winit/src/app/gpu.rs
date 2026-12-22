//! Host GPU lifecycle: profile, admission, recovery and disposal of generations.
//! The device itself is opened and kept behind [`renderer`](super::renderer).

use super::*;
use iron_engine_core::scene::backend_contract::BackendCapabilities;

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

/// The graphics API an app draws its windows with. Only the chosen one is
/// loaded: the other opens no device and no system library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphicsApi {
    /// wgpu on every system: Direct3D 12 on Windows, Metal on Apple systems,
    /// Vulkan or OpenGL elsewhere. Draws everything.
    Wgpu,
    /// Direct3D 11, on Windows only (elsewhere it means [`Self::Wgpu`]), with
    /// a small memory footprint. Without 3D and textures of a wgpu
    /// device ([`WinitApp::gpu_context`] is `None`), zero-copy video, partial
    /// repaint and GPU timing; charts are drawn on the CPU.
    /// [`capabilities`](Self::capabilities) lists it.
    Direct3d11,
}

/// What the app declared it uses, among what not every backend offers: the
/// automatic choice opens the light API only when its
/// [`capabilities`](GraphicsApi::capabilities) cover all of it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GraphicsNeeds {
    /// `with_on_gpu_ready`, `with_on_gpu_frame`, a texture of the device.
    pub(crate) device_access: bool,
    /// `with_zero_copy_video`.
    pub(crate) zero_copy_video: bool,
    /// `with_flat_damage(true)`.
    pub(crate) partial_repaint: bool,
}

impl GraphicsNeeds {
    /// Whether a backend that declares `offer` has all of it.
    fn met_by(self, offer: &BackendCapabilities) -> bool {
        (!self.device_access || offer.device_access)
            && (!self.zero_copy_video || offer.zero_copy_video)
            && (!self.partial_repaint || offer.partial_repaint)
    }
}

impl GraphicsApi {
    /// The choice of `IRON_GRAPHICS_API`: `d3d11`, or `wgpu` (also `d3d12`).
    fn named(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "d3d11" => Some(Self::Direct3d11),
            "wgpu" | "d3d12" => Some(Self::Wgpu),
            _ => None,
        }
    }

    /// What the backend of this API draws, may refuse and offers, under the
    /// [`backend_contract`](iron_engine_core::scene::backend_contract).
    pub fn capabilities(self) -> BackendCapabilities {
        super::renderer::capabilities_of(self)
    }
}

/// The API to open: what the environment names, else what the app chose, else
/// the light one when its capabilities cover what the app declared it uses.
fn choose_graphics_api(
    environment: Option<&str>,
    chosen: Option<GraphicsApi>,
    needs: GraphicsNeeds,
) -> GraphicsApi {
    environment
        .and_then(GraphicsApi::named)
        .or(chosen)
        .unwrap_or(if needs.met_by(&GraphicsApi::Direct3d11.capabilities()) {
            GraphicsApi::Direct3d11
        } else {
            GraphicsApi::Wgpu
        })
}

impl WinitApp {
    /// Fixes the graphics API of every window. Without this call the host
    /// chooses when it opens the device: on Windows
    /// [`GraphicsApi::Direct3d11`], which uses about a third of the memory,
    /// unless the app declared something only wgpu does with
    /// [`with_on_gpu_ready`](Self::with_on_gpu_ready),
    /// [`with_on_gpu_frame`](Self::with_on_gpu_frame),
    /// [`with_zero_copy_video`](Self::with_zero_copy_video) or
    /// [`with_flat_damage`](Self::with_flat_damage); elsewhere always wgpu.
    ///
    /// Ask for [`GraphicsApi::Wgpu`] in an app that shows 3D, reads
    /// [`gpu_context`](Self::gpu_context) or draws many charts: the host
    /// cannot see those before they are on screen, and only logs a warning
    /// when Direct3D 11 cannot draw them.
    ///
    /// The environment variable `IRON_GRAPHICS_API` (`d3d11` or `wgpu`) wins
    /// over both, to compare the two without rebuilding the app. A system that
    /// cannot open Direct3D 11 gets wgpu. An app built without the `wgpu`
    /// feature has Direct3D 11 alone, whatever is asked. Set before run().
    pub fn with_graphics_api(mut self, api: GraphicsApi) -> Self {
        self.graphics_api = Some(api);
        self
    }

    /// The API to open the next device with.
    fn wanted_graphics_api(&self) -> GraphicsApi {
        let environment = std::env::var("IRON_GRAPHICS_API").ok();
        choose_graphics_api(
            environment.as_deref(),
            self.graphics_api,
            self.graphics_needs,
        )
    }

    /// The graphics API in use, once the GPU is up.
    pub fn graphics_api(&self) -> Option<GraphicsApi> {
        self.gpu.as_ref().map(RenderDevice::api)
    }

    /// What the backend in use draws, may refuse and offers, once the GPU is
    /// up ([`GraphicsApi::capabilities`]).
    pub fn graphics_capabilities(&self) -> Option<BackendCapabilities> {
        self.graphics_api().map(GraphicsApi::capabilities)
    }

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

    #[cfg(feature = "wgpu")]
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

    /// How many textures and buffers can be bound to live bind groups at
    /// once, 65,536 by default. Only D3D12 looks at it: it reserves 32 bytes
    /// of video memory for each when the device opens. Raise it (up to
    /// 1,000,000) in an app that keeps tens of thousands of textures or 3D
    /// materials alive; past the limit the device reports out of memory. Set
    /// before run(); applies to the next device the host creates.
    pub fn with_gpu_binding_limit(mut self, bindings: u32) -> Self {
        self.gpu_binding_limit = bindings.clamp(1024, 1_000_000);
        self
    }

    /// Gives the whole GPU back while every window is hidden, for an app that
    /// stays in the background (a tray app, a launcher). Off by default.
    ///
    /// Five seconds after the last window is hidden the device, its pipelines
    /// and its textures are dropped, and with them the memory the graphics
    /// driver keeps for the process. Showing a window, or opening one with
    /// `open_window`, opens the device again: the window shows the theme's
    /// background until its first frame. Minimized windows are not hidden.
    ///
    /// The app must let go of it too: a clone of the device, the queue or a
    /// texture kept from [`GpuContext`](iron_gpu_wgpu::GpuContext) holds the memory.
    /// `with_on_gpu_ready` is called again with each new device.
    pub fn with_gpu_released_when_hidden(mut self, on: bool) -> Self {
        self.release_hidden_gpu = on;
        self
    }

    #[cfg(feature = "wgpu")]
    /// Opens the GPU device (Vulkan) with what
    /// `iron_video::VideoFrames` needs to show decoder frames without
    /// copy: the YCbCr sampler and, on Android, the `AHardwareBuffer`
    /// import. Off by default; where the device lacks them it opens as
    /// before (on Windows always, without the cargo feature `vulkan`). Set before run(); applies to the next device the host creates.
    pub fn with_zero_copy_video(mut self, on: bool) -> Self {
        iron_video::set_enabled(on);
        self.graphics_needs.zero_copy_video |= on;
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
                .filter(|s| s.lifecycle.is_active() && s.surface.is_open())
                .map(|s| &s.window)
                .or_else(|| {
                    self.window.as_ref().filter(|w| {
                        w.id() == id && self.lifecycle.is_active() && self.surface.is_open()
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
        self.surface.release_scratch(all);
        for window in self.secondary_windows.values_mut() {
            window.surface.release_scratch(all);
        }
        if let Some(gpu) = &mut self.gpu {
            gpu.release_idle_capacity();
        }
    }

    pub(super) fn trim_gpu_pressure(&mut self, width: u32, height: u32) {
        if matches!(
            self.gpu_governor.stats().os_budget.status,
            iron_gpu_wgpu::OsBudgetStatus::Pending
                | iron_gpu_wgpu::OsBudgetStatus::Stale
                | iron_gpu_wgpu::OsBudgetStatus::Invalid
        ) {
            if let Some(gpu) = &self.gpu {
                gpu.refresh_memory_budget();
            }
        }
        if self.gpu_governor.memory_pressure(
            self.gpu_memory.snapshot().live_bytes,
            estimate_frame_bytes(width, height),
        ) {
            self.surface.release_scratch(true);
            for window in self.secondary_windows.values_mut() {
                window.surface.release_scratch(true);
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
        self.drop_gpu_generation();
    }

    /// Every window is hidden and the app asked for it
    /// (`with_gpu_released_when_hidden`): gives the GPU back until a window
    /// needs it.
    pub(super) fn rest_gpu(&mut self) {
        if self.gpu_recovery.rest() {
            self.gpu_resting = true;
            self.drop_gpu_generation();
        }
    }

    /// Nobody needs the GPU that was given back: no window on screen and none
    /// waiting to open.
    fn gpu_stays_at_rest(&self) -> bool {
        self.gpu_resting && self.window_open_requests.is_empty() && self.every_window_hidden()
    }

    /// Drops everything made by the current device. Widgets stay.
    fn drop_gpu_generation(&mut self) {
        self.cancel_native_panel_drag();
        self.touch_router.clear();
        self.surface.release_device();
        self.gpu_initializing = None;
        renderer::forget_device();
        self.gpu = None;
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
            sec.surface.release_device();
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

    /// Starts opening the device on its worker. Called before the event loop
    /// exists, so that a device that needs no window opens meanwhile; the
    /// others wait for the window.
    pub(super) fn start_gpu_initialization(&mut self) {
        if self.lifecycle.is_suspended()
            || self.gpu_initializing.is_some()
            || self.gpu_stays_at_rest()
        {
            return;
        }
        if self.window.is_none() && !DeviceSeed::needs_no_window(self.wanted_graphics_api()) {
            return;
        }
        let Some(generation) = self
            .gpu_recovery
            .begin_attempt(iron_engine_core::time::Instant::now())
        else {
            return;
        };
        if self.gpu_recovery.snapshot().attempts > 0 {
            self.telemetry_issue(
                iron_engine_core::core::telemetry::Severity::Warn,
                "gpu_init_retry",
                &format!("attempt {generation}"),
            );
        }
        if !cfg!(feature = "wgpu") && self.wanted_graphics_api() == GraphicsApi::Wgpu {
            log_warn!(
                "[iron-engine-ui] the app asks for wgpu, but was built without the `wgpu` \
                 feature: the windows are drawn with Direct3D 11"
            );
        }
        // A blocking worker answers through a Reply and wakes the
        // host's MainHandle; the scope cancels it with its generation. It
        // runs on its own thread, not on the shared iron-io worker: the GPU
        // must never wait behind a layout write to disk.
        // The window handle is only available on this (event-loop) thread.
        let seed = match DeviceSeed::new(
            self.window.clone(),
            self.wanted_graphics_api(),
            self.window_material != Default::default(),
        ) {
            Some(Ok(seed)) => {
                self.telemetry_mark(iron_engine_core::core::telemetry::Milestone::GpuSurface);
                seed
            }
            None => return,
            Some(Err(error)) => {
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
        let done = self.main_handle.clone();
        let request = DeviceRequest {
            seed,
            options: DeviceOptions {
                // TIMESTAMP_QUERY is requested whenever telemetry or
                // diagnostics are on and the adapter offers it, in the browser too
                // (WebGPU `timestamp-query`; quantized by the browser, read back
                // without waiting). Without it the device is created as before.
                profiling: self.diagnostics.is_some() || self.telemetry.is_some(),
                #[cfg(feature = "wgpu")]
                memory_hints: self.gpu_memory_hints.clone(),
                binding_limit: self.gpu_binding_limit,
                recovery: self.gpu_recovery.clone(),
                generation,
                wake: self.main_handle.clone(),
                token: scope.token(),
                telemetry: self.telemetry.clone(),
            },
        };
        #[cfg(not(target_arch = "wasm32"))]
        let worker = iron_engine_runtime::conductor::spawn_blocking_thread(
            "iron-gpu-initialization",
            move || iron_engine_runtime::conductor::block_on(request.open()),
            move || done.wake(),
        );
        // The browser has no threads: the same steps run as a future on the
        // page's event loop and wake the host when they finish.
        #[cfg(target_arch = "wasm32")]
        let worker =
            iron_engine_runtime::conductor::spawn_local(request.open(), move || done.wake());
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
        if self.gpu.as_ref().is_some_and(RenderDevice::is_failed) {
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
        ) && (self.gpu.is_some() || self.gpu_initializing.is_some())
        {
            self.discard_gpu_generation();
        }
        // An open device waits for the window it is installed with.
        let init = self.gpu_initializing.as_ref();
        if let Some(init) = init.filter(|_| self.window.is_some()) {
            let generation = init.generation;
            match init.reply.try_take() {
                Some(Ok(Ok(opened))) => {
                    self.gpu_initializing = None;
                    if self.gpu_recovery.snapshot().status == crate::GpuRecoveryStatus::Initializing
                    {
                        self.install_gpu_device(opened);
                        if self.gpu.is_some() {
                            self.gpu_recovery.mark_ready(generation, now);
                            self.gpu_resting = false;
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
    pub(super) fn apply_gpu_profile(&mut self, profile: iron_platform::GpuProfile) {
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

    /// Makes `opened` the device of every window. Without `self.gpu` after it,
    /// this generation's initialization failed, and recovery starts another
    /// after its backoff.
    pub(super) fn install_gpu_device(&mut self, mut opened: OpenedDevice) {
        let Some(win) = self.window.clone() else {
            return;
        };
        self.apply_gpu_profile(opened.profile());
        self.telemetry_gpu(&opened);
        let size = surface_size(&win);
        self.width = size.width;
        self.height = size.height;
        self.lifecycle.resize(size.width, size.height);
        let request = SurfaceRequest {
            size: [size.width, size.height],
            extended_range: self.extended_dynamic_range,
            see_through: self.backdrop.is_see_through(),
            copy_frames: self.frame_capture.enabled,
            frames_in_flight: self.gpu_governor.policy().max_frames_in_flight,
            configure: self.lifecycle.is_active(),
        };
        if !self.surface.adopt(&mut opened, &win, &request) {
            return;
        }

        log_info!("[WinitApp::resumed] Compiling SDF and text render pipelines...");
        // Completions wake the host through its MainHandle: coalesced with
        // every other wake-up into one event-loop user event.
        let handle = self.main_handle.clone();
        let installed = opened.install(
            &self.surface,
            &self.gpu_memory,
            self.telemetry.is_some() || self.diagnostics.is_some(),
            || self.telemetry_mark(iron_engine_core::core::telemetry::Milestone::Pipelines),
            self.os_memory_policy
                .map(|policy| (self.gpu_governor.clone(), policy)),
            move || handle.wake(),
        );
        let gpu = match installed {
            Ok(gpu) => gpu,
            Err(error) => {
                log_warn!("[iron-engine-ui] {error}");
                self.surface.release_device();
                return;
            }
        };
        self.telemetry_gpu_install(&gpu);
        self.gpu_adapter = Some(gpu.adapter_id());
        self.pipeline_cache_saved = None;
        self.pipeline_cache_written = None;

        log_info!("[WinitApp::resumed] Initialization complete. Requesting first RedrawRequested!");
        for sec in self.secondary_windows.values_mut() {
            sec.surface.follow(&gpu);
            sec.gpu_governor = self.gpu_governor.clone();
            sec.gpu_memory = self.gpu_memory.clone();
        }
        self.gpu = Some(gpu);
        self.restore_native_surfaces();
        self.notify_gpu_ready();
        request_redraw(win.as_ref(), &self.diagnostics);
    }
}

#[cfg(test)]
mod tests {
    use super::{choose_graphics_api, DeviceSeed, GraphicsApi, GraphicsNeeds, WinitApp};

    const NOTHING: GraphicsNeeds = GraphicsNeeds {
        device_access: false,
        zero_copy_video: false,
        partial_repaint: false,
    };
    const DEVICE: GraphicsNeeds = GraphicsNeeds {
        device_access: true,
        ..NOTHING
    };

    #[test]
    fn the_environment_names_both_apis() {
        assert_eq!(GraphicsApi::named(" D3D11 "), Some(GraphicsApi::Direct3d11));
        assert_eq!(GraphicsApi::named("d3d12"), Some(GraphicsApi::Wgpu));
        assert_eq!(GraphicsApi::named("wgpu"), Some(GraphicsApi::Wgpu));
        assert_eq!(GraphicsApi::named("metal"), None);
    }

    #[test]
    fn the_light_api_is_chosen_unless_something_needs_the_other() {
        use GraphicsApi::{Direct3d11, Wgpu};
        assert_eq!(choose_graphics_api(None, None, NOTHING), Direct3d11);
        assert_eq!(choose_graphics_api(None, None, DEVICE), Wgpu);
        // Extended range is not among the needs: both APIs draw it.
        assert!(GraphicsApi::Direct3d11.capabilities().extended_range);
        // The app's choice wins over the automatic one, and the environment
        // over both; a name it does not know changes nothing.
        assert_eq!(choose_graphics_api(None, Some(Wgpu), NOTHING), Wgpu);
        assert_eq!(
            choose_graphics_api(None, Some(Direct3d11), DEVICE),
            Direct3d11
        );
        assert_eq!(
            choose_graphics_api(Some("d3d11"), Some(Wgpu), DEVICE),
            Direct3d11
        );
        assert_eq!(choose_graphics_api(Some("wgpu"), None, NOTHING), Wgpu);
        assert_eq!(choose_graphics_api(Some("metal"), None, DEVICE), Wgpu);
    }

    /// Direct3D 11 opens while the window is being made, and waits for it to
    /// be installed. wgpu chooses the adapter with the window.
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "sleeps; wasm32 cannot block its thread"
    )]
    fn only_a_device_that_needs_no_window_opens_before_it() {
        let app = |api| {
            let mut app = WinitApp::new("early", 64, 64).with_graphics_api(api);
            app.start_gpu_initialization();
            app
        };
        #[cfg(feature = "wgpu")]
        assert!(app(GraphicsApi::Wgpu).gpu_initializing.is_none());
        let ready = DeviceSeed::needs_no_window(GraphicsApi::Direct3d11);
        let mut early = app(GraphicsApi::Direct3d11);
        assert_eq!(early.gpu_initializing.is_some(), ready);
        for _ in 0..40 {
            early.service_gpu_recovery();
            assert!(early.gpu.is_none());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(early.gpu_initializing.is_some(), ready);
    }

    #[test]
    fn what_only_wgpu_does_declares_it() {
        let app = || WinitApp::new("api", 64, 64);
        let light = GraphicsApi::Direct3d11.capabilities();
        let needs = |app: WinitApp| app.graphics_needs;
        assert_eq!(needs(app()), NOTHING);
        assert_eq!(needs(app().with_on_renderer_ready(|_, _| {})), NOTHING);
        assert_eq!(needs(app().with_extended_dynamic_range(true)), NOTHING);
        assert_eq!(needs(app().with_flat_damage(false)), NOTHING);
        #[cfg(feature = "wgpu")]
        {
            assert_eq!(needs(app().with_on_gpu_ready(|_, _| {})), DEVICE);
            assert_eq!(needs(app().with_on_gpu_frame(|_| {})), DEVICE);
            assert!(needs(app().with_zero_copy_video(true)).zero_copy_video);
        }
        assert!(needs(app().with_flat_damage(true)).partial_repaint);
        // Each of them is something the light API declares it does not do,
        // and the reference does.
        let full = GraphicsApi::Wgpu.capabilities();
        for need in [
            DEVICE,
            GraphicsNeeds {
                zero_copy_video: true,
                ..NOTHING
            },
            GraphicsNeeds {
                partial_repaint: true,
                ..NOTHING
            },
        ] {
            assert!(!need.met_by(&light), "{need:?}");
            assert!(need.met_by(&full), "{need:?}");
        }
    }
}
