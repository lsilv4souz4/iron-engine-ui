//! The default banner of the page and the app's own handler.
//! No app runs here: the notice is shown by the library on its own.
//! Run with `sh tools/test-wasm.sh --browser iron-host-web`.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use iron_host_web::{set_notice_handler, show_notice, NoticeKind};
use iron_wasm_test::dom_test;
use std::cell::RefCell;
use std::rc::Rc;

fn banner() -> Option<web_sys::Element> {
    web_sys::window()?
        .document()?
        .query_selector("#iron-notice")
        .ok()?
}

/// A panic notice puts the default banner on the page with a "Reload"
/// button; a later notice rewrites the same banner; once the app sets its
/// handler, the notice goes there and the banner stays as it was.
#[dom_test]
async fn the_default_banner_has_a_reload_button_and_the_app_can_replace_it() {
    assert!(banner().is_none(), "nothing at rest");
    show_notice(NoticeKind::Panic, "test panic");
    let bar = banner().expect("the default banner");
    assert_eq!(bar.get_attribute("role").as_deref(), Some("alert"));
    let first = bar.text_content().unwrap_or_default();
    assert!(!first.is_empty());
    let button = bar
        .query_selector("button")
        .unwrap()
        .expect("reload button");
    assert!(!button.text_content().unwrap_or_default().is_empty());

    // The same kind is not shown twice; another kind rewrites the sentence.
    show_notice(NoticeKind::Panic, "again");
    let count = web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .query_selector_all("#iron-notice")
        .unwrap()
        .length();
    assert_eq!(count, 1);
    show_notice(NoticeKind::GpuFailed, "gpu");
    let second = banner().expect("banner").text_content().unwrap_or_default();
    assert_ne!(first, second, "the sentence follows the kind");

    let seen: Rc<RefCell<Vec<(NoticeKind, String)>>> = Rc::default();
    let sink = seen.clone();
    set_notice_handler(move |notice| {
        sink.borrow_mut()
            .push((notice.kind, notice.reload_label.clone()));
    });
    show_notice(NoticeKind::NoWebGpu, "custom");
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1);
    let (kind, label) = seen.first().expect("one notice");
    assert_eq!(*kind, NoticeKind::NoWebGpu);
    assert!(!label.is_empty(), "the handler gets the localized label");
    assert_eq!(
        banner().expect("banner").text_content().unwrap_or_default(),
        second,
        "the default banner is left alone"
    );
}
