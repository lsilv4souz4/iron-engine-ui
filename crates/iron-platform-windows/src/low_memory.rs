//! The system's notice that RAM is running out
//! (`CreateMemoryResourceNotification`). Windows calls back; nothing asks.

use iron_platform::WakeFn;
use std::ffi::c_void;
use std::sync::{Mutex, Once, OnceLock, PoisonError};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Memory::{
    CreateMemoryResourceNotification, HighMemoryResourceNotification,
    LowMemoryResourceNotification, MEMORY_RESOURCE_NOTIFICATION_TYPE,
};
use windows_sys::Win32::System::Threading::{
    CreateThreadpoolWait, SetThreadpoolWait, PTP_CALLBACK_INSTANCE, PTP_WAIT,
};

/// A notice of the system and the wait for it, as integers so they can be
/// shared. Both live as long as the process.
struct Notice {
    object: isize,
    wait: PTP_WAIT,
}

impl Notice {
    /// `which` goes to the callback: 0 for low memory, 1 for its end.
    fn new(kind: MEMORY_RESOURCE_NOTIFICATION_TYPE, which: usize) -> Option<Self> {
        // SAFETY: a plain call; null means failure.
        let object = unsafe { CreateMemoryResourceNotification(kind) };
        if object.is_null() {
            return None;
        }
        let context = std::ptr::without_provenance_mut(which);
        // SAFETY: a static callback; its context is a number, never read
        // through.
        let wait = unsafe { CreateThreadpoolWait(Some(changed), context, std::ptr::null()) };
        (wait != 0).then_some(Self {
            object: object as isize,
            wait,
        })
    }

    /// Calls back once, when the notice is (or already was) given.
    fn arm(&self) {
        // SAFETY: the wait and the object live as long as the process; no
        // time limit. Arming again from the callback is the documented use.
        unsafe { SetThreadpoolWait(self.wait, self.object as HANDLE, std::ptr::null()) };
    }
}

/// Low memory, and its end.
static NOTICES: OnceLock<Option<(Notice, Notice)>> = OnceLock::new();
static LISTENER: Mutex<Option<WakeFn>> = Mutex::new(None);

/// `context` is 0 while waiting for low memory, 1 while waiting for its end.
/// Both notices stay signaled while their state lasts, so each wait is for the
/// other one: one call per shortage, however long it is.
unsafe extern "system" fn changed(
    _instance: PTP_CALLBACK_INSTANCE,
    context: *mut c_void,
    _wait: PTP_WAIT,
    _result: u32,
) {
    let was_low = context as usize == 0;
    if was_low {
        let listener = LISTENER
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(listener) = listener {
            // A panic must not cross into the system's thread.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener()));
        }
    }
    if let Some(Some((low, high))) = NOTICES.get() {
        if was_low { high } else { low }.arm();
    }
}

/// Calls `listener` (from a thread of the system) each time RAM runs low. The
/// last listener given is the one called.
pub(crate) fn watch(listener: WakeFn) -> bool {
    *LISTENER.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
    static ARMED: Once = Once::new();
    let notices = NOTICES.get_or_init(|| {
        Some((
            Notice::new(LowMemoryResourceNotification, 0)?,
            Notice::new(HighMemoryResourceNotification, 1)?,
        ))
    });
    // After the notices are in place: the callback reads them.
    if let Some((low, _)) = notices {
        ARMED.call_once(|| low.arm());
    }
    notices.is_some()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[test]
    fn watching_is_accepted_and_a_shortage_calls_once() {
        let calls = Arc::new(AtomicU32::new(0));
        let seen = calls.clone();
        assert!(super::watch(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })));
        // The system may be short of memory while this runs: count from here.
        let before = calls.load(Ordering::SeqCst);
        // SAFETY: the callback as Windows calls it; the other parameters are
        // not used.
        unsafe { super::changed(0, std::ptr::null_mut(), 0, 0) };
        assert!(calls.load(Ordering::SeqCst) > before);
        let before = calls.load(Ordering::SeqCst);
        // SAFETY: as above, for the end of the shortage.
        unsafe { super::changed(0, std::ptr::without_provenance_mut(1), 0, 0) };
        assert_eq!(
            calls.load(Ordering::SeqCst),
            before,
            "the end is not a notice"
        );
    }
}
