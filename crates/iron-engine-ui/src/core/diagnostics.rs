//! Frame and input diagnostics (`iron_engine_core::core::diagnostics`) plus the
//! process CPU time reading, which depends on the operating system.

// Explicit list: the same names `iron_engine_core::core::diagnostics::*` exposed.
pub use iron_engine_core::core::diagnostics::{
    AcquireWait, FrameCounters, FrameTiming, GpuFrameTiming, InputClass, InputTiming,
    LatencySummary, ReactiveWork, UiDiagnostics, WorkCounters,
};

/// CPU time consumed by this process (user + kernel), when the platform
/// exposes it. Used by idle probes; `None` means unavailable, never zero.
pub fn process_cpu_time() -> Option<std::time::Duration> {
    crate::platform::shared().process.cpu_time()
}
