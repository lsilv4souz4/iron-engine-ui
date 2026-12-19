//! Bounded GPU recovery; stale callbacks cannot mutate a replacement generation.
use crate::time::Instant;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Classes of GPU failure reported to the recovery state machine.
pub enum GpuFault {
    /// The GPU device was lost.
    DeviceLost,
    /// The GPU ran out of memory.
    OutOfMemory,
    /// Internal driver or backend error.
    Internal,
    /// Failure while initializing the GPU device.
    Initialization,
    /// The GPU operation timed out.
    Timeout,
    /// A validation error was raised by the GPU API. Recovered like the
    /// others, within the same attempt budget: one that comes back on every
    /// generation (a bug in what is drawn, not a passing state) uses the
    /// budget up and ends in [`GpuRecoveryStatus::Exhausted`].
    Validation,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Lifecycle state of GPU recovery.
pub enum GpuRecoveryStatus {
    /// No GPU device has been requested yet, or the host gave it back on
    /// purpose ([`GpuRecovery::rest`]).
    Dormant,
    /// Device initialization is in progress.
    Initializing,
    /// The GPU is ready for rendering.
    Ready,
    /// A fault was reported and recovery has not started yet.
    Faulted,
    /// Waiting before the next recovery attempt.
    Backoff,
    /// All recovery attempts were used up.
    Exhausted,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Limits for GPU recovery attempts and timeouts.
pub struct GpuRecoveryPolicy {
    /// Maximum number of recovery attempts.
    pub max_attempts: u32,
    /// Delay between recovery attempts.
    pub retry_delay: Duration,
    /// Positive duration up to five minutes; prevents an unrepresentable deadline.
    pub initialization_timeout: Duration,
    /// Time the GPU must stay ready before the attempt counter resets.
    pub stable_period: Duration,
}
impl Default for GpuRecoveryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            retry_delay: Duration::from_millis(250),
            initialization_timeout: Duration::from_secs(15),
            stable_period: Duration::from_secs(60),
        }
    }
}
impl GpuRecoveryPolicy {
    /// Checks that the policy values are usable: `max_attempts` within
    /// `1..=16`, `retry_delay` within `(0, 60 s]`, `initialization_timeout`
    /// within `(0, 300 s]` and a non-zero `stable_period`. Returns the policy,
    /// or the first field out of range.
    pub fn validate(self) -> Result<Self, GpuRecoveryPolicyError> {
        if self.max_attempts == 0 || self.max_attempts > 16 {
            return Err(GpuRecoveryPolicyError::MaxAttempts {
                max_attempts: self.max_attempts,
            });
        }
        if self.retry_delay.is_zero() || self.retry_delay > Duration::from_secs(60) {
            return Err(GpuRecoveryPolicyError::RetryDelay {
                retry_delay: self.retry_delay,
            });
        }
        if self.initialization_timeout.is_zero()
            || self.initialization_timeout > Duration::from_secs(300)
        {
            return Err(GpuRecoveryPolicyError::InitializationTimeout {
                initialization_timeout: self.initialization_timeout,
            });
        }
        if self.stable_period.is_zero() {
            return Err(GpuRecoveryPolicyError::StablePeriod);
        }
        Ok(self)
    }
}

/// A [`GpuRecoveryPolicy`] field out of its range; returned by
/// [`GpuRecoveryPolicy::validate`] and [`GpuRecovery::new`].
///
/// ```
/// use iron_engine_core::recovery::{GpuRecoveryPolicy, GpuRecoveryPolicyError};
///
/// let policy = GpuRecoveryPolicy { max_attempts: 0, ..Default::default() };
/// assert_eq!(
///     policy.validate(),
///     Err(GpuRecoveryPolicyError::MaxAttempts { max_attempts: 0 })
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GpuRecoveryPolicyError {
    /// `max_attempts` is zero or above 16.
    MaxAttempts {
        /// The rejected value.
        max_attempts: u32,
    },
    /// `retry_delay` is zero or above 60 seconds.
    RetryDelay {
        /// The rejected value.
        retry_delay: Duration,
    },
    /// `initialization_timeout` is zero or above five minutes.
    InitializationTimeout {
        /// The rejected value.
        initialization_timeout: Duration,
    },
    /// `stable_period` is zero.
    StablePeriod,
}

impl std::fmt::Display for GpuRecoveryPolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invalid GPU recovery policy: ")?;
        match self {
            Self::MaxAttempts { max_attempts } => {
                write!(f, "max_attempts {max_attempts} outside 1..=16")
            }
            Self::RetryDelay { retry_delay } => {
                write!(f, "retry_delay {retry_delay:?} outside (0, 60 s]")
            }
            Self::InitializationTimeout {
                initialization_timeout,
            } => write!(
                f,
                "initialization_timeout {initialization_timeout:?} outside (0, 300 s]"
            ),
            Self::StablePeriod => f.write_str("stable_period is zero"),
        }
    }
}

impl std::error::Error for GpuRecoveryPolicyError {}
#[derive(Debug, Clone, Copy)]
/// Snapshot of the recovery state at one point in time.
pub struct GpuRecoverySnapshot {
    /// Generation counter; callbacks from older generations are ignored.
    pub generation: u64,
    /// Current recovery status.
    pub status: GpuRecoveryStatus,
    /// Number of attempts made in the current failure cycle.
    pub attempts: u32,
    /// Most recent fault, if any.
    pub last_fault: Option<GpuFault>,
    /// Deadline for the current initialization attempt, if one is running.
    pub deadline: Option<Instant>,
}
/// Longest fault message kept, in bytes: a validation message names the
/// resources involved and is rarely past a few hundred bytes.
const MAX_FAULT_DETAIL: usize = 4096;

#[derive(Debug)]
struct State {
    snapshot: GpuRecoverySnapshot,
    /// The message of `snapshot.last_fault` (the snapshot stays `Copy`).
    last_fault_detail: Option<String>,
    ready_at: Option<Instant>,
    policy: GpuRecoveryPolicy,
}
/// Share with callbacks, not across different app/device owners.
#[derive(Debug, Clone)]
pub struct GpuRecovery(Arc<Mutex<State>>);
impl Default for GpuRecovery {
    fn default() -> Self {
        Self::from_valid_policy(GpuRecoveryPolicy::default())
    }
}
impl GpuRecovery {
    fn from_valid_policy(policy: GpuRecoveryPolicy) -> Self {
        Self(Arc::new(Mutex::new(State {
            policy,
            last_fault_detail: None,
            ready_at: None,
            snapshot: GpuRecoverySnapshot {
                generation: 0,
                status: GpuRecoveryStatus::Dormant,
                attempts: 0,
                last_fault: None,
                deadline: None,
            },
        })))
    }
    /// Creates a recovery state machine with the given policy, or returns an error if the policy is invalid.
    pub fn new(policy: GpuRecoveryPolicy) -> Result<Self, GpuRecoveryPolicyError> {
        Ok(Self::from_valid_policy(policy.validate()?))
    }
    /// Returns a copy of the current recovery state.
    pub fn snapshot(&self) -> GpuRecoverySnapshot {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).snapshot
    }
    /// The message that came with the last fault (the wgpu error text, for
    /// example), when the reporter had one.
    pub fn last_fault_detail(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .last_fault_detail
            .clone()
    }
    /// Records a fault for `generation` at `now`; returns false if the fault is stale.
    pub fn report_fault(&self, generation: u64, fault: GpuFault, now: Instant) -> bool {
        self.report_fault_with_detail(generation, fault, "", now)
    }
    /// [`report_fault`](Self::report_fault) with the message the GPU API gave
    /// (kept up to 4 KiB, read back with
    /// [`last_fault_detail`](Self::last_fault_detail)). A stale fault keeps
    /// the message of the fault that counted.
    pub fn report_fault_with_detail(
        &self,
        generation: u64,
        fault: GpuFault,
        detail: &str,
        now: Instant,
    ) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if generation != s.snapshot.generation
            || !matches!(
                s.snapshot.status,
                GpuRecoveryStatus::Ready | GpuRecoveryStatus::Initializing
            )
        {
            return false;
        }
        // Stable-period reset only applies to a generation that actually became Ready.
        if s.snapshot.status == GpuRecoveryStatus::Ready
            && s.ready_at
                .is_some_and(|at| now.saturating_duration_since(at) >= s.policy.stable_period)
        {
            s.snapshot.attempts = 0;
        }
        s.snapshot.last_fault = Some(fault);
        s.last_fault_detail = bounded_detail(detail);
        // Every class, validation included, is retried within the same
        // budget: a passing error (a surface reconfigured while another
        // thread submits) gets a new generation, and one that comes back on
        // every generation uses the budget up.
        s.snapshot.status = if s.snapshot.attempts >= s.policy.max_attempts {
            GpuRecoveryStatus::Exhausted
        } else {
            GpuRecoveryStatus::Faulted
        };
        s.snapshot.deadline = None;
        true
    }
    /// Starts an initialization attempt at `now` and returns its generation, or None if no attempt may start.
    pub fn begin_attempt(&self, now: Instant) -> Option<u64> {
        let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if !matches!(
            s.snapshot.status,
            GpuRecoveryStatus::Dormant | GpuRecoveryStatus::Faulted | GpuRecoveryStatus::Backoff
        ) || s.snapshot.deadline.is_some_and(|d| now < d)
        {
            return None;
        }
        if s.snapshot.attempts >= s.policy.max_attempts {
            s.snapshot.status = GpuRecoveryStatus::Exhausted;
            return None;
        }
        // Initial startup does not consume one of the recovery attempts.
        if s.snapshot.status != GpuRecoveryStatus::Dormant {
            s.snapshot.attempts += 1;
        }
        s.snapshot.generation = s.snapshot.generation.saturating_add(1);
        // A new generation has not been Ready yet: drop the previous timestamp.
        s.ready_at = None;
        s.snapshot.status = GpuRecoveryStatus::Initializing;
        s.snapshot.deadline = now.checked_add(s.policy.initialization_timeout);
        Some(s.snapshot.generation)
    }
    /// Marks the attempt of `generation` as ready; returns false if the generation is stale.
    pub fn mark_ready(&self, generation: u64, now: Instant) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if generation != s.snapshot.generation
            || s.snapshot.status != GpuRecoveryStatus::Initializing
        {
            return false;
        }
        s.snapshot.status = GpuRecoveryStatus::Ready;
        s.snapshot.deadline = None;
        s.ready_at = Some(now);
        true
    }
    /// The host gave back a working device on purpose (every window hidden):
    /// not a fault. The next [`begin_attempt`](Self::begin_attempt) starts a
    /// new generation and uses none of the recovery attempts; callbacks of the
    /// old one are ignored from now on. Returns false unless the GPU is ready.
    pub fn rest(&self) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if s.snapshot.status != GpuRecoveryStatus::Ready {
            return false;
        }
        s.snapshot.status = GpuRecoveryStatus::Dormant;
        s.snapshot.deadline = None;
        true
    }
    /// Records a failed initialization of `generation`; returns false if the generation is stale.
    pub fn initialization_failed(&self, generation: u64, fault: GpuFault, now: Instant) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if generation != s.snapshot.generation
            || s.snapshot.status != GpuRecoveryStatus::Initializing
        {
            return false;
        }
        s.snapshot.attempts = s.snapshot.attempts.max(1);
        s.snapshot.last_fault = Some(fault);
        s.last_fault_detail = None;
        if s.snapshot.attempts >= s.policy.max_attempts {
            s.snapshot.status = GpuRecoveryStatus::Exhausted;
            s.snapshot.deadline = None;
        } else {
            s.snapshot.status = GpuRecoveryStatus::Backoff;
            s.snapshot.deadline = now.checked_add(
                s.policy
                    .retry_delay
                    .saturating_mul(1 << s.snapshot.attempts.min(8)),
            );
        }
        true
    }
    /// Call on the initialization deadline. Old result callbacks are then ignored.
    pub fn expire_initialization(&self, now: Instant) -> bool {
        let s = self.snapshot();
        s.status == GpuRecoveryStatus::Initializing
            && s.deadline.is_some_and(|d| now >= d)
            && self.initialization_failed(s.generation, GpuFault::Timeout, now)
    }
    /// Explicit operator/application retry after exhausted attempts or a validation fix.
    pub fn retry(&self) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if s.snapshot.status != GpuRecoveryStatus::Exhausted {
            return false;
        }
        s.snapshot.attempts = 0;
        s.snapshot.status = GpuRecoveryStatus::Faulted;
        s.snapshot.deadline = None;
        true
    }
}
/// `detail` trimmed, cut at [`MAX_FAULT_DETAIL`] on a character boundary;
/// `None` when empty.
fn bounded_detail(detail: &str) -> Option<String> {
    let detail = detail.trim();
    if detail.is_empty() {
        return None;
    }
    let mut end = detail.len().min(MAX_FAULT_DETAIL);
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    Some(detail[..end].to_owned())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_device_given_back_on_purpose_costs_no_recovery_attempt() -> Result<(), &'static str> {
        let r = GpuRecovery::default();
        let t = Instant::now();
        assert!(!r.rest(), "nothing to give back yet");
        // More rests than the policy has attempts.
        for generation in 1..=8 {
            assert_eq!(r.begin_attempt(t), Some(generation));
            assert!(!r.rest(), "not while it initializes");
            assert!(r.mark_ready(generation, t));
            assert!(r.rest());
            assert!(!r.report_fault(generation, GpuFault::DeviceLost, t));
        }
        assert_eq!(r.snapshot().attempts, 0);
        assert_eq!(r.snapshot().last_fault, None);
        Ok(())
    }
    #[test]
    fn generations_backoff_exhaustion_and_explicit_retry() -> Result<(), Box<dyn std::error::Error>>
    {
        let r = GpuRecovery::default();
        let t = Instant::now();
        let first = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.mark_ready(first, t));
        assert!(r.report_fault(first, GpuFault::DeviceLost, t));
        let second = r.begin_attempt(t).ok_or("retry")?;
        assert!(!r.report_fault(first, GpuFault::OutOfMemory, t));
        assert!(r.initialization_failed(second, GpuFault::Initialization, t));
        assert!(r.begin_attempt(t).is_none());
        let third = r
            .begin_attempt(t + Duration::from_secs(1))
            .ok_or("backoff")?;
        assert!(r.initialization_failed(
            third,
            GpuFault::Initialization,
            t + Duration::from_secs(1)
        ));
        let fourth = r
            .begin_attempt(t + Duration::from_secs(3))
            .ok_or("retry3")?;
        assert!(r.initialization_failed(
            fourth,
            GpuFault::Initialization,
            t + Duration::from_secs(3)
        ));
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Exhausted);
        assert!(r.begin_attempt(t + Duration::from_secs(90)).is_none());
        assert!(r.retry());
        assert!(r.begin_attempt(t + Duration::from_secs(90)).is_some());
        Ok(())
    }
    #[test]
    fn timeout_validation_and_stable_reset() -> Result<(), Box<dyn std::error::Error>> {
        assert!(GpuRecovery::new(GpuRecoveryPolicy {
            initialization_timeout: Duration::MAX,
            ..Default::default()
        })
        .is_err());
        assert!(GpuRecovery::new(GpuRecoveryPolicy {
            initialization_timeout: Duration::ZERO,
            ..Default::default()
        })
        .is_err());
        let r = GpuRecovery::default();
        let t = Instant::now();
        let g = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.expire_initialization(t + Duration::from_secs(16)));
        assert!(!r.mark_ready(g, t));
        let g = r
            .begin_attempt(t + Duration::from_secs(20))
            .ok_or("retry")?;
        assert!(r.mark_ready(g, t));
        assert!(r.report_fault(g, GpuFault::DeviceLost, t + Duration::from_secs(61)));
        assert_eq!(r.snapshot().attempts, 0);
        let g = r
            .begin_attempt(t + Duration::from_secs(61))
            .ok_or("retry")?;
        assert!(r.report_fault(g, GpuFault::Validation, t));
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Faulted);
        Ok(())
    }
    #[test]
    fn each_policy_field_out_of_range_has_its_own_variant() {
        let bad = |policy: GpuRecoveryPolicy| GpuRecovery::new(policy).err();
        let err = bad(GpuRecoveryPolicy {
            max_attempts: 17,
            ..Default::default()
        });
        assert_eq!(
            err,
            Some(GpuRecoveryPolicyError::MaxAttempts { max_attempts: 17 })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid GPU recovery policy: max_attempts 17 outside 1..=16")
        );
        let err = bad(GpuRecoveryPolicy {
            retry_delay: Duration::ZERO,
            ..Default::default()
        });
        assert_eq!(
            err,
            Some(GpuRecoveryPolicyError::RetryDelay {
                retry_delay: Duration::ZERO
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid GPU recovery policy: retry_delay 0ns outside (0, 60 s]")
        );
        let err = bad(GpuRecoveryPolicy {
            initialization_timeout: Duration::from_secs(301),
            ..Default::default()
        });
        assert_eq!(
            err,
            Some(GpuRecoveryPolicyError::InitializationTimeout {
                initialization_timeout: Duration::from_secs(301)
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid GPU recovery policy: initialization_timeout 301s outside (0, 300 s]")
        );
        let err = bad(GpuRecoveryPolicy {
            stable_period: Duration::ZERO,
            ..Default::default()
        });
        assert_eq!(err, Some(GpuRecoveryPolicyError::StablePeriod));
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid GPU recovery policy: stable_period is zero")
        );
    }
    /// Reports `fault` on each new generation, right after it is ready,
    /// until recovery gives up; returns how many generations ran.
    fn fault_every_generation(r: &GpuRecovery, fault: GpuFault, t: Instant) -> u32 {
        let mut generations = 0;
        while let Some(g) = r.begin_attempt(t) {
            generations += 1;
            assert!(r.mark_ready(g, t));
            assert!(r.report_fault(g, fault, t));
            assert!(generations <= 16, "recovery must be bounded");
        }
        generations
    }
    /// A validation fault (the F11 case: a surface reconfigured while
    /// another thread submits) gets a new generation, which draws again.
    #[test]
    fn a_passing_validation_fault_recovers_in_a_new_generation(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let r = GpuRecovery::default();
        let t = Instant::now();
        let first = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.mark_ready(first, t));
        assert!(r.report_fault(first, GpuFault::Validation, t));
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Faulted);
        let second = r.begin_attempt(t).ok_or("recovery")?;
        assert_eq!(second, first + 1);
        assert!(r.mark_ready(second, t));
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Ready);
        assert_eq!(r.snapshot().attempts, 1);
        Ok(())
    }
    /// A validation fault that comes back on every generation (every
    /// frame) ends on the error screen after the policy's attempts, and
    /// does not loop.
    #[test]
    fn a_validation_fault_on_every_generation_exhausts() -> Result<(), Box<dyn std::error::Error>> {
        let r = GpuRecovery::default();
        let t = Instant::now();
        let startup = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.mark_ready(startup, t));
        assert!(r.report_fault(startup, GpuFault::Validation, t));
        let max = GpuRecoveryPolicy::default().max_attempts;
        assert_eq!(fault_every_generation(&r, GpuFault::Validation, t), max);
        let s = r.snapshot();
        assert_eq!(s.status, GpuRecoveryStatus::Exhausted);
        assert_eq!(s.attempts, max);
        assert_eq!(s.last_fault, Some(GpuFault::Validation));
        assert!(r.begin_attempt(t + Duration::from_secs(3600)).is_none());
        // A stricter policy stops sooner.
        let r = GpuRecovery::new(GpuRecoveryPolicy {
            max_attempts: 1,
            ..Default::default()
        })?;
        let startup = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.mark_ready(startup, t));
        assert!(r.report_fault(startup, GpuFault::Validation, t));
        assert_eq!(fault_every_generation(&r, GpuFault::Validation, t), 1);
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Exhausted);
        Ok(())
    }
    /// The "Try again" of the error screen. Validation faults on every
    /// generation end recovery; the user's retry gives back the whole
    /// attempt budget, and the next `begin_attempt` starts a new generation.
    #[test]
    fn user_retry_after_a_validation_fault_starts_a_fresh_generation(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let r = GpuRecovery::default();
        let t = Instant::now();
        let startup = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.mark_ready(startup, t));
        assert!(r.report_fault(startup, GpuFault::Validation, t));
        fault_every_generation(&r, GpuFault::Validation, t);
        let first = r.snapshot().generation;
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Exhausted);
        assert!(r.begin_attempt(t).is_none(), "no attempt without the user");
        assert!(r.retry());
        assert_eq!(r.snapshot().attempts, 0);
        assert!(!r.retry(), "one retry per exhaustion");
        let second = r.begin_attempt(t).ok_or("retry")?;
        assert_eq!(second, first + 1);
        assert!(!r.report_fault(first, GpuFault::Validation, t), "stale");
        // The budget is whole again: a failed initialization backs off.
        assert!(r.initialization_failed(second, GpuFault::Initialization, t));
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Backoff);
        Ok(())
    }

    /// A retry that fails again ends in Exhausted again (the error
    /// screen comes back), and retry is refused in every other state.
    #[test]
    fn a_failed_user_retry_exhausts_again() -> Result<(), Box<dyn std::error::Error>> {
        let r = GpuRecovery::default();
        let t = Instant::now();
        assert!(!r.retry(), "dormant");
        let g = r.begin_attempt(t).ok_or("startup")?;
        assert!(!r.retry(), "initializing");
        assert!(r.mark_ready(g, t));
        assert!(!r.retry(), "ready");
        assert!(r.report_fault(g, GpuFault::Validation, t));
        assert!(!r.retry(), "faulted, still within the budget");
        fault_every_generation(&r, GpuFault::Validation, t);
        assert!(r.retry());
        fault_every_generation(&r, GpuFault::Validation, t);
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Exhausted);
        assert!(r.retry());
        assert!(r.begin_attempt(t).is_some());
        Ok(())
    }

    /// The GPU API's message travels with the fault that counted: a
    /// stale report does not replace it, a long one is cut on a character
    /// boundary, and a fault without a message clears the previous one.
    #[test]
    fn the_fault_message_is_kept_with_the_fault_that_counted(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let r = GpuRecovery::default();
        let t = Instant::now();
        let g = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.mark_ready(g, t));
        assert_eq!(r.last_fault_detail(), None);
        let message = "Validation Error

Caused by:
  In a set_scissor_rect command";
        assert!(r.report_fault_with_detail(g, GpuFault::DeviceLost, message, t));
        assert_eq!(r.last_fault_detail().as_deref(), Some(message));
        assert!(!r.report_fault_with_detail(g, GpuFault::Internal, "late", t));
        assert_eq!(r.last_fault_detail().as_deref(), Some(message), "stale");
        let g = r.begin_attempt(t).ok_or("retry")?;
        assert!(r.mark_ready(g, t));
        let long = "é".repeat(MAX_FAULT_DETAIL);
        assert!(r.report_fault_with_detail(g, GpuFault::DeviceLost, &long, t));
        let kept = r.last_fault_detail().ok_or("kept")?;
        assert!(kept.len() <= MAX_FAULT_DETAIL && kept.len() >= MAX_FAULT_DETAIL - 1);
        assert!(kept.chars().all(|c| c == 'é'));
        let g = r.begin_attempt(t).ok_or("retry")?;
        assert!(r.report_fault(g, GpuFault::DeviceLost, t));
        assert_eq!(r.last_fault_detail(), None);
        Ok(())
    }

    #[test]
    fn stale_ready_at_does_not_reset_attempts_of_new_generation(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let r = GpuRecovery::default();
        let t = Instant::now();
        let g = r.begin_attempt(t).ok_or("startup")?;
        assert!(r.mark_ready(g, t));
        assert!(r.report_fault(g, GpuFault::DeviceLost, t + Duration::from_secs(1)));
        let mut now = t + Duration::from_secs(2);
        // Each new attempt faults while Initializing, long after the old Ready.
        for _ in 0..3 {
            now += Duration::from_secs(120);
            let Some(g) = r.begin_attempt(now) else {
                break;
            };
            assert!(r.report_fault(g, GpuFault::DeviceLost, now + Duration::from_secs(100)));
        }
        assert_eq!(r.snapshot().status, GpuRecoveryStatus::Exhausted);
        assert!(r.snapshot().attempts >= 3);
        Ok(())
    }
}
