//! What a conductor is doing and how it ended: a message that does not
//! return shows its age, a death by panic is recorded and told, and a stop
//! can drop the queue.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::conductor::{
    conductors, ended_conductors, Conductor, ConductorHandle, EndReason, MailboxError, Overflow,
    ReplyError, TestRuntime,
};
use std::sync::mpsc;
use std::time::Duration;

const REAL: Duration = Duration::from_secs(10);

fn busy(name: &str) -> Option<Duration> {
    let mine = conductors().into_iter().find(|c| c.name == name);
    mine.expect("listed").busy_for
}

/// Holds the conductor inside one message until the sender is used.
fn hold<S: 'static>(handle: &ConductorHandle<S>) -> mpsc::Sender<()> {
    let (open, gate) = mpsc::channel::<()>();
    let (inside, seen) = mpsc::channel();
    handle
        .tell(move |_| {
            let _ = inside.send(());
            let _ = gate.recv_timeout(REAL);
        })
        .unwrap();
    seen.recv_timeout(REAL).unwrap();
    open
}

#[test]
fn a_message_that_does_not_return_shows_its_age() {
    let rt = TestRuntime::new();
    let (handle, _guard) = Conductor::spawn("life-busy", 0u8, 8, Overflow::Fail).unwrap();
    let open = hold(&handle);
    assert_eq!(busy("life-busy"), Some(Duration::ZERO));
    rt.advance(Duration::from_secs(12));
    assert_eq!(busy("life-busy"), Some(Duration::from_secs(12)));
    // The next message counts from its own start.
    let next = handle.ask(|_| busy("life-busy")).unwrap();
    open.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(1));
    let at = std::time::Instant::now();
    let answer = loop {
        if let Some(answer) = next.try_take() {
            break answer;
        }
        assert!(at.elapsed() < REAL);
        std::thread::yield_now();
    };
    assert_eq!(answer, Ok(Some(Duration::ZERO)));
    // And at rest it is idle.
    while busy("life-busy").is_some() {
        assert!(at.elapsed() < REAL);
        std::thread::yield_now();
    }
}

#[test]
fn a_death_by_panic_is_recorded_and_told_with_what_was_lost() {
    let (handle, _guard) = Conductor::spawn("life-panic", 0u8, 8, Overflow::Fail).unwrap();
    let (tx, rx) = mpsc::channel();
    let second = tx.clone();
    handle.on_end(|_| panic!("a callback that panics is contained"));
    handle.on_end(move |end| tx.send(end.clone()).unwrap());
    let open = hold(&handle);
    handle.tell(|_| panic!("on purpose")).unwrap();
    let lost = handle.ask(|n| *n).unwrap();
    handle.tell(|_| {}).unwrap();
    open.send(()).unwrap();
    let end = rx.recv_timeout(REAL).unwrap();
    assert_eq!((end.reason, end.lost), (EndReason::Panicked, 2));
    assert_eq!(lost.recv_timeout(REAL), Err(ReplyError::Dropped));
    assert_eq!(handle.tell(|_| {}), Err(MailboxError::Closed));
    assert!(ended_conductors().contains(&end));
    // Asked after the end, it answers at once.
    handle.on_end(move |end| second.send(end.clone()).unwrap());
    assert_eq!(rx.try_recv(), Ok(end));
}

#[test]
fn stop_now_drops_the_queue_and_the_timers_and_stop_runs_it() {
    for discard in [true, false] {
        let (tx, rx) = mpsc::channel();
        let (handle, guard) = Conductor::spawn("life-stop", tx, 8, Overflow::Fail).unwrap();
        let (ended, end) = mpsc::channel();
        handle.on_end(move |e| ended.send(e.clone()).unwrap());
        // Waits inside a message until the stop was asked.
        let token = handle.token().clone();
        let (inside, seen) = mpsc::channel();
        handle
            .tell(move |tx: &mut mpsc::Sender<u8>| {
                inside.send(()).unwrap();
                let at = std::time::Instant::now();
                while !token.is_cancelled() && at.elapsed() < REAL {
                    std::thread::yield_now();
                }
                tx.send(0).unwrap();
            })
            .unwrap();
        seen.recv_timeout(REAL).unwrap();
        for n in 1..=3 {
            handle.tell(move |tx| tx.send(n).unwrap()).unwrap();
        }
        let _timer = handle
            .run_after(Duration::ZERO, |tx| tx.send(9).unwrap())
            .unwrap();
        if discard {
            guard.stop_now();
        } else {
            guard.stop();
        }
        // The state (the sender) is gone, so this ends.
        let ran: Vec<u8> = rx.iter().filter(|n| *n != 9).collect();
        let end = end.recv_timeout(REAL).unwrap();
        assert_eq!(end.reason, EndReason::Stopped);
        if discard {
            assert_eq!((ran, end.lost), (vec![0], 3));
        } else {
            assert_eq!((ran, end.lost), (vec![0, 1, 2, 3], 0));
        }
    }
}

#[test]
fn detach_now_does_not_wait_for_the_message_in_course() {
    let (handle, guard) = Conductor::spawn("life-detach", 0u8, 8, Overflow::Fail).unwrap();
    let open = hold(&handle);
    let queued = handle.ask(|n| *n).unwrap();
    // Returns with the message still held.
    guard.detach_now();
    assert_eq!(handle.tell(|_| {}), Err(MailboxError::Closed));
    open.send(()).unwrap();
    assert_eq!(queued.recv_timeout(REAL), Err(ReplyError::Dropped));
}

#[test]
fn an_inline_conductor_dropped_closes_its_handles() {
    let (mut conductor, handle) = Conductor::spawn_inline(0u8, 8, Overflow::Fail);
    handle.tell(|_| panic!("on purpose")).unwrap();
    let queued = handle.ask(|n| *n).unwrap();
    let run = std::panic::AssertUnwindSafe(|| conductor.run_until_idle());
    assert!(std::panic::catch_unwind(run).is_err());
    let (tx, rx) = mpsc::channel();
    handle.on_end(move |end| tx.send((end.reason, end.lost)).unwrap());
    drop(conductor);
    assert_eq!(rx.try_recv(), Ok((EndReason::Panicked, 1)));
    assert_eq!(queued.try_take(), Some(Err(ReplyError::Dropped)));
    assert_eq!(handle.tell(|_| {}), Err(MailboxError::Closed));
}

#[test]
fn an_inline_conductor_times_its_messages_in_groups_of_32() {
    struct Inline(Vec<Option<Duration>>);
    let rt = TestRuntime::new();
    let clock = rt.clock().clone();
    let (mut conductor, handle) = Conductor::spawn_inline(Inline(Vec::new()), 64, Overflow::Fail);
    let age = || {
        let mut all = conductors().into_iter();
        all.find(|c| c.state.ends_with("Inline"))
            .expect("listed")
            .busy_for
    };
    for _ in 0..40 {
        let clock = clock.clone();
        handle
            .tell(move |s: &mut Inline| {
                s.0.push(age());
                clock.advance(Duration::from_secs(1));
            })
            .unwrap();
    }
    assert_eq!(conductor.run_until_idle(), 40);
    let seen = &conductor.state().0;
    assert_eq!(seen[0], Some(Duration::ZERO));
    assert_eq!(seen[31], Some(Duration::from_secs(31)));
    assert_eq!(seen[32], Some(Duration::ZERO));
    assert_eq!(age(), None);
}
