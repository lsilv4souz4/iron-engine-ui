#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Patterns, URL reading and the matcher.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_router::{
    Matcher, ParamError, Params, Pattern, RouteError, RoutePatternError, RouteUrl, Segment,
    TableError,
};

fn table() -> Matcher {
    Matcher::from_patterns([
        "/",                       // 0
        "/boards",                 // 1
        "/boards/new",             // 2
        "/boards/:id",             // 3
        "/boards/:id/photos/:n",   // 4
        "/boards/new/photos/last", // 5
        "/docs/*path",             // 6
        "/*rest",                  // 7
        "/search?:q&:page",        // 8
    ])
    .unwrap()
}

fn index_of(matcher: &Matcher, url: &str) -> Option<usize> {
    matcher.find_url(url).ok().map(|m| m.index)
}

#[test]
fn pattern_parts_are_read() {
    let pattern = Pattern::parse("/boards/:id/files/*path?:q&:page").unwrap();
    assert_eq!(
        pattern.segments(),
        &[
            Segment::Static("boards".into()),
            Segment::Param("id".into()),
            Segment::Static("files".into()),
            Segment::Rest("path".into()),
        ]
    );
    assert_eq!(pattern.query_names(), &["q".to_owned(), "page".to_owned()]);
    assert_eq!(
        pattern.names().collect::<Vec<_>>(),
        ["id", "path", "q", "page"]
    );
    assert!(pattern.is_rest("path") && !pattern.is_rest("id"));
    assert!(Pattern::parse("/").unwrap().segments().is_empty());
}

#[test]
fn malformed_patterns_are_refused() {
    let cases = [
        ("boards", RoutePatternError::MissingLeadingSlash),
        ("/boards/", RoutePatternError::EmptySegment),
        ("/a//b", RoutePatternError::EmptySegment),
        ("/:", RoutePatternError::InvalidName(String::new())),
        ("/:1d", RoutePatternError::InvalidName("1d".into())),
        ("/*rest/more", RoutePatternError::RestNotLast),
        ("/:id/:id", RoutePatternError::DuplicateName("id".into())),
        ("/:id?:id", RoutePatternError::DuplicateName("id".into())),
        ("/a?q", RoutePatternError::InvalidQuery("q".into())),
    ];
    for (text, expected) in cases {
        assert_eq!(Pattern::parse(text), Err(expected), "{text}");
    }
}

#[test]
fn static_wins_over_param_and_rest_comes_last() {
    let m = table();
    assert_eq!(index_of(&m, "/"), Some(0));
    assert_eq!(index_of(&m, "/boards"), Some(1));
    assert_eq!(index_of(&m, "/boards/"), Some(1), "trailing slash ignored");
    assert_eq!(index_of(&m, "/boards/new"), Some(2));
    assert_eq!(index_of(&m, "/boards/7"), Some(3));
    assert_eq!(index_of(&m, "/boards/7/photos/2"), Some(4));
    // Static `new` is tried first, then the branch backtracks to `:id`.
    assert_eq!(index_of(&m, "/boards/new/photos/2"), Some(4));
    assert_eq!(index_of(&m, "/boards/new/photos/last"), Some(5));
    assert_eq!(index_of(&m, "/docs"), Some(6), "rest may be empty");
    assert_eq!(index_of(&m, "/docs/a/b"), Some(6));
    assert_eq!(index_of(&m, "/anything/else"), Some(7));
    assert_eq!(index_of(&m, "/boards/7/other"), Some(7));
    assert_eq!(index_of(&m, "/search?q=x"), Some(8));
}

#[test]
fn without_a_catch_all_unknown_urls_are_not_found() {
    let m = Matcher::from_patterns(["/a", "/a/:id"]).unwrap();
    assert_eq!(m.find_url("/b"), Err(RouteError::NotFound));
    assert_eq!(m.find_url("/a/1/2"), Err(RouteError::NotFound));
    // A path parameter never matches an empty segment.
    assert_eq!(m.find_url("/a//"), Err(RouteError::NotFound));
    assert!(matches!(m.find_url("/a b"), Err(RouteError::InvalidUrl(_))));
}

#[test]
fn values_are_decoded() {
    let m = table();
    let found = m.find_url("/boards/S%C3%A3o%20Paulo%2F1/photos/9").unwrap();
    assert_eq!(found.index, 4);
    assert_eq!(found.params.get("id").first(), Some("São Paulo/1"));
    assert_eq!(found.params.parse::<u32>("n"), Ok(9));

    let docs = m.find_url("/docs/guia/caf%C3%A9").unwrap();
    assert_eq!(
        docs.params.parse::<Vec<String>>("path").unwrap(),
        ["guia", "café"]
    );
    assert_eq!(docs.params.parse::<String>("path").unwrap(), "guia/café");

    let search = m.find_url("/search?q=a+b%26c&page=2&other=1").unwrap();
    assert_eq!(search.params.parse::<String>("q").unwrap(), "a b&c");
    assert_eq!(search.params.parse::<Option<u32>>("page"), Ok(Some(2)));
    assert_eq!(search.params.names().collect::<Vec<_>>(), ["q", "page"]);
}

#[test]
fn typed_params_report_missing_and_invalid() {
    let m = table();
    let search = m.find_url("/search?page=x").unwrap();
    assert_eq!(
        search.params.parse::<String>("q"),
        Err(RouteError::Param {
            name: "q".into(),
            error: ParamError::Missing
        })
    );
    assert_eq!(search.params.parse::<Option<String>>("q"), Ok(None));
    assert_eq!(
        search.params.parse_or("q", || "all".to_owned()).unwrap(),
        "all"
    );
    assert_eq!(
        search.params.parse::<u32>("page"),
        Err(RouteError::Param {
            name: "page".into(),
            error: ParamError::Invalid("x".into())
        })
    );
}

#[test]
fn custom_scheme_host_is_the_first_segment() {
    let m = table();
    assert_eq!(index_of(&m, "app://boards/7"), Some(3));
    assert_eq!(index_of(&m, "https://example.com/boards/7"), Some(3));
    assert_eq!(index_of(&m, "/boards/7#section"), Some(3));
    let url = RouteUrl::parse("app://boards/7?x=1").unwrap();
    assert_eq!(url.segments(), ["boards", "7"]);
    assert_eq!(url.query(), [("x".to_owned(), "1".to_owned())]);
}

#[test]
fn conflicts_are_reported_when_the_table_is_built() {
    let conflict = |a: &str, b: &str| Matcher::from_patterns([a, b]).err();
    let expect = |a: &str, b: &str| {
        Some(TableError::Conflict {
            first: a.to_owned(),
            second: b.to_owned(),
        })
    };
    assert_eq!(conflict("/a/:x", "/a/:y"), expect("/a/:x", "/a/:y"));
    assert_eq!(conflict("/*a", "/*b"), expect("/*a", "/*b"));
    assert_eq!(conflict("/a/*r", "/a/*s"), expect("/a/*r", "/a/*s"));
    assert_eq!(conflict("/a?:q", "/a?:p"), expect("/a?:q", "/a?:p"));
    assert_eq!(conflict("/", "/?:q"), expect("/", "/?:q"));
    // Different shapes do not conflict: priority decides.
    assert_eq!(conflict("/a/:x", "/a/b"), None);
    assert_eq!(conflict("/a/:x", "/a/*r"), None);
    assert_eq!(conflict("/a", "/a/*r"), None);
    assert!(matches!(
        Matcher::from_patterns(["/ok", "bad"]),
        Err(TableError::Pattern { .. })
    ));
}

#[test]
fn format_encodes_each_component() {
    let pattern = Pattern::parse("/boards/:id/*path?:q&:tag").unwrap();
    let url = pattern.format(&mut |name, out| match name {
        "id" => out.push("São Paulo/1?#".into()),
        "path" => out.extend(["a b".to_owned(), "c%d".to_owned()]),
        "q" => out.push("x+y z&=".into()),
        "tag" => out.extend(["1".to_owned(), "2".to_owned()]),
        _ => {}
    });
    assert_eq!(
        url,
        "/boards/S%C3%A3o%20Paulo%2F1%3F%23/a%20b/c%25d?q=x%2By+z%26%3D&tag=1&tag=2"
    );
    let empty = Pattern::parse("/?:q").unwrap().format(&mut |_, _| {});
    assert_eq!(empty, "/");
}

#[test]
fn params_can_be_built_by_hand() {
    let mut params = Params::new();
    params.insert("id", vec!["4".into()], false);
    assert_eq!(params.parse::<u8>("id"), Ok(4));
    assert!(params.get("none").is_empty());
}
