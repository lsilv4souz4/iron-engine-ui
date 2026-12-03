//! Brute-force protection: attempt counter per key with exponential delay
//! and temporary lockout. No timers: every check compares with the clock.

use super::audit::{AuditKind, AuditLog};
use super::clock::{MonotonicClock, SecurityClock};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// Limits of an [`AttemptGuard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptPolicy {
    /// Failures in a row before a lockout (at least 1).
    pub max_attempts: u32,
    /// Wait after the first failure; doubles after each further failure.
    pub base_delay: Duration,
    /// Cap of the per-failure wait.
    pub max_delay: Duration,
    /// First lockout; doubles at each new lockout of the same key.
    pub lockout: Duration,
    /// Cap of the lockout.
    pub max_lockout: Duration,
}

impl Default for AttemptPolicy {
    /// Standard profile: 5 attempts, 1 s doubling up to 8 s, lockout of 30 s
    /// doubling up to 15 min.
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(8),
            lockout: Duration::from_secs(30),
            max_lockout: Duration::from_secs(15 * 60),
        }
    }
}

impl AttemptPolicy {
    /// Strict profile: 3 attempts, lockout of 5 min doubling up to 1 h.
    pub fn strict() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_secs(2),
            max_delay: Duration::from_secs(16),
            lockout: Duration::from_secs(5 * 60),
            max_lockout: Duration::from_secs(60 * 60),
        }
    }
}

/// The key may not try now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockedOut {
    /// Time left before the next attempt is accepted.
    pub remaining: Duration,
    /// `true` for a lockout (attempts exhausted), `false` for the short
    /// delay between failures.
    pub lockout: bool,
}

impl LockedOut {
    /// Whole seconds left, rounded up (for messages).
    pub fn remaining_secs(&self) -> u64 {
        self.remaining.as_millis().div_ceil(1000) as u64
    }
}

/// Result of a recorded failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptOutcome {
    /// Failures left before the lockout (0 once locked).
    pub attempts_left: u32,
    /// When set, the key must wait this long.
    pub wait: Option<LockedOut>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Entry {
    failures: u32,
    lockouts: u32,
    next_allowed: Duration,
    locked: bool,
    /// Time of the last failure (for purging quiet keys).
    last_seen: Duration,
}

/// Most keys one guard tracks. At the cap, keys quiet for the longest
/// lockout are purged; if none is quiet, a new key is refused (fail closed).
const MAX_KEYS: usize = 1024;

struct Inner {
    policy: AttemptPolicy,
    clock: Rc<dyn SecurityClock>,
    entries: HashMap<String, Entry>,
    audit: Option<AuditLog>,
}

impl Inner {
    /// `true` when `key` is tracked, or a new entry fits (now or after purging).
    fn admits(&self, key: &str, now: Duration) -> bool {
        self.entries.contains_key(key)
            || self.entries.len() < MAX_KEYS
            || self
                .entries
                .values()
                .any(|e| purgeable(e, now, self.policy.max_lockout))
    }

    /// Makes room for one new key when the table is at the cap.
    fn make_room(&mut self, now: Duration) {
        if self.entries.len() >= MAX_KEYS {
            let max_lockout = self.policy.max_lockout;
            self.entries.retain(|_, e| !purgeable(e, now, max_lockout));
        }
    }
}

/// Quiet for at least `max_lockout` with no wait left: its history is no
/// longer needed to tell the next attempt apart.
fn purgeable(entry: &Entry, now: Duration, max_lockout: Duration) -> bool {
    entry.next_allowed <= now && now.saturating_sub(entry.last_seen) >= max_lockout
}

/// Canonical form of a key: spaces around it removed and lowercase, so
/// `"Alice"`, `"alice"` and `" alice "` share one counter.
pub(crate) fn normalize_key(key: &str) -> String {
    key.trim().to_lowercase()
}

/// Opaque label of a normalized key for the audit log and telemetry: a short
/// and stable FNV-1a hash. The key text (often a user name) never goes there.
/// It is not keyed, so a guessable name can still be checked against a list.
pub(crate) fn audit_label(normalized: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("key-{hash:016x}")
}

/// Equality that takes the same time whatever the first differing byte.
/// Different lengths answer at once (the length is not hidden). Same rule as
/// `iron_engine_runtime::conductor::distributed::auth::constant_time_eq`, kept here
/// because that module needs the `distributed` feature.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Shared attempt counter (clones share the state). Keys name what is
/// protected: `"login:alice"`, `"otp"`, `"unlock"`.
///
/// Keys are trimmed and lowercased. At most 1024 keys are tracked. The
/// counters belong to this guard: clones share them, two separate guards do
/// not (use one guard per app).
#[derive(Clone)]
pub struct AttemptGuard(Rc<RefCell<Inner>>);

impl std::fmt::Debug for AttemptGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.0.borrow();
        f.debug_struct("AttemptGuard")
            .field("policy", &inner.policy)
            .field("keys", &inner.entries.len())
            .finish()
    }
}

impl AttemptGuard {
    /// Guard with the given policy and the monotonic clock.
    pub fn new(policy: AttemptPolicy) -> Self {
        Self::with_clock(policy, Rc::new(MonotonicClock))
    }

    /// Guard with the given policy and clock (tests use a manual one).
    pub fn with_clock(policy: AttemptPolicy, clock: Rc<dyn SecurityClock>) -> Self {
        let policy = AttemptPolicy {
            max_attempts: policy.max_attempts.max(1),
            ..policy
        };
        Self(Rc::new(RefCell::new(Inner {
            policy,
            clock,
            entries: HashMap::new(),
            audit: None,
        })))
    }

    /// Records failures and lockouts in `audit` (only the key, never the input).
    pub fn with_audit(self, audit: AuditLog) -> Self {
        self.0.borrow_mut().audit = Some(audit);
        self
    }

    /// Current limits.
    pub fn policy(&self) -> AttemptPolicy {
        self.0.borrow().policy
    }

    /// Replaces the limits; counters are kept.
    pub fn set_policy(&self, policy: AttemptPolicy) {
        self.0.borrow_mut().policy = AttemptPolicy {
            max_attempts: policy.max_attempts.max(1),
            ..policy
        };
    }

    /// `Ok` when `key` may try now.
    pub fn check(&self, key: &str) -> Result<(), LockedOut> {
        let key = normalize_key(key);
        let inner = self.0.borrow();
        let now = inner.clock.now();
        match inner.entries.get(&key) {
            Some(entry) if entry.next_allowed > now => Err(LockedOut {
                remaining: entry.next_allowed - now,
                lockout: entry.locked,
            }),
            Some(_) => Ok(()),
            None if inner.admits(&key, now) => Ok(()),
            // Table full of live keys: the new key waits like a lockout.
            None => Err(LockedOut {
                remaining: inner.policy.lockout,
                lockout: true,
            }),
        }
    }

    /// A wrong attempt.
    pub fn record_failure(&self, key: &str) -> AttemptOutcome {
        let key = normalize_key(key);
        let mut inner = self.0.borrow_mut();
        let now = inner.clock.now();
        let policy = inner.policy;
        let audit = inner.audit.clone();
        let tracked = inner.admits(&key, now);
        let outcome = if !tracked {
            // Not stored: the table is full of live keys (fail closed).
            AttemptOutcome {
                attempts_left: 0,
                wait: Some(LockedOut {
                    remaining: policy.lockout,
                    lockout: true,
                }),
            }
        } else {
            if !inner.entries.contains_key(&key) {
                inner.make_room(now);
            }
            let entry = inner.entries.entry(key.clone()).or_default();
            if entry.locked && entry.next_allowed <= now {
                entry.locked = false;
            }
            entry.last_seen = now;
            entry.failures = entry.failures.saturating_add(1);
            if entry.failures >= policy.max_attempts {
                entry.lockouts = entry.lockouts.saturating_add(1);
                entry.failures = 0;
                entry.locked = true;
                let span = doubled(policy.lockout, entry.lockouts, policy.max_lockout);
                entry.next_allowed = now.saturating_add(span);
                AttemptOutcome {
                    attempts_left: 0,
                    wait: Some(LockedOut {
                        remaining: span,
                        lockout: true,
                    }),
                }
            } else {
                let span = doubled(policy.base_delay, entry.failures, policy.max_delay);
                entry.next_allowed = now.saturating_add(span);
                AttemptOutcome {
                    attempts_left: policy.max_attempts - entry.failures,
                    wait: (!span.is_zero()).then_some(LockedOut {
                        remaining: span,
                        lockout: false,
                    }),
                }
            }
        };
        let locked = outcome.wait.is_some_and(|w| w.lockout);
        drop(inner);
        if let Some(audit) = audit {
            let label = audit_label(&key);
            if tracked {
                audit.record(AuditKind::AttemptFailed, &label);
            }
            if locked {
                audit.record(AuditKind::LockedOut, &label);
            }
        }
        outcome
    }

    /// A right attempt: the counter of `key` is cleared (lockout history too).
    pub fn record_success(&self, key: &str) {
        self.0.borrow_mut().entries.remove(&normalize_key(key));
    }

    /// The key was locked out at least once since its last success: the app
    /// may ask for an extra challenge (second factor, external CAPTCHA).
    pub fn needs_challenge(&self, key: &str) -> bool {
        self.0
            .borrow()
            .entries
            .get(&normalize_key(key))
            .is_some_and(|e| e.lockouts > 0)
    }

    /// Failures in a row of `key` since the last lockout or success.
    pub fn failures(&self, key: &str) -> u32 {
        self.0
            .borrow()
            .entries
            .get(&normalize_key(key))
            .map_or(0, |e| e.failures)
    }
}

/// `base * 2^(n-1)`, capped, without overflow.
fn doubled(base: Duration, n: u32, cap: Duration) -> Duration {
    let shift = n.saturating_sub(1).min(30);
    base.checked_mul(1u32 << shift).unwrap_or(cap).min(cap)
}

/// State of the last attempt made through an [`AttemptBinding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptState {
    /// No attempt made yet.
    Idle,
    /// Right input.
    Accepted,
    /// Wrong input; `attempts_left` before the lockout.
    Rejected {
        /// Failed attempts still allowed before the lockout.
        attempts_left: u32,
    },
    /// Refused without verifying: the key must wait.
    Locked(LockedOut),
}

/// Ties an input (password, OTP, unlock screen) to an [`AttemptGuard`]:
/// checks the guard, calls the app's `verify` and records the result.
/// Used by `with_attempt_policy` of `Md3PasswordField` and `Md3OtpField`.
#[derive(Clone)]
pub struct AttemptBinding {
    guard: AttemptGuard,
    key: Rc<str>,
    verify: Rc<dyn Fn(&str) -> bool>,
    on_success: Option<Rc<dyn Fn()>>,
    state: Rc<std::cell::Cell<AttemptState>>,
    changed: Rc<std::cell::Cell<bool>>,
}

impl std::fmt::Debug for AttemptBinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttemptBinding")
            .field("key", &self.key)
            .field("state", &self.state.get())
            .finish_non_exhaustive()
    }
}

impl AttemptBinding {
    /// Binds `guard` and `key`; `verify` returns `true` for the right input.
    pub fn new(
        guard: AttemptGuard,
        key: impl Into<String>,
        verify: impl Fn(&str) -> bool + 'static,
    ) -> Self {
        Self {
            guard,
            key: Rc::from(key.into()),
            verify: Rc::new(verify),
            on_success: None,
            state: Rc::new(std::cell::Cell::new(AttemptState::Idle)),
            changed: Rc::new(std::cell::Cell::new(false)),
        }
    }

    /// Binds `guard` and `key` to a fixed `secret`, compared in constant time
    /// (the time does not depend on where the first wrong byte is). The length
    /// of the secret is not hidden. The secret is kept in memory and never
    /// printed. Prefer this over [`Self::new`] when the check is an equality.
    pub fn new_secret(
        guard: AttemptGuard,
        key: impl Into<String>,
        secret: impl Into<Vec<u8>>,
    ) -> Self {
        let secret: Vec<u8> = secret.into();
        Self::new(guard, key, move |input| {
            constant_time_eq(input.as_bytes(), &secret)
        })
    }

    /// Called after a right attempt.
    pub fn with_on_success(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_success = Some(Rc::new(callback));
        self
    }

    /// One attempt with `input`. The input is only passed to `verify`.
    pub fn submit(&self, input: &str) -> AttemptState {
        let state = match self.guard.check(&self.key) {
            Err(wait) => AttemptState::Locked(wait),
            Ok(()) if (self.verify)(input) => {
                self.guard.record_success(&self.key);
                AttemptState::Accepted
            }
            Ok(()) => {
                let outcome = self.guard.record_failure(&self.key);
                match outcome.wait {
                    Some(wait) if wait.lockout => AttemptState::Locked(wait),
                    _ => AttemptState::Rejected {
                        attempts_left: outcome.attempts_left,
                    },
                }
            }
        };
        self.state.set(state);
        self.changed.set(true);
        if state == AttemptState::Accepted {
            if let Some(callback) = &self.on_success {
                callback();
            }
        }
        state
    }

    /// The key is waiting now (input should be refused).
    pub fn blocked(&self) -> Option<LockedOut> {
        self.guard.check(&self.key).err()
    }

    /// State of the last attempt.
    pub fn state(&self) -> AttemptState {
        self.state.get()
    }

    /// The state changed since the last call (for widgets that update text).
    pub fn take_changed(&self) -> bool {
        self.changed.replace(false)
    }

    /// The state changed and [`Self::take_changed`] was not called since
    /// (it does not consume the change): a widget that shows the state is
    /// not clean meanwhile.
    pub fn is_changed(&self) -> bool {
        self.changed.get()
    }

    /// The key was locked out since its last success (see [`AttemptGuard::needs_challenge`]).
    pub fn needs_challenge(&self) -> bool {
        self.guard.needs_challenge(&self.key)
    }

    /// Message for `state` in the UI language (`None` when there is nothing to say).
    pub fn message(
        state: AttemptState,
        strings: &iron_engine_core::locale::UiStrings,
    ) -> Option<String> {
        use iron_engine_core::locale::fill;
        match state {
            AttemptState::Idle | AttemptState::Accepted => None,
            AttemptState::Rejected { attempts_left } => Some(fill(
                strings.security_attempts_left,
                &[&attempts_left.to_string()],
            )),
            AttemptState::Locked(wait) => Some(fill(
                strings.security_locked_out,
                &[&wait.remaining_secs().to_string()],
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ManualClock;

    #[test]
    fn binding_reports_states() {
        let (g, clock) = guard();
        let b = AttemptBinding::new(g, "pin", |s| s == "1234");
        assert!(matches!(
            b.submit("0"),
            AttemptState::Rejected { attempts_left: 2 }
        ));
        assert!(b.take_changed() && !b.take_changed());
        assert!(matches!(b.submit("1234"), AttemptState::Locked(_)));
        clock.advance(Duration::from_secs(1));
        assert_eq!(b.submit("1234"), AttemptState::Accepted);
        let pt = iron_engine_core::locale::UiStrings::of(iron_engine_core::locale::Locale::PtBr);
        assert!(
            AttemptBinding::message(AttemptState::Rejected { attempts_left: 2 }, pt)
                .is_some_and(|m| m.contains('2'))
        );
        assert!(AttemptBinding::message(AttemptState::Accepted, pt).is_none());
    }

    fn guard() -> (AttemptGuard, ManualClock) {
        let clock = ManualClock::new();
        let policy = AttemptPolicy {
            max_attempts: 3,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(4),
            lockout: Duration::from_secs(30),
            max_lockout: Duration::from_secs(60),
        };
        (
            AttemptGuard::with_clock(policy, Rc::new(clock.clone())),
            clock,
        )
    }

    #[test]
    fn exponential_delay_then_lockout_then_doubling() {
        let (g, clock) = guard();
        assert!(g.check("k").is_ok());
        let o = g.record_failure("k");
        assert_eq!(o.attempts_left, 2);
        assert_eq!(o.wait.map(|w| w.remaining), Some(Duration::from_secs(1)));
        assert!(g.check("k").is_err());
        clock.advance(Duration::from_secs(1));
        assert!(g.check("k").is_ok());
        let o = g.record_failure("k");
        assert_eq!(o.wait.map(|w| w.remaining), Some(Duration::from_secs(2)));
        clock.advance(Duration::from_secs(2));
        let o = g.record_failure("k");
        assert_eq!(o.attempts_left, 0);
        assert_eq!(
            o.wait,
            Some(LockedOut {
                remaining: Duration::from_secs(30),
                lockout: true
            })
        );
        assert!(g.needs_challenge("k"));
        clock.advance(Duration::from_secs(29));
        assert_eq!(g.check("k").map_err(|l| l.remaining_secs()), Err(1));
        clock.advance(Duration::from_secs(1));
        assert!(g.check("k").is_ok());
        for _ in 0..3 {
            clock.advance(Duration::from_secs(10));
            g.record_failure("k");
        }
        // Second lockout doubles (capped at 60 s).
        assert_eq!(
            g.check("k").map_err(|l| l.remaining),
            Err(Duration::from_secs(60))
        );
        g.record_success("k");
        assert!(g.check("k").is_ok() && !g.needs_challenge("k"));
    }

    #[test]
    fn keys_are_independent_and_overflow_is_capped() {
        let (g, _) = guard();
        g.record_failure("a");
        assert!(g.check("b").is_ok());
        assert_eq!(
            doubled(Duration::from_secs(1), u32::MAX, Duration::from_secs(9)),
            Duration::from_secs(9)
        );
        let zero = AttemptGuard::new(AttemptPolicy {
            max_attempts: 0,
            ..AttemptPolicy::default()
        });
        assert_eq!(zero.policy().max_attempts, 1);
    }

    #[test]
    fn failures_are_audited_without_input() {
        let (g, _) = guard();
        let audit = AuditLog::new(16);
        let g = g.with_audit(audit.clone());
        for _ in 0..3 {
            g.record_failure("login:ana");
        }
        let kinds: Vec<_> = audit.entries().iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds
                .iter()
                .filter(|k| **k == AuditKind::AttemptFailed)
                .count(),
            3
        );
        assert!(kinds.contains(&AuditKind::LockedOut));
    }

    #[test]
    fn keys_differing_in_case_or_spaces_share_one_counter() {
        let (g, _) = guard();
        // Two spellings, two failures: the guard locks at 3, so it stays below that.
        g.record_failure("login:Alice");
        g.record_failure(" login:alice ");
        assert_eq!(g.failures("login:alice"), 2);
        g.record_success("LOGIN:ALICE ");
        assert_eq!(g.failures("login:alice"), 0);
    }

    #[test]
    fn audit_subject_never_carries_the_key_text() {
        let (g, _) = guard();
        let audit = AuditLog::new(16);
        let g = g.with_audit(audit.clone());
        for _ in 0..3 {
            g.record_failure("login:alice-secreto");
        }
        let subjects: Vec<String> = audit.entries().into_iter().map(|e| e.subject).collect();
        assert!(!subjects.is_empty());
        assert!(subjects.iter().all(|s| !s.contains("alice")));
    }

    #[test]
    fn tracked_keys_are_capped_and_quiet_keys_make_room() {
        let (g, clock) = guard();
        for i in 0..1524 {
            g.record_failure(&format!("login:u{i}"));
        }
        assert_eq!(g.0.borrow().entries.len(), 1024);
        // While every tracked key is still live, a new key is refused.
        assert!(g.check("login:novo").is_err());
        g.record_failure("login:novo");
        assert_eq!(g.0.borrow().entries.len(), 1024);
        assert_eq!(g.failures("login:novo"), 0);
        // Keys quiet for the longest lockout (60 s here) are purged to make room.
        clock.advance(Duration::from_secs(60));
        assert!(g.check("login:novo").is_ok());
        g.record_failure("login:novo");
        assert!(g.0.borrow().entries.len() <= 1024);
        assert_eq!(g.failures("login:novo"), 1);
    }

    #[test]
    fn lockout_ceiling_holds_and_huge_limits_do_not_panic() {
        let clock = ManualClock::new();
        clock.advance(Duration::from_secs(1));
        let g = AttemptGuard::with_clock(
            AttemptPolicy {
                max_attempts: 1,
                base_delay: Duration::ZERO,
                max_delay: Duration::ZERO,
                lockout: Duration::from_secs(1),
                max_lockout: Duration::from_secs(4),
            },
            Rc::new(clock.clone()),
        );
        for _ in 0..10 {
            let span = g.record_failure("k").wait.map(|w| w.remaining);
            assert!(span.is_some_and(|d| d <= Duration::from_secs(4)));
            clock.advance(Duration::from_secs(5));
        }
        let big = AttemptGuard::with_clock(
            AttemptPolicy {
                max_attempts: 1,
                base_delay: Duration::MAX,
                max_delay: Duration::MAX,
                lockout: Duration::MAX,
                max_lockout: Duration::MAX,
            },
            Rc::new(clock.clone()),
        );
        big.record_failure("k");
        assert!(big.check("k").is_err());
    }

    #[test]
    fn secret_binding_accepts_only_the_exact_secret() {
        let (g, _) = guard();
        let right = AttemptBinding::new_secret(g.clone(), "pin", "1234");
        assert_eq!(right.submit("1234"), AttemptState::Accepted);
        let wrong = AttemptBinding::new_secret(g, "pin2", "1234");
        assert!(matches!(
            wrong.submit("123"),
            AttemptState::Rejected { attempts_left: 2 }
        ));
    }

    #[test]
    fn constant_time_eq_compares_whole_inputs() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"", b"a"));
    }
}
