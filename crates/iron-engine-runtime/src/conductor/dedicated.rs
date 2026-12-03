//! Threads of their own, started through the conductor.
//!
//! The two executors run short jobs on shared workers. Some work cannot use
//! them: a native dialog that blocks until the user answers, a server loop
//! that reads a pipe for as long as the app runs, a build that needs a stack
//! larger than a worker's. That work gets a thread of its own, and it gets it
//! **here**, so that every thread of the engine is created in one place,
//! carries a name, and is counted ([`dedicated_stats`]). Code outside this
//! module does not call `std::thread::spawn`, `std::thread::Builder` or
//! `std::thread::scope` (a test of this crate checks it).
//!
//! | Work | Use |
//! |------|-----|
//! | A short blocking job (a file write) | [`spawn_blocking`](crate::conductor::spawn_blocking) |
//! | CPU-bound work | [`spawn_with`](crate::conductor::spawn_with)`(Traits::compute(), ..)` |
//! | A job that must not wait behind a queue, with a reply | [`spawn_blocking_thread`](crate::conductor::spawn_blocking_thread) |
//! | A loop that lives as long as its owner (a server, a watcher, a dialog) | [`spawn_dedicated`] |
//! | A synchronous call that needs a bigger stack | [`run_on_stack`] |
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

static STARTED: AtomicU64 = AtomicU64::new(0);
static FINISHED: AtomicU64 = AtomicU64::new(0);
static PANICKED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicUsize = AtomicUsize::new(0);
static MAX_RUNNING: AtomicUsize = AtomicUsize::new(0);
#[cfg(not(target_arch = "wasm32"))]
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// Names of the threads alive now, with the id that removes each.
static LIVE: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());

/// Counters of the threads started through [`spawn_dedicated`],
/// [`run_on_stack`] and [`spawn_blocking_thread`](crate::conductor::spawn_blocking_thread),
/// process-wide.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DedicatedStats {
    /// Threads started.
    pub started: u64,
    /// Threads alive now.
    pub running: usize,
    /// Largest `running` seen.
    pub max_running: usize,
    /// Threads whose job returned.
    pub finished: u64,
    /// Threads whose job panicked (also counted in `finished`).
    pub panicked: u64,
    /// Threads the system refused to create.
    pub refused: u64,
}

/// Snapshot of the dedicated-thread counters. Starts no thread.
pub fn dedicated_stats() -> DedicatedStats {
    DedicatedStats {
        started: STARTED.load(Ordering::Relaxed),
        running: RUNNING.load(Ordering::Relaxed),
        max_running: MAX_RUNNING.load(Ordering::Relaxed),
        finished: FINISHED.load(Ordering::Relaxed),
        panicked: PANICKED.load(Ordering::Relaxed),
        refused: REFUSED.load(Ordering::Relaxed),
    }
}

/// Names of the dedicated threads alive now, oldest first.
pub fn dedicated_names() -> Vec<String> {
    LIVE.lock()
        .map(|live| live.iter().map(|(_, name)| name.clone()).collect())
        .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
/// Counts one thread from start to end; dropped when its job returns or panics.
struct Running(u64);

#[cfg(not(target_arch = "wasm32"))]
impl Running {
    fn start(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        STARTED.fetch_add(1, Ordering::Relaxed);
        let now = RUNNING.fetch_add(1, Ordering::Relaxed) + 1;
        MAX_RUNNING.fetch_max(now, Ordering::Relaxed);
        if let Ok(mut live) = LIVE.lock() {
            live.push((id, name.to_owned()));
        }
        Self(id)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::Relaxed);
        FINISHED.fetch_add(1, Ordering::Relaxed);
        if std::thread::panicking() {
            PANICKED.fetch_add(1, Ordering::Relaxed);
        }
        if let Ok(mut live) = LIVE.lock() {
            live.retain(|(id, _)| *id != self.0);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn refused<T>(result: std::io::Result<T>) -> std::io::Result<T> {
    if result.is_err() {
        REFUSED.fetch_add(1, Ordering::Relaxed);
    }
    result
}

/// Starts `job` on a new thread named `name` and returns its join handle.
///
/// For work that lives as long as its owner or blocks for as long as a person
/// takes (a server loop, a file watcher, a native dialog): it would hold a
/// worker of the I/O executor for the whole time. The thread is counted in
/// [`dedicated_stats`] and named in [`dedicated_names`] while it runs. A
/// panic in `job` reaches whoever joins the handle, as with `std::thread`.
///
/// On `wasm32` there are no threads: it returns `ErrorKind::Unsupported`.
pub fn spawn_dedicated<R: Send + 'static>(
    name: &str,
    job: impl FnOnce() -> R + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<R>> {
    spawn_dedicated_with_stack(name, None, job)
}

/// [`spawn_dedicated`] with a stack of `stack_size` bytes (`None`: the default).
pub fn spawn_dedicated_with_stack<R: Send + 'static>(
    name: &str,
    stack_size: Option<usize>,
    job: impl FnOnce() -> R + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<R>> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (stack_size, job);
        REFUSED.fetch_add(1, Ordering::Relaxed);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("{name}: no threads on wasm32"),
        ))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut builder = std::thread::Builder::new().name(name.to_owned());
        if let Some(bytes) = stack_size {
            builder = builder.stack_size(bytes);
        }
        let owned = name.to_owned();
        refused(builder.spawn(move || {
            let _running = Running::start(&owned);
            job()
        }))
    }
}

/// Runs `job` to the end on a thread named `name` with a stack of
/// `stack_size` bytes, and returns its value: a synchronous call for work
/// that needs more stack than the caller has (it may borrow from the caller).
/// A panic in `job` resumes on the calling thread. `Err` when the thread
/// could not be created (`job` did not run).
#[cfg(not(target_arch = "wasm32"))]
pub fn run_on_stack<T: Send>(
    name: &str,
    stack_size: usize,
    job: impl FnOnce() -> T + Send,
) -> std::io::Result<T> {
    let owned = name.to_owned();
    let joined = std::thread::scope(|scope| {
        refused(
            std::thread::Builder::new()
                .name(name.to_owned())
                .stack_size(stack_size)
                .spawn_scoped(scope, move || {
                    let _running = Running::start(&owned);
                    job()
                }),
        )
        .map(std::thread::ScopedJoinHandle::join)
    })?;
    match joined {
        Ok(value) => Ok(value),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// The counters are process-wide and tests run in parallel: each test
    /// uses its own thread name and reads deltas that only it can cause.
    #[test]
    fn a_dedicated_thread_is_named_and_counted_while_it_runs() -> Result<(), String> {
        let (go, wait) = channel::<()>();
        let (ready, started) = channel::<()>();
        let handle = spawn_dedicated("r47-dedicated-a", move || {
            let _ = ready.send(());
            let _ = wait.recv();
            7
        })
        .map_err(|e| e.to_string())?;
        started.recv().map_err(|e| e.to_string())?;
        assert!(dedicated_names().iter().any(|n| n == "r47-dedicated-a"));
        assert!(dedicated_stats().running >= 1);
        assert!(dedicated_stats().max_running >= 1);
        go.send(()).map_err(|e| e.to_string())?;
        assert_eq!(handle.join().ok(), Some(7));
        assert!(!dedicated_names().iter().any(|n| n == "r47-dedicated-a"));
        Ok(())
    }

    #[test]
    fn a_panic_is_counted_and_reaches_the_join() -> Result<(), String> {
        let before = dedicated_stats().panicked;
        let handle = spawn_dedicated("r47-dedicated-panic", || {
            if std::hint::black_box(true) {
                std::panic::resume_unwind(Box::new("boom"));
            }
        })
        .map_err(|e| e.to_string())?;
        assert!(handle.join().is_err());
        assert!(dedicated_stats().panicked > before);
        assert!(!dedicated_names().iter().any(|n| n == "r47-dedicated-panic"));
        Ok(())
    }

    #[test]
    fn run_on_stack_borrows_from_the_caller_and_returns_the_value() -> Result<(), String> {
        let data = [1u64, 2, 3];
        let before = dedicated_stats().started;
        // Deep recursion that a 64 KiB stack would not hold.
        fn depth(n: u64) -> u64 {
            let pad = [n; 64];
            if n == 0 {
                0
            } else {
                1 + depth(n - 1) + (std::hint::black_box(pad)[0] - n)
            }
        }
        let got = run_on_stack("r47-stack", 64 * 1024 * 1024, || {
            data.iter().sum::<u64>() + depth(20_000)
        })
        .map_err(|e| e.to_string())?;
        assert_eq!(got, 6 + 20_000);
        assert!(dedicated_stats().started > before);
        assert_eq!(data.len(), 3, "the caller's data was only borrowed");
        Ok(())
    }

    #[test]
    fn the_thread_carries_its_name() -> Result<(), String> {
        let name = spawn_dedicated("r47-dedicated-name", || {
            std::thread::current().name().map(str::to_owned)
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "panicked".to_string())?;
        assert_eq!(name.as_deref(), Some("r47-dedicated-name"));
        Ok(())
    }
}
