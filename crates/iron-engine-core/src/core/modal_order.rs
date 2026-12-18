//! Open order of modals. The last modal opened sits on top: it is drawn and
//! pressed above the others, it traps focus, and Escape or the system Back
//! closes it first (the web `<dialog>` top layer, Flutter's route stack).

use std::cell::Cell;

iron_thread_store::thread_store! {
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// When a modal opened, relative to the others on this thread. A modal keeps
/// one and calls [`ModalStamp::track`] with whether it is open; the stamp is
/// taken the first time it is seen open and dropped when it closes.
#[derive(Debug, Default)]
pub struct ModalStamp(Cell<u64>);

impl ModalStamp {
    /// A stamp for a modal not open yet.
    pub const fn new() -> Self {
        Self(Cell::new(0))
    }

    /// Records whether the modal is open and returns its open order (`0`
    /// when closed). A modal seen open for the first time goes on top.
    pub fn track(&self, open: bool) -> u64 {
        if !open {
            self.0.set(0);
        } else if self.0.get() == 0 {
            let next = NEXT.with(|n| {
                let v = n.get().saturating_add(1);
                n.set(v);
                v
            });
            self.0.set(next);
        }
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_opens_rank_higher_and_closing_resets() {
        let (a, b) = (ModalStamp::new(), ModalStamp::new());
        let first = a.track(true);
        let second = b.track(true);
        assert!(second > first);
        assert_eq!(a.track(true), first, "stable while open");
        assert_eq!(a.track(false), 0);
        assert!(a.track(true) > second, "reopened goes on top");
    }
}
