//! Automatic lock after inactivity. The state is a deadline compared with
//! the clock; [`super::Md3IdleLockGate`] arms one one-shot timer for it.
//!
//! Every change of the lock state (lock, unlock, a new timeout, the
//! deadline found passed) advances [`IdleLock::changes`], a graph signal, so
//! a widget that shows the lock is told of a change made anywhere (a "lock
//! now" button elsewhere on the page) instead of reading the lock on every
//! frame.

use super::audit::{AuditKind, AuditLog};
use super::clock::{MonotonicClock, SecurityClock};
use iron_engine_core::core::graph::Signal;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

struct Inner {
    timeout: Option<Duration>,
    last_activity: Duration,
    locked: bool,
    clock: Rc<dyn SecurityClock>,
    audit: Option<AuditLog>,
    /// Advanced on every change of the lock state (see [`IdleLock::changes`]).
    changes: Signal<u64>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.changes.dispose();
    }
}

/// Session lock by inactivity. Clones share the state.
#[derive(Clone)]
pub struct IdleLock(Rc<RefCell<Inner>>);

impl std::fmt::Debug for IdleLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.0.borrow();
        f.debug_struct("IdleLock")
            .field("timeout", &inner.timeout)
            .field("locked", &inner.locked)
            .finish()
    }
}

impl IdleLock {
    /// Locks after `timeout` without activity; `None` never locks by itself.
    pub fn new(timeout: Option<Duration>) -> Self {
        Self::with_clock(timeout, Rc::new(MonotonicClock))
    }

    /// Like [`new`](Self::new), with a custom clock.
    pub fn with_clock(timeout: Option<Duration>, clock: Rc<dyn SecurityClock>) -> Self {
        let now = clock.now();
        Self(Rc::new(RefCell::new(Inner {
            timeout,
            last_activity: now,
            locked: false,
            clock,
            audit: None,
            changes: Signal::new_unscoped(0),
        })))
    }

    /// Counts the changes of the lock state: [`lock`](Self::lock),
    /// [`unlock`](Self::unlock), [`set_timeout`](Self::set_timeout) and the
    /// deadline found passed by [`is_locked`](Self::is_locked) (or
    /// [`remaining`](Self::remaining)). Activity does not count: it only
    /// moves the deadline. Read inside a computed, an effect or a `Watch`,
    /// it records the dependency, so the reader is told of every change.
    pub fn changes(&self) -> u64 {
        let changes = self.0.borrow().changes;
        changes.get()
    }

    /// Advances [`changes`](Self::changes), outside any borrow of the state
    /// (a reader told of it may read the lock at once).
    fn changed(&self) {
        let changes = self.0.borrow().changes;
        changes.update(|n| *n = n.wrapping_add(1));
    }

    /// Records the automatic lock in `audit`.
    pub fn with_audit(self, audit: AuditLog) -> Self {
        self.0.borrow_mut().audit = Some(audit);
        self
    }

    /// Configured timeout (`None` never locks by itself).
    pub fn timeout(&self) -> Option<Duration> {
        self.0.borrow().timeout
    }

    /// Changes the timeout and restarts the countdown. A deadline already
    /// passed under the old timeout locks first, so it is not renewed.
    pub fn set_timeout(&self, timeout: Option<Duration>) {
        self.is_locked();
        {
            let mut inner = self.0.borrow_mut();
            inner.timeout = timeout;
            inner.last_activity = inner.clock.now();
        }
        self.changed();
    }

    /// User input: postpones the lock (ignored while locked). A deadline
    /// already passed locks the session instead of being renewed.
    pub fn note_activity(&self) {
        if self.is_locked() {
            return;
        }
        let mut inner = self.0.borrow_mut();
        inner.last_activity = inner.clock.now();
    }

    /// Locked now (the deadline is checked against the clock). The first
    /// check after the deadline locks the session, records it and counts
    /// the change.
    pub fn is_locked(&self) -> bool {
        let audit = {
            let mut inner = self.0.borrow_mut();
            if inner.locked {
                return true;
            }
            let Some(timeout) = inner.timeout else {
                return false;
            };
            if inner.clock.now().saturating_sub(inner.last_activity) < timeout {
                return false;
            }
            inner.locked = true;
            inner.audit.clone()
        };
        if let Some(audit) = audit {
            audit.record(AuditKind::SessionLocked, "idle");
        }
        self.changed();
        true
    }

    /// Locks at once (minimize, user switch, "lock now").
    pub fn lock(&self) {
        let audit = {
            let mut inner = self.0.borrow_mut();
            if inner.locked {
                return;
            }
            inner.locked = true;
            inner.audit.clone()
        };
        if let Some(audit) = audit {
            audit.record(AuditKind::SessionLocked, "manual");
        }
        self.changed();
    }

    /// Unlocks (after the app verified the user) and restarts the timeout.
    /// Without a lock it does nothing: no record, no change, no renewal.
    pub fn unlock(&self) {
        let audit = {
            let mut inner = self.0.borrow_mut();
            if !inner.locked {
                return;
            }
            inner.locked = false;
            inner.last_activity = inner.clock.now();
            inner.audit.clone()
        };
        if let Some(audit) = audit {
            audit.record(AuditKind::SessionUnlocked, "user");
        }
        self.changed();
    }

    /// Time until the lock, `None` when locked or without timeout.
    pub fn remaining(&self) -> Option<Duration> {
        if self.is_locked() {
            return None;
        }
        let inner = self.0.borrow();
        let timeout = inner.timeout?;
        Some(timeout.saturating_sub(inner.clock.now().saturating_sub(inner.last_activity)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ManualClock;

    #[test]
    fn locks_by_clock_and_unlocks() {
        let clock = ManualClock::new();
        let audit = AuditLog::new(8);
        let lock = IdleLock::with_clock(Some(Duration::from_secs(60)), Rc::new(clock.clone()))
            .with_audit(audit.clone());
        clock.advance(Duration::from_secs(59));
        assert!(!lock.is_locked());
        lock.note_activity();
        clock.advance(Duration::from_secs(59));
        assert_eq!(lock.remaining(), Some(Duration::from_secs(1)));
        clock.advance(Duration::from_secs(1));
        assert!(lock.is_locked());
        lock.note_activity();
        assert!(lock.is_locked());
        lock.unlock();
        assert!(!lock.is_locked());
        lock.lock();
        assert!(lock.is_locked());
        assert_eq!(audit.len(), 3);
        let never = IdleLock::new(None);
        assert!(!never.is_locked() && never.remaining().is_none());
    }

    #[test]
    fn every_change_of_the_lock_state_is_counted_and_activity_is_not() {
        let clock = ManualClock::new();
        let lock = IdleLock::with_clock(Some(Duration::from_secs(60)), Rc::new(clock.clone()));
        let start = lock.changes();
        lock.note_activity();
        clock.advance(Duration::from_secs(59));
        assert!(!lock.is_locked());
        assert_eq!(
            lock.changes(),
            start,
            "activity and a check are not changes"
        );
        clock.advance(Duration::from_secs(1));
        assert!(lock.is_locked());
        assert_eq!(lock.changes(), start + 1, "the deadline found passed");
        assert!(lock.is_locked());
        assert_eq!(lock.changes(), start + 1, "locked once");
        lock.unlock();
        lock.lock();
        lock.lock();
        lock.set_timeout(None);
        assert_eq!(lock.changes(), start + 4);
    }

    #[test]
    fn activity_after_the_deadline_locks_instead_of_renewing() {
        let clock = ManualClock::new();
        let audit = AuditLog::new(8);
        let lock = IdleLock::with_clock(Some(Duration::from_secs(60)), Rc::new(clock.clone()))
            .with_audit(audit.clone());
        clock.advance(Duration::from_secs(120));
        lock.note_activity();
        assert!(lock.is_locked(), "the deadline passed before the activity");
        assert_eq!(audit.len(), 1, "the automatic lock is recorded once");
        assert!(matches!(audit.entries()[0].kind, AuditKind::SessionLocked));
    }

    #[test]
    fn set_timeout_after_the_deadline_locks_before_restarting_the_countdown() {
        let clock = ManualClock::new();
        let audit = AuditLog::new(8);
        let lock = IdleLock::with_clock(Some(Duration::from_secs(60)), Rc::new(clock.clone()))
            .with_audit(audit.clone());
        clock.advance(Duration::from_secs(120));
        lock.set_timeout(Some(Duration::from_secs(300)));
        assert!(
            lock.is_locked(),
            "the old deadline passed before the new timeout"
        );
        assert_eq!(audit.len(), 1, "the automatic lock is recorded once");
    }

    #[test]
    fn unlock_while_unlocked_records_nothing_and_counts_no_change() {
        let clock = ManualClock::new();
        let audit = AuditLog::new(8);
        let lock = IdleLock::with_clock(Some(Duration::from_secs(60)), Rc::new(clock.clone()))
            .with_audit(audit.clone());
        let start = lock.changes();
        lock.unlock();
        assert_eq!(
            lock.changes(),
            start,
            "unlock without a lock is not a change"
        );
        assert_eq!(audit.len(), 0, "unlock without a lock records nothing");
    }
}
