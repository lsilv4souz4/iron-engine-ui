#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The `routes!` macro and the compile-time checks.

// Uses proptest, which does not build for wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_router::{
    check, Decision, NavOutcome, Navigator, NoTab, ParamError, Routable, RouteError,
};
use proptest::prelude::*;

/// Tabs of the test app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Cameras.
    Cameras,
    /// Plates.
    Plates,
}

/// A licence plate, seven characters.
#[derive(Debug, Clone, PartialEq)]
pub struct Plate(String);

impl std::str::FromStr for Plate {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        if text.len() == 7 {
            Ok(Self(text.to_owned()))
        } else {
            Err(())
        }
    }
}

impl std::fmt::Display for Plate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

iron_router::from_str_param!(Plate);

iron_router::routes! {
    #[tabs(Tab)]
    /// The routes of the test app.
    pub enum Route {
        /// The login screen.
        #[route("/login")]
        Login,
        #[shell(Tab::Cameras)]
        #[route("/cameras")]
        Cameras,
        #[shell(Tab::Cameras)]
        #[nest(Route::Cameras)]
        #[route("/cameras/:id")]
        Camera { id: u32 },
        #[shell(Tab::Cameras)]
        #[nest(Route::Camera { id: *id })]
        #[route("/cameras/:id/edit")]
        Edit { id: u32 },
        #[shell(Tab::Plates)]
        #[route("/plates?:search&:page")]
        Plates {
            search: Option<String>,
            /// The page, 1 when absent.
            #[param(default = 1)]
            page: u32,
        },
        #[shell(Tab::Plates)]
        #[route("/plates/:plate")]
        Plate { plate: Plate },
        #[present]
        #[route("/plates/filter")]
        Filter,
        #[web("/help/*path")]
        Help { path: String },
        #[route("/*rest")]
        NotFound { rest: Vec<String> },
    }
}

iron_router::routes! {
    #[derive(Eq)]
    enum Simple {
        #[route("/")]
        Home,
        #[route("/items/:id?:tags")]
        Item { id: i64, tags: Vec<String> },
    }
}

#[test]
fn parse_and_format_every_variant() {
    let cases = [
        ("/login", Route::Login),
        ("/cameras", Route::Cameras),
        ("/cameras/7", Route::Camera { id: 7 }),
        ("/cameras/7/edit", Route::Edit { id: 7 }),
        (
            "/plates?search=S%C3%A3o+Paulo&page=3",
            Route::Plates {
                search: Some("São Paulo".into()),
                page: 3,
            },
        ),
        (
            "/plates/ABC1D23",
            Route::Plate {
                plate: Plate("ABC1D23".into()),
            },
        ),
        ("/plates/filter", Route::Filter),
        (
            "/help/guide/start",
            Route::Help {
                path: "guide/start".into(),
            },
        ),
        (
            "/a/b",
            Route::NotFound {
                rest: vec!["a".into(), "b".into()],
            },
        ),
    ];
    for (url, route) in cases {
        assert_eq!(url.parse::<Route>(), Ok(route.clone()), "{url}");
        assert_eq!(Route::parse_url(&route.to_string()), Ok(route.clone()));
    }
    assert_eq!(
        Route::Plates {
            search: Some("São Paulo".into()),
            page: 3
        }
        .to_string(),
        "/plates?search=S%C3%A3o+Paulo&page=3"
    );
}

#[test]
fn defaults_options_and_typed_errors() {
    assert_eq!(
        "/plates".parse::<Route>(),
        Ok(Route::Plates {
            search: None,
            page: 1
        })
    );
    assert_eq!(
        "/cameras/x".parse::<Route>(),
        Err(RouteError::Param {
            name: "id".into(),
            error: ParamError::Invalid("x".into())
        })
    );
    assert_eq!(
        "/plates/short".parse::<Route>(),
        Err(RouteError::Param {
            name: "plate".into(),
            error: ParamError::Invalid("short".into())
        })
    );
    assert_eq!(
        "/items/4?tags=a&tags=b".parse::<Simple>(),
        Ok(Simple::Item {
            id: 4,
            tags: vec!["a".into(), "b".into()]
        })
    );
    assert_eq!("/nothing".parse::<Simple>(), Err(RouteError::NotFound));
}

#[test]
fn attributes_become_trait_answers() {
    assert_eq!(Route::Camera { id: 1 }.shell(), Some(Tab::Cameras));
    assert_eq!(Route::Login.shell(), None);
    assert!(Route::Filter.present());
    assert!(!Route::Cameras.present());
    assert!(Route::Help {
        path: String::new()
    }
    .web());
    assert_eq!(Route::Edit { id: 3 }.nest(), Some(Route::Camera { id: 3 }));
    assert_eq!(Route::Camera { id: 3 }.nest(), Some(Route::Cameras));
    assert_eq!(Route::Cameras.nest(), None);
    // The first route of the tab that builds without parameters.
    assert_eq!(Route::tab_root(Tab::Cameras), Some(Route::Cameras));
    assert_eq!(
        Route::tab_root(Tab::Plates),
        Some(Route::Plates {
            search: None,
            page: 1
        })
    );
    assert_eq!(Simple::Home.shell(), None::<NoTab>);
    assert_eq!(
        Route::ROUTE_PATTERNS,
        [
            "/login",
            "/cameras",
            "/cameras/:id",
            "/cameras/:id/edit",
            "/plates?:search&:page",
            "/plates/:plate",
            "/plates/filter",
            "/help/*path",
            "/*rest"
        ]
    );
}

#[test]
fn macro_routes_drive_the_navigator() {
    let mut nav = Navigator::builder(Route::Login, false)
        .guard(|t, logged_in: &bool| match t.to {
            Some(Route::Login) | None => Decision::Allow,
            Some(_) if *logged_in => Decision::Allow,
            Some(_) => Decision::Redirect(Route::Login),
        })
        .build();
    nav.update_ctx(|logged_in| *logged_in = true);
    let NavOutcome::Changed(_) = nav.open_url("/cameras/9/edit").unwrap() else {
        panic!()
    };
    let stack: Vec<Route> = nav
        .state()
        .active_stack()
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.route().clone())
        .collect();
    assert_eq!(
        stack,
        [
            Route::Cameras,
            Route::Camera { id: 9 },
            Route::Edit { id: 9 }
        ]
    );
    nav.switch_tab(Tab::Plates);
    assert_eq!(
        nav.current(),
        Some(&Route::Plates {
            search: None,
            page: 1
        })
    );
    let saved = nav.save();
    let restored = iron_router::NavState::<Route>::restore(&saved).unwrap();
    assert_eq!(restored.dropped, 0);
}

#[test]
fn const_checks_agree_with_the_runtime_parser() {
    let patterns = [
        "/", "/a", "/a/:b", "/a/*c", "/a?:q&:r", "a", "/a/", "//", "/:", "/:1x", "/*r/x", "/:a/:a",
        "/:a?:a", "/a?q", "/a?:", "/a:b/c*", "/ç/:é",
    ];
    for pattern in patterns {
        let runtime = iron_router::Pattern::parse(pattern).is_ok();
        assert_eq!(
            check::validate_pattern(pattern) == check::OK,
            runtime,
            "{pattern}"
        );
    }
    let table = ["/a/:x", "/a/b", "/a/*r", "/a/:y", "/", "/?:q"];
    let flagged: Vec<bool> = (0..table.len())
        .map(|i| check::conflicts(&table, i))
        .collect();
    assert_eq!(flagged, [true, false, false, true, true, true]);
    assert_eq!(check::check_route(&["/a/:id"], 0, &["id"]), check::OK);
    assert_eq!(
        check::check_route(&["/a/:id"], 0, &[]),
        check::NAME_WITHOUT_FIELD
    );
    assert_eq!(
        check::check_route(&["/a"], 0, &["id"]),
        check::FIELD_WITHOUT_NAME
    );
}

fn text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            proptest::char::range('a', 'z'),
            Just(' '),
            Just('/'),
            Just('%'),
            Just('+'),
            Just('&'),
            Just('?'),
            Just('#'),
            Just('é'),
            Just('ã'),
            Just('日'),
        ],
        1..10,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

// Interpreted by Miri a case takes thousands of times longer: a few are enough
// to look at the memory it uses.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 16 } else { 1000 }))]

    /// `parse(format(route)) == route` for macro routes.
    #[test]
    fn macro_routes_round_trip(
        id in any::<u32>(),
        search in proptest::option::of(text()),
        page in any::<u32>(),
        path in text().prop_filter("rest without empty segments", |p| {
            p.split('/').all(|segment| !segment.is_empty())
        }),
    ) {
        for route in [
            Route::Camera { id },
            Route::Edit { id },
            Route::Plates { search: search.clone(), page },
            Route::Help { path: path.clone() },
        ] {
            let url = route.to_string();
            prop_assert!(url.is_ascii());
            prop_assert_eq!(url.parse::<Route>(), Ok(route));
        }
    }
}

/// `#[shell(expr)]` may read the variant's fields, like `#[nest]`.
mod shell_from_fields {
    use iron_router::Routable;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Side {
        Low,
        High,
    }

    iron_router::routes! {
        #[tabs(Side)]
        pub enum Item {
            #[shell(Side::Low)]
            #[route("/")]
            Start,
            #[shell(if *id > 100 { Side::High } else { Side::Low })]
            #[route("/item/:id")]
            One { id: u32 },
        }
    }

    #[test]
    fn shell_reads_the_fields() {
        assert_eq!(Item::One { id: 7 }.shell(), Some(Side::Low));
        assert_eq!(Item::One { id: 700 }.shell(), Some(Side::High));
        assert_eq!(Item::tab_root(Side::Low), Some(Item::Start));
        assert_eq!(Item::tab_root(Side::High), None);
    }
}
