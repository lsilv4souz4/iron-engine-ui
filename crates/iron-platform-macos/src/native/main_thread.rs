//! Execution on the main thread. AppKit panels and alerts only work
//! on it; the dialog contracts are called from workers.

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker};
use objc2_foundation::NSObjectNSThreadPerformAdditions;
use std::sync::{Arc, Mutex};

type Job = Box<dyn FnOnce() + Send>;

/// Holds the work until the main thread runs it.
struct JobIvars {
    job: Mutex<Option<Job>>,
}

define_class!(
    // SAFETY: NSObject has no requirements for subclasses; the ivars do not
    // hold Objective-C objects and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "IronPlatformMainJob"]
    #[ivars = JobIvars]
    struct MainJob;

    impl MainJob {
        #[unsafe(method(run))]
        fn run(&self) {
            let job = self.ivars().job.lock().ok().and_then(|mut g| g.take());
            if let Some(job) = job {
                job();
            }
        }
    }
);

/// Runs `f` on the main thread and returns the result. On the main thread, runs
/// directly; from another thread, waits for the main one to run it (the app's
/// event loop must be running, as in a winit app).
pub(crate) fn run_on_main<R, F>(f: F) -> Option<R>
where
    R: Send + 'static,
    F: FnOnce(MainThreadMarker) -> R + Send + 'static,
{
    if let Some(mtm) = MainThreadMarker::new() {
        return Some(f(mtm));
    }
    let out = Arc::new(Mutex::new(None));
    let slot = out.clone();
    let job: Job = Box::new(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            let value = f(mtm);
            if let Ok(mut slot) = slot.lock() {
                *slot = Some(value);
            }
        }
    });
    let this = MainJob::alloc().set_ivars(JobIvars {
        job: Mutex::new(Some(job)),
    });
    // SAFETY: `init` is NSObject's designated initializer.
    let runner: Retained<MainJob> = unsafe { msg_send![super(this), init] };
    // SAFETY: `run` exists on the class above and takes no argument; the object
    // stays retained until the synchronous call (`waitUntilDone`) ends.
    unsafe {
        runner.performSelectorOnMainThread_withObject_waitUntilDone(sel!(run), None, true);
    }
    let value = out.lock().ok().and_then(|mut v| v.take());
    value
}

#[cfg(test)]
mod tests {
    #[test]
    fn off_the_main_thread_without_a_run_loop_is_not_attempted_in_tests() {
        // libtest runs each test off the main thread and the main thread has
        // no event loop; the real dispatch is covered by the app.
        assert!(objc2::MainThreadMarker::new().is_none());
    }
}
