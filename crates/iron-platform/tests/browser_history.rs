#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The browser history contract and its in-memory double, which
//! behaves like the History API: `push` drops the forward entries, `go`
//! moves later (the `popstate` arrives on `deliver`, as the browser fires
//! it after the call returns), a reload starts a new document on the same
//! entry, and `push`/`replace` take only same-document addresses.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::RefCell;
use std::rc::Rc;

use iron_platform::{
    BrowserHistory, HistoryPop, MemoryBrowserHistory, PlatformError, UnsupportedBrowserHistory,
};

fn listen(history: &MemoryBrowserHistory) -> (Rc<RefCell<Vec<HistoryPop>>>, impl Drop) {
    let pops = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&pops);
    let subscription = history
        .subscribe(Box::new(move |pop: &HistoryPop| {
            seen.borrow_mut().push(pop.clone())
        }))
        .unwrap();
    (pops, subscription)
}

#[test]
fn push_replace_and_the_current_entry() {
    let history = MemoryBrowserHistory::new("/start?mcp=1");
    assert!(history.is_supported());
    assert_eq!(history.location(), "/start?mcp=1");
    assert_eq!(history.state(), None);
    history.push("/a", "s-a").unwrap();
    history.push("/b#x", "s-b").unwrap();
    assert_eq!(history.location(), "/b#x");
    assert_eq!(history.state().as_deref(), Some("s-b"));
    history.replace("/c", "s-c").unwrap();
    assert_eq!(history.location(), "/c");
    assert_eq!(history.len(), 3, "replace adds no entry");
    assert_eq!(history.index(), 2);
    // Only addresses of the same document: path-absolute or a fragment.
    for bad in ["https://other.example/x", "//other.example/x", "x", ""] {
        assert!(
            matches!(history.push(bad, ""), Err(PlatformError::InvalidInput(_))),
            "{bad:?}"
        );
    }
    history.set_title("Plates · App");
    assert_eq!(history.title(), "Plates · App");
}

#[test]
fn go_moves_on_deliver_and_push_drops_the_forward_entries() {
    let history = MemoryBrowserHistory::new("/");
    history.replace("/", "s0").unwrap();
    history.push("/a", "s1").unwrap();
    history.push("/b", "s2").unwrap();
    let (pops, _subscription) = listen(&history);
    history.go(-2).unwrap();
    assert_eq!(
        history.location(),
        "/b",
        "the move waits for the event loop"
    );
    assert!(pops.borrow().is_empty());
    assert_eq!(history.deliver(), 1);
    assert_eq!(history.location(), "/");
    assert_eq!(
        pops.borrow().as_slice(),
        &[HistoryPop {
            location: "/".into(),
            state: Some("s0".into())
        }]
    );
    // The browser's own buttons.
    history.forward();
    assert_eq!(history.location(), "/a");
    assert_eq!(pops.borrow().len(), 2);
    // Out of range: no move and no event.
    history.go(5).unwrap();
    assert_eq!(history.deliver(), 0);
    assert_eq!(history.location(), "/a");
    history.push("/c", "s3").unwrap();
    assert_eq!(history.len(), 3, "the forward entry /b is gone");
    history.forward();
    assert_eq!(history.location(), "/c");
    assert_eq!(pops.borrow().len(), 2);
}

#[test]
fn reload_starts_a_new_document_on_the_same_entry() {
    let history = MemoryBrowserHistory::new("/");
    history.push("/a", "s1").unwrap();
    let first = history.document_id();
    let (pops, subscription) = listen(&history);
    history.reload();
    assert_ne!(history.document_id(), first);
    assert_eq!(history.location(), "/a");
    assert_eq!(history.state().as_deref(), Some("s1"));
    history.back();
    assert!(pops.borrow().is_empty(), "the old document hears nothing");
    drop(subscription);
    // A dropped subscription stops listening.
    let history = MemoryBrowserHistory::new("/");
    history.push("/a", "").unwrap();
    let (pops, subscription) = listen(&history);
    drop(subscription);
    history.back();
    assert!(pops.borrow().is_empty());
}

#[test]
fn new_tabs_are_recorded_and_the_unsupported_history_says_so() {
    let history = MemoryBrowserHistory::new("/");
    history.open_in_new_tab("/plates?page=2").unwrap();
    assert_eq!(history.opened_tabs(), vec!["/plates?page=2".to_owned()]);
    assert_eq!(history.len(), 1, "the tab is not this history");

    let none = UnsupportedBrowserHistory::new("windows");
    assert!(!none.is_supported());
    assert_eq!(none.location(), "");
    assert!(none.push("/a", "").unwrap_err().is_unsupported());
    assert!(none.replace("/a", "").unwrap_err().is_unsupported());
    assert!(none.go(-1).unwrap_err().is_unsupported());
    assert!(none.open_in_new_tab("/a").unwrap_err().is_unsupported());
    assert!(none
        .subscribe(Box::new(|_| {}))
        .unwrap_err()
        .is_unsupported());
}

/// The page leaves for another address (`location.assign`): a
/// page of the app's own site or an http(s) URL; the app's document ends,
/// so its listeners hear nothing more. A new tab also takes an http(s) URL.
#[test]
fn assign_leaves_the_document_and_new_tabs_take_web_urls() {
    let history = MemoryBrowserHistory::new("/app");
    history.replace("/app", "mark").unwrap();
    let (pops, _subscription) = listen(&history);
    let document = history.document_id();
    history.assign("https://docs.example.com/help").unwrap();
    assert_eq!(history.assigned(), ["https://docs.example.com/help"]);
    assert_eq!(history.location(), "https://docs.example.com/help");
    assert_ne!(history.document_id(), document, "another document");
    history.back();
    assert_eq!(history.location(), "/app");
    assert_eq!(history.state().as_deref(), Some("mark"));
    assert!(pops.borrow().is_empty(), "the old document is gone");
    history.assign("/help/intro").unwrap();
    for bad in [
        "javascript:alert(1)",
        "file:///c:/x",
        "//evil.example/x",
        "",
        "ftp://x/y",
    ] {
        assert!(
            matches!(history.assign(bad), Err(PlatformError::InvalidInput(_))),
            "{bad}"
        );
    }
    history
        .open_in_new_tab("https://docs.example.com/x")
        .unwrap();
    assert!(history.open_in_new_tab("javascript:x").is_err());
    assert_eq!(history.opened_tabs(), ["https://docs.example.com/x"]);
    let unsupported = UnsupportedBrowserHistory::new("windows");
    assert!(matches!(unsupported.assign("/x"), Err(e) if e.is_unsupported()));
}
