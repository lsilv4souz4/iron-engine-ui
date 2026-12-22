#![cfg_attr(not(feature = "ui"), allow(missing_docs))]
#![cfg(feature = "ui")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! E64.12: after a navigation the focus goes to the new screen (its first
//! focusable widget), the way back gives it to where the user was, and the
//! new screen's title is announced to the screen reader. The mechanism is
//! the engine's own (`request_focus_after_layout`, `announce`), so it is the
//! same on every host: the Windows and Android hosts and the web one drain
//! the same queue.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use common::Route;
use iron_engine_ui::core::accessibility::take_announcements;
use iron_engine_ui::core::interaction::{
    focused_widget_now, take_deferred_focus_request, InteractionManager,
};
use iron_engine_ui::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::{ButtonVariant, Md3Button};
use iron_router::ui::{Router, RouterView};
use iron_router::Navigator;

type Ids = Rc<RefCell<HashMap<String, Vec<WidgetId>>>>;

/// A router and a view whose screens hold two buttons each; `ids` has the
/// buttons of every route, by name.
fn setup() -> (Router<Route>, Box<dyn Widget>, Ids) {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let ids: Ids = Rc::default();
    let seen = Rc::clone(&ids);
    let view = RouterView::new(router.clone(), move |route: &Route| {
        let mut col = FlexContainer::col();
        let mut buttons = Vec::new();
        for label in ["first", "second"] {
            let button = Md3Button::new(format!("{label} {route:?}"), ButtonVariant::Tonal);
            buttons.push(button.id);
            col.add_child(button);
        }
        seen.borrow_mut().insert(format!("{route:?}"), buttons);
        Box::new(col) as Box<dyn Widget>
    })
    .with_title(|route: &Route| format!("Title of {route:?}"));
    (router, Box::new(view), ids)
}

fn layout(root: &mut Box<dyn Widget>) {
    let mut engine = LayoutEngine::new();
    root.layout(&mut engine, &CssContext::new(800.0, 600.0));
}

/// Forgets what an earlier test left on this thread (wasm tests share one).
fn clean() {
    let _ = take_deferred_focus_request();
    let _ = take_announcements();
}

fn texts() -> Vec<String> {
    take_announcements().into_iter().map(|a| a.text).collect()
}

#[test]
fn the_first_screen_neither_takes_focus_nor_announces() {
    clean();
    let (_router, mut root, _ids) = setup();
    layout(&mut root);
    assert_eq!(take_deferred_focus_request(), None);
    assert!(texts().is_empty());
}

#[test]
fn navigating_moves_focus_to_the_new_screen_and_announces_its_title() {
    clean();
    let (router, mut root, ids) = setup();
    layout(&mut root);
    router.push(Route::Camera { id: 1 });
    layout(&mut root);
    let first = ids.borrow()["Camera { id: 1 }"][0];
    assert_eq!(
        take_deferred_focus_request(),
        Some(first),
        "focus stays on the old screen"
    );
    assert_eq!(texts(), vec!["Title of Camera { id: 1 }".to_owned()]);
}

#[test]
fn going_back_gives_focus_to_where_the_user_was() {
    clean();
    let (router, mut root, ids) = setup();
    layout(&mut root);
    // The user focused the second button of the first screen, and then
    // navigated from it.
    let second = ids.borrow()["Cameras"][1];
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(second), &mut root, &LayoutBoxes::default());
    assert_eq!(focused_widget_now(), Some(second));
    router.push(Route::Camera { id: 1 });
    layout(&mut root);
    let _ = take_deferred_focus_request();
    let _ = texts();
    // The new screen has focus; then back.
    router.pop();
    layout(&mut root);
    assert_eq!(
        take_deferred_focus_request(),
        Some(second),
        "back does not return to the widget that navigated"
    );
    assert_eq!(texts(), vec!["Title of Cameras".to_owned()]);
}

/// Without `with_title` the title the router writes to the browser history
/// is the one the screen reader hears.
#[test]
fn the_page_title_of_the_browser_history_is_the_fallback_announcement() {
    use iron_platform::MemoryBrowserHistory;
    use iron_router::web::{BrowserRouting, WebUrls};
    clean();
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    assert!(router.attach_browser_history(
        Rc::new(MemoryBrowserHistory::new("/cameras")),
        BrowserRouting::new(WebUrls::path()).with_title(|route: &Route| format!("Page {route:?}")),
    ));
    let view = RouterView::new(router.clone(), |_: &Route| {
        let mut col = FlexContainer::col();
        col.add_child(Md3Button::new("go", ButtonVariant::Tonal));
        Box::new(col) as Box<dyn Widget>
    });
    let mut root: Box<dyn Widget> = Box::new(view);
    layout(&mut root);
    router.push(Route::Camera { id: 3 });
    layout(&mut root);
    assert_eq!(texts(), vec!["Page Camera { id: 3 }".to_owned()]);
    assert!(take_deferred_focus_request().is_some());
}

#[test]
fn a_change_that_keeps_the_screen_does_not_move_focus() {
    clean();
    let (router, mut root, _ids) = setup();
    layout(&mut root);
    router.push(Route::Camera { id: 1 });
    layout(&mut root);
    let _ = take_deferred_focus_request();
    let _ = texts();
    router.update(Route::Camera { id: 2 });
    layout(&mut root);
    assert_eq!(take_deferred_focus_request(), None);
    assert!(texts().is_empty(), "the same screen is not announced again");
}
