//! The code of the reactive state guide (`docs/guia/64-estado-reativo.md`,
//! `64-reactive-state.md`), run with assertions so the guide stays true.
//!
//! `cargo run -p iron-engine-core --example state_guide`
use iron_engine_core::core::conductor::{HeadlessHost, Traits};
use iron_engine_core::core::graph::{
    on_cleanup, use_context, watch, Computed, Effect, Owner, Selector, Signal, SignalError,
};
use iron_engine_core::core::resource::{AsyncState, Resource};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

iron_engine_core::store! {
    /// A user's profile.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Profile => ProfileStore {
        /// Display name.
        pub name: String,
        /// Age in years.
        pub age: u32,
    }
}

/// Owners: a screen owns what it creates; a child goes with its parent.
fn owners() {
    let app = Owner::new();
    let screen = app.child();
    let draft = screen.run(|| Signal::new(String::from("rascunho")));
    drop(app); // the screen goes with the app
    assert!(!draft.is_alive());
}

/// An effect owns what each run creates, and `on_cleanup` undoes it.
fn effects_and_cleanup() {
    let page = Signal::new(1_u32);
    let open = Rc::new(Cell::new(0_i32));
    let counter = open.clone();
    let effect = Effect::new(move || {
        let _page = page.get();
        counter.set(counter.get() + 1); // "open a subscription"
        let counter = counter.clone();
        on_cleanup(move || counter.set(counter.get() - 1)); // "close it"
    });
    page.set(2);
    page.set(3);
    assert_eq!(open.get(), 1, "only the last run's subscription is open");
    effect.dispose();
    assert_eq!(open.get(), 0);
}

/// Context: give a value to a subtree instead of passing it everywhere.
fn context() {
    #[derive(Clone)]
    struct Api {
        base: &'static str,
    }
    let app = Owner::new();
    app.provide(Api {
        base: "https://exemplo",
    });
    let screen = app.child();
    let base = screen.run(|| use_context::<Api>().map(|api| api.base));
    assert_eq!(base, Some("https://exemplo"));
}

/// A store: one signal per field.
fn store() {
    let profile = ProfileStore::new(Profile {
        name: "Ana".into(),
        age: 30,
    });
    let name_runs = Rc::new(Cell::new(0));
    let runs = name_runs.clone();
    let _e = Effect::new(move || {
        let _ = profile.name.get();
        runs.set(runs.get() + 1);
    });
    profile.age.set(31);
    assert_eq!(
        name_runs.get(),
        1,
        "changing the age does not wake name readers"
    );
}

/// `watch`: react to chosen sources, with the previous value.
fn watching() {
    let query = Signal::new(String::from("a"));
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let _w = watch(
        move || query.get(),
        move |now, before| seen.borrow_mut().push(format!("{before:?} -> {now}")),
    );
    query.set("ab".into());
    assert_eq!(*log.borrow(), [r#"Some("a") -> ab"#]);
}

/// `Selector`: many "is it me?" readers, only two wake per change.
fn selection() {
    let selected = Signal::new(Some(0_usize));
    let selector = Selector::new(move || selected.get());
    let woke = Rc::new(Cell::new(0));
    for row in 0..100 {
        let selector = selector.clone();
        let woke = woke.clone();
        Effect::new(move || {
            let _ = selector.is_selected(&Some(row));
            woke.set(woke.get() + 1);
        });
    }
    woke.set(0);
    selected.set(Some(5));
    assert_eq!(woke.get(), 2, "row 0 and row 5");
}

/// Comparing with your own equality, and checked access.
fn equality_and_checked_access() {
    let level = Signal::new(f32::NAN);
    let by_bits = |a: &f32, b: &f32| a.to_bits() == b.to_bits();
    assert!(!level.set_with(f32::NAN, by_bits));
    let total = Computed::new(move || level.get() * 2.0);
    let _ = total.get();
    let list = Signal::new(vec![1, 2]);
    list.update(|items| {
        // Reading the list inside its own update: no panic, a reason.
        assert_eq!(list.read(Vec::len), Err(SignalError::Busy));
        items.push(3);
    });
}

/// Keyed collections: one item changing wakes only its readers.
fn collections() {
    use iron_engine_core::core::graph::{Changes, ListPatch, ListSignal};
    #[derive(Clone)]
    struct Task {
        id: u64,
        done: bool,
    }
    let tasks = ListSignal::new(
        (0..10_000).map(|id| Task { id, done: false }).collect(),
        |t: &Task| t.id,
    );
    let row_runs = Rc::new(Cell::new(0));
    let runs = row_runs.clone();
    let list = tasks.clone();
    let _row = Effect::new(move || {
        let _ = list.with_key(42, |t| t.done);
        runs.set(runs.get() + 1);
    });
    let start = tasks.revision();
    tasks.update_key(3, |t| t.done = true);
    tasks.insert(
        0,
        Task {
            id: 99_999,
            done: false,
        },
    );
    assert_eq!(row_runs.get(), 1, "row 42 did not run");
    let (_, changes) = tasks.changes_since(start);
    assert_eq!(
        changes,
        Changes::Patches(vec![
            ListPatch::Update { index: 3, key: 3 },
            ListPatch::Insert { index: 0, count: 1 },
        ])
    );
}

/// `Resource`: load on a worker, answer on the UI thread.
fn resource() {
    let mut host = HeadlessHost::new();
    let user: Resource<String, String> = Resource::new(&host.handle());
    let _ = user.load(Traits::io(), |_token| Ok("Ana".to_owned()));
    while user.is_loading() {
        let _ = host.drain();
        std::thread::yield_now();
    }
    assert_eq!(user.state(), AsyncState::Data("Ana".to_owned()));
}

fn main() {
    owners();
    effects_and_cleanup();
    context();
    store();
    watching();
    selection();
    equality_and_checked_access();
    collections();
    resource();
    println!("guia de estado reativo: ok");
}
