//! Cost of jobs a worker submits to its own pool, with the watch of lone
//! deque jobs on and off: one link of a chain (each job spawns the next),
//! and the start latency of a helper whose submitter goes on working.
//! Ignored in debug: run with
//! `cargo test -p iron-engine-runtime --release --test conductor_bench_pool -- --nocapture`
//! and read the printed lines. The numbers are asserted only when
//! `IRON_TIME_BUDGETS` is set (the battery's serial step), so a loaded
//! machine does not fail the ordinary suite.
#![allow(clippy::disallowed_types)]
// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]
use iron_engine_runtime::conductor::{
    set_lone_watch, spawn_with, work_stealing_stats, Reply, Traits,
};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const CHAIN: usize = 100_000;

/// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
/// battery sets it, alone and in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

fn tiny_work() -> usize {
    let mut acc = 0usize;
    for i in 0..200usize {
        acc = acc.wrapping_add(std::hint::black_box(i));
    }
    std::hint::black_box(acc)
}

fn link(left: usize, work: bool, done: Arc<AtomicUsize>) {
    if work {
        std::hint::black_box(tiny_work());
    }
    if left == 0 {
        done.store(1, Ordering::Release);
        return;
    }
    let next = Arc::clone(&done);
    let _ = spawn_with(Traits::compute(), move || link(left - 1, work, next), || {});
}

fn chain(work: bool) -> Duration {
    let done = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&done);
    let start = Instant::now();
    let _ = spawn_with(Traits::compute(), move || link(CHAIN, work, first), || {});
    while done.load(Ordering::Acquire) == 0 {
        std::thread::yield_now();
    }
    start.elapsed()
}

/// Runs inside a job: submits one helper and goes on working until the
/// helper started. Time from the submission to the helper's first
/// instruction.
fn measure_helper() -> Option<Duration> {
    let origin = Instant::now();
    let started = Arc::new(AtomicU64::new(0));
    let helper = Arc::clone(&started);
    let _ = spawn_with(
        Traits::compute(),
        move || helper.store(origin.elapsed().as_nanos().max(1) as u64, Ordering::Release),
        || {},
    );
    // Busy, never blocked: only another worker can start the helper.
    while started.load(Ordering::Acquire) == 0 {
        if origin.elapsed() > Duration::from_secs(5) {
            return None;
        }
        std::hint::spin_loop();
    }
    Some(Duration::from_nanos(started.load(Ordering::Acquire)))
}

/// The helper is submitted by a job that came from outside the pool
/// (`continuation == false`) or by a job that itself came from a deque
/// (`continuation == true`, the only case handed to the watch).
fn helper_latency(continuation: bool) -> Option<Duration> {
    let (tx, rx) = mpsc::channel();
    let job = move || {
        if continuation {
            let _ = spawn_with(
                Traits::compute(),
                move || {
                    let _ = tx.send(measure_helper());
                },
                || {},
            );
        } else {
            let _ = tx.send(measure_helper());
        }
    };
    drop(spawn_with(Traits::compute(), job, || {}).ok()?);
    rx.recv_timeout(Duration::from_secs(10)).ok()?
}

fn report(name: &str, case: &str, samples: &mut [Duration]) {
    samples.sort();
    let us = |q: f64| {
        samples
            .get(((samples.len().saturating_sub(1)) as f64 * q) as usize)
            .map_or(f64::NAN, |d| d.as_secs_f64() * 1e6)
    };
    println!(
        "bench helper start, {name}, {case}: p50 {:.1} us, p95 {:.1} us, max {:.1} us (n={})",
        us(0.5),
        us(0.95),
        us(1.0),
        samples.len()
    );
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn deque_jobs_with_and_without_the_watch() {
    let start = Instant::now();
    for _ in 0..CHAIN {
        std::hint::black_box(tiny_work());
    }
    let work_ns = start.elapsed().as_nanos() as f64 / CHAIN as f64;
    let _warm = chain(true);
    // Best chain link with the watch on, across both passes: with and without work.
    let (mut on_work, mut on_bare) = (f64::MAX, f64::MAX);
    for watch in [false, true, false, true] {
        set_lone_watch(watch);
        let name = if watch { "watch on " } else { "watch off" };
        for work in [true, false] {
            let before = work_stealing_stats().1;
            let mut best = Duration::MAX;
            for _ in 0..5 {
                best = best.min(chain(work));
            }
            let after = work_stealing_stats().1;
            if watch {
                let ns = best.as_nanos() as f64 / CHAIN as f64;
                if work {
                    on_work = on_work.min(ns);
                } else {
                    on_bare = on_bare.min(ns);
                }
            }
            println!(
                "bench chain, {name} ({}): best of 5: {:.0} ns/link (work alone {work_ns:.0} ns); per 5 chains: {} steals",
                if work { "with work" } else { "no work" },
                best.as_nanos() as f64 / CHAIN as f64,
                after.steals - before.steals,
            );
        }
        for continuation in [false, true] {
            let from = if continuation {
                "from a continuation"
            } else {
                "from an outside job"
            };
            // At rest: the pool (and the watch) sleeps between two samples.
            let mut rest: Vec<Duration> = (0..200)
                .filter_map(|_| {
                    std::thread::sleep(Duration::from_millis(3));
                    helper_latency(continuation)
                })
                .collect();
            report(name, &format!("{from}, pool at rest"), &mut rest);
            // While another worker runs a chain: the watch is awake.
            let mut busy = Vec::new();
            for _ in 0..10 {
                let done = Arc::new(AtomicUsize::new(0));
                let first = Arc::clone(&done);
                let _ = spawn_with(Traits::compute(), move || link(CHAIN, true, first), || {});
                while done.load(Ordering::Acquire) == 0 {
                    busy.extend(helper_latency(continuation));
                }
            }
            report(name, &format!("{from}, during a chain"), &mut busy);
        }
    }
    set_lone_watch(true);
    if time_budgets() {
        // About 209 ns a link with work and 136 ns without, watch on,
        // (release, Windows); the limit leaves room for a slower run.
        assert!(
            on_work < 530.0,
            "chain link with work, watch on: {on_work:.0} ns"
        );
        assert!(on_bare < 350.0, "chain link, watch on: {on_bare:.0} ns");
    }
}

/// One reply channel created, answered and dropped: what every spawned job
/// pays besides its own closure.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn reply_channel_cost() {
    const N: usize = 2_000_000;
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let start = Instant::now();
        for i in 0..N {
            let (tx, rx) = Reply::<usize>::channel();
            std::hint::black_box(&rx);
            tx.send(i);
        }
        best = best.min(start.elapsed());
    }
    println!(
        "bench reply channel + send + drop: best of 3: {:.0} ns",
        best.as_nanos() as f64 / N as f64
    );
    if time_budgets() {
        // About 45 ns (release, Windows); the limit leaves room for a
        // slower run.
        let ns = best.as_nanos() as f64 / N as f64;
        assert!(ns < 115.0, "reply channel + send + drop: {ns:.0} ns");
    }
}
