//! OS memory budget as a generic contract (D9, REN-06, MOT-10).
//! No type here carries the name of a system.

use crate::PlatformResult;
use std::time::Duration;

/// PCI identity of the adapter, the same one `wgpu::AdapterInfo` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuAdapterId {
    /// PCI identifier of the vendor.
    pub vendor: u32,
    /// PCI identifier of the device.
    pub device: u32,
}

/// Usage and budget assigned by the OS to *this process* (not system totals).
/// "Local" is not necessarily dedicated VRAM on unified-memory GPUs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsVideoMemorySample {
    /// Local identifier (LUID) of the adapter.
    pub adapter_luid: i64,
    /// Local memory used by this process (bytes).
    pub local_usage: u64,
    /// Local memory budget assigned to this process (bytes).
    pub local_budget: u64,
    /// Non-local memory used by this process (bytes).
    pub non_local_usage: u64,
    /// Non-local memory budget assigned to this process (bytes).
    pub non_local_budget: u64,
}

/// Video memory monitor of an adapter. Create and use it on the same native
/// profile/completion thread; it is `Send` so it can be moved to that thread once.
pub trait GpuMemoryMonitor: Send + std::fmt::Debug {
    /// Read-only reading: it never reserves memory nor alters resources.
    fn sample(&self) -> PlatformResult<OsVideoMemorySample>;
}

/// Source of the OS video memory budget.
pub trait OsMemoryBudget: Send + Sync {
    /// `true` when the OS reports a per-process video memory budget.
    fn supports_gpu_budget(&self) -> bool;
    /// Ambiguous identities (two identical GPUs) must fail, not pick one.
    fn open_gpu_monitor(&self, adapter: GpuAdapterId) -> PlatformResult<Box<dyn GpuMemoryMonitor>>;
}

/// Headroom and freshness of the OS budget observations. Independent of the
/// logical payload limits of the frame governor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsMemoryBudgetPolicy {
    /// Minimum headroom, in bytes, that must remain from the budget.
    pub minimum_headroom_bytes: u64,
    /// Headroom required as a fraction of the budget, in basis points (1/10 000).
    pub headroom_basis_points: u32,
    /// Recovery margin, in basis points (1/10 000).
    pub recovery_basis_points: u32,
    /// Interval between two queries to the OS.
    pub sample_interval: Duration,
    /// Maximum age of a reading for it to still be valid.
    pub max_sample_age: Duration,
}

impl Default for OsMemoryBudgetPolicy {
    fn default() -> Self {
        Self {
            minimum_headroom_bytes: 64 * 1024 * 1024,
            headroom_basis_points: 1000,
            recovery_basis_points: 500,
            sample_interval: Duration::from_millis(250),
            max_sample_age: Duration::from_secs(2),
        }
    }
}

impl OsMemoryBudgetPolicy {
    /// Rejects incoherent combinations (headroom of 100 % or more, zero interval, a reading that expires before the interval).
    /// Returns the policy, or the first field out of range.
    pub fn validate(self) -> Result<Self, MemoryBudgetError> {
        if self.headroom_basis_points >= 10_000 {
            return Err(MemoryBudgetError::Headroom {
                basis_points: self.headroom_basis_points,
            });
        }
        if self.recovery_basis_points >= 10_000 {
            return Err(MemoryBudgetError::Recovery {
                basis_points: self.recovery_basis_points,
            });
        }
        if self.sample_interval.is_zero() {
            return Err(MemoryBudgetError::ZeroSampleInterval);
        }
        if self.max_sample_age < self.sample_interval {
            return Err(MemoryBudgetError::SampleAgeBelowInterval {
                max_sample_age: self.max_sample_age,
                sample_interval: self.sample_interval,
            });
        }
        Ok(self)
    }

    /// Usable limit of an OS budget after discounting the headroom.
    pub fn limit(self, budget: u64) -> u64 {
        budget.saturating_sub(
            self.minimum_headroom_bytes
                .max(fraction(budget, self.headroom_basis_points)),
        )
    }
}

/// An [`OsMemoryBudgetPolicy`] field out of its range; returned by
/// [`OsMemoryBudgetPolicy::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MemoryBudgetError {
    /// `headroom_basis_points` is 100 % (`10_000`) or more.
    Headroom {
        /// The rejected value.
        basis_points: u32,
    },
    /// `recovery_basis_points` is 100 % (`10_000`) or more.
    Recovery {
        /// The rejected value.
        basis_points: u32,
    },
    /// `sample_interval` is zero.
    ZeroSampleInterval,
    /// `max_sample_age` is shorter than `sample_interval`: every reading
    /// would expire before the next one.
    SampleAgeBelowInterval {
        /// The rejected maximum age.
        max_sample_age: Duration,
        /// The sampling interval it must cover.
        sample_interval: Duration,
    },
}

impl std::fmt::Display for MemoryBudgetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invalid OS memory headroom/freshness policy: ")?;
        match self {
            Self::Headroom { basis_points } => {
                write!(f, "headroom_basis_points {basis_points} is 10000 or more")
            }
            Self::Recovery { basis_points } => {
                write!(f, "recovery_basis_points {basis_points} is 10000 or more")
            }
            Self::ZeroSampleInterval => f.write_str("sample_interval is zero"),
            Self::SampleAgeBelowInterval {
                max_sample_age,
                sample_interval,
            } => write!(
                f,
                "max_sample_age {max_sample_age:?} is shorter than sample_interval {sample_interval:?}"
            ),
        }
    }
}

impl std::error::Error for MemoryBudgetError {}

/// Fraction in basis points (`10_000` = 100%).
pub fn fraction(bytes: u64, basis_points: u32) -> u64 {
    ((u128::from(bytes) * u128::from(basis_points)) / 10_000) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_is_valid_and_limit_subtracts_the_larger_headroom() {
        let policy = OsMemoryBudgetPolicy::default();
        assert!(policy.validate().is_ok());
        // 10% of 4 GiB (~409 MiB) is more than the 64 MiB minimum.
        let four_gib = 4u64 << 30;
        assert_eq!(policy.limit(four_gib), four_gib - fraction(four_gib, 1000));
        // With a small budget the absolute minimum applies.
        assert_eq!(policy.limit(100 << 20), (100 << 20) - (64 << 20));
        assert_eq!(policy.limit(10), 0);
    }

    #[test]
    fn invalid_policies_are_rejected() {
        let ok = OsMemoryBudgetPolicy::default();
        assert!(OsMemoryBudgetPolicy {
            headroom_basis_points: 10_000,
            ..ok
        }
        .validate()
        .is_err());
        assert!(OsMemoryBudgetPolicy {
            sample_interval: Duration::ZERO,
            ..ok
        }
        .validate()
        .is_err());
        assert!(OsMemoryBudgetPolicy {
            max_sample_age: Duration::from_millis(1),
            ..ok
        }
        .validate()
        .is_err());
    }

    #[test]
    fn each_field_out_of_range_has_its_own_variant_and_text() {
        let ok = OsMemoryBudgetPolicy::default();
        let err = OsMemoryBudgetPolicy {
            headroom_basis_points: 10_000,
            ..ok
        }
        .validate()
        .err();
        assert_eq!(
            err,
            Some(MemoryBudgetError::Headroom {
                basis_points: 10_000
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid OS memory headroom/freshness policy: headroom_basis_points 10000 is 10000 or more")
        );
        let err = OsMemoryBudgetPolicy {
            recovery_basis_points: 12_000,
            ..ok
        }
        .validate()
        .err();
        assert_eq!(
            err,
            Some(MemoryBudgetError::Recovery {
                basis_points: 12_000
            })
        );
        let err = OsMemoryBudgetPolicy {
            sample_interval: Duration::ZERO,
            ..ok
        }
        .validate()
        .err();
        assert_eq!(err, Some(MemoryBudgetError::ZeroSampleInterval));
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid OS memory headroom/freshness policy: sample_interval is zero")
        );
        let err = OsMemoryBudgetPolicy {
            max_sample_age: Duration::from_millis(1),
            ..ok
        }
        .validate()
        .err();
        assert_eq!(
            err,
            Some(MemoryBudgetError::SampleAgeBelowInterval {
                max_sample_age: Duration::from_millis(1),
                sample_interval: ok.sample_interval,
            })
        );
        assert_eq!(
            err.map(|e| e.to_string()).as_deref(),
            Some("Invalid OS memory headroom/freshness policy: max_sample_age 1ms is shorter than sample_interval 250ms")
        );
    }
}
