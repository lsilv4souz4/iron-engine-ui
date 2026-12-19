//! Device-wide frame admission. Memory is an estimate of logical payload, not VRAM.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// A hard frame limit and soft logical memory watermarks shared by all viewports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuFramePolicy {
    /// Maximum frames in flight across all clients (valid range 1..=64).
    pub max_frames_in_flight: u32,
    /// Logical payload level above which memory pressure starts.
    pub memory_high_bytes: u64,
    /// Logical payload level below which memory pressure clears (hysteresis).
    pub memory_low_bytes: u64,
}
impl Default for GpuFramePolicy {
    fn default() -> Self {
        Self {
            max_frames_in_flight: 2,
            memory_high_bytes: 512 * 1024 * 1024,
            memory_low_bytes: 384 * 1024 * 1024,
        }
    }
}
impl GpuFramePolicy {
    /// Returns the policy unchanged if it is consistent, otherwise the first
    /// field out of range.
    pub fn validate(self) -> Result<Self, GpuAdmissionError> {
        if !(1..=64).contains(&self.max_frames_in_flight) {
            return Err(GpuAdmissionError::FramesInFlight {
                max_frames_in_flight: self.max_frames_in_flight,
            });
        }
        if self.memory_low_bytes == 0 || self.memory_low_bytes > self.memory_high_bytes {
            return Err(GpuAdmissionError::MemoryWatermarks {
                memory_low_bytes: self.memory_low_bytes,
                memory_high_bytes: self.memory_high_bytes,
            });
        }
        Ok(self)
    }
}

/// A [`GpuFramePolicy`] field out of its range; returned by
/// [`GpuFramePolicy::validate`] and the [`GpuFrameGovernor`] constructors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GpuAdmissionError {
    /// `max_frames_in_flight` is outside `1..=64`.
    FramesInFlight {
        /// The rejected value.
        max_frames_in_flight: u32,
    },
    /// `memory_low_bytes` is zero or above `memory_high_bytes`.
    MemoryWatermarks {
        /// The rejected low watermark.
        memory_low_bytes: u64,
        /// The high watermark it was compared with.
        memory_high_bytes: u64,
    },
}

impl std::fmt::Display for GpuAdmissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Expected 1..=64 frames and 0 < memory_low <= memory_high: ")?;
        match self {
            Self::FramesInFlight {
                max_frames_in_flight,
            } => write!(f, "max_frames_in_flight is {max_frames_in_flight}"),
            Self::MemoryWatermarks {
                memory_low_bytes,
                memory_high_bytes,
            } => write!(
                f,
                "memory_low_bytes is {memory_low_bytes}, memory_high_bytes is {memory_high_bytes}"
            ),
        }
    }
}

impl std::error::Error for GpuAdmissionError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// Snapshot of admission counters for one governor.
pub struct GpuAdmissionStats {
    /// Includes admitted encoders not submitted yet. Not renderer track_scope counts.
    pub frames_in_flight: u32,
    /// Highest `frames_in_flight` observed so far.
    pub peak_frames_in_flight: u32,
    /// Estimated payload bytes reserved by frames in flight.
    pub reserved_bytes: u64,
    /// Highest `reserved_bytes` observed so far.
    pub peak_reserved_bytes: u64,
    /// Total frames admitted.
    pub admitted: u64,
    /// Total acquire attempts that were denied.
    pub deferred: u64,
    /// Clients currently queued in the FIFO.
    pub waiting_clients: usize,
    /// Frames admitted alone despite pressure, to avoid deadlock with retained scenes.
    pub pressure_frames: u64,
    /// Whether logical or OS memory pressure is currently active.
    pub under_pressure: bool,
    /// Latest OS adapter budget snapshot.
    pub os_budget: super::OsBudgetSnapshot,
}
#[derive(Default)]
struct State {
    stats: GpuAdmissionStats,
    waiting: VecDeque<u64>,
    logical_pressure: bool,
    os_budget: super::os_budget::BudgetState,
}
struct Shared {
    policy: GpuFramePolicy,
    state: Mutex<State>,
    wake: Box<dyn Fn() + Send + Sync>,
}
/// Clone and share one instance per device. Call before acquiring a surface/encoding.
/// FIFO waiters contain only client IDs, never input events or stale scene snapshots.
#[derive(Clone)]
pub struct GpuFrameGovernor(Arc<Shared>);
impl Default for GpuFrameGovernor {
    fn default() -> Self {
        Self(Arc::new(Shared {
            policy: GpuFramePolicy::default(),
            state: Mutex::new(State::default()),
            wake: Box::new(|| {}),
        }))
    }
}
impl std::fmt::Debug for GpuFrameGovernor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuFrameGovernor")
            .field("policy", &self.policy())
            .field("stats", &self.stats())
            .finish()
    }
}
impl GpuFrameGovernor {
    /// Creates a governor with the given policy and no wakeup notifier.
    pub fn new(policy: GpuFramePolicy) -> Result<Self, GpuAdmissionError> {
        Self::with_wakeup(policy, || {})
    }
    /// The notifier must be nonblocking, e.g. an event-loop proxy.
    pub fn with_wakeup(
        policy: GpuFramePolicy,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, GpuAdmissionError> {
        Ok(Self(Arc::new(Shared {
            policy: policy.validate()?,
            state: Mutex::new(State::default()),
            wake: Box::new(wake),
        })))
    }
    /// The validated policy in effect.
    pub fn policy(&self) -> GpuFramePolicy {
        self.0.policy
    }
    /// Current admission statistics, including the waiting client count and OS budget.
    pub fn stats(&self) -> GpuAdmissionStats {
        let s = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        GpuAdmissionStats {
            waiting_clients: s.waiting.len(),
            os_budget: s.os_budget.snapshot(crate::HostInstant::now()),
            ..s.stats
        }
    }
    /// Configure read-only OS budget pressure independently of logical watermarks.
    pub fn configure_os_memory_budget(
        &self,
        policy: Option<super::OsMemoryBudgetPolicy>,
    ) -> Result<(), super::MemoryBudgetError> {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .os_budget
            .configure(policy)
    }
    /// Publish a sample from this device's DXGI adapter. Never adds logical live
    /// bytes to OS usage (the latter already includes process resources).
    pub fn update_os_memory_budget(
        &self,
        observation: super::GpuMemoryObservation,
        sampled_at: crate::HostInstant,
    ) -> bool {
        let (changed, notify) = {
            let mut s = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
            let changed = s.os_budget.update(observation, sampled_at);
            (changed, changed && !s.waiting.is_empty())
        };
        if notify {
            (self.0.wake)();
        }
        changed
    }
    /// The client at the head of the FIFO queue, if any.
    pub fn next_waiter(&self) -> Option<u64> {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .waiting
            .front()
            .copied()
    }
    /// True while `client` was denied a frame and waits for a release. Hosts
    /// must not re-request its redraw: the governor's wake does that (HOS-01).
    pub fn is_waiting(&self, client: u64) -> bool {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .waiting
            .contains(&client)
    }
    /// Forget closed, hidden or suspended clients so they cannot hold the FIFO head.
    pub fn cancel_waiter(&self, client: u64) {
        let notify = {
            let mut s = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
            let was_head = s.waiting.front() == Some(&client);
            s.waiting.retain(|id| *id != client);
            was_head && !s.waiting.is_empty()
        };
        if notify {
            (self.0.wake)();
        }
    }
    /// Update hysteresis from current unique live payload and outstanding reserves.
    /// Estimates are deliberately conservative: tracked payload can overlap reserves.
    pub fn memory_pressure(&self, live_bytes: u64, estimated_new_bytes: u64) -> bool {
        let mut s = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        self.update_pressure(&mut s, live_bytes, estimated_new_bytes)
    }
    fn update_pressure(&self, s: &mut State, live_bytes: u64, estimated_new_bytes: u64) -> bool {
        let projected = live_bytes
            .saturating_add(s.stats.reserved_bytes)
            .saturating_add(estimated_new_bytes);
        let threshold = if s.logical_pressure {
            self.0.policy.memory_low_bytes
        } else {
            self.0.policy.memory_high_bytes
        };
        s.logical_pressure = projected > threshold;
        let os_pressure = s.os_budget.pressure(
            s.stats.reserved_bytes.saturating_add(estimated_new_bytes),
            crate::HostInstant::now(),
        );
        s.stats.under_pressure = s.logical_pressure || os_pressure;
        s.stats.under_pressure
    }
    /// `None` means defer rendering, keeping UI input processing active. Retry only
    /// after completion/cancellation or application invalidation, never in a spin loop.
    /// One frame is allowed alone under memory pressure; memory is a soft budget.
    pub fn try_acquire(
        &self,
        client: u64,
        live_bytes: u64,
        estimated_new_bytes: u64,
    ) -> Option<GpuFramePermit> {
        let (permit, notify) = {
            let mut s = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
            self.update_pressure(&mut s, live_bytes, estimated_new_bytes);
            if !s.waiting.contains(&client) {
                s.waiting.push_back(client);
            }
            if s.waiting.front() != Some(&client)
                || s.stats.frames_in_flight >= self.0.policy.max_frames_in_flight
                || (s.stats.under_pressure && s.stats.frames_in_flight != 0)
                || s.stats
                    .reserved_bytes
                    .checked_add(estimated_new_bytes)
                    .is_none()
            {
                s.stats.deferred = s.stats.deferred.saturating_add(1);
                return None;
            }
            s.waiting.pop_front();
            s.stats.frames_in_flight += 1;
            s.stats.reserved_bytes += estimated_new_bytes;
            s.stats.peak_frames_in_flight =
                s.stats.peak_frames_in_flight.max(s.stats.frames_in_flight);
            s.stats.peak_reserved_bytes = s.stats.peak_reserved_bytes.max(s.stats.reserved_bytes);
            s.stats.admitted = s.stats.admitted.saturating_add(1);
            if s.stats.under_pressure {
                s.stats.pressure_frames = s.stats.pressure_frames.saturating_add(1);
            }
            let notify = !s.waiting.is_empty()
                && !s.stats.under_pressure
                && s.stats.frames_in_flight < self.0.policy.max_frames_in_flight;
            (
                GpuFramePermit {
                    governor: self.clone(),
                    bytes: estimated_new_bytes,
                },
                notify,
            )
        };
        if notify {
            (self.0.wake)();
        }
        Some(permit)
    }
}

/// RAII reservation. Dropping before submit cancels; attaching to an encoder keeps
/// the slot until GPU completion (or discard of that encoder/command buffer).
#[derive(Debug)]
pub struct GpuFramePermit {
    governor: GpuFrameGovernor,
    bytes: u64,
}
impl GpuFramePermit {
    #[cfg(feature = "wgpu")]
    /// Call exactly once per actual frame submission, after all encoding succeeds.
    /// A custom host must service device completion callbacks outside its UI thread.
    pub fn attach(self, encoder: &mut wgpu::CommandEncoder) {
        encoder.on_submitted_work_done(move || drop(self));
    }
}
impl Drop for GpuFramePermit {
    fn drop(&mut self) {
        let notify = {
            let mut s = self
                .governor
                .0
                .state
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            s.stats.frames_in_flight -= 1;
            s.stats.reserved_bytes -= self.bytes;
            !s.waiting.is_empty()
        };
        if notify {
            (self.governor.0.wake)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn governor(max: u32) -> Result<GpuFrameGovernor, GpuAdmissionError> {
        GpuFrameGovernor::new(GpuFramePolicy {
            max_frames_in_flight: max,
            memory_high_bytes: 100,
            memory_low_bytes: 60,
        })
    }
    #[test]
    fn shared_limit_fifo_and_cancellation() -> Result<(), Box<dyn std::error::Error>> {
        let a = governor(2)?;
        let b = a.clone();
        let p = a.try_acquire(1, 0, 10).ok_or("missing permit")?;
        let q = b.try_acquire(2, 0, 10).ok_or("missing permit")?;
        assert!(b.try_acquire(3, 0, 10).is_none());
        assert!(b.try_acquire(3, 0, 10).is_none());
        assert!(a.try_acquire(4, 0, 10).is_none());
        drop(p);
        assert!(a.try_acquire(4, 0, 10).is_none());
        a.cancel_waiter(3);
        let r = a.try_acquire(4, 0, 10).ok_or("missing permit")?;
        assert_eq!(a.stats().peak_frames_in_flight, 2);
        drop((q, r));
        assert_eq!(a.stats().frames_in_flight, 0);
        assert_eq!(a.stats().reserved_bytes, 0);
        assert_eq!(a.next_waiter(), None);
        Ok(())
    }
    #[test]
    fn pressure_serializes_with_hysteresis_and_no_oversize_deadlock(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let a = governor(2)?;
        let p = a.try_acquire(1, 50, 30).ok_or("missing permit")?;
        assert!(a.try_acquire(2, 60, 30).is_none());
        assert!(a.stats().under_pressure);
        drop(p);
        let q = a.try_acquire(2, 200, 300).ok_or("missing permit")?;
        assert_eq!(a.stats().pressure_frames, 1);
        drop(q);
        assert!(a.memory_pressure(70, 0));
        assert!(!a.memory_pressure(60, 0));
        assert!(!a.memory_pressure(100, 0));
        Ok(())
    }
    #[test]
    fn each_policy_field_out_of_range_has_its_own_variant_and_text() {
        let err = GpuFrameGovernor::new(GpuFramePolicy {
            max_frames_in_flight: 65,
            ..Default::default()
        })
        .err();
        assert_eq!(
            err,
            Some(GpuAdmissionError::FramesInFlight {
                max_frames_in_flight: 65
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Expected 1..=64 frames and 0 < memory_low <= memory_high: max_frames_in_flight is 65")
        );
        let err = GpuFramePolicy {
            memory_low_bytes: 200,
            memory_high_bytes: 100,
            ..Default::default()
        }
        .validate()
        .err();
        assert_eq!(
            err,
            Some(GpuAdmissionError::MemoryWatermarks {
                memory_low_bytes: 200,
                memory_high_bytes: 100
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Expected 1..=64 frames and 0 < memory_low <= memory_high: memory_low_bytes is 200, memory_high_bytes is 100")
        );
    }
    #[test]
    fn invalid_policy_and_saturating_projection() -> Result<(), Box<dyn std::error::Error>> {
        assert!(GpuFramePolicy {
            max_frames_in_flight: 0,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(GpuFramePolicy {
            memory_low_bytes: u64::MAX,
            ..Default::default()
        }
        .validate()
        .is_err());
        let a = governor(2)?;
        let p = a
            .try_acquire(0, u64::MAX, u64::MAX)
            .ok_or("missing permit")?;
        assert!(a.try_acquire(1, u64::MAX, 1).is_none());
        drop(p);
        assert!(a.try_acquire(1, 0, 1).is_some());
        Ok(())
    }
    #[test]
    fn notifier_runs_outside_lock_and_only_for_waiters() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let n = Arc::new(AtomicUsize::new(0));
        let count = n.clone();
        let a = GpuFrameGovernor::with_wakeup(
            GpuFramePolicy {
                max_frames_in_flight: 1,
                ..Default::default()
            },
            move || {
                count.fetch_add(1, Ordering::Relaxed);
            },
        )?;
        drop(a.try_acquire(1, 0, 0));
        assert_eq!(n.load(Ordering::Relaxed), 0);
        let p = a.try_acquire(1, 0, 0).ok_or("missing permit")?;
        assert!(a.try_acquire(2, 0, 0).is_none());
        drop(p);
        assert_eq!(n.load(Ordering::Relaxed), 1);
        Ok(())
    }
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn concurrent_clients_cannot_exceed_global_limit() -> Result<(), Box<dyn std::error::Error>> {
        let a = governor(2)?;
        let barrier = Arc::new(std::sync::Barrier::new(9));
        let threads: Vec<_> = (0..8)
            .map(|id| {
                let a = a.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    let p = a.try_acquire(id, 0, 1);
                    barrier.wait();
                    p
                })
            })
            .collect();
        barrier.wait();
        barrier.wait();
        let results = threads
            .into_iter()
            .map(|t| t.join().map_err(|_| "worker panicked"))
            .collect::<Result<Vec<_>, _>>()?;
        let permits: Vec<_> = results.into_iter().flatten().collect();
        assert!(!permits.is_empty());
        assert!(permits.len() <= 2);
        assert!(a.stats().peak_frames_in_flight <= 2);
        assert_eq!(a.stats().waiting_clients, 8 - permits.len());
        drop(permits);
        assert_eq!(a.stats().frames_in_flight, 0);
        Ok(())
    }
}
