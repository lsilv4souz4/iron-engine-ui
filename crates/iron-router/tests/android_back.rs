#![cfg_attr(not(feature = "webview"), allow(missing_docs))]
#![cfg(feature = "webview")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The Android Back as the host routes it, on the desktop with the
//! Android policy on (`WinitApp::with_platform_back(true)`), through the
//! same `system_back_key` the Android key handler calls. The router's view
//! takes Back in order: the modal on top, then the embedded page in its own
//! history, then the stack. At the root nothing in the app takes it and it
//! goes to the platform (the NativeActivity finishes or moves to the
//! background); it never walks the router's timeline there. On the desktop
//! (policy off) the key goes on to the widgets, where the browser Back key
//! walks the timeline.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::webview::WebViewPolicy;
use iron_engine_ui::window::app::SystemBackKey;
use iron_engine_ui::window::WinitApp;
use iron_router::ui::{EmbeddedPage, PageRequest, Router, RouterView, WebPages};
use iron_router::{NavOutcome, Navigator, WebPolicy};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// The tabs of the test.
pub enum Tab {
    /// Cameras.
    Cameras,
    /// Plates.
    Plates,
}

iron_router::routes! {
    #[tabs(Tab)]
    /// The routes of the test.
    pub enum Route {
        #[shell(Tab::Cameras)]
        #[route("/cameras")]
        Cameras,
        #[shell(Tab::Cameras)]
        #[route("/cameras/:id")]
        Camera { id: u32 },
        #[shell(Tab::Plates)]
        #[route("/plates")]
        Plates,
        #[present]
        #[route("/filter")]
        Filter,
        #[shell(Tab::Cameras)]
        #[web("/help/:topic")]
        Help { topic: String },
    }
}

/// An embedded page with one step of history, without an engine.
#[derive(Default)]
struct FakePage {
    can_back: Cell<bool>,
    backs: Cell<u32>,
}

impl EmbeddedPage for FakePage {
    fn can_go_back(&self) -> bool {
        self.can_back.get()
    }
    fn go_back(&self) {
        self.backs.set(self.backs.get() + 1);
        self.can_back.set(false);
    }
    fn can_go_forward(&self) -> bool {
        false
    }
    fn go_forward(&self) {}
}

/// Where the test keeps the page the view embedded.
type PageSlot = Rc<Cell<Option<Rc<FakePage>>>>;

fn screen(_: &Route) -> Box<dyn Widget> {
    Box::new(FlexContainer::col())
}

/// A host with the router's view as its root, and the embedded page.
fn host(platform_back: bool, key: &str) -> (WinitApp, Router<Route>, PageSlot) {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let page: PageSlot = Rc::default();
    let seen = Rc::clone(&page);
    router
        .set_web_pages(
            WebPages::new(|route: &Route| format!("https://docs.example.com{route}"))
                .with_policy(WebPolicy::Embedded)
                .with_origins(WebViewPolicy::allow_only(["https://docs.example.com"]))
                .with_state_key(key, 1)
                .with_embedder(move |_: PageRequest| {
                    let fake = Rc::new(FakePage::default());
                    fake.can_back.set(true);
                    seen.set(Some(Rc::clone(&fake)));
                    let fake: Rc<dyn EmbeddedPage> = fake;
                    (Box::new(FlexContainer::col()) as Box<dyn Widget>, fake)
                }),
        )
        .unwrap();
    let view = RouterView::new(router.clone(), screen);
    let mut app = WinitApp::new("Back", 400, 300)
        .with_platform_back(platform_back)
        .with_root(view);
    assert!(app.build_main_scene(400, 300));
    (app, router, page)
}

fn relayout(app: &mut WinitApp) {
    assert!(app.build_main_scene(400, 300));
}

#[test]
fn back_takes_the_modal_then_the_page_then_the_stack_and_leaves_the_root_to_android() {
    let (mut app, router, page) = host(true, "android-back/order");
    // A timeline step behind the root: Plates, then back to Cameras. The
    // Android Back at the root must not walk it.
    router.switch_tab(Tab::Plates);
    router.switch_tab(Tab::Cameras);
    router.push(Route::Camera { id: 7 });
    router.push(Route::Help {
        topic: "intro".into(),
    });
    relayout(&mut app);
    router.present(Route::Filter);
    relayout(&mut app);
    let page = page.take().expect("the help page is embedded");

    // 1. The modal route closes.
    assert_eq!(app.system_back_key(), SystemBackKey::Handled);
    relayout(&mut app);
    assert_eq!(
        router.current(),
        Some(Route::Help {
            topic: "intro".into()
        })
    );
    // 2. The embedded page goes back in its own history; the route stays.
    assert_eq!(app.system_back_key(), SystemBackKey::Handled);
    assert_eq!(page.backs.get(), 1);
    assert_eq!(
        router.current(),
        Some(Route::Help {
            topic: "intro".into()
        })
    );
    // 3. The page has no history left: the route pops.
    assert_eq!(app.system_back_key(), SystemBackKey::Handled);
    relayout(&mut app);
    assert_eq!(router.current(), Some(Route::Camera { id: 7 }));
    assert_eq!(app.system_back_key(), SystemBackKey::Handled);
    relayout(&mut app);
    assert_eq!(router.current(), Some(Route::Cameras));

    // 4. The root: the navigator answers ExitApp, the view leaves it, and
    //    the host hands the key to Android; the timeline does not move.
    assert!(router.can_history_back());
    assert_eq!(app.system_back_key(), SystemBackKey::ToPlatform);
    assert_eq!(app.system_back_key(), SystemBackKey::ToPlatform);
    relayout(&mut app);
    assert_eq!(router.current(), Some(Route::Cameras));
    assert_eq!(router.back(), NavOutcome::ExitApp);
}

#[test]
fn on_the_desktop_the_root_back_goes_on_to_the_widgets() {
    let (mut app, router, _page) = host(false, "android-back/desktop");
    router.push(Route::Camera { id: 3 });
    relayout(&mut app);
    assert_eq!(app.system_back_key(), SystemBackKey::Handled);
    relayout(&mut app);
    assert_eq!(router.current(), Some(Route::Cameras));
    // The root: the browser Back key goes on as a key press.
    assert_eq!(app.system_back_key(), SystemBackKey::ToWidgets);
}

#[test]
fn the_android_policy_is_the_default_only_on_android() {
    assert_eq!(
        WinitApp::new("Default", 100, 100).platform_back(),
        cfg!(target_os = "android")
    );
}
