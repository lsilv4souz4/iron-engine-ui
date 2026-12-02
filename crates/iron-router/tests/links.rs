#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Link aliases — an old or alternative link shape, declared once,
//! rewritten to a route URL before the route reads it, through the guards.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

mod common;

use common::Route;
use iron_router::{Decision, LinkAliases, NavOutcome, Navigator, Transition};

fn aliases() -> LinkAliases {
    LinkAliases::new()
        .alias("/camera/:id", "/cameras/:id")
        .unwrap()
        .alias("/p", "/plates")
        .unwrap()
}

fn no_camera_13(t: &Transition<'_, Route>, _: &()) -> Decision<Route> {
    match t.to {
        Some(Route::Camera { id: 13 }) => Decision::Block,
        _ => Decision::Allow,
    }
}

fn nav() -> Navigator<Route, ()> {
    Navigator::builder(Route::Cameras, ())
        .link_aliases(aliases())
        .guard_named("no_camera_13", no_camera_13)
        .build()
}

#[test]
fn an_alias_rewrites_the_link_and_the_route_reads_it() {
    let mut nav = nav();
    assert_eq!(nav.read_url("app://camera/7"), Ok(Route::Camera { id: 7 }));
    assert_eq!(nav.read_url("/camera/9"), Ok(Route::Camera { id: 9 }));
    // The query of the link goes along.
    assert_eq!(
        nav.read_url("app://p?search=a%20b&page=3"),
        Ok(Route::Plates {
            search: Some("a b".into()),
            page: 3
        })
    );
    // Routes win: a URL a route reads is never rewritten.
    assert_eq!(nav.read_url("app://cameras/4"), Ok(Route::Camera { id: 4 }));
    assert!(nav.read_url("app://nowhere/at/all").is_err());
    // The host of a link is case-insensitive (RFC 3986): it is read in
    // lowercase, as the first segment. The path keeps its case.
    assert_eq!(nav.read_url("app://CAMERA/7"), Ok(Route::Camera { id: 7 }));
    assert_eq!(nav.read_url("app://Cameras/4"), Ok(Route::Camera { id: 4 }));
    assert!(nav.read_url("/Cameras/4").is_err());

    assert!(matches!(
        nav.open_url("app://camera/7"),
        Ok(NavOutcome::Changed(_))
    ));
    assert_eq!(nav.current(), Some(&Route::Camera { id: 7 }));
    // The deep link built its stack as for the route's own URL.
    assert_eq!(
        nav.state().active_stack().map(|s| s.entries().len()),
        Some(2)
    );
    // Guards still decide.
    assert!(matches!(
        nav.open_url("app://camera/13"),
        Ok(NavOutcome::Blocked {
            guard: "no_camera_13"
        })
    ));
    assert_eq!(nav.current(), Some(&Route::Camera { id: 7 }));
}

#[test]
fn an_alias_must_name_what_its_target_needs() {
    assert!(LinkAliases::new()
        .alias("/x/:id", "/cameras/:other")
        .is_err());
    assert!(LinkAliases::new().alias("x", "/cameras").is_err());
    assert!(LinkAliases::new().alias("/x", "cameras").is_err());
    assert!(LinkAliases::new()
        .alias("/x/:id", "/cameras/:id")
        .unwrap()
        .alias("/x/:other", "/cameras/:other")
        .is_err());
    let aliases = aliases();
    assert_eq!(aliases.len(), 2);
    assert_eq!(
        aliases.rewrite(&iron_router::RouteUrl::parse("app://camera/5?x=1").unwrap()),
        Some(iron_router::RouteUrl::parse("/cameras/5?x=1").unwrap())
    );
    assert_eq!(
        aliases.rewrite(&iron_router::RouteUrl::parse("/other").unwrap()),
        None
    );
}
