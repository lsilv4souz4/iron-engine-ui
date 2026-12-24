#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! `parse(format(route)) == route` for random parameter values,
//! with accents, spaces, `/`, `%`, `+`, `&`, `=`, `?` and `#` inside values.

// Property test: proptest does not build for wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_router::Matcher;
use proptest::prelude::*;

/// Text with the characters that need escaping in a URL.
fn text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            proptest::char::range('a', 'z'),
            Just(' '),
            Just('/'),
            Just('%'),
            Just('+'),
            Just('&'),
            Just('='),
            Just('?'),
            Just('#'),
            Just(':'),
            Just('.'),
            Just('é'),
            Just('ã'),
            Just('ç'),
            Just('日'),
            Just('😀'),
        ],
        0..12,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

/// `text`, plus the dot segments that browsers resolve.
fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => text(),
        1 => Just(".".to_owned()),
        1 => Just("..".to_owned()),
    ]
}

fn non_empty() -> impl Strategy<Value = String> {
    value().prop_filter("path parameters are non-empty", |v| !v.is_empty())
}

#[derive(Debug, Clone, PartialEq)]
struct Route {
    id: String,
    n: u32,
    rest: Vec<String>,
    q: Option<String>,
    tags: Vec<String>,
}

const PATTERNS: [&str; 3] = [
    "/boards/:id/photos/:n/*rest?:q&:tag",
    "/boards/:id",
    "/boards/new/photos/:n",
];

fn format(matcher: &Matcher, route: &Route) -> String {
    matcher
        .pattern(0)
        .unwrap()
        .format(&mut |name, out| match name {
            "id" => out.push(route.id.clone()),
            "n" => out.push(route.n.to_string()),
            "rest" => out.extend(route.rest.iter().cloned()),
            "q" => out.extend(route.q.iter().cloned()),
            "tag" => out.extend(route.tags.iter().cloned()),
            _ => {}
        })
}

fn parse(matcher: &Matcher, url: &str) -> Route {
    let found = matcher.find_url(url).unwrap();
    assert_eq!(found.index, 0, "{url}");
    let p = &found.params;
    Route {
        id: p.parse("id").unwrap(),
        n: p.parse("n").unwrap(),
        rest: p.parse("rest").unwrap(),
        q: p.parse("q").unwrap(),
        tags: p.parse("tag").unwrap(),
    }
}

// Interpreted by Miri a case takes thousands of times longer: a few are enough
// to look at the memory it uses.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 16 } else { 2000 }))]

    #[test]
    fn route_round_trips(
        id in non_empty(),
        n in any::<u32>(),
        rest in proptest::collection::vec(value(), 0..4),
        q in proptest::option::of(value()),
        tags in proptest::collection::vec(value(), 0..3),
    ) {
        let matcher = Matcher::from_patterns(PATTERNS).unwrap();
        let route = Route { id, n, rest, q, tags };
        let url = format(&matcher, &route);
        prop_assert!(url.is_ascii(), "{url}");
        prop_assert_eq!(parse(&matcher, &url), route);
    }

    #[test]
    fn any_text_is_refused_or_matched_without_panic(text in "\\PC{0,40}") {
        let matcher = Matcher::from_patterns(PATTERNS).unwrap();
        let _ = matcher.find_url(&text);
    }
}

/// `boards` with each letter in a random case.
fn mixed_case_boards() -> impl Strategy<Value = String> {
    proptest::collection::vec(any::<bool>(), 6).prop_map(|flags| {
        "boards"
            .chars()
            .zip(flags)
            .map(|(c, up)| if up { c.to_ascii_uppercase() } else { c })
            .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 16 } else { 500 }))]

    /// The host of a custom-scheme link is case-insensitive.
    #[test]
    fn host_case_does_not_matter(host in mixed_case_boards(), id in "[a-z0-9]{1,6}") {
        let matcher = Matcher::from_patterns(PATTERNS).unwrap();
        let found = matcher.find_url(&format!("app://{host}/{id}")).unwrap();
        prop_assert_eq!(found.index, 1);
        prop_assert_eq!(found.params.parse::<String>("id").unwrap(), id);
    }
}
