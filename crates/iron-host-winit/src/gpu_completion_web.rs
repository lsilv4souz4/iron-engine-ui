//! Cooperative completion servicing for the browser.
//!
//! There is no worker and no `device.poll` here: WebGPU resolves
//! `queue.onSubmittedWorkDone()` from the page's own event loop, and wgpu
//! forwards that to the callback that `GpuFramePermit::attach` registers. The
//! callback drops the permit, which wakes the host through the governor. The
//! service therefore only submits; it never waits and never starts a thread.
use iron_gpu_wgpu::{GpuFrameGovernor, OsMemoryBudgetPolicy};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

struct Shared {
    failed: AtomicBool,
    budget_error: Option<&'static str>,
}

/// Submission front for one browser device, shared across windows.
#[derive(Clone)]
pub struct GpuCompletionService(Arc<Shared>);
impl std::fmt::Debug for GpuCompletionService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCompletionService")
            .field("failed", &self.is_failed())
            .finish()
    }
}
impl GpuCompletionService {
    /// `wake` is not needed: the governor wakes the host when a permit drops.
    pub fn new(_device: wgpu::Device, _wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        Ok(Self::with_budget_error(None))
    }
    /// The browser exposes no GPU memory counters, so the OS budget stays off
    /// and `memory_budget_unavailable_reason` says why.
    pub fn new_with_os_memory_budget(
        _device: wgpu::Device,
        _adapter: wgpu::AdapterInfo,
        _governor: GpuFrameGovernor,
        _policy: OsMemoryBudgetPolicy,
        _wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        Ok(Self::with_budget_error(Some(
            "the browser does not expose GPU memory counters",
        )))
    }
    fn with_budget_error(budget_error: Option<&'static str>) -> Self {
        Self(Arc::new(Shared {
            failed: AtomicBool::new(false),
            budget_error,
        }))
    }
    /// Why the OS budget is not sampled (always, on the web, when requested).
    pub fn memory_budget_unavailable_reason(&self) -> Option<String> {
        self.0.budget_error.map(str::to_owned)
    }
    /// Nothing to refresh: no sampler exists in the browser.
    pub fn refresh_memory_budget(&self) -> bool {
        false
    }
    /// True when the service refuses work. Device loss is reported through
    /// `GpuRecovery`, which discards the generation.
    pub fn is_failed(&self) -> bool {
        self.0.failed.load(Ordering::Acquire)
    }
    /// Submits one admitted frame. No wait: the permit is released by the
    /// work-done callback that the browser delivers.
    pub fn submit(
        &self,
        permit: iron_gpu_wgpu::GpuFramePermit,
        queue: &wgpu::Queue,
        encoder: wgpu::CommandEncoder,
    ) -> Result<wgpu::SubmissionIndex, crate::GpuCompletionError> {
        self.follow(true)?;
        Ok(Self::submit_unfollowed(permit, queue, encoder))
    }
    /// [`submit`](Self::submit) for a frame about to be presented.
    pub(crate) fn submit_unfollowed(
        permit: iron_gpu_wgpu::GpuFramePermit,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
    ) -> wgpu::SubmissionIndex {
        permit.attach(&mut encoder);
        queue.submit([encoder.finish()])
    }
    /// The browser follows the frames by itself; an error when the service
    /// refuses work.
    pub(crate) fn follow(&self, _announce: bool) -> Result<(), crate::GpuCompletionError> {
        if self.is_failed() {
            return Err(crate::GpuCompletionError::ServiceUnavailable);
        }
        Ok(())
    }
}
