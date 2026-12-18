//! Re-entrancy diagnostics. Moved from `iron-engine-core` so the
//! platform crates can count skips without depending on the core; the core
//! re-exports it as `iron_engine_core::core::reentrancy`.
//!
//! Callbacks and event handlers that write to shared `RefCell` state use
//! [`try_borrow_mut`](std::cell::RefCell::try_borrow_mut). When the cell is
//! already borrowed (a callback re-entered the code that owns the borrow),
//! the write is skipped instead of panicking with `BorrowMutError`, and the
//! skip is counted here so tests and telemetry can see it.
//!
//! ```
//! use std::cell::RefCell;
//! use iron_engine_runtime::reentrancy::{reentrant_skips, with_mut};
//!
//! let cell = RefCell::new(0);
//! let before = reentrant_skips();
//! let held = cell.borrow();
//! assert!(with_mut(&cell, "doc", |v| *v += 1).is_none());
//! drop(held);
//! assert_eq!(with_mut(&cell, "doc", |v| { *v += 1; *v }), Some(1));
//! assert_eq!(reentrant_skips() - before, 1);
//! assert_eq!(last_site(), Some("doc"));
//! # use iron_engine_runtime::reentrancy::last_site;
//! ```

use std::cell::{Cell, RefCell};

iron_thread_store::thread_store! {
    static SKIPS: Cell<u64> = const { Cell::new(0) };
    static LAST_SITE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Records one skipped re-entrant write at `site`.
pub fn note_reentrant_skip(site: &'static str) {
    let _ = SKIPS.try_with(|n| n.set(n.get().saturating_add(1)));
    let _ = LAST_SITE.try_with(|s| s.set(Some(site)));
}

/// Re-entrant writes skipped on this thread so far.
pub fn reentrant_skips() -> u64 {
    SKIPS.try_with(Cell::get).unwrap_or(0)
}

/// Site name of the most recent skip on this thread.
pub fn last_site() -> Option<&'static str> {
    LAST_SITE.try_with(Cell::get).unwrap_or(None)
}

/// Runs `f` on the mutably borrowed contents of `cell`, or records a skip at
/// `site` and returns `None` when the cell is already borrowed.
pub fn with_mut<T: ?Sized, R>(
    cell: &RefCell<T>,
    site: &'static str,
    f: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    match cell.try_borrow_mut() {
        Ok(mut value) => Some(f(&mut value)),
        Err(_) => {
            note_reentrant_skip(site);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    /// A callback that writes to the state its caller is still mutating
    /// (the shape of a widget `on_*` handler re-entering its owner).
    #[test]
    fn reentrant_callback_is_skipped_and_counted() {
        let state = Rc::new(RefCell::new(Vec::<u32>::new()));
        let sink = state.clone();
        let callback = move |v: u32| with_mut(&sink, "test.callback", |s| s.push(v));
        let before = reentrant_skips();
        let outer = with_mut(&state, "test.outer", |s| {
            s.push(1);
            callback(2)
        });
        assert_eq!(outer, Some(None), "inner write skipped, outer ran");
        assert_eq!(reentrant_skips() - before, 1);
        assert_eq!(last_site(), Some("test.callback"));
        assert_eq!(callback(3), Some(()), "not re-entrant: writes");
        assert_eq!(*state.borrow(), vec![1, 3]);
        assert_eq!(reentrant_skips() - before, 1);
    }

    #[test]
    fn shared_borrow_also_blocks_write() {
        let cell = RefCell::new(5);
        let before = reentrant_skips();
        let read = cell.borrow();
        assert_eq!(with_mut(&cell, "test.read", |v| *v = 6), None);
        drop(read);
        assert_eq!(*cell.borrow(), 5);
        assert_eq!(reentrant_skips() - before, 1);
    }
}
