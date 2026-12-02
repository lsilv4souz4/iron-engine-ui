//! Generic rate limit for sensitive actions: a token bucket per key, refilled
//! by the clock when an action is tried (no timer in idle).

use super::attempts::{audit_label, normalize_key};
use super::audit::{AuditKind, AuditLog};
use super::clock::{MonotonicClock, SecurityClock};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// Most keys one limiter tracks (same cap as the attempt guard).
const MAX_KEYS: usize = 1024;

/// The action must wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryAfter(pub Duration);

impl RetryAfter {
    /// Whole seconds to wait, rounded up.
    pub fn secs(&self) -> u64 {
        self.0.as_millis().div_ceil(1000) as u64
    }
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    last: Duration,
}

struct Inner {
    burst: u32,
    window: Duration,
    clock: Rc<dyn SecurityClock>,
    buckets: HashMap<String, Bucket>,
    audit: Option<AuditLog>,
}

/// At most `burst` actions per `window` and key, refilled continuously.
/// Clones share the state.
#[derive(Clone)]
pub struct RateLimiter(Rc<RefCell<Inner>>);

impl std::fmt::Debug for RateLimiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.0.borrow();
        f.debug_struct("RateLimiter")
            .field("burst", &inner.burst)
            .field("window", &inner.window)
            .finish()
    }
}

impl RateLimiter {
    /// Limiter with `burst` actions per `window` and key, on the monotonic clock.
    pub fn new(burst: u32, window: Duration) -> Self {
        Self::with_clock(burst, window, Rc::new(MonotonicClock))
    }

    /// Like [`new`](Self::new), with a custom clock.
    pub fn with_clock(burst: u32, window: Duration, clock: Rc<dyn SecurityClock>) -> Self {
        Self(Rc::new(RefCell::new(Inner {
            burst: burst.max(1),
            window: window.max(Duration::from_millis(1)),
            clock,
            buckets: HashMap::new(),
            audit: None,
        })))
    }

    /// Records rejected actions in `audit`.
    pub fn with_audit(self, audit: AuditLog) -> Self {
        self.0.borrow_mut().audit = Some(audit);
        self
    }

    /// Takes one token of `key`, or says how long to wait for one. Keys are
    /// normalized like [`AttemptGuard`](super::AttemptGuard) keys.
    pub fn try_acquire(&self, key: &str) -> Result<(), RetryAfter> {
        let key = normalize_key(key);
        let mut inner = self.0.borrow_mut();
        let now = inner.clock.now();
        let window = inner.window;
        let burst = f64::from(inner.burst);
        let per_sec = burst / window.as_secs_f64();
        let audit = inner.audit.clone();
        if !inner.buckets.contains_key(&key) && inner.buckets.len() >= MAX_KEYS {
            // A bucket unused for a whole window is full again, as a new one
            // would be: dropping it loses nothing.
            inner
                .buckets
                .retain(|_, b| now.saturating_sub(b.last) < window);
        }
        let result = if !inner.buckets.contains_key(&key) && inner.buckets.len() >= MAX_KEYS {
            // Table full of live buckets: the new key waits a whole window (fail closed).
            Err(RetryAfter(window))
        } else {
            let bucket = inner.buckets.entry(key.clone()).or_insert(Bucket {
                tokens: burst,
                last: now,
            });
            let elapsed = now.saturating_sub(bucket.last).as_secs_f64();
            bucket.tokens = (bucket.tokens + elapsed * per_sec).min(burst);
            bucket.last = now;
            if bucket.tokens >= 1.0 {
                bucket.tokens -= 1.0;
                Ok(())
            } else {
                // A huge window makes the wait too big for `Duration`: saturate.
                let secs = ((1.0 - bucket.tokens) / per_sec).max(0.001);
                let wait = Duration::try_from_secs_f64(secs).unwrap_or(Duration::MAX);
                Err(RetryAfter(wait))
            }
        };
        drop(inner);
        if result.is_err() {
            if let Some(audit) = audit {
                audit.record(AuditKind::RateLimited, &audit_label(&key));
            }
        }
        result
    }

    /// Forgets every key (e.g. after the profile changed).
    pub fn reset(&self) {
        self.0.borrow_mut().buckets.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ManualClock;

    #[test]
    fn burst_then_refill() {
        let clock = ManualClock::new();
        let r = RateLimiter::with_clock(3, Duration::from_secs(3), Rc::new(clock.clone()));
        for _ in 0..3 {
            assert!(r.try_acquire("export").is_ok());
        }
        let wait = r.try_acquire("export");
        assert_eq!(wait.map_err(|w| w.secs()), Err(1));
        assert!(r.try_acquire("other").is_ok());
        clock.advance(Duration::from_secs(1));
        assert!(r.try_acquire("export").is_ok());
        assert!(r.try_acquire("export").is_err());
        r.reset();
        assert!(r.try_acquire("export").is_ok());
    }

    #[test]
    fn keys_differing_in_case_or_spaces_share_one_bucket() {
        let clock = ManualClock::new();
        let r = RateLimiter::with_clock(1, Duration::from_secs(60), Rc::new(clock.clone()));
        assert!(r.try_acquire("Export").is_ok());
        assert!(r.try_acquire(" export ").is_err());
    }

    #[test]
    fn rejected_key_is_audited_without_its_text() {
        let clock = ManualClock::new();
        let audit = AuditLog::new(16);
        let r = RateLimiter::with_clock(1, Duration::from_secs(60), Rc::new(clock.clone()))
            .with_audit(audit.clone());
        assert!(r.try_acquire("usuario-secreto").is_ok());
        assert!(r.try_acquire("usuario-secreto").is_err());
        let subjects: Vec<String> = audit.entries().into_iter().map(|e| e.subject).collect();
        assert_eq!(subjects.len(), 1);
        assert!(subjects.iter().all(|s| !s.contains("usuario")));
    }

    #[test]
    fn full_table_refuses_new_keys_until_buckets_refill() {
        let clock = ManualClock::new();
        let r = RateLimiter::with_clock(2, Duration::from_secs(10), Rc::new(clock.clone()));
        for i in 0..1024 {
            assert!(r.try_acquire(&format!("k{i}")).is_ok());
        }
        assert!(r.try_acquire("novo").is_err());
        assert_eq!(r.0.borrow().buckets.len(), 1024);
        // Full buckets are the same as new ones: they are purged to make room.
        clock.advance(Duration::from_secs(10));
        assert!(r.try_acquire("novo").is_ok());
        assert!(r.0.borrow().buckets.len() <= 1024);
    }

    #[test]
    fn huge_window_does_not_panic() {
        let clock = ManualClock::new();
        let r = RateLimiter::with_clock(1, Duration::MAX, Rc::new(clock.clone()));
        assert!(r.try_acquire("a").is_ok());
        assert!(r.try_acquire("a").is_err());
    }
}
