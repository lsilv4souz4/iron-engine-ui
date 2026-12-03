//! Faults: panics and errors of the host environment (a browser's uncaught
//! exceptions), kept even while the observer is disabled. They are rare and
//! are what a tester or an agent most needs to see after the fact.

use std::sync::{Mutex, Once};

/// Faults kept (the oldest goes first).
pub const FAULT_CAPACITY: usize = 64;

/// One fault.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// Time of the fault, on [`now_ms`](crate::observe::now_ms).
    pub at_ms: f64,
    /// `panic`, `js_error`, `js_rejection`...
    pub kind: &'static str,
    /// What happened, with the place when known.
    pub message: String,
}

static FAULTS: Mutex<Vec<Fault>> = Mutex::new(Vec::new());

/// Keeps a fault and, when the global observer records, logs it as an error
/// (which also raises an issue).
pub fn record_fault(kind: &'static str, message: String) {
    let at_ms = crate::observe::now_ms();
    crate::observe::global().log(
        at_ms,
        crate::observe::Severity::Error,
        kind,
        message.clone(),
    );
    keep(&mut crate::observe::lock(&FAULTS), at_ms, kind, message);
}

fn keep(faults: &mut Vec<Fault>, at_ms: f64, kind: &'static str, message: String) {
    if faults.len() >= FAULT_CAPACITY {
        faults.remove(0);
    }
    faults.push(Fault {
        at_ms,
        kind,
        message,
    });
}

/// The faults kept, oldest first.
pub fn faults() -> Vec<Fault> {
    crate::observe::lock(&FAULTS).clone()
}

/// Forgets the faults kept.
pub fn clear_faults() {
    crate::observe::lock(&FAULTS).clear();
}

/// Installs, once per process, a panic hook that keeps every panic as a
/// `panic` fault and then runs the hook that was there before (so the
/// message still reaches stderr or the browser console).
pub fn capture_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let place = info
                .location()
                .map(|l| format!(" at {}:{}", l.file(), l.line()))
                .unwrap_or_default();
            let what = crate::common::panic_text(info.payload())
                .unwrap_or("panic")
                .to_owned();
            // Only the fault list, and only if free: a panic inside the
            // observer or while the list is locked must not deadlock.
            if let Ok(mut faults) = FAULTS.try_lock() {
                keep(
                    &mut faults,
                    crate::observe::now_ms(),
                    "panic",
                    format!("{what}{place}"),
                );
            }
            previous(info);
        }));
    });
}
