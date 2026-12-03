//! The real-time I/O lane (`spawn_blocking_realtime`, `Traits::realtime`):
//! reserved threads that ordinary I/O jobs never take. This file is its own
//! test process with a single test, run in steps, so nothing else used the
//! executors before the "at rest" check and no other test competes for the
//! I/O threads while they are saturated on purpose.
#![allow(clippy::disallowed_types)]
// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::conductor::{
    executor_stats, realtime_io_stats, spawn_blocking, spawn_blocking_realtime, spawn_with,
    ReplyError, Traits, IO_THREADS, REALTIME_IO_QUEUE_CAPACITY, REALTIME_IO_THREADS,
    REALTIME_IO_THREAD_NAME,
};
use std::io::{Error, ErrorKind, Result};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const REAL: Duration = Duration::from_secs(10);

/// One audio block of slack: the real-time job must answer within it.
/// An app's audio queue holds about 0.5 s; this is well inside.
const BLOCK: Duration = Duration::from_millis(200);

/// Submits a job that blocks until the returned sender is used (or
/// dropped), and returns once it really started.
type Job = Box<dyn FnOnce() + Send>;
type Spawn = fn(&str, Job, Job) -> Result<iron_engine_runtime::conductor::Reply<()>>;

fn occupy(
    spawn: Spawn,
    name: &str,
) -> Result<(mpsc::Sender<()>, iron_engine_runtime::conductor::Reply<()>)> {
    let (started_tx, started_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let reply = spawn(
        name,
        Box::new(move || {
            let _ = started_tx.send(());
            let _ = gate_rx.recv_timeout(REAL);
        }),
        Box::new(|| {}),
    )?;
    started_rx
        .recv_timeout(REAL)
        .map_err(|_| Error::other(format!("{name} never started")))?;
    Ok((gate_tx, reply))
}

fn ordinary(name: &str, job: Job, then: Job) -> Result<iron_engine_runtime::conductor::Reply<()>> {
    spawn_blocking(name, job, then)
}

fn realtime(name: &str, job: Job, then: Job) -> Result<iron_engine_runtime::conductor::Reply<()>> {
    spawn_blocking_realtime(name, job, then)
}

fn eventually(done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < REAL {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    done()
}

#[test]
#[allow(clippy::panic)]
fn the_realtime_lane_is_reserved_ordered_bounded_and_idle_at_rest() -> Result<()> {
    // 1. At rest: no reserved thread exists before the first real-time job,
    //    and ordinary I/O work does not create one.
    let before = realtime_io_stats();
    assert_eq!(before.threads, 0);
    assert_eq!(before.max_threads, REALTIME_IO_THREADS);
    assert_eq!(before.submitted, 0);
    let warm = spawn_blocking("warm-up", || 1, || {})?;
    assert_eq!(warm.recv_timeout(REAL), Ok(1));
    assert_eq!(
        realtime_io_stats().threads,
        0,
        "ordinary I/O leaves the lane untouched"
    );

    // 2. The ordinary I/O executor saturated by long jobs (thumbnails,
    //    waveforms, scene detection): a real-time job still answers within
    //    one block, while an ordinary one waits behind them.
    let mut long = Vec::new();
    for n in 0..IO_THREADS {
        long.push(occupy(ordinary, &format!("long-{n}"))?);
    }
    assert_eq!(executor_stats().io.running, IO_THREADS);
    let starved = spawn_blocking("thumbnail", || 7, || {})?;
    let start = Instant::now();
    let prefetch = spawn_blocking_realtime(
        "audio-prefetch-1",
        || std::thread::current().name().map(str::to_owned),
        || {},
    )?;
    assert_eq!(
        prefetch.recv_timeout(BLOCK),
        Ok(Some(REALTIME_IO_THREAD_NAME.to_owned())),
        "the real-time job ran on a reserved thread within one block"
    );
    assert!(start.elapsed() < BLOCK);
    assert!(
        starved.try_take().is_none(),
        "the ordinary job is really stuck behind the long ones"
    );

    // Serial order per name, two sequences sharing the reserved threads,
    // all while the ordinary executor is still saturated.
    let log: Arc<Mutex<Vec<(u32, u32)>>> = Arc::default();
    let mut replies = Vec::new();
    for block in 0..32 {
        for clip in [1, 2] {
            let log = log.clone();
            replies.push(spawn_with(
                Traits::io()
                    .realtime()
                    .serial(format!("audio-prefetch-{clip}")),
                move || {
                    if let Ok(mut log) = log.lock() {
                        log.push((clip, block));
                    }
                },
                || {},
            )?);
        }
    }
    for reply in replies {
        assert_eq!(reply.recv_timeout(REAL), Ok(()));
    }
    let log = log.lock().map(|log| log.clone()).unwrap_or_default();
    for clip in [1, 2] {
        let order: Vec<u32> = log
            .iter()
            .filter(|(c, _)| *c == clip)
            .map(|(_, b)| *b)
            .collect();
        assert_eq!(order, (0..32).collect::<Vec<_>>(), "clip {clip} in order");
    }
    assert!(realtime_io_stats().threads <= REALTIME_IO_THREADS);

    for (gate, reply) in long {
        drop(gate);
        assert_eq!(reply.recv_timeout(REAL), Ok(()));
    }
    assert_eq!(starved.recv_timeout(REAL), Ok(7));

    // 3. A full queue refuses with WouldBlock and runs `then` on the caller.
    let mut gates = Vec::new();
    for n in 0..REALTIME_IO_THREADS {
        gates.push(occupy(realtime, &format!("rt-gate-{n}"))?);
    }
    let mut queued = Vec::new();
    for n in 0..REALTIME_IO_QUEUE_CAPACITY {
        queued.push(spawn_blocking_realtime(
            &format!("rt-fill-{}", n % 4),
            move || n,
            || {},
        )?);
    }
    let caller = std::thread::current().id();
    let (note_tx, note_rx) = mpsc::channel();
    let refused = spawn_blocking_realtime(
        "audio-prefetch-9",
        || 0,
        move || {
            let _ = note_tx.send(std::thread::current().id());
        },
    );
    let error = refused.err().ok_or_else(|| Error::other("accepted"))?;
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    assert!(error.to_string().starts_with("audio-prefetch-9: "));
    assert_eq!(note_rx.try_recv().ok(), Some(caller));
    assert_eq!(realtime_io_stats().rejected, 1);
    let dropped = spawn_blocking_realtime("audio-prefetch-9", || -> usize { panic!("job") }, || {});
    assert!(dropped.is_err(), "still full: nothing ran");
    for (gate, reply) in gates {
        drop(gate);
        assert_eq!(reply.recv_timeout(REAL), Ok(()));
    }
    for (n, reply) in queued.into_iter().enumerate() {
        assert_eq!(reply.recv_timeout(REAL), Ok(n));
    }
    let panicking = spawn_blocking_realtime("audio-prefetch-9", || -> u8 { panic!("job") }, || {})?;
    assert_eq!(panicking.recv_timeout(REAL), Err(ReplyError::Dropped));

    // 4. At rest again: nothing queued or running, the reserved threads
    //    park, and no counter moves while nobody submits.
    assert!(eventually(|| {
        let stats = realtime_io_stats();
        stats.running == 0 && stats.queued == 0
    }));
    let idle = realtime_io_stats();
    assert!(idle.threads >= 1 && idle.threads <= REALTIME_IO_THREADS);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(realtime_io_stats(), idle, "no work while nobody submits");
    Ok(())
}
