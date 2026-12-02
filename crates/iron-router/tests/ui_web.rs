#![cfg_attr(not(feature = "ui"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The UI router in the browser history. `popstate` reaches the
//! router on the UI thread, the view gets the change like any other, the
//! browser follows the app's own back, and links get their address.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use std::rc::Rc;

use common::Route;
use iron_engine_ui::core::accessibility::take_announcements;
use iron_engine_ui::core::interaction::take_deferred_focus_request;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::locale::Locale;
use iron_engine_ui::prelude::Md3Text;
use iron_platform::{BrowserHistory, MemoryBrowserHistory};
use iron_router::ui::{Router, RouterView};
use iron_router::web::{BrowserRouting, WebUrls};
use iron_router::Navigator;

fn router() -> Router<Route> {
    Router::new(Navigator::builder(Route::Cameras, ()).build())
}

fn routing() -> BrowserRouting<Route> {
    BrowserRouting::new(WebUrls::path().with_base("/app")).with_title(|r: &Route| format!("{r:?}"))
}

#[test]
fn the_router_writes_the_history_and_follows_the_browser_buttons() {
    let history = MemoryBrowserHistory::new("/app/cameras/4?debug=1");
    let router = router();
    let mut view = RouterView::new(router.clone(), |_route: &Route| {
        Box::new(FlexContainer::col()) as Box<dyn Widget>
    });
    assert!(router.attach_browser_history(Rc::new(history.clone()), routing()));
    assert!(router.has_browser_history());
    assert_eq!(router.current(), Some(Route::Camera { id: 4 }), "deep link");
    assert!(!router.can_history_back());
    assert_eq!(history.location(), "/app/cameras/4");
    assert_eq!(history.title(), "Camera { id: 4 }");
    router.push(Route::Edit { id: 4 });
    assert_eq!(history.location(), "/app/cameras/4/edit");
    let version = router.version();
    // The browser's Back button: the router follows, nothing is pushed.
    history.back();
    assert_eq!(router.current(), Some(Route::Camera { id: 4 }));
    assert!(router.version() > version, "the graph hears it");
    assert_eq!(history.len(), 2);
    let mut engine = LayoutEngine::new();
    view.layout(&mut engine, &CssContext::new(800.0, 600.0));
    history.forward();
    assert_eq!(router.current(), Some(Route::Edit { id: 4 }));
    // The app's own back moves the browser; the echo changes nothing.
    router.history_back();
    assert_eq!(history.index(), 1, "the move waits for the event loop");
    assert_eq!(history.deliver(), 1);
    assert_eq!(history.index(), 0);
    assert_eq!(router.current(), Some(Route::Camera { id: 4 }));
    assert!(router.can_history_forward());
    // Links.
    assert_eq!(router.href(&Route::Camera { id: 9 }), "/app/cameras/9");
    assert!(router.open_in_new_tab(&Route::Camera { id: 9 }));
    assert_eq!(history.opened_tabs(), vec!["/app/cameras/9".to_owned()]);
    assert_eq!(history.len(), 2);
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "in Chrome the platform history is the real one"
)]
fn without_a_browser_history_nothing_changes() {
    let router = router();
    // The platform's history: unsupported on the desktop that runs tests.
    let router = router.with_browser_history(routing());
    assert!(!router.has_browser_history());
    assert_eq!(router.href(&Route::Camera { id: 2 }), "/cameras/2");
    assert!(!router.open_in_new_tab(&Route::Camera { id: 2 }));
    router.push(Route::Camera { id: 2 });
    assert_eq!(router.current(), Some(Route::Camera { id: 2 }));
}

/// Every accessible label of the tree, in order.
fn labels(widget: &dyn Widget, out: &mut Vec<String>) {
    use iron_engine_ui::layout::LayoutRect;
    if let Some(label) = widget
        .accessibility_node(LayoutRect::default())
        .and_then(|node| node.label)
    {
        out.push(label);
    }
    for child in widget.children() {
        labels(child.as_ref(), out);
    }
}

fn shown_labels(view: &RouterView<Route>) -> Vec<String> {
    let mut out = Vec::new();
    labels(view, &mut out);
    out
}

fn lay(view: &mut RouterView<Route>, locale: Locale) {
    let mut engine = LayoutEngine::new();
    view.layout(
        &mut engine,
        &CssContext::new(800.0, 600.0).with_locale(locale),
    );
}

fn view_of(router: &Router<Route>) -> RouterView<Route> {
    RouterView::new(router.clone(), |route: &Route| {
        let mut col = FlexContainer::col();
        col.add_child(Md3Text::new(format!("Screen {route:?}")));
        Box::new(col) as Box<dyn Widget>
    })
}

/// An address no route reads shows the library's "page not
/// found", in the locale of the layout, with the address; the app stays
/// where it is and the address is left as typed. The button (or
/// `dismiss_not_found`) goes back to the app's start and rewrites it.
#[test]
fn an_unknown_address_shows_the_page_not_found_in_the_locale() {
    let _ = take_announcements();
    let _ = take_deferred_focus_request();
    let history = MemoryBrowserHistory::new("/app/no/such/page");
    let router = router();
    let mut view = view_of(&router);
    assert!(router.attach_browser_history(Rc::new(history.clone()), routing()));
    assert_eq!(router.not_found().as_deref(), Some("/app/no/such/page"));
    assert_eq!(router.current(), Some(Route::Cameras), "the app stays");
    assert_eq!(history.location(), "/app/no/such/page", "kept as typed");
    lay(&mut view, Locale::EnUs);
    let texts = shown_labels(&view);
    assert!(texts.contains(&"Page not found".to_owned()), "{texts:?}");
    assert!(
        texts.iter().any(|t| t.contains("/app/no/such/page")),
        "the address is told: {texts:?}"
    );
    assert!(texts.contains(&"Go to the start".to_owned()), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t.starts_with("Screen")),
        "the screen is hidden meanwhile: {texts:?}"
    );
    assert_eq!(
        take_announcements().first().map(|a| a.text.clone()),
        Some("Page not found".to_owned())
    );
    assert!(
        take_deferred_focus_request().is_some(),
        "focus on the button"
    );
    // Another locale builds it again.
    lay(&mut view, Locale::PtBr);
    assert!(shown_labels(&view).contains(&"Página não encontrada".to_owned()));
    // Leaving: the screen is back, the address is the route's.
    assert!(router.dismiss_not_found());
    lay(&mut view, Locale::PtBr);
    assert_eq!(router.not_found(), None);
    assert_eq!(history.location(), "/app/cameras");
    let texts = shown_labels(&view);
    assert!(texts.iter().any(|t| t.starts_with("Screen")), "{texts:?}");
    assert!(!router.dismiss_not_found(), "nothing left to end");
}

/// The app's own page replaces the library's, and any navigation ends it.
#[test]
fn the_app_can_bring_its_own_page_not_found() {
    let history = MemoryBrowserHistory::new("/app/ghost");
    let router = router();
    let mut view = view_of(&router).with_not_found(|address: &str| {
        Box::new(Md3Text::new(format!("Mine: {address}"))) as Box<dyn Widget>
    });
    router.attach_browser_history(Rc::new(history.clone()), routing());
    lay(&mut view, Locale::EnUs);
    assert_eq!(shown_labels(&view), vec!["Mine: /app/ghost".to_owned()]);
    router.push(Route::Camera { id: 1 });
    lay(&mut view, Locale::EnUs);
    assert_eq!(router.not_found(), None);
    let texts = shown_labels(&view);
    assert!(texts.iter().any(|t| t.contains("Camera")), "{texts:?}");
    assert!(!texts.iter().any(|t| t.starts_with("Mine")));
}

/// A `popstate` to an entry no route reads shows the page; the browser's
/// Back to an entry of the app takes it away.
#[test]
fn the_browser_buttons_enter_and_leave_the_page_not_found() {
    let history = MemoryBrowserHistory::new("/app/cameras/1");
    let router = router();
    let mut view = view_of(&router);
    router.attach_browser_history(Rc::new(history.clone()), routing());
    router.push(Route::Camera { id: 2 });
    history.push("/app/ghost", "").unwrap();
    history.back();
    assert_eq!(router.not_found(), None);
    history.forward();
    assert_eq!(router.not_found().as_deref(), Some("/app/ghost"));
    lay(&mut view, Locale::EnUs);
    assert!(shown_labels(&view).contains(&"Page not found".to_owned()));
    history.back();
    lay(&mut view, Locale::EnUs);
    assert_eq!(router.not_found(), None);
    assert_eq!(router.current(), Some(Route::Camera { id: 2 }));
    assert!(shown_labels(&view).iter().any(|t| t.starts_with("Screen")));
}

#[test]
fn a_dropped_router_stops_listening() {
    let history = MemoryBrowserHistory::new("/app/cameras");
    let router = router();
    router.attach_browser_history(Rc::new(history.clone()), routing());
    router.push(Route::Camera { id: 1 });
    drop(router);
    history.back();
    assert_eq!(history.location(), "/app/cameras");
}
