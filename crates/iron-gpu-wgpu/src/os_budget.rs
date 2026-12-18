//! OS video-memory budgets are independent of logical payload accounting.
//! The policy type lives in `iron-platform`, so it carries no OS name.
use super::GpuMemoryObservation;
use crate::HostInstant as Instant;
use iron_platform::memory::fraction;
pub use iron_platform::{MemoryBudgetError, OsMemoryBudgetPolicy};

/// State of the last OS budget observation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum OsBudgetStatus {
    /// No OS budget policy is configured.
    #[default]
    Disabled,
    /// A policy is set but no observation has been accepted yet.
    Pending,
    /// The last observation is fresh and complete.
    Available,
    /// The last observation lacks usage, budget or adapter identity.
    Unavailable,
    /// The last observation is older than the policy allows.
    Stale,
    /// The adapter identity changed or the sample time is inconsistent.
    Invalid,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
/// Read-only view of the OS budget state at one instant.
pub struct OsBudgetSnapshot {
    /// Status of the last observation.
    pub status: OsBudgetStatus,
    /// The configured policy, if any.
    pub policy: Option<OsMemoryBudgetPolicy>,
    /// The last accepted observation.
    pub observation: GpuMemoryObservation,
    /// When the last observation was taken, if any.
    pub sampled_at: Option<Instant>,
    /// Number of accepted observations.
    pub updates: u64,
    /// Effective local (video) memory limit when the status is available.
    pub local_limit_bytes: Option<u64>,
    /// Effective non-local memory limit when available and active.
    pub non_local_limit_bytes: Option<u64>,
    /// Last segment decision; pending/stale observations conservatively serialize.
    pub under_pressure: bool,
}
#[derive(Default)]
pub(crate) struct BudgetState {
    policy: Option<OsMemoryBudgetPolicy>,
    observation: GpuMemoryObservation,
    sampled_at: Option<Instant>,
    updates: u64,
    local_pressure: bool,
    non_local_pressure: bool,
    pinned_luid: Option<i64>,
    invalid_identity: bool,
}
impl BudgetState {
    pub(crate) fn configure(
        &mut self,
        policy: Option<OsMemoryBudgetPolicy>,
    ) -> Result<(), MemoryBudgetError> {
        let policy = policy.map(OsMemoryBudgetPolicy::validate).transpose()?;
        *self = Self {
            policy,
            ..Default::default()
        };
        Ok(())
    }
    pub(crate) fn update(&mut self, observation: GpuMemoryObservation, at: Instant) -> bool {
        if self.policy.is_none() || self.sampled_at.is_some_and(|old| at < old) {
            return false;
        }
        self.invalid_identity = self
            .pinned_luid
            .zip(observation.os_adapter_luid)
            .is_some_and(|(a, b)| a != b);
        if !self.invalid_identity
            && observation.os_local_usage_bytes.is_some()
            && observation.os_local_budget_bytes.is_some()
        {
            self.pinned_luid = observation.os_adapter_luid.or(self.pinned_luid);
        }
        self.observation = observation;
        self.sampled_at = Some(at);
        self.updates = self.updates.saturating_add(1);
        true
    }
    pub(crate) fn snapshot(&self, now: Instant) -> OsBudgetSnapshot {
        use OsBudgetStatus::*;
        let status = match (self.policy, self.sampled_at) {
            (None, _) => Disabled,
            (Some(_), None) => Pending,
            (Some(_), Some(_)) if self.invalid_identity => Invalid,
            (Some(p), Some(at)) => match now.checked_duration_since(at) {
                None => Invalid,
                Some(age) if age > p.max_sample_age => Stale,
                Some(_)
                    if self.observation.os_local_usage_bytes.is_none()
                        || self.observation.os_local_budget_bytes.is_none()
                        || self.observation.os_adapter_luid.is_none() =>
                {
                    Unavailable
                }
                Some(_) => Available,
            },
        };
        let available = status == Available;
        OsBudgetSnapshot {
            status,
            policy: self.policy,
            observation: self.observation,
            sampled_at: self.sampled_at,
            updates: self.updates,
            local_limit_bytes: if available {
                self.policy
                    .zip(self.observation.os_local_budget_bytes)
                    .map(|(p, b)| p.limit(b))
            } else {
                None
            },
            non_local_limit_bytes: if available && self.non_local_active() {
                self.policy
                    .zip(self.observation.os_non_local_budget_bytes)
                    .map(|(p, b)| p.limit(b))
            } else {
                None
            },
            under_pressure: matches!(status, Pending | Stale | Invalid)
                || (available && (self.local_pressure || self.non_local_pressure)),
        }
    }
    fn non_local_active(&self) -> bool {
        self.observation
            .os_non_local_budget_bytes
            .is_some_and(|b| b > 0)
            || self
                .observation
                .os_non_local_usage_bytes
                .is_some_and(|b| b > 0)
    }
    pub(crate) fn pressure(&mut self, extra: u64, now: Instant) -> bool {
        let snapshot = self.snapshot(now);
        if snapshot.status != OsBudgetStatus::Available {
            if matches!(
                snapshot.status,
                OsBudgetStatus::Unavailable | OsBudgetStatus::Disabled
            ) {
                self.local_pressure = false;
                self.non_local_pressure = false;
            }
            return snapshot.under_pressure;
        }
        if let Some(p) = self.policy {
            let evaluate =
                |usage: Option<u64>, budget: Option<u64>, was: bool| match usage.zip(budget) {
                    Some((usage, budget)) => {
                        let high = p.limit(budget);
                        let limit = if was {
                            high.saturating_sub(fraction(budget, p.recovery_basis_points))
                        } else {
                            high
                        };
                        usage.saturating_add(extra) > limit
                    }
                    None => false,
                };
            self.local_pressure = evaluate(
                self.observation.os_local_usage_bytes,
                self.observation.os_local_budget_bytes,
                self.local_pressure,
            );
            self.non_local_pressure = self.non_local_active()
                && evaluate(
                    self.observation.os_non_local_usage_bytes,
                    self.observation.os_non_local_budget_bytes,
                    self.non_local_pressure,
                );
        }
        self.local_pressure || self.non_local_pressure
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn sample(usage: u64, budget: u64) -> GpuMemoryObservation {
        GpuMemoryObservation {
            os_local_usage_bytes: Some(usage),
            os_local_budget_bytes: Some(budget),
            os_adapter_luid: Some(7),
            os_non_local_budget_bytes: Some(0),
            os_non_local_usage_bytes: Some(0),
            ..Default::default()
        }
    }
    fn state() -> Result<BudgetState, MemoryBudgetError> {
        let mut s = BudgetState::default();
        s.configure(Some(OsMemoryBudgetPolicy {
            minimum_headroom_bytes: 0,
            ..Default::default()
        }))?;
        Ok(s)
    }
    #[test]
    fn budget_shrink_growth_hysteresis_and_no_logical_double_count() -> Result<(), MemoryBudgetError>
    {
        let mut s = state()?;
        let now = Instant::now();
        s.update(sample(700, 1000), now);
        assert!(!s.pressure(100, now));
        s.update(sample(700, 800), now);
        assert!(s.pressure(100, now));
        s.update(sample(700, 1000), now);
        assert!(s.pressure(160, now)); // Recovery at 850, high at 900.
        assert!(!s.pressure(150, now));
        assert_eq!(s.snapshot(now).local_limit_bytes, Some(900));
        s.update(sample(950, 1000), now);
        assert!(s.pressure(0, now));
        let later = now + Duration::from_secs(3);
        assert!(s.pressure(0, later));
        s.update(sample(860, 1000), later);
        assert!(s.pressure(0, later)); // A stale interval must not erase hysteresis.
        s.update(sample(850, 1000), later);
        assert!(!s.pressure(0, later));
        Ok(())
    }
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "needs time to pass; the wasm32 clock stays at zero until a host injects one"
    )]
    fn unavailable_stale_invalid_and_out_of_order_samples() -> Result<(), MemoryBudgetError> {
        let mut s = state()?;
        let now = Instant::now();
        assert!(s.pressure(0, now));
        s.update(sample(1, 1000), now);
        assert!(!s.pressure(1, now));
        assert_eq!(
            s.snapshot(now + Duration::from_secs(3)).status,
            OsBudgetStatus::Stale
        );
        assert!(s.pressure(1, now + Duration::from_secs(3)));
        assert!(!s.update(sample(999, 1000), now - Duration::from_secs(1)));
        let mut wrong = sample(1, 1000);
        wrong.os_adapter_luid = Some(9);
        s.update(wrong, now);
        assert_eq!(s.snapshot(now).status, OsBudgetStatus::Invalid);
        s.update(Default::default(), now);
        assert_eq!(s.snapshot(now).status, OsBudgetStatus::Unavailable);
        assert!(!s.pressure(1, now));
        s.update(sample(1, 1000), now + Duration::from_secs(1));
        assert_eq!(s.snapshot(now).status, OsBudgetStatus::Invalid);
        Ok(())
    }
    #[test]
    fn nonlocal_zero_budget_headroom_and_overflow() -> Result<(), MemoryBudgetError> {
        let mut s = state()?;
        let now = Instant::now();
        let mut o = sample(1, 1000);
        o.os_non_local_usage_bytes = Some(95);
        o.os_non_local_budget_bytes = Some(100);
        s.update(o, now);
        assert!(s.pressure(1, now));
        s.update(sample(0, 0), now);
        assert!(s.pressure(1, now));
        s.update(sample(u64::MAX, u64::MAX), now);
        assert!(s.pressure(u64::MAX, now));
        assert!(OsMemoryBudgetPolicy {
            headroom_basis_points: 10_000,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(OsMemoryBudgetPolicy {
            sample_interval: Duration::ZERO,
            ..Default::default()
        }
        .validate()
        .is_err());
        s.configure(None)?;
        assert!(!s.pressure(u64::MAX, now));
        assert_eq!(s.snapshot(now).status, OsBudgetStatus::Disabled);
        Ok(())
    }
    #[test]
    fn minimum_headroom_and_invalid_configuration_preserve_previous_policy(
    ) -> Result<(), MemoryBudgetError> {
        let mut s = state()?;
        s.configure(Some(OsMemoryBudgetPolicy {
            minimum_headroom_bytes: 200,
            ..Default::default()
        }))?;
        let now = Instant::now();
        s.update(sample(700, 1000), now);
        assert_eq!(s.snapshot(now).local_limit_bytes, Some(800));
        assert!(s.pressure(101, now));
        let previous = s.snapshot(now);
        assert!(s
            .configure(Some(OsMemoryBudgetPolicy {
                max_sample_age: Duration::ZERO,
                ..Default::default()
            }))
            .is_err());
        assert_eq!(s.snapshot(now), previous);
        assert!(!s.pressure(50, now));
        Ok(())
    }
}
