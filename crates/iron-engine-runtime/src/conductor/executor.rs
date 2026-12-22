//! Minimal executor: drives one future to completion on the calling thread,
//! parking between wake-ups instead of spinning (replaces the busy-wait
//! `block_on_safe` of the host). Not for the browser main thread,
//! where futures complete through the JS event loop.
use crate::conductor::queue::DeadlineQueue;
use crate::conductor::{Reply, ReplySender};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::{pin, Pin};
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::Duration;

struct ThreadWaker {
    thread: Thread,
    /// Set by every wake: [`block_on`] polls again only after a wake or a
    /// timeout, never after a spurious unpark.
    woken: std::sync::atomic::AtomicBool,
}

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.woken.store(true, std::sync::atomic::Ordering::Release);
        self.thread.unpark();
    }
}

/// Upper bound of one sleep. A correct future wakes the thread long before.
/// Debug builds re-poll every 10 ms, so a future that forgets its waker shows
/// up as slow progress in tests. Release builds re-poll once a second: idle
/// costs one poll per second instead of about a hundred, and a future that
/// forgets its waker is late instead of hanging the app forever.
#[cfg(debug_assertions)]
const MAX_PARK: Duration = Duration::from_millis(10);
#[cfg(not(debug_assertions))]
const MAX_PARK: Duration = Duration::from_secs(1);

/// A waker that unparks the current thread.
pub(crate) fn thread_waker() -> Waker {
    Waker::from(flagged_thread_waker())
}

fn flagged_thread_waker() -> Arc<ThreadWaker> {
    Arc::new(ThreadWaker {
        thread: std::thread::current(),
        woken: std::sync::atomic::AtomicBool::new(false),
    })
}

iron_thread_store::thread_store! {
    /// Sleeps registered by futures polled inside [`block_on`] on this
    /// thread (system clock): `block_on` parks until the earliest one.
    static LOCAL_SLEEPERS: RefCell<DeadlineQueue<Waker>> = RefCell::new(DeadlineQueue::default());
    static BLOCK_ON_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// True while a [`block_on`] runs on this thread (it then drives sleeps).
pub(crate) fn in_block_on() -> bool {
    BLOCK_ON_DEPTH.with(Cell::get) > 0
}

/// Registers (or moves) a sleep with this thread's `block_on`. `None` when
/// `at` already passed.
pub(crate) fn register_local(key: Option<u64>, at: Duration, waker: Waker) -> Option<u64> {
    if crate::conductor::clock::now() >= at {
        if let Some(key) = key {
            unregister_local(key);
        }
        return None;
    }
    LOCAL_SLEEPERS.with(|sleepers| {
        let mut sleepers = sleepers.borrow_mut();
        Some(match key {
            Some(key) => {
                sleepers.insert_with_id(key, at, waker);
                key
            }
            None => sleepers.insert(at, waker),
        })
    })
}

pub(crate) fn unregister_local(key: u64) {
    let removed = LOCAL_SLEEPERS.with(|sleepers| sleepers.borrow_mut().remove(key));
    drop(removed);
}

/// Runs `future` to completion, sleeping until it is woken.
///
/// It is also the timer driver of the [`Sleep`](crate::conductor::timer::Sleep)s polled
/// inside it: the thread parks until the earliest sleep's deadline (or a
/// wake-up), never in a hot loop and without a timer thread. Debug builds
/// also re-poll every 10 ms, which exposes futures that forget their waker.
///
/// Only a wake through the future's [`Waker`] polls again early: a bare
/// [`Thread::unpark`] of this thread is treated as spurious and waits out
/// the rest of the park (at most 10 ms in debug, 1 s in release).
pub fn block_on<F: Future>(future: F) -> F::Output {
    struct Depth;
    impl Drop for Depth {
        fn drop(&mut self) {
            BLOCK_ON_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
        }
    }
    BLOCK_ON_DEPTH.with(|d| d.set(d.get() + 1));
    let _depth = Depth;
    let flag = flagged_thread_waker();
    let waker = Waker::from(flag.clone());
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        // Cleared before the poll: a wake during the poll is kept.
        flag.woken
            .store(false, std::sync::atomic::Ordering::Release);
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        let now = crate::conductor::clock::now();
        let (due, next) = LOCAL_SLEEPERS.with(|sleepers| {
            let mut sleepers = sleepers.borrow_mut();
            let mut due = Vec::new();
            while let Some((_, _, waker)) = sleepers.pop_due(now) {
                due.push(waker);
            }
            (due, sleepers.next_deadline())
        });
        if !due.is_empty() {
            for waker in due {
                waker.wake();
            }
            continue;
        }
        // Parks for `park` of real time, or until a wake. An unpark that is
        // not a wake (allowed by `park`, and Windows can return early) parks
        // again for what is left instead of polling the future for nothing.
        let park = next.map_or(MAX_PARK, |at| at.saturating_sub(now).min(MAX_PARK));
        // Without threads (wasm32) `park_timeout` returns at once and nothing
        // else can wake this thread: poll again, as before.
        #[cfg(target_arch = "wasm32")]
        {
            let _ = &flag;
            std::thread::park_timeout(park);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let parked = crate::conductor::clock::wall_now();
        #[cfg(not(target_arch = "wasm32"))]
        loop {
            if flag.woken.swap(false, std::sync::atomic::Ordering::Acquire) {
                break;
            }
            let left =
                park.saturating_sub(crate::conductor::clock::wall_now().saturating_sub(parked));
            if left.is_zero() {
                break;
            }
            std::thread::park_timeout(left);
        }
    }
}

/// The reply and the `then` of one job on a dedicated thread. Fields drop in
/// order: the reply resolves before `then` runs, whether the job answered or
/// panicked.
#[cfg(not(target_arch = "wasm32"))]
struct Answer<R, G: FnOnce()> {
    tx: ReplySender<R>,
    then: Then<G>,
}

/// Runs a blocking `job` on the process-wide I/O executor and answers
/// through a [`Reply`]: a documented shortcut for
/// [`spawn_with`](crate::conductor::spawn_with)`(Traits::io().serial(name), job, then)`.
///
/// Jobs with the same `name` keep the order they had on a single
/// `iron-io` thread: one at a time, FIFO (two writes of the same
/// layout never cross). Jobs with different names run in parallel on up to
/// [`IO_THREADS`](crate::conductor::IO_THREADS) threads named
/// [`IO_THREAD_NAME`](crate::conductor::IO_THREAD_NAME). `then` runs on the worker
/// after the answer is available, also when `job` panics (the reply then
/// resolves with [`ReplyError::Dropped`](crate::conductor::ReplyError::Dropped)); pass a
/// cheap notification such as [`MainHandle::wake`](crate::conductor::MainHandle::wake).
///
/// Errors: the queue ([`IO_QUEUE_CAPACITY`](crate::conductor::IO_QUEUE_CAPACITY) jobs
/// not yet started) is full (`ErrorKind::WouldBlock`) or no thread could be
/// started (`ErrorKind::Other`); the message starts with `name`. A refused
/// job still runs `then` (on the caller's thread) when it is dropped.
///
/// Supervision: a panicking job is contained (`catch_unwind`) and the worker
/// goes on; a worker that dies anyway is replaced. The workers are never
/// joined: a process may exit while a job is still writing. CPU-bound work
/// belongs on [`Traits::compute`](crate::conductor::Traits::compute); work that must
/// not wait behind any queue (GPU initialization) uses
/// [`spawn_blocking_thread`].
///
/// On `wasm32` there are no threads: the job runs inline, on the calling
/// thread, and the reply is already resolved when this returns. Use it only
/// for short jobs there (the browser callers are `localStorage` writes);
/// asynchronous work belongs in [`spawn_local`].
#[track_caller]
pub fn spawn_blocking<R: Send + 'static>(
    name: &str,
    job: impl FnOnce() -> R + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) -> std::io::Result<Reply<R>> {
    crate::conductor::pool::spawn_with(crate::conductor::Traits::io().serial(name), job, then)
        .map_err(|error| {
            let kind = std::io::Error::from(error).kind();
            std::io::Error::new(kind, format!("{name}: {error}"))
        })
}

/// Like [`spawn_blocking`], but on the real-time I/O lane: a documented
/// shortcut for
/// [`spawn_with`](crate::conductor::spawn_with)`(Traits::io().realtime().serial(name), job, then)`.
///
/// The lane has [`REALTIME_IO_THREADS`](crate::conductor::REALTIME_IO_THREADS) threads
/// of its own, named
/// [`REALTIME_IO_THREAD_NAME`](crate::conductor::REALTIME_IO_THREAD_NAME), that
/// ordinary I/O jobs never take: when thumbnails, waveforms or scene
/// detection keep all [`IO_THREADS`](crate::conductor::IO_THREADS) threads busy, a job
/// here still starts at once. The threads are shared by every real-time
/// sequence and are created on the first real-time job (none at rest, none
/// in a process that never uses the lane).
///
/// Same guarantees as [`spawn_blocking`]: jobs with the same `name` run one
/// at a time in submission order; `then` always runs (after the answer, or
/// on the caller's thread when the job is refused); a full queue
/// ([`REALTIME_IO_QUEUE_CAPACITY`](crate::conductor::REALTIME_IO_QUEUE_CAPACITY) jobs
/// not yet started) refuses with `ErrorKind::WouldBlock`, the message
/// starting with `name`.
///
/// When to use it: short reads with a deadline of a few frames or audio
/// blocks, such as the prefetch of the next audio block, which must reach
/// the device before its queue (about half a second) runs dry. Not for long
/// jobs: one slow job here delays every other real-time sequence, and the
/// lane has only two threads. Whole-file work, thumbnails, waveforms or a
/// network call stay on [`spawn_blocking`]; rare work that must not wait
/// behind any queue at all uses [`spawn_blocking_thread`].
///
/// On `wasm32` the job runs inline, like [`spawn_blocking`].
#[track_caller]
pub fn spawn_blocking_realtime<R: Send + 'static>(
    name: &str,
    job: impl FnOnce() -> R + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) -> std::io::Result<Reply<R>> {
    crate::conductor::pool::spawn_with(
        crate::conductor::Traits::io().realtime().serial(name),
        job,
        then,
    )
    .map_err(|error| {
        let kind = std::io::Error::from(error).kind();
        std::io::Error::new(kind, format!("{name}: {error}"))
    })
}

/// Like [`spawn_blocking`], but on a new thread named `name` of its own:
/// the job starts at once and never waits behind the I/O executor's queue.
/// For rare, latency-sensitive work such as GPU initialization, which must
/// not queue behind a layout write to disk. The reply resolves before `then`
/// runs, also when `job` panics.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_blocking_thread<R: Send + 'static>(
    name: &str,
    job: impl FnOnce() -> R + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) -> std::io::Result<Reply<R>> {
    let (tx, rx): (ReplySender<R>, Reply<R>) = Reply::channel();
    let answer = Answer {
        tx,
        then: Then(Some(then)),
    };
    // A counted thread: it shows in `dedicated_stats`.
    crate::conductor::spawn_dedicated(name, move || {
        let Answer { tx, then } = answer;
        let _then = then;
        let tx = tx;
        tx.send(job());
    })?;
    Ok(rx)
}

/// `wasm32` flavour of [`spawn_blocking_thread`]: runs `job` inline.
#[cfg(target_arch = "wasm32")]
pub fn spawn_blocking_thread<R: Send + 'static>(
    _name: &str,
    job: impl FnOnce() -> R + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) -> std::io::Result<Reply<R>> {
    let (tx, rx): (ReplySender<R>, Reply<R>) = Reply::channel();
    let _then = Then(Some(then));
    tx.send(job());
    Ok(rx)
}

/// Calls `then` on drop, also while unwinding.
pub(crate) struct Then<F: FnOnce()>(pub(crate) Option<F>);
impl<F: FnOnce()> Drop for Then<F> {
    fn drop(&mut self) {
        if let Some(then) = self.0.take() {
            then();
        }
    }
}

/// A future with its output type erased, ready for a [`LocalSpawner`].
pub type LocalTask = Pin<Box<dyn Future<Output = ()> + 'static>>;

/// Runs a future on the current thread's event loop without blocking it. The
/// browser host installs `wasm_bindgen_futures::spawn_local`; a native host
/// may install its own single-thread executor.
pub type LocalSpawner = fn(LocalTask);

static LOCAL_SPAWNER: OnceLock<LocalSpawner> = OnceLock::new();

/// Installs the process-wide [`LocalSpawner`]. Only the first call wins; the
/// rejected spawner is returned.
pub fn set_local_spawner(spawner: LocalSpawner) -> Result<(), LocalSpawner> {
    LOCAL_SPAWNER.set(spawner)
}

/// Why [`spawn_local`] could not start a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoLocalSpawner;

impl std::fmt::Display for NoLocalSpawner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no local spawner installed")
    }
}
impl std::error::Error for NoLocalSpawner {}

/// Starts `future` on the installed [`LocalSpawner`] (the current thread's
/// event loop) and answers through a [`Reply`]; `then` runs right after the
/// answer is available. The future needs no `Send`: it may hold browser
/// objects. This is the thread-free sibling of [`spawn_blocking`] used for
/// asynchronous GPU initialization on the web.
pub fn spawn_local<R: 'static>(
    future: impl Future<Output = R> + 'static,
    then: impl FnOnce() + 'static,
) -> Result<Reply<R>, NoLocalSpawner> {
    let spawner = LOCAL_SPAWNER.get().ok_or(NoLocalSpawner)?;
    let (tx, rx): (ReplySender<R>, Reply<R>) = Reply::channel();
    spawner(Box::pin(async move {
        let _then = Then(Some(then));
        let tx = tx;
        tx.send(future.await);
    }));
    Ok(rx)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::disallowed_types)]
mod tests {
    use super::*;
    use crate::conductor::IO_THREAD_NAME;
    use std::time::{Duration, Instant};

    #[test]
    fn block_on_parks_instead_of_spinning() {
        let (tx, rx) = crate::conductor::Reply::channel();
        let start = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            tx.send(1u8);
        });
        assert_eq!(block_on(rx), Ok(1));
        assert!(start.elapsed() >= Duration::from_millis(25));
        assert_eq!(block_on(async { 5 }), 5);
    }

    /// Release builds do not re-poll an idle future: a 150 ms sleep takes the
    /// first poll, the wake-up at the deadline and the final one (the 10 ms
    /// debug guard would give about 15).
    #[cfg(not(debug_assertions))]
    #[test]
    fn block_on_does_not_poll_while_idle() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let polls = AtomicU32::new(0);
        let mut sleep = Box::pin(crate::conductor::timer::sleep(Duration::from_millis(150)));
        block_on(std::future::poll_fn(|cx| {
            polls.fetch_add(1, Ordering::Relaxed);
            sleep.as_mut().poll(cx)
        }));
        assert!(polls.load(Ordering::Relaxed) <= 4, "{polls:?}");
    }

    /// Release builds keep a safety net: a future that returns `Pending`
    /// without ever calling its waker is polled again within a second,
    /// instead of hanging the thread forever.
    #[cfg(not(debug_assertions))]
    #[test]
    fn block_on_repolls_a_future_that_forgets_its_waker() {
        let mut first = true;
        let started = std::time::Instant::now();
        block_on(std::future::poll_fn(|_| {
            if std::mem::take(&mut first) {
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        }));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn spawn_blocking_answers_then_notifies_even_after_a_panic() -> std::io::Result<()> {
        let _turn = io_turn();
        let (note_tx, note_rx) = std::sync::mpsc::channel();
        let note = note_tx.clone();
        let reply = spawn_blocking(
            "test-blocking",
            || 6 * 7,
            move || {
                let _ = note.send(());
            },
        )?;
        assert_eq!(reply.recv_timeout(Duration::from_secs(5)), Ok(42));
        assert!(note_rx.recv_timeout(Duration::from_secs(5)).is_ok());

        #[allow(clippy::panic)]
        let reply = spawn_blocking(
            "test-blocking-panic",
            || -> u8 { panic!("worker failed on purpose") },
            move || {
                let _ = note_tx.send(());
            },
        )?;
        assert_eq!(
            reply.recv_timeout(Duration::from_secs(5)),
            Err(crate::conductor::ReplyError::Dropped)
        );
        assert!(note_rx.recv_timeout(Duration::from_secs(5)).is_ok());
        Ok(())
    }

    /// The I/O executor is one per process: tests that block it take turns.
    static IO_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn io_turn() -> std::sync::MutexGuard<'static, ()> {
        IO_TESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn blocking_jobs_with_one_name_run_in_order_on_the_io_pool() -> std::io::Result<()> {
        let _turn = io_turn();
        let log: Arc<std::sync::Mutex<Vec<u8>>> = Arc::default();
        let first = log.clone();
        let a = spawn_blocking(
            "test-layout",
            move || {
                crate::conductor::lock(&first).push(1);
                std::thread::current().name().map(str::to_owned)
            },
            || {},
        )?;
        let second = log.clone();
        let b = spawn_blocking(
            "test-layout",
            move || {
                crate::conductor::lock(&second).push(2);
                std::thread::current().name().map(str::to_owned)
            },
            || {},
        )?;
        let real = Duration::from_secs(5);
        assert_eq!(a.recv_timeout(real), Ok(Some(IO_THREAD_NAME.to_owned())));
        assert_eq!(b.recv_timeout(real), Ok(Some(IO_THREAD_NAME.to_owned())));
        assert_eq!(
            *crate::conductor::lock(&log),
            vec![1, 2],
            "FIFO within one name"
        );
        Ok(())
    }

    #[test]
    fn a_panicking_job_does_not_kill_the_io_worker_for_good() -> std::io::Result<()> {
        let _turn = io_turn();
        let real = Duration::from_secs(5);
        let (note_tx, note_rx) = std::sync::mpsc::channel();
        #[allow(clippy::panic)]
        let reply = spawn_blocking(
            "panics",
            || -> u8 { panic!("blocking job fails on purpose") },
            move || {
                let _ = note_tx.send(());
            },
        )?;
        assert_eq!(
            reply.recv_timeout(real),
            Err(crate::conductor::ReplyError::Dropped)
        );
        assert!(note_rx.recv_timeout(real).is_ok(), "`then` still runs");
        // The worker answers the next job.
        let again = spawn_blocking(
            "after",
            || std::thread::current().name().map(str::to_owned),
            || {},
        )?;
        assert_eq!(
            again.recv_timeout(real),
            Ok(Some(IO_THREAD_NAME.to_owned()))
        );
        // Contained: no thread beyond the pool's size was needed.
        assert!(crate::conductor::executor_stats().io.threads <= crate::conductor::IO_THREADS);
        Ok(())
    }

    #[test]
    fn a_dedicated_thread_does_not_wait_behind_a_slow_io_job() -> std::io::Result<()> {
        let _turn = io_turn();
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        // A "persistence write" that holds the io worker until the gate opens.
        let slow = spawn_blocking("slow-write", move || gate_rx.recv().is_ok(), || {})?;
        // "GPU initialization" on its own thread answers meanwhile.
        let gpu = spawn_blocking_thread(
            "gpu-init",
            || std::thread::current().name().map(str::to_owned),
            || {},
        )?;
        let real = Duration::from_secs(5);
        assert_eq!(gpu.recv_timeout(real), Ok(Some("gpu-init".to_owned())));
        assert_eq!(slow.try_take(), None, "the io job is still gated");
        let _ = gate_tx.send(());
        assert_eq!(slow.recv_timeout(real), Ok(true));
        Ok(())
    }

    #[test]
    fn spawn_local_answers_through_the_installed_spawner() {
        fn run_now(task: LocalTask) {
            block_on(task);
        }
        // The spawner is process-wide; this is the only test that sets it.
        let _ = set_local_spawner(run_now);
        let (note_tx, note_rx) = std::sync::mpsc::channel();
        let reply = spawn_local(async { 6 * 7 }, move || {
            let _ = note_tx.send(());
        });
        assert_eq!(reply.map(|r| r.try_take()), Ok(Some(Ok(42))));
        assert!(note_rx.try_recv().is_ok());
    }
}
