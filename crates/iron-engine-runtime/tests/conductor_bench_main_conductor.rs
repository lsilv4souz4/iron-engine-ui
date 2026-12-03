//! Throughput and wake-latency numbers of the `MainConductor`.
//! Ignored in debug: run with
//! `cargo test -p iron-engine-runtime --release --test conductor_bench_main_conductor -- --nocapture`
//! and read the printed lines. The numbers are asserted only when
//! `IRON_TIME_BUDGETS` is set (the battery's serial step), so a loaded
//! machine does not fail the ordinary suite.
#![allow(clippy::disallowed_types)]
// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]
use iron_engine_runtime::conductor::{DrainBudget, MainConductor};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Host;

const JOBS: usize = 100_000;

/// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
/// battery sets it, alone and in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn post_and_drain_throughput() {
    let main = MainConductor::<Host>::new(JOBS);
    let handle = main.handle();
    let mut host = Host;
    let budget = DrainBudget {
        max_jobs: usize::MAX,
        max_time: Duration::MAX,
    };
    // Warm-up.
    for _ in 0..1_000 {
        let _ = handle.post(|_: &mut Host| {});
    }
    let _report = main.drain_until_idle(&mut host, budget);
    let mut best_post = Duration::MAX;
    let mut best_total = Duration::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        for _ in 0..JOBS {
            let _ = handle.post(|_: &mut Host| {});
        }
        let posted = start.elapsed();
        let report = main.drain_until_idle(&mut host, budget);
        let total = start.elapsed();
        assert_eq!(report.ran, JOBS);
        best_post = best_post.min(posted);
        best_total = best_total.min(total);
    }
    let per_post = best_post.as_nanos() as f64 / JOBS as f64;
    let jobs_per_s = JOBS as f64 / best_total.as_secs_f64();
    println!("bench post+drain: {JOBS} no-op jobs, best of 5: post {per_post:.0} ns/job, post+drain {jobs_per_s:.0} jobs/s ({:.2} ms total)", best_total.as_secs_f64() * 1000.0);
    if time_budgets() {
        // About 2.8 ms for 100 000 jobs (release, Windows); the limit
        // leaves room for a slower run.
        let total_ms = best_total.as_secs_f64() * 1000.0;
        assert!(
            total_ms < 7.0,
            "post+drain of {JOBS} jobs: {total_ms:.2} ms"
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn wake_latency_worker_to_drain() {
    let main = MainConductor::<Host>::new(1024);
    let handle = main.handle();
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    main.set_wake_notifier(Arc::new(move || {
        let _ = wake_tx.send(());
    }));
    let (go_tx, go_rx) = mpsc::channel::<Instant>();
    let worker_handle = handle.clone();
    let worker = std::thread::spawn(move || {
        for _ in 0..1_000 {
            let Ok(at) = go_rx.recv() else { break };
            // Spin until the agreed instant so the wake is the only cost.
            while Instant::now() < at {
                std::hint::spin_loop();
            }
            let _ = worker_handle.post(|_: &mut Host| {});
        }
    });
    let mut host = Host;
    let mut samples = Vec::with_capacity(1_000);
    for _ in 0..1_000 {
        let at = Instant::now() + Duration::from_micros(200);
        let _ = go_tx.send(at);
        let _ = wake_rx.recv_timeout(Duration::from_secs(5));
        let _report = main.drain(&mut host, DrainBudget::default());
        samples.push(Instant::now().saturating_duration_since(at));
    }
    drop(go_tx);
    let _ = worker.join();
    samples.sort();
    let p = |q: f64| samples[((samples.len() - 1) as f64 * q) as usize];
    println!(
        "bench wake latency worker->drain (1000 iterations): p50 {:.1} us, p95 {:.1} us, max {:.1} us",
        p(0.5).as_secs_f64() * 1e6,
        p(0.95).as_secs_f64() * 1e6,
        samples[samples.len() - 1].as_secs_f64() * 1e6
    );
    if time_budgets() {
        // About 5.8 us at the median (release, Windows); the limit leaves
        // room for a slower run.
        let p50_us = p(0.5).as_secs_f64() * 1e6;
        assert!(p50_us < 15.0, "wake latency p50: {p50_us:.1} us");
    }
}
