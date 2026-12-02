//! What the router costs in a browser build with the session history
//! (feature `web`): `wasm_size.rs` plus `web::BrowserSync` and
//! `web::WebUrls`. Build with
//! `cargo build --profile release-wasm --target wasm32-unknown-unknown -p iron-router --features web --examples`
//! and compare with `wasm_size.wasm` (the core) and `wasm_baseline.wasm`.
//! The history here is a stand-in that only hands its arguments to
//! `black_box`: the browser's own binding (`iron-platform-web`, History API)
//! is the app's platform code, measured with the gallery.

use std::rc::Rc;

use iron_platform::{BrowserHistory, HistoryPop, HistorySubscription, PlatformResult, PopListener};
use iron_router::web::{BrowserRouting, BrowserSync, WebUrls};
use iron_router::{Decision, Navigator, NavigatorBuilder};

iron_router::routes! {
    enum Route {
        #[route("/")]
        Home,
        #[nest(Route::Home)]
        #[route("/boards/:id")]
        Board { id: u32 },
        #[route("/search?:q&:page")]
        Search { q: Option<String>, #[param(default = 1)] page: u32 },
        #[route("/*rest")]
        NotFound { rest: Vec<String> },
    }
}

struct Stand;

impl BrowserHistory for Stand {
    fn is_supported(&self) -> bool {
        true
    }
    fn location(&self) -> String {
        std::hint::black_box(String::from("/app/boards/7?mcp=1"))
    }
    fn state(&self) -> Option<String> {
        std::hint::black_box(None)
    }
    fn push(&self, address: &str, state: &str) -> PlatformResult<()> {
        std::hint::black_box((address, state));
        Ok(())
    }
    fn replace(&self, address: &str, state: &str) -> PlatformResult<()> {
        std::hint::black_box((address, state));
        Ok(())
    }
    fn go(&self, delta: i32) -> PlatformResult<()> {
        std::hint::black_box(delta);
        Ok(())
    }
    fn title(&self) -> String {
        String::new()
    }
    fn set_title(&self, title: &str) {
        std::hint::black_box(title);
    }
    fn document_id(&self) -> u64 {
        std::hint::black_box(7)
    }
    fn subscribe(&self, listener: PopListener) -> PlatformResult<HistorySubscription> {
        drop(std::hint::black_box(listener));
        Ok(HistorySubscription::new(|| {}))
    }
    fn open_in_new_tab(&self, address: &str) -> PlatformResult<()> {
        std::hint::black_box(address);
        Ok(())
    }
}

fn main() {
    let url = std::hint::black_box(String::from("/boards/7?page=2"));
    let builder: NavigatorBuilder<Route, bool> = Navigator::builder(Route::Home, true);
    let mut nav = builder
        .guard(|t, logged_in: &bool| match t.to {
            Some(Route::Board { .. }) if !*logged_in => Decision::Redirect(Route::Home),
            _ => Decision::Allow,
        })
        .build();
    std::hint::black_box(nav.open_url(&url).ok());
    std::hint::black_box(
        nav.push_for(Route::Search { q: None, page: 1 }, |v: Option<u32>| {
            std::hint::black_box(v);
        }),
    );
    std::hint::black_box(nav.pop_with(3_u32));
    let saved = nav.save();
    std::hint::black_box(nav.restore(&saved).ok());
    std::hint::black_box(nav.back());

    // The session history.
    let hash = std::hint::black_box(false);
    let urls = if hash {
        WebUrls::hash()
    } else {
        WebUrls::path()
    };
    let routing = BrowserRouting::new(urls.with_base("/app").with_page_parameters(&["mcp"]))
        .with_title(|route: &Route| format!("{route}"));
    let (mut sync, opened) = BrowserSync::attach(Rc::new(Stand), routing, &mut nav);
    std::hint::black_box(opened);
    let outcome = nav.push(Route::Board { id: 8 });
    sync.after(&nav, &outcome);
    let pop = std::hint::black_box(HistoryPop {
        location: String::from("/app/boards/7?mcp=1"),
        state: Some(String::from("iron-router/1 7 1")),
    });
    std::hint::black_box(sync.pop(&mut nav, &pop));
    std::hint::black_box(sync.open_in_new_tab(&Route::Home));
}
