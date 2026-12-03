//! Work owned by a scope: dropping or renewing the owner cancels what it
//! started; a group can cancel the rest at its first failure; an answer read
//! twice says so.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_runtime::conductor::{GroupError, ReplyError, TaskGroup, TaskScope, Traits};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const REAL: Duration = Duration::from_secs(10);

/// A serial lane runs one job at a time, so a second job waits in the queue
/// behind a first one that is held until the test lets it go.
fn hold_lane(key: &'static str) -> (mpsc::Sender<()>, iron_engine_runtime::conductor::Reply<()>) {
    let (release, wait) = mpsc::channel::<()>();
    let (started_tx, started) = mpsc::channel::<()>();
    let reply = iron_engine_runtime::conductor::spawn_with(
        Traits::io().serial(key),
        move || {
            let _ = started_tx.send(());
            let _ = wait.recv_timeout(REAL);
        },
        || {},
    )
    .unwrap();
    started.recv_timeout(REAL).unwrap();
    (release, reply)
}

#[test]
fn dropping_a_scope_skips_its_queued_job() {
    let (release, first) = hold_lane("ownership-drop");
    let ran = Arc::new(AtomicBool::new(false));
    let scope = TaskScope::new();
    let flag = ran.clone();
    let queued = scope
        .spawn(
            Traits::io().serial("ownership-drop"),
            move |_token| flag.store(true, Ordering::SeqCst),
            || {},
        )
        .unwrap();
    drop(scope);
    release.send(()).unwrap();
    first.recv_timeout(REAL).unwrap();
    assert_eq!(queued.recv_timeout(REAL), Err(ReplyError::Dropped));
    assert!(!ran.load(Ordering::SeqCst), "the owner left before it ran");
}

#[test]
fn renewing_a_scope_cancels_the_old_work_and_keeps_the_new() {
    let mut scope = TaskScope::new();
    let (seen_tx, seen) = mpsc::channel::<bool>();
    let (go_tx, go) = mpsc::channel::<()>();
    let (started_tx, started) = mpsc::channel::<()>();
    let old = scope
        .spawn(
            Traits::compute(),
            move |token| {
                let _ = started_tx.send(());
                go.recv_timeout(REAL).unwrap();
                let _ = seen_tx.send(token.is_cancelled());
            },
            || {},
        )
        .unwrap();
    // Running, not queued: renewing must reach it through the token.
    started.recv_timeout(REAL).unwrap();
    scope.renew();
    go_tx.send(()).unwrap();
    assert!(
        seen.recv_timeout(REAL).unwrap(),
        "running work sees the token"
    );
    old.recv_timeout(REAL).unwrap();
    let fresh = scope
        .spawn(Traits::compute(), |token| token.is_cancelled(), || {})
        .unwrap();
    assert_eq!(
        fresh.recv_timeout(REAL),
        Ok(false),
        "the renewed scope works"
    );
}

#[test]
fn a_group_cancels_the_rest_at_its_first_error() {
    let mut group =
        TaskGroup::<Result<u32, &'static str>>::new(Traits::io().serial("ownership-group"))
            .cancel_on_error();
    group.spawn(|_| Err("falhou")).unwrap();
    group.spawn(|_| Ok(2)).unwrap();
    let results = group.join_all().recv_timeout(REAL).unwrap();
    assert_eq!(results[0], Ok(Err("falhou")));
    assert_eq!(results[1], Err(GroupError::Cancelled));
}

#[test]
fn a_group_without_the_option_keeps_going() {
    let mut group =
        TaskGroup::<Result<u32, &'static str>>::new(Traits::io().serial("ownership-plain"));
    group.spawn(|_| Err("falhou")).unwrap();
    group.spawn(|_| Ok(2)).unwrap();
    let results = group.join_all().recv_timeout(REAL).unwrap();
    assert_eq!(results[1], Ok(Ok(2)));
}

#[test]
fn an_answer_read_twice_says_it_was_taken() {
    let reply = iron_engine_runtime::conductor::spawn_with(Traits::compute(), || 7, || {}).unwrap();
    let mut first = None;
    for _ in 0..1000 {
        first = reply.try_take();
        if first.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(first, Some(Ok(7)));
    assert_eq!(reply.try_take(), Some(Err(ReplyError::Taken)));
}
