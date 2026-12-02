//! The UI part of the iron-router guide (`docs/guia/63-router.md`): a
//! `Router` shared on the UI thread, a `RouterView` that shows the screen
//! of each route, the system back, incoming links, a route in a window of
//! its own, the browser address on the web and the navigation saved across
//! runs.
//!
//! Run with `cargo run -p iron-router --features ui --example guide_ui`.

use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_router::ui::{RouteWindow, Router, RouterView};
use iron_router::web::{BrowserRouting, WebUrls};
use iron_router::{LinkAliases, Navigator};

/// The app's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Tab {
    Home,
    Cameras,
}

iron_router::routes! {
    #[tabs(Tab)]
    enum Route {
        #[shell(Tab::Home)]
        #[route("/")]
        Home,
        #[shell(Tab::Cameras)]
        #[route("/cameras")]
        Cameras,
        #[shell(Tab::Cameras)]
        #[nest(Route::Cameras)]
        #[route("/cameras/:id")]
        Camera { id: u32 },
        #[present]
        #[route("/settings")]
        Settings,
    }
}

/// The guard context; `Clone` lets other windows start from it.
#[derive(Debug, Clone, Default)]
struct Ctx;

fn navigator(ctx: Ctx) -> Navigator<Route, Ctx> {
    Navigator::builder(Route::Home, ctx).build()
}

fn button(label: &str, action: impl Fn() + 'static) -> Md3Button {
    Md3Button::new(label, ButtonVariant::Tonal).with_on_click(action)
}

/// The screen of each route. Buttons only ask the router; the view does
/// the rest (mount, keep hidden tabs alive, animate by cause).
fn screen(router: &Router<Route, Ctx>, route: &Route) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style = col.style.clone().with_gap(12.0).with_padding_all(24.0);
    col.add_child(Md3Text::new(format!("{route}")).with_role(TypeRole::TitleLarge));
    let r = router.clone();
    col.add_child(button("Câmeras", move || {
        let _ = r.switch_tab(Tab::Cameras);
    }));
    let r = router.clone();
    col.add_child(button("Câmera 7", move || {
        let _ = r.navigate(Route::Camera { id: 7 });
    }));
    let r = router.clone();
    col.add_child(button("Ajustes (modal)", move || {
        let _ = r.present(Route::Settings);
    }));
    let r = router.clone();
    col.add_child(button("Voltar", move || {
        let _ = r.back();
    }));
    let r = router.clone();
    col.add_child(button("Câmera 7 em nova janela", move || {
        let _ = r.open_window(
            Route::Camera { id: 7 },
            RouteWindow::new("Câmera 7", 640, 480),
            |window_router| {
                let screens = window_router.clone();
                Box::new(RouterView::new(window_router, move |r| screen(&screens, r)))
            },
        );
    }));
    Box::new(col)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let router = Router::new(
        Navigator::builder(Route::Home, Ctx)
            // Old link shapes still open: routerguide://camera/7.
            .link_aliases(LinkAliases::new().alias("/camera/:id", "/cameras/:id")?)
            .build(),
    )
    // On the web the route lives in the address bar; elsewhere a no-op.
    .with_browser_history(
        BrowserRouting::new(WebUrls::path()).with_title(|r| format!("{r} · Guide")),
    )
    // "Open in a new window" builds the other window's navigator.
    .with_windows(navigator);
    // The navigation comes back on the next run (keep the entry alive).
    let _saved = router.save_state("router-guide/navigation", 1)?;

    let screens = router.clone();
    let view = RouterView::new(router.clone(), move |r| screen(&screens, r)).with_motion(true);
    let links = router.clone();
    WinitApp::new("iron-router guide", 900, 640)
        .with_saved_state("iron-router-guide")
        .with_url_schemes(["routerguide"])?
        .with_on_open_url(move |_, uri| {
            let _ = links.open_url(&uri.to_string());
        })
        .with_root(view)
        .run()
}
