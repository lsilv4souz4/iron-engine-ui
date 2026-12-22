//! Native completion servicing: no GPU wait on the window/input thread.
//!
//! The worker is an `iron_engine_runtime::conductor::Conductor` that owns the device
//! poller. Its mailbox holds one message under `Overflow::DropNewest`, which
//! is the old "one pending notification" contract: a queued poll covers every
//! submission made before it runs.
use iron_engine_runtime::conductor::{
    CancellationToken, Conductor, ConductorGuard, ConductorHandle, EndReason, Overflow,
};
use iron_gpu_wgpu::{GpuFrameGovernor, GpuMemoryProbe, OsMemoryBudgetPolicy};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

type BudgetSource = (
    wgpu::AdapterInfo,
    GpuFrameGovernor,
    OsMemoryBudgetPolicy,
    Arc<Mutex<Option<String>>>,
);

/// State owned by the completion conductor's thread.
struct Poller {
    device: wgpu::Device,
    /// Taken by the first message: the OS sampler is created on the worker.
    budget: Option<BudgetSource>,
    sampler: Option<BudgetSampler>,
    wake: Box<dyn Fn() + Send>,
    /// A completion wakes the host: something waits for its results.
    announce: Arc<AtomicBool>,
    refresh: Arc<AtomicBool>,
    /// Set before every notification. A notification dropped because one is
    /// already queued is served by the queued one.
    requested: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    /// The conductor's token: cancelled when the service is dropped, when the
    /// device fails, or when the worker thread ends for any reason (a panic
    /// in a message included; the conductor cancels it on worker exit).
    /// `ConductorHandle::tell` refuses messages once it is cancelled.
    token: CancellationToken,
}
impl Poller {
    fn start(&mut self, token: CancellationToken) {
        self.token = token;
        self.sampler = self
            .budget
            .take()
            .map(|(adapter, governor, policy, error)| {
                BudgetSampler::new(adapter, governor, policy, error)
            });
        if let Some(sampler) = &mut self.sampler {
            sampler.sample(true);
            (self.wake)();
        }
        self.service();
    }
    fn service(&mut self) {
        if self.requested.swap(false, Ordering::AcqRel) {
            self.poll();
        }
    }
    /// Waits, in bounded slices, until the latest submission completes.
    fn poll(&mut self) {
        let mut announce = false;
        while !self.token.is_cancelled() {
            // Taken before the wait, which covers every frame submitted until
            // now. Taken after it, the request of a frame submitted meanwhile
            // would be spent on this wake, and that frame would end unnoticed.
            announce |= self.announce.swap(false, Ordering::AcqRel);
            if let Some(sampler) = &mut self.sampler {
                sampler.sample(self.refresh.swap(false, Ordering::AcqRel));
            }
            match self.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_millis(100)),
            }) {
                Ok(_) => {
                    if let Some(sampler) = &mut self.sampler {
                        sampler.sample(false);
                    }
                    if announce {
                        (self.wake)();
                    }
                    return;
                }
                Err(wgpu::PollError::Timeout) => continue,
                Err(_) => {
                    self.failed.store(true, Ordering::Release);
                    // Cancelling closes the mailbox: `submit` reports the failure.
                    self.token.cancel();
                    (self.wake)();
                    return;
                }
            }
        }
    }
}

struct Worker {
    handle: ConductorHandle<Poller>,
    guard: Option<ConductorGuard>,
    requested: Arc<AtomicBool>,
    announce: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    refresh_budget: Arc<AtomicBool>,
    budget_enabled: bool,
    budget_error: Arc<Mutex<Option<String>>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        // Do not join on the UI thread. The worker exits after its bounded
        // poll, or immediately when idle.
        if let Some(guard) = self.guard.take() {
            guard.detach();
        }
    }
}
/// One worker per native device, shared across windows. Sleeps on its
/// mailbox when idle. The mailbox holds at most one notification; the
/// governor independently bounds admitted frames, including unsubmitted
/// encoders.
#[derive(Clone)]
pub struct GpuCompletionService(Arc<Worker>);
impl std::fmt::Debug for GpuCompletionService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCompletionService")
            .field("failed", &self.is_failed())
            .finish()
    }
}
impl GpuCompletionService {
    /// Start a native-device worker. `wake` should only post a lightweight event.
    /// Share one service and governor per device; do not use this for WebGPU.
    pub fn new(device: wgpu::Device, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        Self::start(device, None, wake)
    }
    /// Attach throttled, OS-only budget sampling to the native completion worker.
    /// The DXGI monitor is created/queried on that worker, not the UI thread.
    pub fn new_with_os_memory_budget(
        device: wgpu::Device,
        adapter: wgpu::AdapterInfo,
        governor: GpuFrameGovernor,
        policy: OsMemoryBudgetPolicy,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        governor
            .configure_os_memory_budget(Some(policy))
            .map_err(std::io::Error::other)?;
        Self::start(device, Some((adapter, governor, policy)), wake)
    }
    fn start(
        device: wgpu::Device,
        budget: Option<(wgpu::AdapterInfo, GpuFrameGovernor, OsMemoryBudgetPolicy)>,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let budget_enabled = budget.is_some();
        let budget_error = Arc::new(Mutex::new(None));
        let refresh_budget = Arc::new(AtomicBool::new(false));
        let requested = Arc::new(AtomicBool::new(false));
        let announce = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let error = budget_error.clone();
        // Shared with the end of the conductor, which outlives its state.
        let wake = Arc::new(Mutex::new(wake));
        let wake_at_end = wake.clone();
        let poller = Poller {
            device,
            budget: budget.map(|(adapter, governor, policy)| (adapter, governor, policy, error)),
            sampler: None,
            wake: Box::new(move || call(&wake)),
            announce: announce.clone(),
            refresh: refresh_budget.clone(),
            requested: requested.clone(),
            failed: failed.clone(),
            token: CancellationToken::new(),
        };
        let (handle, guard) =
            Conductor::spawn("iron-gpu-completion", poller, 1, Overflow::DropNewest)?;
        // A poller that panicked answers no frame: without this wake, the
        // host would only learn it at the next event of its own.
        handle.on_end(move |end| {
            if end.reason == EndReason::Panicked {
                call(&wake_at_end);
            }
        });
        // First message, FIFO: build the sampler on the worker and adopt the
        // conductor's token so a device failure closes the mailbox.
        let token = handle.token().clone();
        let _ = handle.tell(move |poller: &mut Poller| poller.start(token));
        Ok(Self(Arc::new(Worker {
            handle,
            guard: Some(guard),
            requested,
            announce,
            failed,
            refresh_budget,
            budget_enabled,
            budget_error,
        })))
    }
    /// Asks the worker to poll. Coalesced into the queued message, if any.
    fn notify(&self) -> bool {
        self.0.requested.store(true, Ordering::Release);
        self.0.handle.tell(Poller::service).is_ok()
    }
    /// Last OS source error, including unknown/ambiguous adapter identity.
    /// None means no recorded error; inspect governor status for pending/disabled.
    pub fn memory_budget_unavailable_reason(&self) -> Option<String> {
        self.0
            .budget_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    /// Request an immediate OS refresh on activation/resume. Coalesced and
    /// asynchronous: no GPU submit, UI query, timer, or unconditional redraw.
    pub fn refresh_memory_budget(&self) -> bool {
        if !self.0.budget_enabled {
            return false;
        }
        self.0.refresh_budget.store(true, Ordering::Release);
        // No frame follows this: the wake is what brings the new budget in.
        self.0.announce.store(true, Ordering::Release);
        self.notify()
    }
    /// True after a fatal device poll error. Timeouts preserve reservations and
    /// retry on the worker; fatal errors require host device recovery.
    pub fn is_failed(&self) -> bool {
        completion_failed(&self.0.failed, self.0.handle.token())
    }
    /// Submit a single admitted frame using this service's device/queue. No wait.
    /// Errors report unavailable completion servicing after submit; never resubmit
    /// the encoder or treat its resources as already completed.
    pub fn submit(
        &self,
        permit: iron_gpu_wgpu::GpuFramePermit,
        queue: &wgpu::Queue,
        encoder: wgpu::CommandEncoder,
    ) -> Result<wgpu::SubmissionIndex, crate::GpuCompletionError> {
        let index = Self::submit_unfollowed(permit, queue, encoder);
        self.follow(true)?;
        Ok(index)
    }
    /// [`submit`](Self::submit) for a frame about to be presented: nothing
    /// looks at its completion until [`follow`](Self::follow).
    pub(crate) fn submit_unfollowed(
        permit: iron_gpu_wgpu::GpuFramePermit,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
    ) -> wgpu::SubmissionIndex {
        permit.attach(&mut encoder);
        queue.submit([encoder.finish()])
    }
    /// The worker waits for the submissions made so far. Call it after the
    /// frame was presented: while the worker waits, wgpu holds a lock that
    /// `present` needs, and the window's thread would wait for the GPU too.
    /// `announce` wakes the host when they complete; the governor wakes it by
    /// itself for a frame that waits for a permit.
    pub(crate) fn follow(&self, announce: bool) -> Result<(), crate::GpuCompletionError> {
        self.0.announce.fetch_or(announce, Ordering::AcqRel);
        // A closed mailbox means the device failed. Do not fabricate completion
        // or release an in-flight reservation before the backend releases it.
        // A queued notification polls the latest submission when it runs,
        // including this one.
        if self.notify() {
            Ok(())
        } else {
            Err(crate::GpuCompletionError::WorkerUnavailable)
        }
    }
}

fn call(wake: &Mutex<impl Fn()>) {
    wake.lock().unwrap_or_else(|p| p.into_inner())();
}

/// Failed when the device reported a fatal poll error, or when the poller is
/// dead (its token was cancelled, e.g. the worker thread panicked): nobody
/// will ever poll the device again.
fn completion_failed(failed: &AtomicBool, token: &CancellationToken) -> bool {
    failed.load(Ordering::Acquire) || token.is_cancelled()
}

struct BudgetSampler {
    probe: GpuMemoryProbe,
    governor: GpuFrameGovernor,
    policy: OsMemoryBudgetPolicy,
    last: Option<Instant>,
    error: Arc<Mutex<Option<String>>>,
}
impl BudgetSampler {
    fn new(
        adapter: wgpu::AdapterInfo,
        governor: GpuFrameGovernor,
        policy: OsMemoryBudgetPolicy,
        error: Arc<Mutex<Option<String>>>,
    ) -> Self {
        Self {
            probe: GpuMemoryProbe::new(&adapter),
            governor,
            policy,
            last: None,
            error,
        }
    }
    fn sample(&mut self, force: bool) {
        let now = Instant::now();
        if !force
            && self
                .last
                .is_some_and(|last| now.duration_since(last) < self.policy.sample_interval)
        {
            return;
        }
        let observation = self.probe.sample_os();
        *self.error.lock().unwrap_or_else(|p| p.into_inner()) =
            self.probe.os_unavailable_reason().map(str::to_owned);
        let at = Instant::now();
        self.governor.update_os_memory_budget(observation, at);
        self.last = Some(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_poller_counts_as_failed() {
        let failed = AtomicBool::new(false);
        let token = CancellationToken::new();
        assert!(!completion_failed(&failed, &token));
        token.cancel();
        assert!(completion_failed(&failed, &token));
        let failed = AtomicBool::new(true);
        assert!(completion_failed(&failed, &CancellationToken::new()));
    }
}
