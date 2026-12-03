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
use iron_engine_core::core::resource::{AsyncState, Resource};
use iron_engine_core::time::Instant;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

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
    assert!(AsyncState::<u32, String>::default().is_loading());
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn a_load_answers_on_the_ui_thread() {
    let mut host = HeadlessHost::new();
    let resource: Resource<u32, String> = Resource::new(&host.handle());
    assert!(resource.load(Traits::io(), |_| Ok(41 + 1)));
    assert!(resource.is_loading());
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Data(42));
    assert_eq!(resource.latest(), Some(42));

    resource.load(Traits::io(), |_| Err("offline".to_owned()));
    drain_until(&mut host, || !resource.is_loading());
    assert_eq!(resource.state(), AsyncState::Error("offline".to_owned()));
    assert_eq!(resource.latest(), Some(42), "the last data is kept");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_superseded_load_never_arrives() {
    let mut host = HeadlessHost::new();
    let resource: Resource<&'static str, String> = Resource::new(&host.handle());
    let (release_old, old_gate) = mpsc::channel::<()>();
    resource.load(Traits::io(), move |_| {
        let _ = old_gate.recv_timeout(Duration::from_secs(5));
        Ok("old")
    });
    resource.load(Traits::io(), |_| Ok("new"));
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
    resource.load(Traits::io(), move |token| {
        let _ = gate.recv_timeout(Duration::from_secs(5));
        let _ = seen_tx.send(token.is_cancelled());
        Ok(1)
    });
    resource.cancel();
    let _ = go.send(());
    // Either the job ran and saw the cancellation, or it was dropped unrun
    // (cancelled before it started): both stop the work.
    match seen.recv_timeout(Duration::from_secs(5)) {
        Ok(cancelled) => assert!(cancelled),
        Err(error) => assert_eq!(error, mpsc::RecvTimeoutError::Disconnected),
    }
    std::thread::sleep(Duration::from_millis(20));
    let _ = host.drain();
    assert!(resource.is_loading(), "the cancelled answer did not arrive");

    resource.set(9);
    assert_eq!(resource.state(), AsyncState::Data(9));
    drop(resource);
    let _ = host.drain();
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

    store.load.load(Traits::io(), |_| Ok(seed()));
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
    store
        .load
        .load(Traits::io(), |_| Err("no network".to_owned()));
    drain_until(&mut host, || !store.load.is_loading());
    assert_eq!(
        store.load.state().error().map(String::as_str),
        Some("no network")
    );
    assert!(store.todos.get().is_empty());
}
