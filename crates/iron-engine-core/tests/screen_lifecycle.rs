//! Fixed guards of two things that are easy to lose without noticing:
//!
//! * a screen opened and closed a thousand times leaves nothing behind
//!   (graph nodes, queued UI work, memory);
//! * the reactive hot path allocates nothing, with the inspection compiled
//!   out and, when it is compiled in, with the causality recording off.
//!
//! A global allocator that forwards every call to `System` counts what the
//! test thread allocates and how many bytes the whole process holds.

#![allow(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_core::core::conductor::{HeadlessHost, Traits};
use iron_engine_core::core::graph::{self, batch, Computed, Effect, Owner, Signal};
use iron_engine_core::core::resource::Resource;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}
static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);

struct Counting;

fn note_allocation() {
    let _ = COUNTING.try_with(|on| {
        if on.get() {
            let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        }
    });
}

// SAFETY: every call is forwarded unchanged to `System`; the bookkeeping
// uses atomics and `const` thread-local `Cell`s, so it never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        LIVE_BYTES.fetch_add(
            new_size as isize - layout.size() as isize,
            Ordering::Relaxed,
        );
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> u64 {
    ALLOCATIONS.with(|n| n.set(0));
    COUNTING.with(|on| on.set(true));
    f();
    COUNTING.with(|on| on.set(false));
    ALLOCATIONS.with(Cell::get)
}

/// The byte count is process-wide: one test at a time.
static SERIAL: Mutex<()> = Mutex::new(());
fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One visit to a screen: state, derived state, an effect, a timer, a
/// worker writing progress and a load. Half the visits leave before the
/// load answers.
fn visit(host: &mut HeadlessHost, round: u32) {
    let screen = Owner::new();
    let handle = host.handle();
    let (resource, progress, _timer, gate) = screen.run(|| {
        let count = Signal::new(round);
        let double = Computed::new(move || count.get() * 2);
        let seen = Signal::new(0_u32);
        let _effect = Effect::new(move || seen.set(double.get()));
        let progress = Signal::new(0_u32);
        let remote = progress.remote(&handle);
        for step in 0..8 {
            let _ = remote.update(move |p| *p += step);
        }
        let timer = handle.interval(Duration::from_millis(250), |_| {}).ok();
        let resource: Rc<Resource<u32, String>> = Rc::new(Resource::new(&handle));
        let (release, gate) = mpsc::channel::<()>();
        let started =
            resource.load_with_timeout(Traits::io(), Duration::from_secs(30), move |_| {
                let _ = gate.recv_timeout(Duration::from_secs(5));
                Ok(round)
            });
        assert_eq!(started, Ok(()));
        count.set(round + 1);
        (resource, progress, timer, release)
    });
    let _ = host.drain();
    assert_eq!(progress.get(), 28);
    if round.is_multiple_of(2) {
        // Stay until the answer.
        let _ = gate.send(());
        for _ in 0..20_000 {
            let _ = host.drain();
            if !resource.is_loading() {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(resource.latest(), Some(round));
    }
    // Leave: with the load in flight on odd rounds.
    drop(resource);
    drop(screen);
    let _ = gate.send(());
    let _ = host.drain();
}

#[test]
fn a_screen_opened_and_closed_a_thousand_times_leaves_nothing() {
    let _serial = serial();
    let mut host = HeadlessHost::new();
    let nodes = graph::live_node_count();
    let stats = graph::stats();
    // The pools, queues and arenas reach their working size first.
    for round in 0..200 {
        visit(&mut host, round);
    }
    let settle = |host: &mut HeadlessHost| {
        for _ in 0..50 {
            let _ = host.drain();
            std::thread::sleep(Duration::from_millis(1));
        }
        LIVE_BYTES.load(Ordering::Relaxed)
    };
    let warm = settle(&mut host);
    for round in 200..1200 {
        visit(&mut host, round);
    }
    let after = settle(&mut host);

    assert_eq!(graph::live_node_count(), nodes, "graph nodes left behind");
    assert_eq!(host.handle().pending(), 0, "UI work left in the queue");
    let delta = graph::stats().since(stats);
    assert_eq!(
        (
            delta.dispose_failures,
            delta.dead_accesses,
            delta.orphan_cleanups
        ),
        (0, 0, 0)
    );
    let grown = after - warm;
    println!("bytes held after 200 visits: {warm}; after 1200: {after}; growth: {grown}");
    assert!(
        grown < 64 * 1024,
        "{grown} bytes kept by 1000 visits ({} per visit)",
        grown / 1000
    );
}

#[test]
fn the_reactive_hot_path_allocates_nothing() {
    let _serial = serial();
    let owner = Owner::new();
    let (count, total, seen) = owner.run(|| {
        let count = Signal::new(0_u64);
        let other = Signal::new(1_u64);
        let total = Computed::new(move || count.get() + other.get());
        let seen = Signal::new(0_u64);
        let _effect = Effect::new(move || seen.set(total.get()));
        (count, total, seen)
    });
    let write = |rounds: u64| {
        for value in 1..=rounds {
            count.set(value);
            batch(|| {
                count.update(|v| *v += 1);
                count.update(|v| *v -= 1);
            });
            assert_eq!(total.get(), value + 1);
        }
    };
    // First writes size the queues.
    write(64);
    let plain = allocations(|| write(1000));
    assert_eq!(seen.get(), 1001);
    assert_eq!(
        plain, 0,
        "a write that runs a computed and an effect allocated"
    );

    #[cfg(feature = "inspector")]
    {
        // Recording costs memory while it is on; turned off, the path is
        // the same as before.
        graph::set_causality(true);
        write(64);
        graph::set_causality(false);
        write(64);
        let after_recording = allocations(|| write(1000));
        assert_eq!(after_recording, 0, "the recording left a cost behind");
    }
    drop(owner);
}
