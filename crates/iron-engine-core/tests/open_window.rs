//! A job on the UI thread asks the host for a new window with a
//! root widget; a host that cannot open one gives the request back.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::conductor::{HeadlessHost, MainContext, WindowRequest};
use iron_engine_core::core::widget::FlexContainer;
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn the_headless_host_opens_a_window_and_says_which() {
    let mut host = HeadlessHost::new().with_windows(1);
    let opened = Rc::new(Cell::new(None));
    let seen = opened.clone();
    let request = WindowRequest::new("Detalhe", 640, 480, Box::new(FlexContainer::col()))
        .with_on_open(move |id| seen.set(Some(id)));
    assert!(host.open_window(request).is_ok());
    let id = opened.get().flatten().expect("the window was opened");
    assert_eq!(host.window_ids().len(), 2);
    assert!(host.window_ids().contains(&id));
}

/// A host that cannot open windows (the web page, a phone) gives the
/// request back with its root, so the app can show it another way.
#[test]
fn a_host_that_cannot_open_windows_gives_the_request_back() {
    let mut host = HeadlessHost::new().without_new_windows();
    let request = WindowRequest::new("Detalhe", 640, 480, Box::new(FlexContainer::col()));
    let back = host.open_window(request).expect_err("refused");
    assert_eq!(back.title(), "Detalhe");
    let _root = back.into_root();
    assert_eq!(host.window_ids().len(), 1);
}
