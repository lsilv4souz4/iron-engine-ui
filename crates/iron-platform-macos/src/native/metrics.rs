//! Metrics: the process's GPU memory through Metal (`MTLDevice`).

use iron_platform::{GpuMemoryMonitor, OsVideoMemorySample, PlatformError, PlatformResult};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;

#[link(name = "Metal", kind = "framework")]
extern "C" {
    fn MTLCreateSystemDefaultDevice() -> *mut AnyObject;
}

/// Monitor of the default Metal device.
pub(crate) struct MetalMonitor {
    device: Retained<AnyObject>,
}

// SAFETY: `MTLDevice` is thread-safe (Apple documentation); the monitor only
// reads properties and never reserves memory.
unsafe impl Send for MetalMonitor {}

impl std::fmt::Debug for MetalMonitor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MetalMonitor")
    }
}

impl MetalMonitor {
    pub(crate) fn open() -> PlatformResult<Self> {
        // SAFETY: Metal function with no arguments; returns an object with +1
        // (Create rule) or null without a compatible GPU.
        let device = unsafe { Retained::from_raw(MTLCreateSystemDefaultDevice()) };
        device
            .map(|device| Self { device })
            .ok_or_else(|| PlatformError::Failed("no Metal device".into()))
    }
}

impl GpuMemoryMonitor for MetalMonitor {
    fn sample(&self) -> PlatformResult<OsVideoMemorySample> {
        // SAFETY: read-only `MTLDevice` properties with the types
        // declared in the headers (NSUInteger, uint64_t).
        let (used, budget, registry): (usize, u64, u64) = unsafe {
            (
                msg_send![&*self.device, currentAllocatedSize],
                msg_send![&*self.device, recommendedMaxWorkingSetSize],
                msg_send![&*self.device, registryID],
            )
        };
        Ok(OsVideoMemorySample {
            adapter_luid: i64::from_ne_bytes(registry.to_ne_bytes()),
            local_usage: used as u64,
            local_budget: budget,
            // Unified memory: there is no separate "non-local" pool.
            non_local_usage: 0,
            non_local_budget: 0,
        })
    }
}
