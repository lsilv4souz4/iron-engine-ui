use super::*;
use std::sync::atomic::AtomicUsize;

#[derive(Default)]
struct Host {
    log: Vec<u32>,
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn jobs_run_in_order_on_drain_and_wakes_coalesce() {
    let main = MainConductor::<Host>::new(16);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let handle = main.handle();
    let worker = std::thread::spawn(move || {
        for i in 0..5 {
            let _ = handle.post(move |host: &mut Host| host.log.push(i));
        }
    });
    let _ = worker.join();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "five posts, one wake");
    let mut host = Host::default();
    let report = main.drain(
        &mut host,
        DrainBudget {
            max_jobs: 64,
            // Generous time: this test counts jobs, not the 2 ms frame budget,
            // which a loaded machine can exhaust after one job.
            max_time: Duration::from_secs(5),
        },
    );
    assert_eq!((report.ran, report.remaining), (5, 0));
    assert_eq!(host.log, vec![0, 1, 2, 3, 4]);
}

#[test]
fn job_posting_a_job_runs_on_the_next_drain() {
    let main = MainConductor::<Host>::new(16);
    let handle = main.handle();
    let again = handle.clone();
    let _ = handle.post(move |host: &mut Host| {
        host.log.push(1);
        let _ = again.post(|host: &mut Host| host.log.push(2));
    });
    let mut host = Host::default();
    assert_eq!(main.drain(&mut host, DrainBudget::default()).ran, 1);
    assert_eq!(host.log, vec![1]);
    assert_eq!(main.drain(&mut host, DrainBudget::default()).ran, 1);
    assert_eq!(host.log, vec![1, 2]);
}

#[test]
fn budget_cancellation_capacity_and_ask() {
    let main = MainConductor::<Host>::new(4);
    let handle = main.handle();
    let token = CancellationToken::new();
    let _ = handle.post_scoped(Some(token.clone()), |host: &mut Host| host.log.push(9));
    token.cancel();
    for i in 0..3 {
        let _ = handle.post(move |host: &mut Host| host.log.push(i));
    }
    assert_eq!(
        handle.post(|_: &mut Host| {}),
        Err(MailboxError::Full),
        "commands are refused, never dropped"
    );
    let mut host = Host::default();
    let report = main.drain(
        &mut host,
        DrainBudget {
            max_jobs: 2,
            max_time: Duration::from_secs(1),
        },
    );
    assert_eq!(
        (report.ran, report.skipped_cancelled, report.remaining),
        (2, 1, 1)
    );
    let _report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(host.log, vec![0, 1, 2]);

    let reply = handle.ask(|host: &mut Host| host.log.len());
    let _report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(
        reply.map(|r| r.recv_timeout(Duration::from_secs(1))),
        Ok(Ok(3))
    );
}

trait Context {
    fn push(&mut self, value: u32);
}
impl Context for Host {
    fn push(&mut self, value: u32) {
        self.log.push(value);
    }
}

#[test]
fn drain_until_idle_runs_follow_ups_but_respects_the_budget() {
    let main = MainConductor::<Host>::new(16);
    let handle = main.handle();
    let again = handle.clone();
    let _ = handle.post(move |host: &mut Host| {
        host.log.push(1);
        let _ = again.post(|host: &mut Host| host.log.push(2));
    });
    let mut host = Host::default();
    let report = main.drain_until_idle(
        &mut host,
        DrainBudget {
            max_jobs: 64,
            // Generous time: this test counts jobs, not the 2 ms frame budget,
            // which a loaded machine can exhaust after one job.
            max_time: Duration::from_secs(5),
        },
    );
    assert_eq!((report.ran, report.remaining), (2, 0));
    assert_eq!(host.log, vec![1, 2]);

    fn forever(handle: MainHandle<Host>) {
        let next = handle.clone();
        let _ = handle.post(move |host: &mut Host| {
            host.log.push(0);
            forever(next);
        });
    }
    forever(handle);
    let budget = DrainBudget {
        max_jobs: 5,
        max_time: Duration::from_secs(5),
    };
    let report = main.drain_until_idle(&mut host, budget);
    assert_eq!((report.ran, report.remaining), (5, 1));
}

#[test]
fn dropping_the_conductor_closes_the_mailbox_and_resolves_pending_asks() {
    let main = MainConductor::<Host>::new(8);
    let handle = main.handle();
    let pending = handle.ask(|host: &mut Host| host.log.len());
    assert!(pending.is_ok());
    drop(main);
    assert_eq!(handle.post(|_: &mut Host| {}), Err(MailboxError::Closed));
    let reply = pending.ok();
    assert_eq!(
        reply.map(|r| r.recv_timeout(Duration::from_secs(1))),
        Some(Err(crate::conductor::ReplyError::Dropped))
    );
    assert_eq!(handle.pending(), 0);
}

#[test]
fn wake_before_the_notifier_does_not_leave_wake_pending_stuck() {
    let main = MainConductor::<Host>::new(8);
    let handle = main.handle();
    handle.wake(); // nobody listens yet
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "mailbox is empty");
    let _ = handle.post(|_: &mut Host| {});
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the first post must wake");
}

#[test]
fn zero_budget_still_makes_progress() {
    let main = MainConductor::<Host>::new(8);
    let handle = main.handle();
    for i in 0..3 {
        let _ = handle.post(move |host: &mut Host| host.log.push(i));
    }
    let mut host = Host::default();
    for budget in [
        DrainBudget {
            max_jobs: 8,
            max_time: Duration::ZERO,
        },
        DrainBudget {
            max_jobs: 0,
            max_time: Duration::from_secs(1),
        },
    ] {
        let report = main.drain(&mut host, budget);
        assert_eq!(report.ran, 1, "exactly one job per drain");
    }
    assert_eq!(host.log, vec![0, 1]);
    assert_eq!(main.drain(&mut host, DrainBudget::default()).ran, 1);
}

// -- Priority lanes ----------------------------------

/// Posts `n` normal no-op jobs that log `0`.
fn flood(handle: &MainHandle<Host>, n: usize) {
    for _ in 0..n {
        let _ = handle.post(|host: &mut Host| host.log.push(0));
    }
}

#[test]
fn an_urgent_job_posted_after_normal_ones_runs_first_in_the_next_drain() {
    let main = MainConductor::<Host>::new(16);
    let handle = main.handle();
    let _ = handle.post(|host: &mut Host| host.log.push(1));
    let _ = handle.post(|host: &mut Host| host.log.push(2));
    let _ = handle.post_with(Priority::Urgent, |host: &mut Host| host.log.push(10));
    let _ = handle.post_with(Priority::Urgent, |host: &mut Host| host.log.push(11));
    assert_eq!(handle.pending(), 4);
    assert_eq!(handle.pending_with(Priority::Urgent), 2);
    assert_eq!(handle.pending_with(Priority::Normal), 2);
    let mut host = Host::default();
    let report = main.drain(
        &mut host,
        DrainBudget {
            max_jobs: 64,
            max_time: Duration::from_secs(5),
        },
    );
    assert_eq!((report.ran, report.remaining), (4, 0));
    assert_eq!(
        host.log,
        vec![10, 11, 1, 2],
        "urgent first, FIFO in each lane"
    );
}

#[test]
fn urgent_jobs_are_not_starved_by_a_flood_of_normal_jobs_with_a_small_budget() {
    let main = MainConductor::<Host>::new(1024);
    let handle = main.handle();
    flood(&handle, 500);
    for i in 1..=3 {
        let _ = handle.post_with(Priority::Urgent, move |host: &mut Host| host.log.push(i));
    }
    let mut host = Host::default();
    let small = DrainBudget {
        max_jobs: 4,
        max_time: Duration::from_secs(5),
    };
    let report = main.drain_until_idle(&mut host, small);
    assert_eq!(report.ran, 4);
    assert_eq!(host.log, vec![1, 2, 3, 0], "three urgent, then one normal");
    assert_eq!(report.remaining, 499);
    // An urgent job posted while normal jobs are still queued runs at the
    // start of the next drain, ahead of every queued normal job.
    let _ = handle.post_with(Priority::Urgent, |host: &mut Host| host.log.push(4));
    let _report = main.drain(&mut host, small);
    assert_eq!(host.log, vec![1, 2, 3, 0, 4, 0, 0, 0]);
}

#[test]
fn urgent_jobs_run_before_due_timers_and_jobs_posted_during_the_round_wait(
) -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let handle = main.handle();
    let _timer = handle.run_after(Duration::ZERO, |host: &mut Host| host.log.push(5))?;
    rt.advance(Duration::from_millis(1));
    let again = handle.clone();
    let _ = handle.post_with(Priority::Urgent, move |host: &mut Host| {
        host.log.push(1);
        // Posted during the round: both wait for the next round.
        let _ = again.post(|host: &mut Host| host.log.push(3));
        let _ = again.post_with(Priority::Urgent, |host: &mut Host| host.log.push(2));
    });
    let _ = handle.post(|host: &mut Host| host.log.push(6));
    let mut host = Host::default();
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(host.log, vec![1, 5, 6], "urgent, due timer, normal");
    assert_eq!(report.remaining, 2);
    let _report = main.drain_until_idle(&mut host, DrainBudget::default());
    assert_eq!(
        host.log,
        vec![1, 5, 6, 2, 3],
        "next round: urgent first again"
    );
    Ok(())
}

#[test]
fn each_lane_has_its_own_capacity_and_full_is_reported_on_the_right_lane() {
    let main = MainConductor::<Host>::new(2);
    let handle = main.handle();
    flood(&handle, 2);
    assert_eq!(handle.post(|_: &mut Host| {}), Err(MailboxError::Full));
    assert_eq!(
        handle.post_with(Priority::Urgent, |_: &mut Host| {}),
        Ok(()),
        "a full normal lane never refuses input"
    );
    assert_eq!(
        handle.post_with(Priority::Urgent, |_: &mut Host| {}),
        Ok(())
    );
    assert_eq!(
        handle.post_with(Priority::Urgent, |_: &mut Host| {}),
        Err(MailboxError::Full)
    );
    assert_eq!(handle.pending(), 4);
    let scoped = handle.post_scoped_with(Priority::Urgent, None, |_: &mut Host| {});
    assert_eq!(scoped, Err(MailboxError::Full));
    let asked = handle.ask_with(Priority::Urgent, |host: &mut Host| host.log.len());
    assert!(matches!(asked, Err(MailboxError::Full)));
    let mut host = Host::default();
    let _report = main.drain_until_idle(&mut host, DrainBudget::default());
    let asked = handle.ask_with(Priority::Urgent, |host: &mut Host| host.log.len());
    let _report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(
        asked.map(|r| r.recv_timeout(Duration::from_secs(1))),
        Ok(Ok(2))
    );
}

#[test]
fn cancelled_urgent_jobs_are_skipped_and_dropping_the_conductor_drops_both_lanes() {
    let main = MainConductor::<Host>::new(8);
    let handle = main.handle();
    let token = CancellationToken::new();
    let _ = handle.post_scoped_with(Priority::Urgent, Some(token.clone()), |host: &mut Host| {
        host.log.push(1)
    });
    token.cancel();
    let mut host = Host::default();
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!((report.ran, report.skipped_cancelled), (0, 1));
    let pending = handle.ask_with(Priority::Urgent, |host: &mut Host| host.log.len());
    drop(main);
    assert_eq!(
        pending.map(|r| r.recv_timeout(Duration::from_secs(1))),
        Ok(Err(crate::conductor::ReplyError::Dropped))
    );
    assert_eq!(
        handle.post_with(Priority::Urgent, |_: &mut Host| {}),
        Err(MailboxError::Closed)
    );
}

#[test]
fn the_time_budget_is_checked_after_the_first_job_and_then_every_eight() {
    // Every job costs 1 ms of virtual time; the budget is 3 ms. The
    // clock is checked after the first job and then every
    // CLOCK_CHECK_INTERVAL jobs, so the drain stops after job 8.
    let virtual_clock = crate::conductor::VirtualClock::new();
    let main = MainConductor::<Host>::with_clock(64, Clock::Virtual(virtual_clock.clone()));
    let handle = main.handle();
    for i in 0..40 {
        let tick = virtual_clock.clone();
        let _ = handle.post(move |host: &mut Host| {
            host.log.push(i);
            tick.advance(ms(1));
        });
    }
    let mut host = Host::default();
    let report = main.drain(
        &mut host,
        DrainBudget {
            max_jobs: 64,
            max_time: ms(3),
        },
    );
    assert_eq!(report.ran, CLOCK_CHECK_INTERVAL, "checked at jobs 1 and 8");
    assert_eq!(report.remaining, 32);
    // A zero time budget still runs exactly one job (checked after it).
    let report = main.drain(
        &mut host,
        DrainBudget {
            max_jobs: 64,
            max_time: Duration::ZERO,
        },
    );
    assert_eq!(report.ran, 1);
    // The job budget is exact at any count.
    let report = main.drain(
        &mut host,
        DrainBudget {
            max_jobs: 5,
            max_time: Duration::from_secs(5),
        },
    );
    assert_eq!(report.ran, 5);
    assert_eq!(host.log.len(), 14);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn wakes_from_many_threads_share_the_notifier_and_replacing_it_resets_coalescing() {
    let main = MainConductor::<Host>::new(64);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let handle = main.handle();
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let handle = handle.clone();
            std::thread::spawn(move || {
                for _ in 0..100 {
                    handle.wake();
                }
            })
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "800 wakes, one call");
    // A new notifier resets `wake_pending`: the next wake reaches it.
    let second = Arc::new(AtomicUsize::new(0));
    let counter = second.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(second.load(Ordering::SeqCst), 0, "nothing queued: no wake");
    handle.wake();
    assert_eq!(second.load(Ordering::SeqCst), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the old one is gone");
}

#[test]
fn context_may_be_a_trait_object() {
    let main = MainConductor::<dyn Context>::new(8);
    let _ = main.handle().post(|ctx| ctx.push(7));
    let mut host = Host::default();
    assert_eq!(main.drain(&mut host, DrainBudget::default()).ran, 1);
    assert_eq!(host.log, vec![7]);
}

#[test]
fn nested_drain_is_a_no_op_and_keeps_fifo() {
    struct Nesting {
        main: Rc<MainConductor<Nesting>>,
        log: Vec<u32>,
        nested: Option<DrainReport>,
    }
    let main = Rc::new(MainConductor::<Nesting>::new(8));
    let handle = main.handle();
    let _ = handle.post(|host: &mut Nesting| {
        host.log.push(1);
        let main = host.main.clone();
        host.nested = Some(main.drain(host, DrainBudget::default()));
    });
    let _ = handle.post(|host: &mut Nesting| host.log.push(2));
    let mut host = Nesting {
        main: main.clone(),
        log: Vec::new(),
        nested: None,
    };
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(report.ran, 2);
    assert_eq!(host.log, vec![1, 2], "the nested call ran nothing");
    assert!(host.nested.is_some_and(|r| r.nested && r.ran == 0));
}

// -- Timers (virtual clock) ------------------------------------------

use crate::conductor::sync::{PubSub, SignalCell, Watch};
use crate::conductor::timer::Deadline;
use crate::conductor::TestRuntime;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn timer_fires_report_lateness_coalesced_ticks_and_the_current_fire() -> Result<(), MailboxError> {
    use crate::conductor::timer::{current_fire, TimerFire, TimerStats};
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let fires: Arc<Mutex<Vec<TimerFire>>> = Arc::default();
    let sink = fires.clone();
    main.set_timer_observer(Some(Arc::new(move |fire: &TimerFire| {
        lock(&sink).push(*fire);
    })));
    assert!(main.has_timer_observer());
    let seen: Arc<Mutex<Vec<Option<TimerFire>>>> = Arc::default();
    let inside = seen.clone();
    let _ticker = main.handle().interval(ms(100), move |_: &mut Host| {
        lock(&inside).push(current_fire());
    })?;
    let _once = main.handle().run_after(ms(50), |_: &mut Host| {})?;
    let mut host = Host::default();
    let _report = rt.advance_and_drain(&main, &mut host, ms(60)); // once: 10 ms late
    let _report = rt.advance_and_drain(&main, &mut host, ms(70)); // tick of 100 at 130
    let _report = rt.advance_and_drain(&main, &mut host, ms(350)); // tick of 200 at 480
    let got = lock(&fires).clone();
    assert_eq!(got.len(), 3);
    assert_eq!(
        (got[0].kind, got[0].period, got[0].lateness()),
        (TimerKind::Once, ms(50), ms(10))
    );
    assert_eq!(
        (got[1].kind, got[1].period, got[1].lateness()),
        (TimerKind::Interval, ms(100), ms(30))
    );
    assert_eq!(got[1].coalesced, 0);
    // 300 and 400 were skipped; the next tick keeps the phase (500).
    assert_eq!(
        (got[2].scheduled, got[2].fired, got[2].coalesced),
        (ms(200), ms(480), 2)
    );
    assert_eq!(main.next_deadline(), Some(ms(500)));
    assert!(got.iter().all(|fire| !fire.is_early()));
    let seen = lock(&seen).clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        seen[1].map(|f| (f.scheduled, f.coalesced)),
        Some((ms(200), 2))
    );
    assert_eq!(current_fire(), None, "only inside a timer job");
    let mut stats = TimerStats::new();
    for fire in &got {
        stats.record(fire);
    }
    let interval = stats.slot(TimerKind::Interval, ms(100)).copied();
    assert_eq!(
        interval.map(|s| (s.fires, s.coalesced, s.early)),
        Some((2, 2, 0))
    );
    assert_eq!(interval.and_then(|s| s.lateness.max()), Some(ms(280)));

    // A sleep on the UI thread is a `Sleep` fire; removing the observer
    // stops the calls.
    main.set_timer_observer(None);
    assert!(!main.has_timer_observer());
    let _report = rt.advance_and_drain(&main, &mut host, ms(20));
    assert_eq!(lock(&fires).len(), 3);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 cannot block and has no std clock"
)]
fn a_sleep_driven_by_the_ui_queue_is_reported_as_a_sleep_fire() {
    use crate::conductor::timer::{sleep, TimerFire};
    use std::future::Future;
    // Real clock: a virtual one would register the sleep itself.
    let main = MainConductor::<Host>::new(16);
    let fires: Arc<Mutex<Vec<TimerFire>>> = Arc::default();
    let sink = fires.clone();
    main.set_timer_observer(Some(Arc::new(move |fire: &TimerFire| {
        lock(&sink).push(*fire);
    })));
    // Polled outside block_on: the main driver schedules a Sleep timer.
    let mut future = Box::pin(sleep(ms(5)));
    let mut cx = std::task::Context::from_waker(Waker::noop());
    let pending = future.as_mut().poll(&mut cx).is_pending();
    assert!(pending, "a sleep with a UI conductor waits for its queue");
    let start = main.now();
    while main.now() < start + ms(6) {
        std::thread::yield_now();
    }
    let _report = main.drain(&mut Host::default(), DrainBudget::default());
    let fires = lock(&fires).clone();
    assert_eq!(fires.len(), 1);
    assert_eq!(fires[0].kind, TimerKind::Sleep);
    assert!(fires[0].period <= ms(5) && fires[0].period >= ms(4));
    assert!(!fires[0].is_early());
    assert!(future.as_mut().poll(&mut cx).is_ready());
}

#[test]
fn run_after_fires_once_at_the_deadline_and_not_before() -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    assert_eq!(
        main.next_deadline(),
        None,
        "no timer: the host stays in Wait"
    );
    let timer = main
        .handle()
        .run_after(ms(500), |host: &mut Host| host.log.push(1))?;
    assert_eq!(main.next_deadline(), Some(ms(500)));
    assert_eq!(main.time_until_next_timer(), Some(ms(500)));
    let mut host = Host::default();
    assert_eq!(rt.advance_and_drain(&main, &mut host, ms(499)).ran, 0);
    assert_eq!(main.time_until_next_timer(), Some(ms(1)));
    assert!(host.log.is_empty(), "not before the deadline");
    let report = rt.advance_and_drain(&main, &mut host, ms(1));
    assert_eq!((report.ran, report.remaining), (1, 0));
    assert_eq!(host.log, vec![1]);
    assert_eq!(rt.advance_and_drain(&main, &mut host, ms(10_000)).ran, 0);
    assert_eq!(host.log, vec![1], "exactly once");
    assert_eq!(main.next_deadline(), None, "idle again: no deadline");
    assert!(!timer.is_cancelled());
    Ok(())
}

#[test]
fn interval_ticks_each_period_coalesces_missed_ticks_and_stops_on_drop() -> Result<(), MailboxError>
{
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let mut n = 0;
    let ticker = main.handle().interval(ms(100), move |host: &mut Host| {
        n += 1;
        host.log.push(n);
    })?;
    let mut host = Host::default();
    for _ in 0..3 {
        let _report = rt.advance_and_drain(&main, &mut host, ms(100));
    }
    assert_eq!(host.log, vec![1, 2, 3], "one tick per period");
    // The host stalls for 3.5 periods: one tick, no burst, same phase.
    let report = rt.advance_and_drain(&main, &mut host, ms(350));
    assert_eq!(report.ran, 1);
    assert_eq!(host.log, vec![1, 2, 3, 4]);
    assert_eq!(main.next_deadline(), Some(ms(700)), "phase kept: 700");
    let _report = rt.advance_and_drain(&main, &mut host, ms(50));
    assert_eq!(host.log.len(), 5);
    drop(ticker);
    assert_eq!(main.next_deadline(), None, "dropping the handle removes it");
    let _report = rt.advance_and_drain(&main, &mut host, ms(1_000));
    assert_eq!(host.log.len(), 5);

    // Cancelled through a parent token: skipped and never waking the host.
    let scope = crate::conductor::TaskScope::new();
    let _scoped = main
        .handle()
        .interval_scoped(&scope.token(), ms(10), |host: &mut Host| host.log.push(0))?;
    assert!(main.next_deadline().is_some());
    drop(scope);
    assert_eq!(main.next_deadline(), None);
    let _report = rt.advance_and_drain(&main, &mut host, ms(100));
    assert_eq!(host.log.len(), 5);
    Ok(())
}

#[test]
fn an_interval_can_cancel_itself_from_its_own_tick() -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let slot: Arc<Mutex<Option<crate::conductor::TaskHandle>>> = Arc::default();
    let inner = slot.clone();
    let handle = main.handle().interval(ms(10), move |host: &mut Host| {
        host.log.push(1);
        if host.log.len() == 2 {
            drop(lock(&inner).take());
        }
    })?;
    *lock(&slot) = Some(handle);
    let mut host = Host::default();
    for _ in 0..5 {
        let _report = rt.advance_and_drain(&main, &mut host, ms(10));
    }
    assert_eq!(host.log, vec![1, 1]);
    assert_eq!(main.timers(), 0);
    Ok(())
}

#[test]
fn a_timer_can_schedule_another_timer() -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let handle = main.handle();
    let again = handle.clone();
    handle
        .run_after(ms(100), move |host: &mut Host| {
            host.log.push(1);
            if let Ok(next) = again.run_after(ms(50), |host: &mut Host| host.log.push(2)) {
                next.detach();
            }
            // Zero delay: due now, but it waits for the next round.
            if let Ok(now) = again.run_after(Duration::ZERO, |host: &mut Host| host.log.push(3)) {
                now.detach();
            }
        })?
        .detach();
    let mut host = Host::default();
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(report.ran, 0);
    rt.advance(ms(100));
    assert_eq!(main.drain(&mut host, DrainBudget::default()).remaining, 1);
    assert_eq!(host.log, vec![1], "the follow-up waits for the next drain");
    assert_eq!(main.time_until_next_timer(), Some(Duration::ZERO));
    let _report = rt.advance_and_drain(&main, &mut host, Duration::ZERO);
    assert_eq!(host.log, vec![1, 3]);
    assert_eq!(main.next_deadline(), Some(ms(150)));
    let _report = rt.advance_and_drain(&main, &mut host, ms(50));
    assert_eq!(host.log, vec![1, 3, 2]);
    assert_eq!(main.next_deadline(), None);
    Ok(())
}

#[test]
fn a_new_earliest_timer_wakes_the_host_once_and_a_due_timer_respects_the_budget(
) -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let handle = main.handle();
    let _late = handle.run_after(ms(500), |_: &mut Host| {})?;
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "earliest: recompute the sleep"
    );
    let mut host = Host::default();
    let _report = main.drain(&mut host, DrainBudget::default());
    let _later = handle.run_after(ms(900), |_: &mut Host| {})?;
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "not earliest: no wake");
    let mut timers = Vec::new();
    for i in 0..3 {
        timers.push(handle.run_after(ms(100), move |host: &mut Host| host.log.push(i))?);
    }
    let _report = main.drain(&mut host, DrainBudget::default());
    rt.advance(ms(100));
    let one = DrainBudget {
        max_jobs: 2,
        max_time: Duration::from_secs(5),
    };
    let report = main.drain_until_idle(&mut host, one);
    assert_eq!((report.ran, report.remaining), (2, 1));
    assert_eq!(main.drain(&mut host, one).ran, 1);
    assert_eq!(host.log, vec![0, 1, 2]);
    Ok(())
}

#[test]
fn post_before_skips_late_work() -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let handle = main.handle();
    handle.post_before(Deadline::after(ms(10)), |host: &mut Host| host.log.push(1))?;
    handle.post_before(Deadline::after(ms(100)), |host: &mut Host| host.log.push(2))?;
    rt.advance(ms(50));
    let mut host = Host::default();
    let _report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(host.log, vec![2]);
    Ok(())
}

#[test]
fn dropping_the_conductor_drops_its_timers() -> Result<(), MailboxError> {
    let _rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let handle = main.handle();
    let (tx, rx) = Reply::<u8>::channel();
    let timer = handle.run_after(ms(10), move |_: &mut Host| tx.send(1))?;
    drop(main);
    assert_eq!(
        rx.try_take(),
        Some(Err(crate::conductor::ReplyError::Dropped))
    );
    assert_eq!(
        handle.run_after(ms(1), |_: &mut Host| {}).err(),
        Some(MailboxError::Closed)
    );
    drop(timer);
    Ok(())
}

// -- Drain contract -----------------------------------------------------

#[test]
fn a_timer_scheduled_during_a_drain_does_not_wake_the_host_and_is_in_the_report(
) -> Result<(), MailboxError> {
    let rt = TestRuntime::new();
    let main = MainConductor::<Host>::new(16);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let handle = main.handle();
    let _ = handle.post(|_: &mut Host| {});
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the post wakes");
    let mut host = Host::default();
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(report.next_deadline, None, "no timer yet");
    let again = handle.clone();
    let _ = handle.post(move |_: &mut Host| {
        // Scheduled inside the drain: the host recomputes its sleep from
        // the report, so no wake-up is sent.
        let _ = again
            .run_after(ms(40), |host: &mut Host| host.log.push(1))
            .map(TaskHandle::detach);
    });
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "no wake for the timer");
    assert_eq!(report.next_deadline, Some(ms(40)));
    assert_eq!(report.next_deadline, main.next_deadline());
    assert_eq!(main.time_until_next_timer(), Some(ms(40)));
    assert!(!main.timers_changed_since_drain(), "the report is exact");
    // Outside a drain the earliest timer does wake, as before.
    let _early = handle.run_after(ms(10), |_: &mut Host| {})?;
    assert_eq!(wakes.load(Ordering::SeqCst), 3);
    assert!(
        main.timers_changed_since_drain(),
        "scheduled after the drain"
    );
    let report = rt.advance_and_drain(&main, &mut host, ms(10));
    assert_eq!((report.ran, report.next_deadline), (1, Some(ms(40))));
    let report = rt.advance_and_drain(&main, &mut host, ms(30));
    assert_eq!((report.ran, report.next_deadline), (1, None));
    assert_eq!(host.log, vec![1]);
    // A cancelled timer is discarded by the report, never waking anyone.
    let gone = handle.run_after(ms(5), |_: &mut Host| {})?;
    drop(gone);
    assert!(main.timers_changed_since_drain(), "dropped after the drain");
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(report.next_deadline, None);
    assert!(!report.nested);
    Ok(())
}

// -- Listeners ---------------------------------------------------------

#[test]
fn one_listener_run_delivers_at_most_the_documented_number_of_items() {
    let main = MainConductor::<Host>::new(16);
    let bus = PubSub::new(256);
    let _sub = main
        .handle()
        .listen(bus.subscribe(), |host: &mut Host, m: Result<u32, _>| {
            host.log.push(m.unwrap_or(0));
        });
    let mut host = Host::default();
    let _report = main.drain(&mut host, DrainBudget::default());
    for i in 0..150 {
        bus.publish(i);
    }
    let one = DrainBudget {
        max_jobs: 1,
        max_time: Duration::from_secs(5),
    };
    let report = main.drain(&mut host, one);
    assert_eq!(report.ran, 1, "a listener run is one job");
    assert_eq!(host.log.len(), crate::conductor::MAX_ITEMS_PER_LISTENER_RUN);
    assert_eq!(report.remaining, 1, "re-queued for the next drain");
    let _report = main.drain_until_idle(&mut host, DrainBudget::default());
    assert_eq!(host.log.len(), 150);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_worker_publishes_to_a_watch_and_the_ui_reads_the_latest_on_drain() {
    let main = MainConductor::<Host>::new(16);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let progress = Watch::new();
    let listener = main
        .handle()
        .listen(progress.subscribe(), |host: &mut Host, p: u32| {
            host.log.push(p)
        });
    let mut host = Host::default();
    let _report = main.drain(&mut host, DrainBudget::default());
    assert!(host.log.is_empty(), "registered, nothing published yet");
    let before = wakes.load(Ordering::SeqCst);
    let worker = std::thread::spawn(move || {
        for p in 1..=100 {
            progress.send(p);
        }
    });
    let _ = worker.join();
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        before + 1,
        "a hundred sends, one wake"
    );
    let report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(report.ran, 1);
    assert_eq!(host.log, vec![100], "only the latest value");
    drop(listener);
    let _report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(host.log, vec![100]);
}

#[test]
fn listeners_deliver_pubsub_lag_and_signals_and_stop_when_dropped() {
    #[derive(Default)]
    struct Events {
        got: Vec<Result<u32, crate::conductor::sync::Lagged>>,
        signals: Vec<&'static str>,
    }
    let main = MainConductor::<Events>::new(16);
    let bus = PubSub::new(2);
    let handle = main.handle();
    let sub = handle.listen(bus.subscribe(), |e: &mut Events, m| e.got.push(m));
    let cell = SignalCell::new();
    let _sig = handle.listen(cell.clone(), |e: &mut Events, s| e.signals.push(s));
    let mut events = Events::default();
    let _report = main.drain(&mut events, DrainBudget::default());
    for i in 1..=5 {
        bus.publish(i);
    }
    cell.signal("old");
    cell.signal("new");
    let _report = main.drain(&mut events, DrainBudget::default());
    assert_eq!(
        events.got,
        vec![Err(crate::conductor::sync::Lagged(3)), Ok(4), Ok(5)],
        "the slow UI is told it lagged; the publisher never blocked"
    );
    assert_eq!(events.signals, vec!["new"]);
    drop(sub);
    assert_eq!(
        bus.subscribers(),
        0,
        "dropping the handle drops the subscriber"
    );
    bus.publish(6);
    let _report = main.drain(&mut events, DrainBudget::default());
    assert_eq!(events.got.len(), 3);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 cannot block and has no std clock"
)]
fn sleep_on_the_ui_thread_is_driven_by_the_conductor_timer() {
    use std::future::Future;
    struct Count(AtomicUsize);
    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let main = MainConductor::<Host>::new(16);
    let count = Arc::new(Count(AtomicUsize::new(0)));
    let waker = Waker::from(count.clone());
    let mut cx = std::task::Context::from_waker(&waker);
    let mut nap = crate::conductor::timer::sleep(ms(5));
    assert!(std::pin::Pin::new(&mut nap).poll(&mut cx).is_pending());
    assert!(
        main.time_until_next_timer().is_some(),
        "the host would WaitUntil"
    );
    std::thread::sleep(ms(6));
    let mut host = Host::default();
    let _report = main.drain(&mut host, DrainBudget::default());
    assert_eq!(count.0.load(Ordering::SeqCst), 1);
    assert!(std::pin::Pin::new(&mut nap).poll(&mut cx).is_ready());
    assert_eq!(main.next_deadline(), None);
}

/// A round takes its jobs from the lane under one lock. Seen from
/// inside a job, the lane still counts the jobs of the round that did not
/// run yet, and still refuses a post past its capacity.
#[test]
fn jobs_of_a_round_still_count_in_pending_and_against_the_capacity() {
    let main = MainConductor::<Host>::new(3);
    let handle = main.handle();
    let seen = Arc::new(Mutex::new(Vec::new()));
    for _ in 0..3 {
        let (inner, seen) = (handle.clone(), seen.clone());
        let posted = handle.post(move |_: &mut Host| {
            // This job left the queue; the ones behind it did not.
            let pending = inner.pending();
            let room = inner.post(|host: &mut Host| host.log.push(9)).is_ok();
            lock(&seen).push((pending, room));
        });
        assert!(posted.is_ok());
    }
    assert_eq!(handle.post(|_: &mut Host| {}), Err(MailboxError::Full));
    let mut host = Host::default();
    let budget = DrainBudget {
        max_jobs: 64,
        max_time: Duration::from_secs(5),
    };
    let report = main.drain(&mut host, budget);
    assert_eq!(report.ran, 3);
    // Each job frees one place and fills it again: 2 pending, then 2 (one
    // old, one new) and 2 again; every post found room for exactly one.
    assert_eq!(*lock(&seen), vec![(2, true), (2, true), (2, true)]);
    assert_eq!(report.remaining, 3, "the three follow-ups wait");
    let report = main.drain(&mut host, budget);
    assert_eq!((report.ran, report.remaining), (3, 0));
    assert_eq!(host.log, vec![9, 9, 9]);
}

/// A job that panics in the middle of a round leaves the jobs behind
/// it in the lane, in order, and the conductor usable.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn a_panicking_job_leaves_the_rest_of_its_round_queued_in_order() {
    let main = MainConductor::<Host>::new(8);
    let handle = main.handle();
    let _ = handle.post(|host: &mut Host| host.log.push(1));
    let _ = handle.post(|_: &mut Host| std::panic::resume_unwind(Box::new("on purpose")));
    let _ = handle.post(|host: &mut Host| host.log.push(3));
    let _ = handle.post(|host: &mut Host| host.log.push(4));
    let mut host = Host::default();
    let budget = DrainBudget {
        max_jobs: 64,
        max_time: Duration::from_secs(5),
    };
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        main.drain(&mut host, budget)
    }));
    assert!(unwound.is_err());
    assert_eq!(host.log, vec![1]);
    assert_eq!(handle.pending(), 2);
    assert!(!main.is_draining());
    let report = main.drain(&mut host, budget);
    assert_eq!((report.ran, report.remaining), (2, 0));
    assert_eq!(host.log, vec![1, 3, 4]);
}

/// A round cut by the budget returns the jobs it did not run to the
/// front of the lane, ahead of the ones posted meanwhile.
#[test]
fn a_round_cut_by_the_budget_keeps_fifo_with_jobs_posted_meanwhile() {
    let main = MainConductor::<Host>::new(8);
    let handle = main.handle();
    let inner = handle.clone();
    let _ = handle.post(move |host: &mut Host| {
        host.log.push(1);
        let _ = inner.post(|host: &mut Host| host.log.push(4));
    });
    let _ = handle.post(|host: &mut Host| host.log.push(2));
    let _ = handle.post(|host: &mut Host| host.log.push(3));
    let mut host = Host::default();
    let one = DrainBudget {
        max_jobs: 1,
        max_time: Duration::from_secs(5),
    };
    let report = main.drain(&mut host, one);
    assert_eq!((report.ran, report.remaining), (1, 3));
    let all = DrainBudget {
        max_jobs: 64,
        max_time: Duration::from_secs(5),
    };
    let _ = main.drain(&mut host, all);
    assert_eq!(host.log, vec![1, 2, 3, 4]);
}

/// A posted job carries where it was posted while origins are
/// tracked, so telemetry can name the job that woke a frame at rest.
#[test]
fn a_posted_job_reports_its_origin_while_tracked() {
    let conductor = MainConductor::<u32>::new(16);
    let handle = conductor.handle();
    super::set_job_origin_tracking(true);
    let line = line!() + 1;
    let posted = handle.post(|n| *n += 1);
    super::set_job_origin_tracking(false);
    assert!(posted.is_ok());
    let untracked = handle.post(|n| *n += 1);
    assert!(untracked.is_ok());
    let mut n = 0;
    let _ = conductor.drain(&mut n, DrainBudget::default());
    assert_eq!(n, 2);
    let origins = conductor.take_job_origins();
    assert_eq!(origins.len(), 1, "only the tracked post has an origin");
    assert!(
        origins
            .first()
            .is_some_and(|o| o.file() == file!() && o.line() == line),
        "{origins:?} is not {}:{line}",
        file!()
    );
    assert!(conductor.take_job_origins().is_empty(), "taken once");
}

fn counting_notifier(main: &MainConductor<Host>) -> Arc<AtomicUsize> {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    main.set_wake_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    wakes
}

const ROOMY: DrainBudget = DrainBudget {
    max_jobs: 64,
    max_time: Duration::from_secs(5),
};

#[test]
fn a_job_posting_a_job_costs_no_wake_when_the_same_drain_runs_it() {
    let main = MainConductor::<Host>::new(16);
    let wakes = counting_notifier(&main);
    let inner = main.handle();
    let _ = main.handle().post(move |host: &mut Host| {
        host.log.push(1);
        let _ = inner.post(|host: &mut Host| host.log.push(2));
    });
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the outside post wakes");
    let mut host = Host::default();
    let report = main.drain_until_idle(&mut host, ROOMY);
    assert_eq!((report.ran, report.remaining), (2, 0));
    assert_eq!(host.log, vec![1, 2]);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "the job posted inside the drain ran in it: no second wake"
    );
}

#[test]
fn a_job_left_for_the_next_drain_wakes_once_at_the_end() {
    let main = MainConductor::<Host>::new(16);
    let wakes = counting_notifier(&main);
    let inner = main.handle();
    let _ = main.handle().post(move |host: &mut Host| {
        host.log.push(1);
        let _ = inner.post(|host: &mut Host| host.log.push(2));
        let _ = inner.post(|host: &mut Host| host.log.push(3));
    });
    let mut host = Host::default();
    let report = main.drain(&mut host, ROOMY);
    assert_eq!((report.ran, report.remaining), (1, 2));
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "one wake for the leftover");
    let report = main.drain(&mut host, ROOMY);
    assert_eq!((report.ran, report.remaining), (2, 0));
    assert_eq!(host.log, vec![1, 2, 3]);
}

#[test]
#[allow(clippy::panic)]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
)]
fn a_panicking_drain_still_wakes_for_what_was_posted_during_it() {
    let main = MainConductor::<Host>::new(16);
    let wakes = counting_notifier(&main);
    let inner = main.handle();
    let _ = main.handle().post(move |_: &mut Host| {
        let _ = inner.post(|host: &mut Host| host.log.push(7));
        panic!("job failed");
    });
    let mut host = Host::default();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        main.drain(&mut host, ROOMY)
    }));
    assert!(unwound.is_err());
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        2,
        "the reset wakes the host for the job posted before the panic"
    );
    let report = main.drain(&mut host, ROOMY);
    assert_eq!(report.ran, 1);
    assert_eq!(host.log, vec![7]);
}

/// A sustained flood on the urgent lane must not keep the other work
/// waiting forever: every drain that spends its budget on higher lanes still
/// gives one turn to each lane it did not reach.
#[test]
fn a_flood_of_urgent_work_does_not_starve_the_rest() -> Result<(), MailboxError> {
    let main: MainConductor<Vec<&'static str>> = MainConductor::new(1024);
    let handle = main.handle();
    let budget = DrainBudget {
        max_jobs: 4,
        max_time: Duration::from_secs(60),
    };
    handle.post(|log| log.push("normal"))?;
    let _timer = handle.run_after(Duration::ZERO, |log| log.push("timer"))?;
    let coalesced = handle.coalesced(|log: &mut Vec<&'static str>| log.push("coalesced"));
    assert!(coalesced.request());
    let mut log = Vec::new();
    let mut drains = 0;
    while drains < 200 && log.len() < 3 {
        // More urgent work than one drain's budget, every time.
        for _ in 0..8 {
            handle.post_with(Priority::Urgent, |_| {})?;
        }
        let report = main.drain(&mut log, budget);
        drains += 1;
        assert!(report.ran <= budget.max_jobs + 3, "{report:?}");
    }
    log.sort_unstable();
    assert_eq!(
        log,
        ["coalesced", "normal", "timer"],
        "starved for {drains} drains under an urgent flood"
    );
    assert_eq!(
        drains, 1,
        "each waiting lane got its turn in the first drain"
    );
    Ok(())
}
