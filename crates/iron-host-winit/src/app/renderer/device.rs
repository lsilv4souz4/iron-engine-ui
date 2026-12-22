//! The device: the choice of the system's graphics backend, its opening off
//! the event loop, and what every window shares once it is open.

use super::*;
use crate::gpu_completion::GpuCompletionService;
use iron_engine_core::core::telemetry::TelemetryGpu;
use iron_gpu_wgpu::{GpuProfiler, PrimitiveRenderer, TextRenderer};

pub(crate) type SwapchainImage = wgpu::SurfaceTexture;
pub(crate) type OwnTexture = wgpu::Texture;
pub(crate) type Encoder = wgpu::CommandEncoder;

/// The instance and the main window's surface, made on the event-loop thread
/// (winit only hands out the window handle there) for the worker that opens
/// the device.
#[derive(Debug)]
pub(crate) struct WgpuSeed {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
}

/// An open device not installed in the host yet.
#[derive(Debug)]
pub(crate) struct WgpuOpened {
    instance: wgpu::Instance,
    pub(super) adapter: wgpu::Adapter,
    /// Taken by the window it belongs to.
    pub(super) surface: Option<wgpu::Surface<'static>>,
    pub(super) device: wgpu::Device,
    queue: wgpu::Queue,
}

/// The device every window draws with, its pipelines and its submissions.
pub(crate) struct WgpuDevice {
    pub(super) instance: wgpu::Instance,
    pub(super) adapter: wgpu::Adapter,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    /// Format and color space of the main window, which the pipelines were
    /// made for: every other window uses them too.
    pub(super) format: wgpu::TextureFormat,
    pub(super) color_space: wgpu::SurfaceColorSpace,
    pub(super) primitives: PrimitiveRenderer,
    pub(super) text: TextRenderer,
    /// Timestamp scopes around the flat path's passes: present with telemetry
    /// or diagnostics; inactive without `TIMESTAMP_QUERY`.
    pub(super) flat_profiler: Option<GpuProfiler>,
    completion: GpuCompletionService,
    info: wgpu::AdapterInfo,
}

/// The two pipelines every frame needs. Natively they compile at the same
/// time: the D3D compiler takes about 130 ms on the primitive shader and 17 ms
/// on the text one, with the event loop waiting for both.
#[cfg(not(target_arch = "wasm32"))]
fn flat_renderers(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    memory: &iron_gpu_wgpu::GpuMemoryTracker,
) -> Result<(PrimitiveRenderer, TextRenderer), String> {
    iron_engine_runtime::conductor::compute::join(
        || PrimitiveRenderer::new_with_memory(device, format, memory.clone()),
        || TextRenderer::new_with_memory(device, format, memory.clone()),
    )
    .map_err(|error| error.to_string())
}

#[cfg(target_arch = "wasm32")]
fn flat_renderers(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    memory: &iron_gpu_wgpu::GpuMemoryTracker,
) -> Result<(PrimitiveRenderer, TextRenderer), String> {
    Ok((
        PrimitiveRenderer::new_with_memory(device, format, memory.clone()),
        TextRenderer::new_with_memory(device, format, memory.clone()),
    ))
}

impl WgpuSeed {
    /// Instance and surface for a window. Must run on the event-loop thread: on
    /// Windows winit refuses the window handle anywhere else ("the underlying
    /// handle is not available"), which left the native window empty.
    pub(crate) fn new(window: Arc<Window>, see_through: bool) -> Result<Self, String> {
        let instance = host_instance(see_through);
        crate::app::shared_gpu::note_host_instance();
        let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
        Ok(Self { instance, surface })
    }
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
pub(crate) fn host_backends(from_env: Option<wgpu::Backends>, preferred: bool) -> wgpu::Backends {
    host_backends_for(iron_platform_detect::detect_family(), from_env, preferred)
}

/// What `WGPU_BACKEND` asks for, of the backends this program was built with.
/// With none of them (Vulkan on Windows without the feature `vulkan`) the
/// variable is ignored, with a warning: no window would open.
fn built_backends(asked: Option<wgpu::Backends>, built: wgpu::Backends) -> Option<wgpu::Backends> {
    let asked = asked?;
    let usable = asked & built;
    if usable.is_empty() {
        log_warn!(
            "[iron-engine-ui] WGPU_BACKEND asks for {asked:?}, which this program was built without (it has {built:?}): ignored. Vulkan on Windows is the cargo feature `vulkan`"
        );
        return None;
    }
    Some(usable)
}

/// [`host_backends`] for a given system family (the choice reads the
/// family at run time instead of `cfg!`, so it is testable for every system).
pub(crate) fn host_backends_for(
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

/// The default limits, lowered to what the adapter offers. The Metal
/// of the iOS simulator reports 15 inter-stage shader variables against the
/// default 16, and asking for the default made the device request fail.
/// Adapters that meet the defaults get exactly the defaults, but for
/// `bindings` (see [`DEFAULT_BINDING_LIMIT`]).
pub(super) fn device_limits(adapter: &wgpu::Limits, bindings: u32) -> wgpu::Limits {
    wgpu::Limits {
        max_non_sampler_bindings: bindings,
        ..wgpu::Limits::default()
    }
    .or_worse_values_from(adapter)
}

/// DX12 gave no adapter in this process: the next attempts look at every
/// backend.
static DX12_WITHOUT_ADAPTER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// `see_through`: on Windows the frames go through DirectComposition, the only
/// way their alpha is taken.
fn host_instance(see_through: bool) -> wgpu::Instance {
    let instance_for = |backends| {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        desc.backends = backends;
        if see_through {
            desc.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        }
        // The event loop waits for the display (`frame_turn.rs`), not the
        // frame.
        let wait = &mut desc.backend_options.dx12.latency_waitable_object;
        if matches!(wait, wgpu::Dx12UseFrameLatencyWaitableObject::Wait) {
            *wait = wgpu::Dx12UseFrameLatencyWaitableObject::DontWait;
        }
        wgpu::Instance::new(desc)
    };
    let from_env = built_backends(
        wgpu::Backends::from_env(),
        wgpu::Instance::enabled_backend_features(),
    );
    // The system backend (DX12 / Vulkan) when it has an adapter; otherwise the fallback.
    let family = iron_platform_detect::detect_family();
    let has_preferred = matches!(
        family,
        crate::platform::OsFamily::Windows | crate::platform::OsFamily::Android
    );
    let is_windows = matches!(family, crate::platform::OsFamily::Windows);
    let tried = DX12_WITHOUT_ADAPTER.load(std::sync::atomic::Ordering::Relaxed);
    if from_env.is_none() && has_preferred && !(is_windows && tried) {
        let preferred = host_backends(None, true);
        let instance = instance_for(preferred);
        // Windows always has a DX12 adapter, the software one at least. To
        // list them here would open each one twice (the request below does it
        // again), about 160 ms with the event loop stopped. Should the request
        // find none, the next attempt uses every backend.
        if is_windows {
            return instance;
        }
        let found =
            iron_engine_runtime::conductor::block_on(instance.enumerate_adapters(preferred));
        if !found.is_empty() {
            return instance;
        }
    }
    instance_for(host_backends(from_env, false))
}

impl WgpuSeed {
    /// The steps of [`DeviceRequest::open`] with wgpu.
    pub(super) async fn open(self, options: DeviceOptions) -> Result<OpenedDevice, String> {
        let DeviceOptions {
            profiling,
            memory_hints,
            binding_limit,
            recovery,
            generation,
            wake,
            token,
            telemetry,
        } = options;
        const CANCELLED: &str = "GPU initialization cancelled";
        let Self { instance, surface } = self;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| {
                // Read only on Windows, where DX12 is tried alone first.
                DX12_WITHOUT_ADAPTER.store(true, std::sync::atomic::Ordering::Relaxed);
                e.to_string()
            })?;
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
        let limits = device_limits(&adapter.limits(), binding_limit);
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
        load_pipeline_cache(&device, &adapter.get_info(), telemetry.as_ref());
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
                log_warn!(
                    "[iron-engine-ui] GPU fault {fault:?} in generation {generation}: {message}"
                );
                wake.wake();
            }
        }));
        Ok(OpenedDevice::Wgpu(Box::new(WgpuOpened {
            instance,
            adapter,
            surface: Some(surface),
            device,
            queue,
        })))
    }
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

/// Seeds the pipelines of `device` with the cache saved for this adapter, if
/// the device has `PIPELINE_CACHE`. Call before creating the renderers.
fn load_pipeline_cache(
    device: &wgpu::Device,
    info: &wgpu::AdapterInfo,
    telemetry: Option<&iron_engine_core::core::telemetry::TelemetryRecorder>,
) {
    // A device without a cache clears the one of the device before
    // it (a recovery onto another backend), which would keep that device.
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        iron_gpu_wgpu::clear_pipeline_cache();
        return;
    }
    let Some(key) = iron_gpu_cache::key(info) else {
        iron_gpu_wgpu::clear_pipeline_cache();
        return;
    };
    let stored = crate::app::pipeline_cache::read_cache(&key);
    if let Some(t) = telemetry {
        let (state, bytes) = match iron_gpu_cache::stored_state(info, stored.as_deref()) {
            iron_gpu_cache::Stored::Valid(bytes) => ("valid", bytes as u64),
            iron_gpu_cache::Stored::Refused => ("refused", 0),
            _ => ("missing", 0),
        };
        t.pipeline_cache_loaded(state, bytes);
    }
    let cache = iron_gpu_cache::create_for(device, stored.as_deref());
    iron_gpu_wgpu::set_pipeline_cache(device, cache);
}

/// The short list of features `session.gpu` reports (etapa 13).
const INTERESTING_FEATURES: [(wgpu::Features, &str); 6] = [
    (wgpu::Features::TIMESTAMP_QUERY, "TIMESTAMP_QUERY"),
    (
        wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        "TIMESTAMP_QUERY_INSIDE_ENCODERS",
    ),
    (
        wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES,
        "TIMESTAMP_QUERY_INSIDE_PASSES",
    ),
    (wgpu::Features::SHADER_F16, "SHADER_F16"),
    (wgpu::Features::FLOAT32_FILTERABLE, "FLOAT32_FILTERABLE"),
    (wgpu::Features::PIPELINE_CACHE, "PIPELINE_CACHE"),
];

impl WgpuOpened {
    /// Class of the adapter (device type, PCI vendor, limits and downlevel
    /// capabilities; never a machine name).
    pub(crate) fn profile(&self) -> iron_platform::GpuProfile {
        iron_gpu_wgpu::gpu_profile::profile_for_adapter(&self.adapter)
    }

    /// The adapter and the device, as the telemetry reports them.
    pub(crate) fn describe(&self, class: String) -> TelemetryGpu {
        let info = self.adapter.get_info();
        let limits = self.device.limits();
        let features = |set: wgpu::Features| {
            INTERESTING_FEATURES
                .iter()
                .filter(|(feature, _)| set.contains(*feature))
                .map(|(_, name)| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        TelemetryGpu {
            limits: vec![
                (
                    "max_texture_dimension_2d".into(),
                    u64::from(limits.max_texture_dimension_2d),
                ),
                ("max_buffer_size".into(), limits.max_buffer_size),
                (
                    "max_uniform_buffer_binding_size".into(),
                    limits.max_uniform_buffer_binding_size,
                ),
                (
                    "min_uniform_buffer_offset_alignment".into(),
                    u64::from(limits.min_uniform_buffer_offset_alignment),
                ),
                ("max_bind_groups".into(), u64::from(limits.max_bind_groups)),
                (
                    "max_color_attachments".into(),
                    u64::from(limits.max_color_attachments),
                ),
            ],
            adapter_features: features(self.adapter.features()),
            features: features(self.device.features()),
            refuses: refusal_names(&iron_gpu_wgpu::CAPABILITIES),
            adapter: info.name,
            vendor_id: info.vendor,
            device_id: info.device,
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            driver: [info.driver, info.driver_info]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            class,
        }
    }

    /// Compiles the pipelines every frame needs for the format of `surface`
    /// (`pipelines_ready` runs when they are made) and starts the service
    /// that follows the submissions and, with a `budget`, the system's video
    /// memory. `wake` is called from its thread.
    pub(crate) fn install(
        self,
        surface: &super::surface::WgpuSurface,
        memory: &iron_gpu_wgpu::GpuMemoryTracker,
        profiling: bool,
        pipelines_ready: impl FnOnce(),
        budget: Option<(
            iron_gpu_wgpu::GpuFrameGovernor,
            iron_gpu_wgpu::OsMemoryBudgetPolicy,
        )>,
        wake: impl Fn() + Send + 'static,
    ) -> Result<WgpuDevice, String> {
        let (Some(format), Some(color_space)) = (surface.format(), surface.color_space()) else {
            return Err("the main window has no surface".into());
        };
        let Self {
            instance,
            adapter,
            device,
            queue,
            ..
        } = self;
        let (primitives, text) = flat_renderers(&device, format, memory)?;
        pipelines_ready();
        let flat_profiler = profiling
            .then(|| {
                iron_gpu_wgpu::GpuProfiler::new_with_memory(&device, &queue, 8, memory.clone()).ok()
            })
            .flatten();
        let info = adapter.get_info();
        let completion = match budget {
            Some((governor, policy)) => GpuCompletionService::new_with_os_memory_budget(
                device.clone(),
                info.clone(),
                governor,
                policy,
                wake,
            ),
            None => GpuCompletionService::new(device.clone(), wake),
        }
        .map_err(|error| format!("Cannot start GPU completion service: {error}"))?;
        Ok(WgpuDevice {
            instance,
            adapter,
            device,
            queue,
            format,
            color_space,
            primitives,
            text,
            flat_profiler,
            completion,
            info,
        })
    }
}

impl WgpuDevice {
    /// The device itself, for an app that draws on it.
    pub(crate) fn context(&self) -> iron_gpu_wgpu::GpuContext {
        iron_gpu_wgpu::GpuContext {
            device: self.device.clone(),
            queue: self.queue.clone(),
            adapter_info: self.info.clone(),
            surface_format: self.format,
        }
    }

    /// The adapter the system charges this process's GPU memory to.
    pub(crate) fn adapter_id(&self) -> crate::platform::GpuAdapterId {
        crate::platform::GpuAdapterId {
            vendor: self.info.vendor,
            device: self.info.device,
        }
    }

    /// A fatal error stopped the service that follows the submissions.
    pub(crate) fn is_failed(&self) -> bool {
        self.completion.is_failed()
    }

    pub(crate) fn refresh_memory_budget(&self) {
        self.completion.refresh_memory_budget();
    }

    /// Submits one admitted frame; [`follow_frames`](Self::follow_frames)
    /// comes after it is presented.
    pub(super) fn submit(
        &self,
        permit: iron_gpu_wgpu::GpuFramePermit,
        commands: wgpu::CommandEncoder,
    ) {
        GpuCompletionService::submit_unfollowed(permit, &self.queue, commands);
    }

    /// Follows the frames submitted so far; `false` when that cannot be done.
    /// `announce` wakes the host when the GPU finished them.
    pub(super) fn follow_frames(&self, announce: bool) -> bool {
        let followed = self.completion.follow(announce);
        if let Err(error) = &followed {
            log_warn!("[iron-engine-ui] {error}");
        }
        followed.is_ok()
    }

    pub(super) fn present(&self, image: FrameImage) {
        if let FrameImage::Screen(image) = image {
            self.queue.present(image);
        }
    }

    pub(super) fn offscreen_image(&self, [width, height]: [u32; 2]) -> FrameImage {
        FrameImage::Offscreen(self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Offscreen Frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        }))
    }

    /// Every glyph of the last frame fit the atlas.
    pub(super) fn drew_all_text(&self) -> bool {
        !self.text.atlas.overflowed()
    }

    /// Instance buffers a past peak left oversized shrink to the last frame.
    pub(crate) fn release_idle_capacity(&mut self) {
        self.primitives.release_idle_capacity(&self.device);
        self.text.release_idle_capacity(&self.device);
    }

    /// Freed memory goes back to the system when the device is looked at, and
    /// a hidden app may submit nothing for hours. No wait.
    pub(crate) fn collect_freed(&self) {
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    /// The device to compile shaders ahead on, where the graphics API keeps
    /// no compiled pipelines between runs (Direct3D 12: wgpu has no cache
    /// to fill there, and every run compiles every shader again).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shader_warm_up(&self) -> Option<wgpu::Device> {
        (self.info.backend == wgpu::Backend::Dx12).then(|| self.device.clone())
    }

    /// The compiled pipelines to keep for the next run, under their key.
    pub(crate) fn pipeline_cache(&self) -> Option<(String, Vec<u8>)> {
        let cache = iron_gpu_wgpu::pipeline_cache(&self.device)?;
        let key = iron_gpu_cache::key(&self.info)?;
        let bytes = iron_gpu_cache::encode_for(&self.device, &cache.get_data()?)?;
        Some((key, bytes))
    }

    /// Creation times of the pipelines every frame needs.
    pub(crate) fn creation_timings(&self) -> [iron_gpu_wgpu::PipelineTiming; 2] {
        [
            self.primitives.creation_timing(),
            self.text.creation_timing(),
        ]
    }

    /// Whether GPU time can be measured.
    pub(crate) fn timing_support(&self) -> TimingSupport {
        let query = wgpu::Features::TIMESTAMP_QUERY;
        let backend = self.info.backend;
        let supported = self
            .flat_profiler
            .as_ref()
            .is_some_and(GpuProfiler::is_supported);
        let reason = if supported {
            None
        } else if !self.adapter.features().contains(query) {
            Some(if cfg!(target_arch = "wasm32") {
                format!("the browser does not offer timestamp-query (backend {backend:?})")
            } else {
                format!("the adapter does not offer TIMESTAMP_QUERY (backend {backend:?})")
            })
        } else if !self.device.features().contains(query) {
            Some("the device was created without TIMESTAMP_QUERY (request refused)".to_owned())
        } else {
            Some("invalid timestamp period in the queue".to_owned())
        };
        TimingSupport { supported, reason }
    }

    /// GPU times of flat frames that completed.
    pub(crate) fn drain_gpu_samples(&self) -> Vec<iron_gpu_wgpu::GpuTimingSample> {
        self.flat_profiler
            .as_ref()
            .map(GpuProfiler::drain_samples)
            .unwrap_or_default()
    }

    pub(crate) fn gpu_profile_counters(&self) -> Option<iron_gpu_wgpu::GpuProfileCounters> {
        self.flat_profiler.as_ref().map(GpuProfiler::counters)
    }
}

/// The device is going away: the process-wide pipeline cache holds it.
pub(crate) fn forget_device() {
    iron_gpu_wgpu::clear_pipeline_cache();
}

#[cfg(test)]
mod tests {
    use super::{built_backends, device_limits, host_backends, host_backends_for};

    #[test]
    fn device_limits_follow_a_weaker_adapter_and_keep_the_defaults_otherwise() {
        let defaults = wgpu::Limits::default();
        assert_eq!(
            device_limits(&defaults, defaults.max_non_sampler_bindings),
            defaults
        );
        let better = wgpu::Limits {
            max_inter_stage_shader_variables: 31,
            ..wgpu::Limits::default()
        };
        assert_eq!(
            device_limits(&better, defaults.max_non_sampler_bindings),
            defaults
        );
        let simulator = wgpu::Limits {
            max_inter_stage_shader_variables: 15,
            ..wgpu::Limits::default()
        };
        assert_eq!(
            device_limits(&simulator, defaults.max_non_sampler_bindings)
                .max_inter_stage_shader_variables,
            15
        );
        assert_eq!(
            device_limits(&simulator, defaults.max_non_sampler_bindings).max_texture_dimension_2d,
            defaults.max_texture_dimension_2d
        );
    }

    #[test]
    fn the_device_does_not_reserve_a_million_bindings() {
        let limits = device_limits(&wgpu::Limits::default(), super::DEFAULT_BINDING_LIMIT);
        assert_eq!(limits.max_non_sampler_bindings, 65_536);
        // Nothing else moves away from the defaults.
        assert_eq!(
            wgpu::Limits {
                max_non_sampler_bindings: wgpu::Limits::default().max_non_sampler_bindings,
                ..limits
            },
            wgpu::Limits::default()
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
    fn a_backend_that_was_not_built_is_ignored() {
        use wgpu::Backends;
        let built = Backends::DX12;
        assert_eq!(built_backends(None, built), None);
        assert_eq!(built_backends(Some(Backends::VULKAN), built), None);
        assert_eq!(
            built_backends(Some(Backends::VULKAN | Backends::DX12), built),
            Some(Backends::DX12)
        );
        assert_eq!(
            built_backends(Some(Backends::VULKAN), Backends::VULKAN | Backends::DX12),
            Some(Backends::VULKAN)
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
