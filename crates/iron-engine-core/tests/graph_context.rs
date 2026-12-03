//! Typed context on the owner tree.
#![allow(clippy::unwrap_used, clippy::expect_used)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::{
    provide_context, use_context, with_context, Effect, Owner, Signal,
};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
struct Theme(&'static str);

#[test]
fn context_goes_down_the_tree_and_children_shadow_it() {
    let app = Owner::new();
    app.provide(Theme("light"));
    app.provide(42_u32);
    let window = app.child();
    let screen = window.child();
    assert_eq!(screen.run(use_context::<Theme>), Some(Theme("light")));
    window.provide(Theme("dark"));
    assert_eq!(screen.run(use_context::<Theme>), Some(Theme("dark")));
    assert_eq!(app.run(use_context::<Theme>), Some(Theme("light")));
    assert_eq!(screen.run(use_context::<u32>), Some(42));
    // Same type again on one owner: replaced.
    app.provide(7_u32);
    assert_eq!(screen.run(use_context::<u32>), Some(7));
}

#[test]
fn absent_context_is_none() {
    assert_eq!(use_context::<Theme>(), None, "no owner current");
    assert_eq!(Owner::new().run(use_context::<Theme>), None);
    assert!(!provide_context(Theme("x")), "nothing to provide to");
}

#[test]
fn effects_see_the_context_of_the_owner_they_were_created_in() {
    let app = Owner::new();
    app.provide(Theme("light"));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let tick = Signal::new(0);
    let s = seen.clone();
    app.run(|| {
        Effect::new(move || {
            tick.get();
            s.borrow_mut().push(use_context::<Theme>());
        });
    });
    // The effect re-runs outside `app.run`: it still finds the context.
    tick.set(1);
    assert_eq!(*seen.borrow(), [Some(Theme("light")), Some(Theme("light"))]);
}

#[test]
fn a_run_provides_to_what_it_creates() {
    let owner = Owner::new();
    let found = owner.run(|| {
        assert!(provide_context(Theme("run")));
        let inner = Owner::new(); // a root: does not inherit
        let child_effect_saw = Rc::new(RefCell::new(None));
        let saw = child_effect_saw.clone();
        Effect::new(move || *saw.borrow_mut() = use_context::<Theme>());
        let root_saw = inner.run(use_context::<Theme>);
        let effect_saw = child_effect_saw.borrow().clone();
        (effect_saw, root_saw)
    });
    assert_eq!(found, (Some(Theme("run")), None));
}

#[test]
fn with_context_reads_without_cloning_and_values_go_with_the_owner() {
    let shared = Rc::new(String::from("store"));
    let owner = Owner::new();
    owner.provide(shared.clone());
    let len = owner.run(|| with_context::<Rc<String>, _>(|s| s.len()));
    assert_eq!(len, Some(5));
    assert_eq!(Rc::strong_count(&shared), 2);
    drop(owner);
    assert_eq!(Rc::strong_count(&shared), 1, "the owner released its value");
}
