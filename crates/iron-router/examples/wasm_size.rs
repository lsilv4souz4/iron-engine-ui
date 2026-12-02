//! What the router costs in a browser build. See
//! `wasm_baseline.rs` for the build command; the difference between the two
//! `.wasm` files is the router's share, checked against the size budget.
//! It uses the matcher, the navigator with a
//! guard, the saved text, a typed result and `routes!`, so the whole core
//! is linked.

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
}
