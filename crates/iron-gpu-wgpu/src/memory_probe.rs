//! Explicit, sampled backend/OS observations. Not a hot-path or residency API.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// One sampled set of backend and OS video-memory values.
pub struct GpuMemoryObservation {
    /// Number of samples taken so far.
    pub samples: u64,
    /// Bytes allocated by the backend allocator, if reported.
    pub backend_allocated_bytes: Option<u64>,
    /// Bytes reserved by the backend allocator, if reported.
    pub backend_reserved_bytes: Option<u64>,
    /// Maximum backend allocated bytes seen across samples.
    pub peak_backend_allocated_bytes: Option<u64>,
    /// Maximum backend reserved bytes seen across samples.
    pub peak_backend_reserved_bytes: Option<u64>,
    /// Current-process OS local (video) memory usage.
    pub os_local_usage_bytes: Option<u64>,
    /// OS budget for local (video) memory.
    pub os_local_budget_bytes: Option<u64>,
    /// Current-process OS non-local (system) memory usage.
    pub os_non_local_usage_bytes: Option<u64>,
    /// OS budget for non-local memory.
    pub os_non_local_budget_bytes: Option<u64>,
    /// Maximum OS local usage seen across samples.
    pub peak_os_local_usage_bytes: Option<u64>,
    /// Maximum OS non-local usage seen across samples.
    pub peak_os_non_local_usage_bytes: Option<u64>,
    /// Identifier of the adapter the OS values belong to.
    pub os_adapter_luid: Option<i64>,
}
#[cfg(feature = "wgpu")]
/// Aggregates numeric allocator data and, where the platform exposes it
/// (`OsMemoryBudget`), current-process OS video-memory usage and budget.
/// Peak fields are maxima of explicit samples, never an unobserved physical peak.
#[derive(Debug)]
pub struct GpuMemoryProbe {
    monitor: Option<Box<dyn iron_platform::GpuMemoryMonitor>>,
    os_error: Option<String>,
    peaks: GpuMemoryObservation,
}
#[cfg(feature = "wgpu")]
fn describe(error: iron_platform::PlatformError) -> String {
    match error {
        iron_platform::PlatformError::Unsupported { .. } => {
            "OS video-memory queries unavailable on this platform".into()
        }
        iron_platform::PlatformError::InvalidInput(why)
        | iron_platform::PlatformError::Failed(why) => why,
        other => other.to_string(),
    }
}
#[cfg(feature = "wgpu")]
impl GpuMemoryProbe {
    /// Probe over the detected platform's OS memory budget.
    pub fn new(adapter: &wgpu::AdapterInfo) -> Self {
        Self::with_platform(adapter, &*iron_platform_detect::shared().memory)
    }
    /// Probe over an injected `OsMemoryBudget` (tests use the mock).
    pub fn with_platform(
        adapter: &wgpu::AdapterInfo,
        memory: &dyn iron_platform::OsMemoryBudget,
    ) -> Self {
        let id = iron_platform::GpuAdapterId {
            vendor: adapter.vendor,
            device: adapter.device,
        };
        match memory.open_gpu_monitor(id) {
            Ok(monitor) => Self {
                monitor: Some(monitor),
                os_error: None,
                peaks: Default::default(),
            },
            Err(e) => Self {
                monitor: None,
                os_error: Some(describe(e)),
                peaks: Default::default(),
            },
        }
    }
    /// Why OS video-memory queries are unavailable or failed last, if they did.
    pub fn os_unavailable_reason(&self) -> Option<&str> {
        self.os_error.as_deref()
    }
    /// Clears the recorded peak values; the next sample starts new peaks.
    pub fn reset_peaks(&mut self) {
        self.peaks = GpuMemoryObservation::default();
    }
    /// May allocate while generating the backend report. Call outside latency
    /// measurements. Does not poll, wait, submit, reserve memory or start a timer.
    pub fn sample(&mut self, device: &wgpu::Device) -> GpuMemoryObservation {
        self.sample_inner(Some(device))
    }
    /// Lightweight OS-only query: never generates a backend allocator report.
    /// Suitable for throttled sampling on a native memory/completion worker.
    pub fn sample_os(&mut self) -> GpuMemoryObservation {
        self.sample_inner(None)
    }
    fn sample_inner(&mut self, device: Option<&wgpu::Device>) -> GpuMemoryObservation {
        let mut sample = GpuMemoryObservation {
            samples: self.peaks.samples.saturating_add(1),
            ..Default::default()
        };
        if let Some(report) = device.and_then(wgpu::Device::generate_allocator_report) {
            sample.backend_allocated_bytes = Some(report.total_allocated_bytes);
            sample.backend_reserved_bytes = Some(report.total_reserved_bytes);
        }
        if let Some(monitor) = &self.monitor {
            match monitor.sample() {
                Ok(os) => {
                    self.os_error = None;
                    sample.os_adapter_luid = Some(os.adapter_luid);
                    sample.os_local_usage_bytes = Some(os.local_usage);
                    sample.os_local_budget_bytes = Some(os.local_budget);
                    sample.os_non_local_usage_bytes = Some(os.non_local_usage);
                    sample.os_non_local_budget_bytes = Some(os.non_local_budget);
                }
                Err(e) => {
                    self.os_error = Some(describe(e));
                }
            }
        }
        let max = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        sample.peak_backend_allocated_bytes = max(
            self.peaks.peak_backend_allocated_bytes,
            sample.backend_allocated_bytes,
        );
        sample.peak_backend_reserved_bytes = max(
            self.peaks.peak_backend_reserved_bytes,
            sample.backend_reserved_bytes,
        );
        sample.peak_os_local_usage_bytes = max(
            self.peaks.peak_os_local_usage_bytes,
            sample.os_local_usage_bytes,
        );
        sample.peak_os_non_local_usage_bytes = max(
            self.peaks.peak_os_non_local_usage_bytes,
            sample.os_non_local_usage_bytes,
        );
        self.peaks = sample;
        sample
    }
}
