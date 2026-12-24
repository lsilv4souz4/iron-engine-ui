//! Integration tests of the fork-join layer (`compute`), `TaskGroup`, the
//! deterministic `TestRuntime` and the work-stealing deques.
//!
//! The tests share process-wide counters (live helpers, executor stats), so
//! each one holds `serial()` for its whole body.

// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::conductor::{
    block_on, compute, executor_stats, spawn_with, work_stealing_stats, CancellationToken,
    DrainBudget, GroupError, MainConductor, TaskGroup, TestRuntime, Traits,
};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Locks a test-local mutex, recovering from poisoning.
fn take<T>(mutex: &Mutex<T>) -> T
where
    T: Default,
{
    std::mem::take(&mut *mutex.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Deterministic pseudo-random numbers (64-bit LCG).
struct Lcg(u64);

impl Lcg {
    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }
    fn next_u64(&mut self) -> u64 {
        u64::from(self.next_u32()) << 32 | u64::from(self.next_u32())
    }
}

/// Polls `cond` every 10 ms for up to 2 s.
fn eventually(cond: impl FnMut() -> bool) -> bool {
    eventually_for(Duration::from_secs(2), cond)
}

fn no_helpers_left() -> bool {
    eventually(|| compute::live_helpers() == 0)
}

fn par_sum(values: &[u64], depth: u32) -> Result<u64, compute::TaskPanicked> {
    if depth == 0 || values.len() < 2 {
        return Ok(values.iter().sum());
    }
    let (left, right) = values.split_at(values.len() / 2);
    let (a, b) = compute::join(|| par_sum(left, depth - 1), || par_sum(right, depth - 1))?;
    Ok(a? + b?)
}

fn fib(n: u64) -> Result<u64, compute::TaskPanicked> {
    if n < 2 {
        return Ok(n);
    }
    let (a, b) = compute::join(|| fib(n - 1), || fib(n - 2))?;
    Ok(a? + b?)
}

fn fib_sequential(n: u64) -> u64 {
    let (mut a, mut b) = (0u64, 1u64);
    for _ in 0..n {
        let next = a + b;
        a = b;
        b = next;
    }
    a
}

#[test]
fn par_sort_by_matches_std_and_is_stable() -> TestResult {
    let _serial = serial();
    let mut rng = Lcg(0x5eed);
    let lengths = [0usize, 1, 2, 1_000, 50_000, 300_000];
    // Interpreted, the long ones take hours.
    let some = if cfg!(miri) { 4 } else { lengths.len() };
    for len in lengths.into_iter().take(some) {
        // Many duplicates: keys in 0..16.
        let keyed: Vec<(u8, usize)> = (0..len)
            .map(|index| ((rng.next_u32() % 16) as u8, index))
            .collect();

        let mut expected = keyed.clone();
        expected.sort_by_key(|a| a.0);

        let mut got = keyed;
        compute::par_sort_by(&mut got, 1, |a, b| a.0.cmp(&b.0))?;
        assert_eq!(got, expected, "stable by key, len {len}");

        let numbers: Vec<u64> = (0..len).map(|_| rng.next_u64()).collect();
        let mut expected_numbers = numbers.clone();
        expected_numbers.sort_by(u64::cmp);
        let mut got_numbers = numbers;
        compute::par_sort_by(&mut got_numbers, 1, u64::cmp)?;
        assert_eq!(got_numbers, expected_numbers, "numbers, len {len}");
    }
    Ok(())
}

#[test]
fn par_map_and_par_for_each_match_sequential() -> TestResult {
    let _serial = serial();
    let values: Vec<u64> = (0..if cfg!(miri) { 2_000 } else { 100_000u64 })
        .map(|i| i * 7 % 1_013)
        .collect();

    let got = compute::par_map(&values, 1, |x| x * x + 1)?;
    let want: Vec<u64> = values.iter().map(|x| x * x + 1).collect();
    assert_eq!(got, want);

    let empty: Vec<u64> = Vec::new();
    assert_eq!(compute::par_map(&empty, 1, |x| *x)?, Vec::<u64>::new());

    let sum = AtomicU64::new(0);
    compute::par_for_each(&values, 1, |x| {
        sum.fetch_add(*x, Ordering::SeqCst);
    })?;
    assert_eq!(sum.load(Ordering::SeqCst), values.iter().sum::<u64>());
    Ok(())
}

#[test]
fn par_chunks_equals_slice_chunks_for_any_thread_count() -> TestResult {
    let _serial = serial();
    let values: Vec<u32> = (0..10_007u32)
        .map(|i| i.wrapping_mul(2_654_435_761))
        .collect();
    for size in [1usize, 3, 64, 1_000, 4_096] {
        let want: Vec<(usize, Vec<u32>)> = values
            .chunks(size)
            .enumerate()
            .map(|(index, part)| (index, part.to_vec()))
            .collect();

        let parallel = compute::par_chunks(&values, size, |index, part| (index, part.to_vec()))?;
        assert_eq!(parallel, want, "default threads, size {size}");

        let one_thread = {
            let _limit = compute::limit_threads(1);
            compute::par_chunks(&values, size, |index, part| (index, part.to_vec()))?
        };
        assert_eq!(one_thread, want, "one thread, size {size}");
    }
    Ok(())
}

#[test]
fn par_chunks_mut_fills_like_sequential() -> TestResult {
    let _serial = serial();
    for size in [1usize, 7, 128, 2_000] {
        let mut parallel = vec![0u64; 10_007];
        compute::par_chunks_mut(&mut parallel, size, |index, part| {
            for slot in part.iter_mut() {
                *slot = index as u64;
            }
        })?;

        let mut sequential = vec![0u64; 10_007];
        for (index, part) in sequential.chunks_mut(size).enumerate() {
            for slot in part.iter_mut() {
                *slot = index as u64;
            }
        }
        assert_eq!(parallel, sequential, "size {size}");
    }
    Ok(())
}

#[test]
fn scope_tasks_write_disjoint_parts_and_read_borrowed_data() -> TestResult {
    let _serial = serial();
    let source: Vec<u64> = (1..=800).collect();
    let mut sums = [0u64; 8];
    let returned = compute::scope(|s| {
        for (index, slot) in sums.iter_mut().enumerate() {
            let source = &source;
            s.spawn(move || {
                *slot = source.iter().skip(index * 100).take(100).sum();
            });
        }
        "body done"
    })?;
    assert_eq!(returned, "body done");
    for (index, sum) in sums.iter().enumerate() {
        let want: u64 = source.iter().skip(index * 100).take(100).sum();
        assert_eq!(*sum, want, "chunk {index}");
    }
    Ok(())
}

#[test]
fn nested_join_matches_sequential() -> TestResult {
    let _serial = serial();
    let values: Vec<u64> = (0..4_096).collect();
    assert_eq!(par_sum(&values, 10)?, values.iter().sum::<u64>());
    assert_eq!(fib(18)?, fib_sequential(18));
    Ok(())
}

#[test]
#[allow(clippy::panic)]
fn panic_in_scope_task_is_caught_and_others_run() -> TestResult {
    let _serial = serial();
    let ran = AtomicUsize::new(0);
    let result = compute::scope(|s| {
        s.spawn(|| panic!("boom"));
        s.spawn(|| {
            ran.fetch_add(1, Ordering::SeqCst);
        });
    });
    let error = match result {
        Err(error) => error,
        Ok(()) => return Err("the scope should report the panic".into()),
    };
    assert!(
        error.message().contains("boom"),
        "message: {}",
        error.message()
    );
    assert_eq!(ran.load(Ordering::SeqCst), 1, "the other task still ran");
    assert!(no_helpers_left());
    Ok(())
}

#[test]
#[allow(clippy::panic)]
fn panic_in_join_and_par_map_is_caught() -> TestResult {
    let _serial = serial();
    let joined = compute::join(|| 1u32, || -> u32 { panic!("boom") });
    match joined {
        Err(error) => assert!(error.message().contains("boom")),
        Ok(_) => return Err("join should report the panic".into()),
    }

    let values: Vec<u64> = (0..10_000).collect();
    let mapped = compute::par_map(&values, 1, |x| {
        if *x == 5_000 {
            panic!("boom");
        }
        x * 2
    });
    match mapped {
        Err(error) => assert!(error.message().contains("boom")),
        Ok(_) => return Err("par_map should report the panic".into()),
    }
    assert!(no_helpers_left());
    Ok(())
}

#[test]
fn one_thread_runs_everything_without_deadlock() -> TestResult {
    let _serial = serial();
    let _limit = compute::limit_threads(1);
    let values: Vec<u64> = (0..20_000).collect();
    assert_eq!(par_sum(&values, 10)?, values.iter().sum::<u64>());

    let mut rng = Lcg(7);
    let keys: Vec<u32> = (0..20_000).map(|_| rng.next_u32() % 100).collect();
    let mut sorted = keys.clone();
    compute::par_sort_by(&mut sorted, 1, u32::cmp)?;
    let mut want = keys;
    want.sort();
    assert_eq!(sorted, want);
    Ok(())
}

#[test]
fn join_and_sort_inside_compute_job_and_nested_scopes_do_not_deadlock() -> TestResult {
    let _serial = serial();
    let job = move || -> Result<(u64, Vec<u32>), compute::TaskPanicked> {
        let values: Vec<u64> = (0..5_000).collect();
        let total = par_sum(&values, 8)?;
        let mut keys: Vec<u32> = (0..5_000u32).rev().collect();
        compute::par_sort_by(&mut keys, 1, u32::cmp)?;

        // A join inside a task of a scope, inside a compute job.
        let mut nested = 0u64;
        compute::scope(|s| {
            s.spawn(|| {
                nested = par_sum(&values, 4).unwrap_or_default();
            });
        })?;
        Ok((total + nested, keys))
    };
    let reply = spawn_with(Traits::compute(), job, || {})?;
    let (total, keys) = reply.recv_timeout(Duration::from_secs(30))??;
    assert_eq!(total, 2 * (0..5_000u64).sum::<u64>());
    assert_eq!(keys, (0..5_000u32).collect::<Vec<u32>>());
    Ok(())
}

#[test]
fn join_and_sort_inside_compute_job_with_one_thread_do_not_deadlock() -> TestResult {
    let _serial = serial();
    let job = move || -> Result<u64, compute::TaskPanicked> {
        let _limit = compute::limit_threads(1);
        let (a, b) = compute::join(|| fib(12), || fib(13))?;
        let mut keys: Vec<u32> = (0..3_000u32).rev().collect();
        compute::par_sort_by(&mut keys, 1, u32::cmp)?;
        Ok(a? + b? + u64::from(keys.first().copied().unwrap_or(0)))
    };
    let reply = spawn_with(Traits::compute(), job, || {})?;
    let value = reply.recv_timeout(Duration::from_secs(30))??;
    assert_eq!(value, fib_sequential(12) + fib_sequential(13));
    Ok(())
}

#[test]
fn test_runtime_sequential_compute_runs_in_spawn_order_on_caller() -> TestResult {
    let _serial = serial();
    let rt = TestRuntime::new();
    let _seq = rt.sequential_compute();

    let order = Mutex::new(Vec::<usize>::new());
    let same_thread = AtomicUsize::new(0);
    let caller = std::thread::current().id();
    compute::scope(|s| {
        for number in 0..8usize {
            let order = &order;
            let same_thread = &same_thread;
            s.spawn(move || {
                order
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(number);
                if std::thread::current().id() == caller {
                    same_thread.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    })?;
    assert_eq!(take(&order), (0..8).collect::<Vec<usize>>());
    assert_eq!(same_thread.load(Ordering::SeqCst), 8);
    Ok(())
}

#[test]
fn no_helper_threads_remain_after_parallel_work() -> TestResult {
    let _serial = serial();
    let values: Vec<u64> = (0..50_000).collect();
    let _ = compute::par_map(&values, 1, |x| x + 1)?;
    let _ = par_sum(&values, 6)?;
    assert!(
        no_helpers_left(),
        "live helpers: {}",
        compute::live_helpers()
    );
    Ok(())
}

#[test]
fn task_group_join_all_answers_in_spawn_order() -> TestResult {
    let _serial = serial();
    let mut group = TaskGroup::new(Traits::compute());
    for i in 0..8u64 {
        group.spawn(move |_token| i * i)?;
    }
    let results = block_on(group.join_all());
    let want: Vec<Result<u64, GroupError>> = (0..8u64).map(|i| Ok(i * i)).collect();
    assert_eq!(results, Ok(want));
    Ok(())
}

#[test]
fn task_group_join_next_returns_every_job_then_none() -> TestResult {
    let _serial = serial();
    let mut group = TaskGroup::new(Traits::compute());
    for i in 0..8u64 {
        group.spawn(move |_token| i * i)?;
    }
    let seen = block_on(async {
        let mut seen = Vec::new();
        while let Some(next) = group.join_next().await {
            seen.push(next);
        }
        seen
    });
    let mut by_index: Vec<(usize, Result<u64, GroupError>)> = seen;
    by_index.sort_by_key(|(index, _)| *index);
    let want: Vec<(usize, Result<u64, GroupError>)> =
        (0..8u64).map(|i| (i as usize, Ok(i * i))).collect();
    assert_eq!(by_index, want);
    assert_eq!(block_on(group.join_next()), None);
    Ok(())
}

#[test]
#[allow(clippy::panic)]
fn task_group_panicking_job_yields_panicked_for_its_index() -> TestResult {
    let _serial = serial();
    let mut group = TaskGroup::new(Traits::compute());
    group.spawn(|_token| 0u64)?;
    group.spawn(|_token| 1u64)?;
    group.spawn(|_token| -> u64 { panic!("boom") })?;
    group.spawn(|_token| 3u64)?;
    let results = block_on(group.join_all());
    assert_eq!(
        results,
        Ok(vec![Ok(0), Ok(1), Err(GroupError::Panicked), Ok(3)])
    );
    Ok(())
}

#[test]
#[allow(clippy::panic)]
fn task_group_first_ok_returns_a_success_and_all_errors_on_failure() -> TestResult {
    let _serial = serial();
    let mut group = TaskGroup::new(Traits::compute());
    group.spawn(|_token| -> u64 { panic!("boom") })?;
    group.spawn(|_token| 5u64)?;
    assert_eq!(block_on(group.first_ok()), Ok(Ok(5)));

    let mut failing = TaskGroup::new(Traits::compute());
    for _ in 0..3 {
        failing.spawn(|_token| -> u64 { panic!("boom") })?;
    }
    assert_eq!(
        block_on(failing.first_ok()),
        Ok(Err(vec![GroupError::Panicked; 3]))
    );
    Ok(())
}

#[test]
fn task_group_cancel_skips_jobs_waiting_behind_a_gate() -> TestResult {
    let _serial = serial();
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let mut group = TaskGroup::new(Traits::io().serial("group-cancel-test"));
    group.spawn(move |_token| {
        let _ = started_tx.send(());
        let _ = gate_rx.recv_timeout(Duration::from_secs(30));
        0u64
    })?;
    group.spawn(|_token| 1u64)?;
    group.spawn(|_token| 2u64)?;

    started_rx.recv_timeout(Duration::from_secs(30))?;
    group.cancel();
    gate_tx.send(())?;

    let results = block_on(group.join_all());
    assert_eq!(
        results,
        Ok(vec![
            Ok(0),
            Err(GroupError::Cancelled),
            Err(GroupError::Cancelled)
        ])
    );
    Ok(())
}

#[test]
fn dropping_a_group_cancels_its_token() -> TestResult {
    let _serial = serial();
    let group: TaskGroup<u64> = TaskGroup::new(Traits::compute());
    let token = group.token().clone();
    assert!(!token.is_cancelled());
    drop(group);
    assert!(token.is_cancelled());
    Ok(())
}

#[test]
fn group_with_parent_is_cancelled_with_the_parent() -> TestResult {
    let _serial = serial();
    let parent = CancellationToken::new();
    let group: TaskGroup<u64> = TaskGroup::with_parent(Traits::compute(), &parent);
    assert!(!group.token().is_cancelled());
    parent.cancel();
    assert!(group.token().is_cancelled());
    Ok(())
}

#[test]
fn join_all_on_main_posts_results_to_the_main_conductor() -> TestResult {
    let _serial = serial();
    let main = MainConductor::<Vec<u64>>::new(16);
    let mut group = TaskGroup::new(Traits::compute());
    for i in 0..4u64 {
        group.spawn(move |_token| i + 10)?;
    }
    let posted = group.join_all_on_main(&main.handle(), |log: &mut Vec<u64>, results| {
        for result in results.into_iter().flatten() {
            log.push(result);
        }
    });
    assert_eq!(posted.recv_timeout(Duration::from_secs(30))?, Ok(()));

    let mut log = Vec::new();
    let report = main.drain(&mut log, DrainBudget::default());
    assert_eq!(report.remaining, 0);
    assert_eq!(log, vec![10, 11, 12, 13]);
    Ok(())
}

#[test]
fn jobs_submitted_from_a_compute_job_are_stolen_and_all_run() -> TestResult {
    let _serial = serial();
    let before_pushes = work_stealing_stats().1.local_pushes;
    let before = executor_stats().compute;
    let counter = Arc::new(AtomicUsize::new(0));
    let outer_counter = Arc::clone(&counter);

    let outer = spawn_with(
        Traits::compute(),
        move || {
            for _ in 0..2_000 {
                loop {
                    let counter = Arc::clone(&outer_counter);
                    let accepted = spawn_with(
                        Traits::compute(),
                        move || {
                            counter.fetch_add(1, Ordering::SeqCst);
                        },
                        || {},
                    )
                    .is_ok();
                    if accepted {
                        break;
                    }
                    std::thread::yield_now();
                }
            }
        },
        || {},
    )?;
    outer.recv_timeout(Duration::from_secs(30))?;

    assert!(
        eventually_for(Duration::from_secs(30), || counter.load(Ordering::SeqCst)
            == 2_000),
        "counter reached {}",
        counter.load(Ordering::SeqCst)
    );

    let stats = executor_stats().compute;
    assert!(work_stealing_stats().1.local_pushes > before_pushes);
    assert!(
        eventually_for(Duration::from_secs(30), || executor_stats().compute.queued
            == 0),
        "queued: {}",
        executor_stats().compute.queued
    );
    assert!(stats.submitted >= before.submitted + 2_001);
    assert!(
        eventually_for(Duration::from_secs(30), || {
            executor_stats().compute.completed >= before.completed + 2_001
        }),
        "completed: {}",
        executor_stats().compute.completed
    );
    Ok(())
}

/// Polls `cond` every 10 ms for up to `timeout`.
fn eventually_for(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let polls = timeout.as_millis() / 10;
    for _ in 0..polls {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    cond()
}

/// Cancelling is not stopping: the join answers only when the work is over,
/// and until then it names the job that has not noticed the token.
#[test]
fn cancel_and_join_waits_for_the_real_stop_and_names_the_stragglers() -> TestResult {
    let _serial = serial();
    let mut group = TaskGroup::new(Traits::io());
    // Job 0 obeys the token.
    group.spawn(|token| {
        while !token.is_cancelled() {
            std::thread::yield_now();
        }
        0_u32
    })?;
    // Job 1 is stuck in a blocking call that ignores it.
    let (release, gate) = mpsc::channel::<()>();
    let (started_tx, started) = mpsc::channel::<()>();
    group.spawn(move |_| {
        let _ = started_tx.send(());
        let _ = gate.recv_timeout(Duration::from_secs(20));
        1
    })?;
    started.recv_timeout(Duration::from_secs(10))?;
    assert_eq!(group.running(), [0, 1]);

    let join = group.cancel_and_join();
    let late = match join.wait(Duration::from_millis(50)) {
        Ok(results) => return Err(format!("ended with a job blocked: {results:?}").into()),
        Err(late) => late,
    };
    assert!(eventually(|| late.join.running() == [1]));
    assert_eq!(late.join.try_take(), None);
    assert!(late.to_string().contains("still running"));

    release.send(())?;
    let results = late
        .join
        .wait(Duration::from_secs(10))
        .map_err(|late| late.to_string())?;
    assert_eq!(results, [Ok(0), Ok(1)]);
    Ok(())
}

/// The join with a time limit leaves the jobs running; it is also a future.
#[test]
fn join_with_deadline_reports_who_is_late_and_can_be_awaited() -> TestResult {
    let _serial = serial();
    let mut group = TaskGroup::new(Traits::io());
    group.spawn(|_| 10_u32)?;
    let (release, gate) = mpsc::channel::<()>();
    group.spawn(move |token| {
        let _ = gate.recv_timeout(Duration::from_secs(20));
        if token.is_cancelled() {
            0
        } else {
            20
        }
    })?;
    let late = match group.join_with_deadline(Duration::from_millis(30)) {
        Ok(results) => return Err(format!("ended with a job blocked: {results:?}").into()),
        Err(late) => late,
    };
    assert!(eventually(|| late.join.running() == [1]));
    release.send(())?;
    assert_eq!(
        block_on(late.join),
        [Ok(10), Ok(20)],
        "nothing was cancelled"
    );

    let mut quick = TaskGroup::new(Traits::io());
    quick.spawn(|_| 1_u32)?;
    quick.spawn(|_| 2)?;
    let results = quick
        .join_with_deadline(Duration::from_secs(10))
        .map_err(|late| late.to_string())?;
    assert_eq!(results, [Ok(1), Ok(2)]);
    Ok(())
}
