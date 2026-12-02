#![cfg_attr(not(feature = "ui"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The UI binding runs queued commands through
//! the navigator's own `run_command`, so a link that does not parse is
//! reported there the same way as in `Navigator::drain`: a `Refused`
//! event, not silence.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::Route;
use iron_router::ui::Router;
use iron_router::{NavEventKind, Navigator};

#[test]
fn a_bad_link_sent_through_the_ui_is_reported_not_silent() {
    let router: Router<Route, ()> = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let kinds = Rc::new(RefCell::new(Vec::new()));
    let seen = kinds.clone();
    let _subscription = router
        .subscribe(move |event| seen.borrow_mut().push(event.kind))
        .unwrap();
    assert!(router.handle().open_url("app://%%%not a route"));
    router.drain();
    assert!(
        kinds.borrow().contains(&NavEventKind::Refused),
        "events: {:?}",
        kinds.borrow()
    );
}
