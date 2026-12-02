//! Process metrics and GPU memory budget (B6).

use crate::MacPlatform;
use iron_platform::{
    GpuAdapterId, GpuMemoryMonitor, OsMemoryBudget, PlatformResult, ProcessMetrics,
};
use std::time::Duration;

impl ProcessMetrics for MacPlatform {
    fn process_platform(&self) -> &'static str {
        "macos"
    }

    fn cpu_time(&self) -> Option<Duration> {
        #[cfg(target_os = "macos")]
        {
            iron_platform_unix::process_cpu_time()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
}

impl OsMemoryBudget for MacPlatform {
    fn supports_gpu_budget(&self) -> bool {
        cfg!(target_os = "macos")
    }

    /// macOS exposes a single default device per process; the `wgpu` PCI
    /// id corresponds to nothing in Metal, so it is not used for filtering.
    fn open_gpu_monitor(&self, adapter: GpuAdapterId) -> PlatformResult<Box<dyn GpuMemoryMonitor>> {
        let _ = adapter;
        #[cfg(target_os = "macos")]
        {
            crate::native::metrics::MetalMonitor::open()
                .map(|m| Box::new(m) as Box<dyn GpuMemoryMonitor>)
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(iron_platform::PlatformError::unsupported(
                "OS video memory budget",
                "macos",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn cpu_time_grows_with_work() {
        let first = MacPlatform.cpu_time();
        let mut x = 0u64;
        for i in 0..3_000_000u64 {
            x = x.wrapping_mul(31).wrapping_add(i);
        }
        std::hint::black_box(x);
        let second = MacPlatform.cpu_time();
        assert!(first.is_some() && second >= first, "{first:?} {second:?}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn metal_reports_a_budget_for_this_process() {
        assert!(MacPlatform.supports_gpu_budget());
        let monitor = MacPlatform.open_gpu_monitor(GpuAdapterId {
            vendor: 0,
            device: 0,
        });
        let sample = monitor.and_then(|m| m.sample());
        assert!(
            sample
                .as_ref()
                .is_ok_and(|s| s.local_budget > 0 && s.local_usage <= s.local_budget),
            "{sample:?}"
        );
    }
}
