use super::*;
use crate::conductor::{ReplyError, VirtualClock};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

const REAL: Duration = Duration::from_secs(10);

fn pool(kind: TaskKind, threads: usize, capacity: usize) -> Arc<Pool> {
    Pool::new(
        Config {
            kind,
            name: "iron-pool-test",
            threads,
            capacity,
        },
        Clock::System,
    )
}

/// Occupies one worker until the returned sender is used (or dropped);
/// returns once the job really started.
fn occupy(pool: &Arc<Pool>) -> Result<mpsc::Sender<()>, SpawnError> {
    let (started_tx, started_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    drop(submit_to(
        pool,
        Traits::compute(),
        None,
        move || {
            let _ = started_tx.send(());
            let _ = gate_rx.recv_timeout(REAL);
        },
        || {},
    )?);
    assert!(started_rx.recv_timeout(REAL).is_ok(), "gate job started");
    Ok(gate_tx)
}

fn log_job(
    pool: &Arc<Pool>,
    traits: Traits,
    log: &Arc<Mutex<Vec<String>>>,
    name: String,
) -> Result<Reply<()>, SpawnError> {
    let log = log.clone();
    submit_to(pool, traits, None, move || lock(&log).push(name), || {})
}

#[test]
fn user_visible_jobs_start_before_background_ones() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Compute, 1, 64);
    let gate = occupy(&pool)?;
    let log = Arc::default();
    let mut replies = Vec::new();
    for name in ["bg1", "bg2"] {
        replies.push(log_job(
            &pool,
            Traits::compute().background(),
            &log,
            name.into(),
        )?);
    }
    for name in ["uv1", "uv2"] {
        replies.push(log_job(&pool, Traits::compute(), &log, name.into())?);
    }
    let _ = gate.send(());
    for reply in replies {
        assert_eq!(reply.recv_timeout(REAL), Ok(()));
    }
    assert_eq!(*lock(&log), ["uv1", "uv2", "bg1", "bg2"]);
    pool.close();
    Ok(())
}

#[test]
fn a_background_job_runs_after_at_most_sixteen_user_visible_ones() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Compute, 1, 128);
    let gate = occupy(&pool)?;
    let log = Arc::default();
    let mut replies = vec![log_job(
        &pool,
        Traits::compute().background(),
        &log,
        "bg".into(),
    )?];
    for index in 0..40 {
        replies.push(log_job(
            &pool,
            Traits::compute(),
            &log,
            format!("uv{index}"),
        )?);
    }
    let _ = gate.send(());
    for reply in replies {
        assert_eq!(reply.recv_timeout(REAL), Ok(()));
    }
    let log = lock(&log);
    let position = log.iter().position(|name| name == "bg");
    assert_eq!(position, Some(BACKGROUND_EVERY as usize), "{log:?}");
    assert_eq!(log.len(), 41);
    drop(log);
    pool.close();
    Ok(())
}

#[test]
fn jobs_of_one_sequence_run_in_order_and_never_overlap() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Io, 4, 1024);
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let log: Arc<Mutex<Vec<u32>>> = Arc::default();
    let mut replies = Vec::new();
    for index in 0..200u32 {
        let (in_flight, max_in_flight, log) =
            (in_flight.clone(), max_in_flight.clone(), log.clone());
        replies.push(submit_to(
            &pool,
            Traits::io().serial("docking-layout"),
            None,
            move || {
                let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                max_in_flight.fetch_max(now, Ordering::SeqCst);
                std::thread::yield_now();
                lock(&log).push(index);
                in_flight.fetch_sub(1, Ordering::SeqCst);
            },
            || {},
        )?);
        // Unsequenced work keeps the other workers busy meanwhile.
        drop(submit_to(
            &pool,
            Traits::io(),
            None,
            std::thread::yield_now,
            || {},
        )?);
    }
    for reply in replies {
        assert_eq!(reply.recv_timeout(REAL), Ok(()));
    }
    assert_eq!(max_in_flight.load(Ordering::SeqCst), 1, "no overlap");
    assert_eq!(*lock(&log), (0..200).collect::<Vec<_>>(), "FIFO");
    pool.close();
    Ok(())
}

#[test]
fn different_sequences_run_in_parallel() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Io, 2, 16);
    let (a_tx, a_rx) = mpsc::channel::<()>();
    let (b_tx, b_rx) = mpsc::channel::<()>();
    // Each job answers true only if the other one runs at the same time.
    let a = submit_to(
        &pool,
        Traits::io().serial("a"),
        None,
        move || {
            let _ = a_tx.send(());
            b_rx.recv_timeout(REAL).is_ok()
        },
        || {},
    )?;
    let b = submit_to(
        &pool,
        Traits::io().serial("b"),
        None,
        move || {
            let _ = b_tx.send(());
            a_rx.recv_timeout(REAL).is_ok()
        },
        || {},
    )?;
    assert_eq!(a.recv_timeout(REAL), Ok(true));
    assert_eq!(b.recv_timeout(REAL), Ok(true));
    pool.close();
    Ok(())
}

#[test]
fn the_pool_is_lazy_and_grows_up_to_its_size() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Compute, 3, 64);
    assert_eq!(pool.stats().threads, 0, "no thread before the first job");
    let gates = (0..3)
        .map(|_| occupy(&pool))
        .collect::<Result<Vec<_>, _>>()?;
    let extra = submit_to(&pool, Traits::compute(), None, || 7, || {})?;
    let stats = pool.stats();
    assert_eq!(stats.threads, 3);
    assert_eq!(stats.running, 3);
    assert_eq!(stats.queued, 1);
    drop(gates);
    assert_eq!(extra.recv_timeout(REAL), Ok(7));
    assert_eq!(pool.stats().threads, 3, "never more than its size");
    pool.close();
    Ok(())
}

#[test]
fn the_compute_pool_keeps_a_core_for_the_ui_thread() {
    let hardware = std::thread::available_parallelism().map_or(1, |n| n.get());
    assert_eq!(compute_threads(), hardware.saturating_sub(1).max(1));
    assert_eq!(config(TaskKind::Compute).threads, compute_threads());
    assert_eq!(config(TaskKind::Io).threads, IO_THREADS);
}

#[test]
fn a_panicking_job_is_contained_in_both_kinds() -> Result<(), SpawnError> {
    for kind in [TaskKind::Compute, TaskKind::Io] {
        let pool = pool(kind, 1, 16);
        let (note_tx, note_rx) = mpsc::channel();
        #[allow(clippy::panic)]
        let failed = submit_to(
            &pool,
            Traits::of(kind),
            None,
            || -> u8 { panic!("pool job fails on purpose") },
            move || {
                let _ = note_tx.send(());
            },
        )?;
        assert_eq!(failed.recv_timeout(REAL), Err(ReplyError::Dropped));
        assert!(note_rx.recv_timeout(REAL).is_ok(), "`then` still runs");
        let next = submit_to(&pool, Traits::of(kind), None, || 42, || {})?;
        assert_eq!(next.recv_timeout(REAL), Ok(42), "the worker goes on");
        // Counted before the single worker took the next job.
        let stats = pool.stats();
        assert_eq!((stats.panicked, stats.threads), (1, 1));
        pool.close();
    }
    Ok(())
}

#[test]
fn a_worker_that_dies_is_replaced() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Io, 1, 16);
    let gate = occupy(&pool)?;
    pool.submit_poison()?;
    let after = submit_to(&pool, Traits::io(), None, || 5, || {})?;
    let _ = gate.send(());
    // The poisoned worker ends; its replacement answers the next job.
    assert_eq!(after.recv_timeout(REAL), Ok(5));
    let stats = pool.stats();
    assert_eq!(stats.threads, 1);
    assert_eq!(stats.panicked, 1);
    pool.close();
    Ok(())
}

#[test]
fn a_full_queue_refuses_and_runs_then_on_the_caller() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Compute, 1, 2);
    let gate = occupy(&pool)?;
    let first = submit_to(&pool, Traits::compute(), None, || 1, || {})?;
    let second = submit_to(&pool, Traits::compute(), None, || 2, || {})?;
    let caller = std::thread::current().id();
    let (note_tx, note_rx) = mpsc::channel();
    let refused = submit_to(
        &pool,
        Traits::compute(),
        None,
        || 3,
        move || {
            let _ = note_tx.send(std::thread::current().id());
        },
    );
    assert_eq!(refused.err(), Some(SpawnError::Full(TaskKind::Compute)));
    assert_eq!(note_rx.try_recv().ok(), Some(caller));
    let io_error = std::io::Error::from(SpawnError::Full(TaskKind::Compute));
    assert_eq!(io_error.kind(), std::io::ErrorKind::WouldBlock);
    let stats = pool.stats();
    assert_eq!((stats.rejected, stats.max_queue_depth), (1, 2));
    drop(gate);
    assert_eq!(first.recv_timeout(REAL), Ok(1));
    assert_eq!(second.recv_timeout(REAL), Ok(2));
    pool.close();
    Ok(())
}

#[test]
fn a_job_cancelled_before_it_starts_is_skipped() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Io, 1, 16);
    let gate = occupy(&pool)?;
    let ran = Arc::new(AtomicBool::new(false));
    let token = CancellationToken::new();
    let (note_tx, note_rx) = mpsc::channel();
    let flag = ran.clone();
    let reply = submit_to(
        &pool,
        Traits::io(),
        Some(token.clone()),
        move || flag.store(true, Ordering::SeqCst),
        move || {
            let _ = note_tx.send(());
        },
    )?;
    token.cancel();
    let _ = gate.send(());
    assert_eq!(reply.recv_timeout(REAL), Err(ReplyError::Dropped));
    assert!(note_rx.recv_timeout(REAL).is_ok(), "`then` still runs");
    assert!(!ran.load(Ordering::SeqCst));
    // The single worker counts the skip before it takes the next job.
    let after = submit_to(&pool, Traits::io(), None, || (), || {})?;
    assert_eq!(after.recv_timeout(REAL), Ok(()));
    assert_eq!(pool.stats().cancelled, 1);
    pool.close();
    Ok(())
}

#[test]
fn the_queue_wait_is_timed_on_the_pool_clock() -> Result<(), SpawnError> {
    let clock = VirtualClock::new();
    let pool = Pool::new(
        Config {
            kind: TaskKind::Compute,
            name: "iron-pool-test",
            threads: 1,
            capacity: 8,
        },
        Clock::Virtual(clock.clone()),
    );
    let gate = occupy(&pool)?;
    let waiting = submit_to(&pool, Traits::compute(), None, || (), || {})?;
    clock.advance(Duration::from_millis(5));
    let _ = gate.send(());
    assert_eq!(waiting.recv_timeout(REAL), Ok(()));
    // The single worker records `waiting` before it takes `after`.
    let after = submit_to(&pool, Traits::compute(), None, || (), || {})?;
    assert_eq!(after.recv_timeout(REAL), Ok(()));
    let stats = pool.stats();
    assert!(stats.queue_wait.count() >= 2);
    assert_eq!(stats.queue_wait.max(), Some(Duration::from_millis(5)));
    assert_eq!(stats.queue_wait.min(), Some(Duration::ZERO), "the gate job");
    let p95 = stats.queue_wait_p95().unwrap_or_default();
    assert!(p95 > Duration::from_millis(4) && p95 <= Duration::from_millis(5));
    pool.close();
    Ok(())
}

#[test]
fn the_process_pools_answer_by_traits() -> Result<(), SpawnError> {
    let compute = spawn_with(
        Traits::compute(),
        || std::thread::current().name().map(str::to_owned),
        || {},
    )?;
    assert_eq!(
        compute.recv_timeout(REAL),
        Ok(Some(COMPUTE_THREAD_NAME.to_owned()))
    );
    let io = spawn_with(
        Traits::io().serial("pool-test"),
        || std::thread::current().name().map(str::to_owned),
        || {},
    )?;
    assert_eq!(io.recv_timeout(REAL), Ok(Some(IO_THREAD_NAME.to_owned())));
    let token = CancellationToken::new();
    token.cancel();
    let skipped = spawn_with_token(Traits::compute().background(), token, || 1, || {})?;
    assert_eq!(skipped.recv_timeout(REAL), Err(ReplyError::Dropped));
    let stats = executor_stats();
    assert!(stats.compute.threads >= 1 && stats.compute.threads <= compute_threads());
    assert!(stats.compute.submitted >= 2);
    assert!(stats.io.threads >= 1 && stats.io.threads <= IO_THREADS);
    Ok(())
}

#[test]
fn spawn_with_main_posts_the_result_on_the_normal_lane() -> Result<(), SpawnError> {
    let main = crate::conductor::MainConductor::<Vec<u32>>::new(8);
    let posted = spawn_with_main(
        Traits::compute(),
        &main.handle(),
        || 6 * 7,
        |log: &mut Vec<u32>, value| log.push(value),
    )?;
    assert_eq!(posted.recv_timeout(REAL), Ok(Ok(())));
    assert_eq!(
        main.handle()
            .pending_with(crate::conductor::Priority::Normal),
        1
    );
    let mut log = Vec::new();
    let _report = main.drain(&mut log, crate::conductor::DrainBudget::default());
    assert_eq!(log, [42]);
    Ok(())
}

/// Waits (real time) until `done` holds; false past `REAL`.
fn eventually(done: impl Fn() -> bool) -> bool {
    let start = std::time::Instant::now();
    while !done() {
        if start.elapsed() > REAL {
            return false;
        }
        std::thread::yield_now();
    }
    true
}

/// Workers park without the pool lock. Rounds that alternate an idle
/// pool with a burst from both paths (the shared queue from outside, the
/// deques from inside a job) must never lose a wake: every round finishes.
#[test]
fn no_wake_is_lost_between_parking_workers_and_both_submission_paths() -> Result<(), SpawnError> {
    const ROUNDS: usize = 400;
    const FAN: usize = 16;
    let pool = pool(TaskKind::Compute, 4, 1024);
    let done = Arc::new(AtomicUsize::new(0));
    for round in 0..ROUNDS {
        let (inner, count) = (pool.clone(), done.clone());
        drop(submit_to(
            &pool,
            Traits::compute(),
            None,
            move || {
                for _ in 0..FAN {
                    let count = count.clone();
                    let job = move || {
                        count.fetch_add(1, Ordering::SeqCst);
                    };
                    // From a worker of the same pool: the deque path.
                    let _ = submit_to(&inner, Traits::compute(), None, job, || {});
                }
            },
            || {},
        )?);
        let target = (round + 1) * FAN;
        assert!(
            eventually(|| done.load(Ordering::SeqCst) >= target),
            "round {round}: {} of {target} jobs ran",
            done.load(Ordering::SeqCst)
        );
        // Let the workers go back to sleep before the next burst.
        if round % 8 == 0 {
            // No searcher stays counted once everyone sleeps (a leak
            // would stop every later wake from a deque push). Checked as
            // "eventually": a `notify` preempted between counting a
            // searcher and waking it leaves a short, legitimate window.
            assert!(
                eventually(|| {
                    pool.sleepers.asleep.load(Ordering::SeqCst) == pool.stats().threads
                        && pool.sleepers.searching.load(Ordering::SeqCst) == 0
                }),
                "round {round}: asleep {}, threads {}, searching {}, local {}",
                pool.sleepers.asleep.load(Ordering::SeqCst),
                pool.stats().threads,
                pool.sleepers.searching.load(Ordering::SeqCst),
                pool.local_len.load(Ordering::SeqCst),
            );
        }
    }
    pool.close();
    Ok(())
}

/// Once the work ends every worker parks (none spins or polls), and
/// closing the pool wakes them all so they end.
#[test]
fn idle_workers_park_and_closing_wakes_them_all() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Compute, 3, 64);
    let gates = (0..3)
        .map(|_| occupy(&pool))
        .collect::<Result<Vec<_>, _>>()?;
    drop(gates);
    assert!(
        eventually(|| pool.sleepers.asleep.load(Ordering::SeqCst) == 3),
        "the three workers park"
    );
    let next = submit_to(&pool, Traits::compute(), None, || 9, || {})?;
    assert_eq!(next.recv_timeout(REAL), Ok(9), "a parked worker wakes");
    pool.close();
    assert!(
        eventually(|| pool.stats().threads == 0),
        "closing wakes every parked worker and they end"
    );
    Ok(())
}

#[test]
fn a_deque_job_is_stamped_only_for_the_observer() -> Result<(), SpawnError> {
    let clock = VirtualClock::new();
    let pool_clock = Clock::Virtual(clock.clone());
    let at = pool_clock.now();
    clock.advance(Duration::from_millis(7));
    assert_eq!(
        waited_since(&pool_clock, Some(at)),
        Duration::from_millis(7)
    );
    assert_eq!(waited_since(&pool_clock, None), Duration::ZERO);

    // Submitted from a worker, the job stays in that worker's deque; with
    // the observer off nobody reads its wait, so the clock is not read.
    let pool = pool(TaskKind::Compute, 1, 8);
    let inner = pool.clone();
    let stamp = submit_to(
        &pool,
        Traits::compute(),
        None,
        move || {
            drop(submit_to(&inner, Traits::compute(), None, || (), || {}));
            let slot = inner.own_slot().and_then(|slot| inner.locals.get(slot));
            slot.and_then(|deque| lock(deque).back().map(|task| task.enqueued))
        },
        || {},
    )?;
    assert_eq!(stamp.recv_timeout(REAL), Ok(Some(None)));
    // Only the outer job, which came through the shared queue, is in the
    // histogram (the worker records it right after the reply resolves).
    assert!(eventually(|| pool.stats().queue_wait.count() == 1));
    std::thread::yield_now();
    assert_eq!(pool.stats().queue_wait.count(), 1, "only the outer job");
    Ok(())
}

/// Runs `inner` as a continuation: a job a worker took from a deque, the
/// only kind whose lone push is handed to the watch. `inner` starts once
/// the other worker of a two-thread pool is parked, so nobody is awake to
/// take what it pushes.
fn as_continuation<R: Send + 'static>(
    pool: &Arc<Pool>,
    inner: impl FnOnce(&Arc<Pool>) -> R + Send + 'static,
) -> Result<Reply<R>, SpawnError> {
    let (tx, rx) = Reply::channel();
    let outer = pool.clone();
    drop(submit_to(
        pool,
        Traits {
            kind: pool.config.kind,
            ..Traits::compute()
        },
        None,
        move || {
            let pool = outer.clone();
            let traits = Traits {
                kind: outer.config.kind,
                ..Traits::compute()
            };
            drop(submit_to(
                &outer,
                traits,
                None,
                move || {
                    let parked = eventually(|| pool.sleepers.asleep.load(Ordering::SeqCst) > 0);
                    assert!(parked, "the other worker parks");
                    tx.send(inner(&pool));
                },
                || {},
            ));
        },
        || {},
    )?);
    Ok(rx)
}

/// The lone push of a continuation wakes nobody; the watch makes sure
/// the job still starts when its submitter stays busy (here: blocked on it).
#[test]
fn the_watch_rescues_a_lone_job_whose_submitter_stays_busy() -> Result<(), SpawnError> {
    let pool = pool(TaskKind::Compute, 2, 8);
    let done = as_continuation(&pool, |pool| {
        let (helper_tx, helper_rx) = mpsc::channel();
        drop(submit_to(
            pool,
            Traits::compute(),
            None,
            move || {
                let _ = helper_tx.send(());
            },
            || {},
        ));
        // Blocked on the helper: only another worker can run it.
        helper_rx.recv_timeout(REAL).is_ok()
    })?;
    assert_eq!(done.recv_timeout(REAL), Ok(true), "the helper ran");
    assert!(pool.watch.rescues.load(Ordering::Relaxed) >= 1);
    // At rest the watch parks: no periodic wake-up.
    assert!(eventually(|| pool.watch.is_parked()), "the watch parks");
    Ok(())
}

/// A job that pushes twice is spreading work; its pushes wake a
/// worker themselves and the watch is never started. Same for the I/O
/// pools, whose jobs may block.
#[test]
fn only_the_first_push_of_a_compute_continuation_goes_to_the_watch() -> Result<(), SpawnError> {
    let io = pool(TaskKind::Io, 2, 8);
    let ran = as_continuation(&io, |pool| {
        let (helper_tx, helper_rx) = mpsc::channel();
        drop(submit_to(
            pool,
            Traits::io(),
            None,
            move || {
                let _ = helper_tx.send(());
            },
            || {},
        ));
        helper_rx.recv_timeout(REAL).is_ok()
    })?;
    assert_eq!(ran.recv_timeout(REAL), Ok(true));
    assert!(!io.watch.is_started(), "no watch in an I/O pool");

    // From the shared queue (not a continuation): the push wakes a worker.
    let compute = pool(TaskKind::Compute, 2, 8);
    let inner = compute.clone();
    let ran = submit_to(
        &compute,
        Traits::compute(),
        None,
        move || {
            let (helper_tx, helper_rx) = mpsc::channel();
            drop(submit_to(
                &inner,
                Traits::compute(),
                None,
                move || {
                    let _ = helper_tx.send(());
                },
                || {},
            ));
            helper_rx.recv_timeout(REAL).is_ok()
        },
        || {},
    )?;
    assert_eq!(ran.recv_timeout(REAL), Ok(true));
    assert!(
        !compute.watch.is_started(),
        "an outside job wakes a worker itself"
    );
    Ok(())
}
