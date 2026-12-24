//! `AsyncState` and `Resource`, plus the `TodoStore` of the
//! `signals_rs` draft ported to the engine's API (owner with context,
//! resource, computeds, watch).
#![allow(clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::conductor::{HeadlessHost, Traits};
use iron_engine_core::core::graph::{live_node_count, use_context, watch, Computed, Owner, Signal};
use iron_engine_core::core::resource::{AsyncState, LoadError, LoadStatus, Resource, Retry};
use iron_engine_core::time::Instant;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

/// Held by the test that records operations and by the one that fills a
/// queue with hundreds of jobs: the record is process-wide and keeps the
/// last 256, so those jobs would push the recorded load out of it.
static RECORD: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn record_lock() -> std::sync::MutexGuard<'static, ()> {
    RECORD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Drains the host until `done` holds (or 5 s pass).
fn drain_until(host: &mut HeadlessHost, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out");
        let _ = host.drain();
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn async_state_helpers() {
    let data: AsyncState<u32, String> = Ok(3).into();
    assert_eq!(data.data(), Some(&3));
    assert_eq!(data.clone().map(|v| v * 2), AsyncState::Data(6));
    let error: AsyncState<u32, String> = Err("x".to_owned()).into();
    assert_eq!(error.error().map(String::as_str), Some("x"));
    assert_eq!(AsyncState::<u32, String>::default(), AsyncState::Idle);
    assert!(AsyncState::<u32, String>::Loading.is_loading());
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_load_answers_on_the_ui_thread() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    assert_eq!(resource.state(), AsyncState::Idle);
    assert_eq!(resource.load(Traits::io(), |_| Ok(41 + 1)), Ok(()));
    assert!(resource.is_loading());
    assert_eq!(resource.status(), LoadStatus::Loading);
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Data(42));
    assert_eq!(resource.latest(), Some(42));
    assert_eq!(resource.status(), LoadStatus::Loaded);

    let _ = resource.load(Traits::io(), |_| Err("offline".to_owned()));
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Error("offline".to_owned()));
    assert_eq!(resource.latest(), Some(42), "the last data is kept");
    assert_eq!(resource.status(), LoadStatus::Failed);
}

/// Short waits, so the tests do not sleep long.
const QUICK: Retry = Retry::new(3).with_waits(Duration::from_millis(2), Duration::from_millis(8));

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_load_tries_again_until_it_gets_data() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    let tries = Arc::new(AtomicU32::new(0));
    let count = tries.clone();
    let started = resource.load_with_retry(
        Traits::io(),
        QUICK,
        |_| true,
        move |_| {
            if count.fetch_add(1, Ordering::SeqCst) < 2 {
                Err("busy".to_owned())
            } else {
                Ok(7)
            }
        },
    );
    assert_eq!(started, Ok(()));
    assert_eq!(resource.attempt(), 1);
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Data(7));
    assert_eq!(resource.status(), LoadStatus::Loaded);
    assert_eq!(tries.load(Ordering::SeqCst), 3);
    assert_eq!(resource.attempt(), 3, "the third try answered");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_load_gives_up_after_its_tries_or_on_an_error_not_worth_one() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    let tries = Arc::new(AtomicU32::new(0));
    let count = tries.clone();
    let _ = resource.load_with_retry(
        Traits::io(),
        QUICK,
        |_| true,
        move |_| {
            let n = count.fetch_add(1, Ordering::SeqCst) + 1;
            Err(format!("busy {n}"))
        },
    );
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(
        resource.state(),
        AsyncState::Error("busy 3".to_owned()),
        "the last error"
    );
    assert_eq!(resource.status(), LoadStatus::Failed);
    assert_eq!(tries.load(Ordering::SeqCst), 3);

    // "Not found" is not worth another try.
    tries.store(0, Ordering::SeqCst);
    let count = tries.clone();
    let _ = resource.load_with_retry(
        Traits::io(),
        QUICK,
        |error: &String| error != "not found",
        move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Err("not found".to_owned())
        },
    );
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Error("not found".to_owned()));
    assert_eq!(tries.load(Ordering::SeqCst), 1);
    assert_eq!(resource.attempt(), 1);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn cancelling_during_the_wait_stops_the_next_try() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    let tries = Arc::new(AtomicU32::new(0));
    let count = tries.clone();
    let slow = Retry::new(5).with_waits(Duration::from_millis(200), Duration::from_secs(1));
    let _ = resource.load_with_retry(
        Traits::io(),
        slow,
        |_| true,
        move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Err("busy".to_owned())
        },
    );
    drain_until(&mut host, || tries.load(Ordering::SeqCst) == 1);
    resource.cancel();
    assert_eq!(resource.status(), LoadStatus::Cancelled);
    let until = Instant::now() + Duration::from_millis(400);
    while Instant::now() < until {
        let _ = host.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(tries.load(Ordering::SeqCst), 1, "no try after the cancel");
    assert_eq!(resource.status(), LoadStatus::Cancelled);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_superseded_load_never_arrives() {
    let mut host = HeadlessHost::new();
    let resource: Resource<&'static str, String> = Resource::new(&host.handle());
    let (release_old, old_gate) = mpsc::channel::<()>();
    let _ = resource.load(Traits::io(), move |_| {
        let _ = old_gate.recv_timeout(Duration::from_secs(5));
        Ok("old")
    });
    let _ = resource.load(Traits::io(), |_| Ok("new"));
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Data("new"));
    // The old job finishes now (if it started at all: a job cancelled before
    // it starts is dropped unrun): its answer never arrives.
    let _ = release_old.send(());
    std::thread::sleep(Duration::from_millis(50));
    let _ = host.drain();
    assert_eq!(resource.state(), AsyncState::Data("new"));
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn cancel_and_drop_stop_the_work() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    let (seen_tx, seen) = mpsc::channel::<bool>();
    let (go, gate) = mpsc::channel::<()>();
    let _ = resource.load(Traits::io(), move |token| {
        let _ = gate.recv_timeout(Duration::from_secs(5));
        let _ = seen_tx.send(token.is_cancelled());
        Ok(1)
    });
    assert!(resource.is_loading());
    resource.cancel();
    assert_eq!(
        (resource.state(), resource.status()),
        (AsyncState::Idle, LoadStatus::Cancelled),
        "a cancelled first load leaves no indicator behind"
    );
    let _ = go.send(());
    // Either the job ran and saw the cancellation, or it was dropped unrun
    // (cancelled before it started): both stop the work.
    match seen.recv_timeout(Duration::from_secs(5)) {
        Ok(cancelled) => assert!(cancelled),
        Err(error) => assert_eq!(error, mpsc::RecvTimeoutError::Disconnected),
    }
    std::thread::sleep(Duration::from_millis(20));
    let _ = host.drain();
    assert_eq!(
        resource.state(),
        AsyncState::Idle,
        "the cancelled answer did not arrive"
    );

    resource.set(9);
    assert_eq!(resource.state(), AsyncState::Data(9));
    drop(resource);
    let _ = host.drain();
}

/// T01: an executor that takes no more work refuses the load, and the screen
/// is told instead of being left with an indicator.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_refused_load_changes_nothing_and_says_so() {
    use iron_engine_core::core::conductor::{spawn_with, SpawnError, TaskKind};
    let _record = record_lock();
    let mut host = HeadlessHost::new();
    let fresh: Resource<u32, String> = Resource::new(&host.handle());
    let kept: Resource<u32, String> = Resource::new(&host.handle());
    kept.set(7);
    // Fill the real-time I/O lane (no other test uses it): its threads and
    // its whole queue hold jobs that wait on a gate.
    let gate = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let mut held = Vec::new();
    let mut refusals = 0;
    loop {
        let gate = gate.clone();
        let job = spawn_with(
            Traits::io().realtime(),
            move || {
                let (open, signal) = &*gate;
                let mut open = open.lock().unwrap();
                while !*open {
                    open = signal.wait(open).unwrap();
                }
            },
            || {},
        );
        match job {
            Ok(reply) => {
                held.push(reply);
                refusals = 0;
            }
            // A worker that is still starting takes a job from the full queue
            // and leaves room for one more: full is refused for a while.
            Err(_) if refusals < 50 => {
                refusals += 1;
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(_) => break,
        }
        assert!(held.len() < 10_000, "the lane never filled");
    }
    let refused = fresh.load(Traits::io().realtime(), |_| Ok(1));
    assert_eq!(
        refused,
        Err(LoadError::Refused(SpawnError::Full(TaskKind::Io)))
    );
    assert_eq!(
        (fresh.state(), fresh.status()),
        (AsyncState::Idle, LoadStatus::Rejected),
        "no indicator for a load that never started"
    );
    assert!(kept.load(Traits::io().realtime(), |_| Ok(8)).is_err());
    assert_eq!(
        kept.state(),
        AsyncState::Data(7),
        "the data stays on screen"
    );
    assert_eq!(kept.status(), LoadStatus::Rejected);
    {
        let (open, signal) = &*gate;
        *open.lock().unwrap() = true;
        signal.notify_all();
    }
    for reply in held {
        let _ = reply.recv_timeout(Duration::from_secs(10));
    }
    // With room again the same call goes through.
    assert_eq!(fresh.load(Traits::io().realtime(), |_| Ok(1)), Ok(()));
    drain_until(&mut host, || !fresh.is_loading());
    assert_eq!(fresh.state(), AsyncState::Data(1));
}

/// T02: the answer reaches the screen with the UI queue full, and the data
/// and the state change together.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn the_answer_arrives_whole_with_the_ui_queue_full() {
    use iron_engine_core::core::graph::Effect;
    let mut host = HeadlessHost::new();
    let handle = host.handle();
    let resource: Rc<Resource<u32, String>> = Rc::new(Resource::new(&handle));
    resource.set(1);
    // Every pair a reader can see.
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _watch = {
        let (resource, seen) = (resource.clone(), seen.clone());
        Effect::new(move || {
            seen.borrow_mut()
                .push((resource.state(), resource.latest()));
        })
    };
    let (done_tx, done) = mpsc::channel::<()>();
    let _ = resource.load(Traits::io(), move |_| {
        let _ = done_tx.send(());
        Ok(2)
    });
    // The normal lane takes nothing more while the worker answers.
    let mut filled = 0_usize;
    while handle.post(|_| {}).is_ok() {
        filled += 1;
    }
    assert!(filled > 0 && handle.post(|_| {}).is_err());
    done.recv_timeout(Duration::from_secs(5)).unwrap();
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Data(2));
    assert_eq!(resource.latest(), Some(2));
    for (state, latest) in seen.borrow().iter() {
        if let AsyncState::Data(value) = state {
            assert_eq!(latest, &Some(*value), "data and state out of step");
        }
    }
    assert_eq!(
        seen.borrow().last(),
        Some(&(AsyncState::Data(2), Some(2))),
        "the reader saw the answer"
    );
}

/// Cancelling a refresh puts back what was on screen.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn cancelling_a_refresh_goes_back_to_the_data() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    resource.set(5);
    let (go, gate) = mpsc::channel::<()>();
    let _ = resource.load(Traits::io(), move |_| {
        let _ = gate.recv_timeout(Duration::from_secs(5));
        Ok(6)
    });
    assert!(resource.is_loading());
    resource.cancel();
    assert_eq!(resource.state(), AsyncState::Data(5));
    assert_eq!(resource.status(), LoadStatus::Cancelled);
    resource.cancel();
    assert_eq!(
        resource.status(),
        LoadStatus::Cancelled,
        "nothing to cancel"
    );
    let _ = go.send(());
    std::thread::sleep(Duration::from_millis(30));
    let _ = host.drain();
    assert_eq!(
        resource.state(),
        AsyncState::Data(5),
        "the answer was dropped"
    );
}

/// A load with a time limit leaves `Loading` by itself, and the late answer
/// of the stuck job is not shown.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_load_past_its_time_limit_ends_and_its_answer_is_dropped() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    resource.set(1);
    let (go, gate) = mpsc::channel::<()>();
    let (saw_tx, saw) = mpsc::channel::<bool>();
    let started =
        resource.load_with_timeout(Traits::io(), Duration::from_millis(20), move |token| {
            // A blocking call that does not look at the token.
            let _ = gate.recv_timeout(Duration::from_secs(5));
            let _ = saw_tx.send(token.is_cancelled());
            Ok(2)
        });
    assert_eq!(started, Ok(()));
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(
        (resource.state(), resource.status()),
        (AsyncState::Data(1), LoadStatus::TimedOut)
    );
    let _ = go.send(());
    assert_eq!(
        saw.recv_timeout(Duration::from_secs(5)),
        Ok(true),
        "the job was told to stop"
    );
    std::thread::sleep(Duration::from_millis(30));
    let _ = host.drain();
    assert_eq!(resource.state(), AsyncState::Data(1));
    assert_eq!(resource.status(), LoadStatus::TimedOut);

    // An answer within the limit disarms it.
    let _ = resource.load_with_timeout(Traits::io(), Duration::from_secs(30), |_| Ok(3));
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(
        (resource.state(), resource.status()),
        (AsyncState::Data(3), LoadStatus::Loaded)
    );
}

// --- The TodoStore of the draft, on the engine's API ------------------------

#[derive(Clone, Debug, PartialEq)]
struct Todo {
    id: u64,
    title: String,
    done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Filter {
    #[default]
    All,
    Active,
    Done,
}

/// Saves the list; a real one would hand the work to a worker.
trait TodoRepo {
    fn save(&self, todos: Vec<Todo>);
}

#[derive(Default)]
struct FakeRepo(RefCell<Vec<Vec<Todo>>>);

impl TodoRepo for FakeRepo {
    fn save(&self, todos: Vec<Todo>) {
        self.0.borrow_mut().push(todos);
    }
}

struct TodoStore {
    load: Resource<Vec<Todo>, String>,
    todos: Signal<Vec<Todo>>,
    filter: Signal<Filter>,
    visible: Computed<Vec<Todo>>,
    pending: Computed<usize>,
    next_id: Signal<u64>,
}

impl TodoStore {
    /// Built inside the screen's owner; the repository comes by context.
    fn new(host: &HeadlessHost) -> Self {
        let repo = use_context::<Rc<dyn TodoRepo>>().expect("repo provided");
        let load: Resource<Vec<Todo>, String> = Resource::new(&host.handle());
        let todos = Signal::new(Vec::<Todo>::new());
        let filter = Signal::new(Filter::All);
        let visible = Computed::new(move || {
            let filter = filter.get();
            todos.with(|list| {
                list.iter()
                    .filter(|t| match filter {
                        Filter::All => true,
                        Filter::Active => !t.done,
                        Filter::Done => t.done,
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
        });
        let pending = Computed::new(move || todos.with(|l| l.iter().filter(|t| !t.done).count()));
        // The loaded list becomes the editable one.
        let loaded = load.signal();
        watch(
            move || loaded.get(),
            move |state, _| {
                if let AsyncState::Data(list) = state {
                    todos.set(list.clone());
                }
            },
        );
        // Saves every change after the first load.
        watch(
            move || todos.get(),
            move |list, previous| {
                if previous.is_some() {
                    repo.save(list.clone());
                }
            },
        );
        Self {
            load,
            todos,
            filter,
            visible,
            pending,
            next_id: Signal::new(1),
        }
    }

    fn add(&self, title: &str) {
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        self.todos.update(|list| {
            list.push(Todo {
                id,
                title: title.into(),
                done: false,
            })
        });
    }

    fn toggle(&self, id: u64) {
        self.todos.update(|list| {
            if let Some(todo) = list.iter_mut().find(|t| t.id == id) {
                todo.done = !todo.done;
            }
        });
    }
}

fn seed() -> Vec<Todo> {
    vec![
        Todo {
            id: 1,
            title: "buy bread".into(),
            done: false,
        },
        Todo {
            id: 2,
            title: "train model".into(),
            done: true,
        },
    ]
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn todo_store_full_flow_and_leaving_the_screen_frees_it() {
    let before = live_node_count();
    let mut host = HeadlessHost::new();
    let repo = Rc::new(FakeRepo::default());
    let screen = Owner::new();
    screen.provide::<Rc<dyn TodoRepo>>(repo.clone());
    let store = screen.run(|| TodoStore::new(&host));

    let _ = store.load.load(Traits::io(), |_| Ok(seed()));
    drain_until(&mut host, || !store.load.is_loading());
    assert_eq!(store.pending.get(), 1);
    store.next_id.set(3);

    store.add("write tests");
    assert_eq!(store.pending.get(), 2);
    store.toggle(1);
    assert_eq!(store.pending.get(), 1);
    store.filter.set(Filter::Done);
    let titles: Vec<String> = store.visible.get().into_iter().map(|t| t.title).collect();
    assert_eq!(titles, ["buy bread", "train model"]);
    store.filter.set(Filter::Active);
    assert_eq!(store.visible.get().len(), 1);
    assert_eq!(repo.0.borrow().len(), 3, "load + add + toggle saved");

    drop(store);
    drop(screen);
    assert_eq!(live_node_count(), before, "leaving the screen frees it all");
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn todo_store_load_error_keeps_an_empty_list() {
    let mut host = HeadlessHost::new();
    let screen = Owner::new();
    screen.provide::<Rc<dyn TodoRepo>>(Rc::new(FakeRepo::default()));
    let store = screen.run(|| TodoStore::new(&host));
    let _ = store
        .load
        .load(Traits::io(), |_| Err("no network".to_owned()));
    drain_until(&mut host, || !store.load.is_loading());
    assert_eq!(
        store.load.state().error().map(String::as_str),
        Some("no network")
    );
    assert!(store.todos.get().is_empty());
}

/// With the inspection compiled in, a recording follows a load from the call
/// to the writes it made and the frame that showed them.
#[cfg(feature = "inspector")]
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
#[allow(clippy::panic, clippy::expect_used)]
fn a_recording_follows_a_load_to_its_writes_and_frame() {
    use iron_engine_core::core::graph::{self, CausalEvent, Effect};
    use iron_engine_core::core::operation::operations;
    let _record = record_lock();
    let mut host = HeadlessHost::new();
    let resource: Rc<Resource<u32, String>> = Rc::new(Resource::new(&host.handle()));
    let _watch = {
        let resource = resource.clone();
        Effect::new(move || {
            let _ = resource.state();
        })
    };
    graph::set_causality(true);
    let line = line!() + 1;
    let _ = resource.load(Traits::io(), |_| Ok(7));
    graph::note_frame();
    drain_until(&mut host, || !resource.is_loading());
    graph::note_frame();
    graph::note_frame();

    let report = graph::causality_report(usize::MAX).expect("recording");
    // The record is process-wide (workers write to it): other tests running
    // now may be in it too.
    let ops = operations(report.operations_after);
    let Some(load) = ops
        .iter()
        .find(|op| op.origin.file().ends_with("resource.rs") && op.origin.line() == line)
    else {
        panic!("the load is not in the record: {ops:?}");
    };
    assert_eq!((load.kind, load.outcome), ("load", Some("loaded")));
    let (Some(began), Some(ended), Some(applied)) =
        (load.job_started, load.job_ended, load.applied)
    else {
        panic!("every stage expected: {load:?}");
    };
    assert!(load.started <= began && began <= ended && ended <= applied);
    let frames: Vec<u64> = report
        .events
        .iter()
        .filter_map(|e| match e {
            CausalEvent::Frame { index, .. } => Some(*index),
            _ => None,
        })
        .collect();
    assert_eq!(frames, [1, 2], "the idle third frame leaves no event");
    // Before the first mark: the write of `Loading`, made by the caller.
    // Between the marks: the answer, tagged with the operation.
    let mut frame = 0;
    let mut tagged = Vec::new();
    for event in &report.events {
        match event {
            CausalEvent::Frame { index, .. } => frame = *index,
            CausalEvent::Write { operation, .. } => tagged.push((frame + 1, *operation)),
            CausalEvent::Run { .. } => {}
        }
    }
    assert!(tagged.contains(&(1, None)), "{tagged:?}");
    assert!(tagged.contains(&(2, Some(load.id))), "{tagged:?}");
    assert!(tagged.iter().all(|(frame, op)| *frame == 2 || op.is_none()));
    graph::set_causality(false);
}
