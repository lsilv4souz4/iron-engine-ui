#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Edges of URL reading and writing (`//x`, `.`/`..`, host case,
//! empty parameters, NaN, rest with an empty segment, optional `?`).

#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_router::{Matcher, ParamError, Pattern, RouteError, RoutePatternError};

fn format(matcher: &Matcher, values: &[(&str, Vec<&str>)]) -> String {
    matcher.pattern(0).unwrap().format(&mut |name, out| {
        for (key, list) in values {
            if *key == name {
                out.extend(list.iter().map(|v| (*v).to_owned()));
            }
        }
    })
}

#[test]
fn double_slash_is_not_found() {
    let m = Matcher::from_patterns(["/", "/login", "/*rest"]).unwrap();
    for url in ["//login", "//", "//x/y", "///x"] {
        assert_eq!(m.find_url(url), Err(RouteError::NotFound), "{url}");
    }
    assert_eq!(m.find_url("/login").unwrap().index, 1);
}

#[test]
fn dot_segments_are_written_encoded_and_round_trip() {
    let m = Matcher::from_patterns(["/cameras/:id/*rest"]).unwrap();
    for value in [".", ".."] {
        let url = format(&m, &[("id", vec![value]), ("rest", vec![value, "x"])]);
        assert!(!url.split('/').any(|s| s == "." || s == ".."), "{url}");
        let found = m.find_url(&url).unwrap();
        assert_eq!(found.params.parse::<String>("id").unwrap(), value);
        assert_eq!(
            found.params.parse::<Vec<String>>("rest").unwrap(),
            [value, "x"]
        );
    }
    // A longer dotted value is not a dot segment and stays as it is.
    assert_eq!(format(&m, &[("id", vec!["..."])]), "/cameras/...");
}

#[test]
fn host_is_compared_without_case() {
    let m = Matcher::from_patterns(["/About", "/Boards/:id", "/Boards/new"]).unwrap();
    assert_eq!(m.find_url("app://About").unwrap().index, 0);
    assert_eq!(m.find_url("app://about").unwrap().index, 0);
    assert_eq!(m.find_url("app://ABOUT").unwrap().index, 0);
    assert_eq!(m.find_url("app://BOARDS/7").unwrap().index, 1);
    assert_eq!(m.find_url("app://boards/new").unwrap().index, 2);
    // Only the host is case-insensitive: the path keeps its case.
    assert!(m.find_url("/about").is_err());
    assert!(m.find_url("app://x/About").is_err());
}

#[test]
fn empty_number_is_absent() {
    let m = Matcher::from_patterns(["/plates?:page&:q"]).unwrap();
    let found = m.find_url("/plates?page=&q=").unwrap();
    assert_eq!(found.params.parse::<Option<u32>>("page"), Ok(None));
    assert_eq!(found.params.parse_or::<u32>("page", || 7), Ok(7));
    assert_eq!(
        found.params.parse::<u32>("page"),
        Err(RouteError::Param {
            name: "page".into(),
            error: ParamError::Missing
        })
    );
    // A text parameter keeps its empty value.
    assert_eq!(
        found.params.parse::<Option<String>>("q"),
        Ok(Some(String::new()))
    );
    // A wrong, non-empty value is still an error.
    let bad = m.find_url("/plates?page=abc").unwrap();
    assert!(bad.params.parse_or::<u32>("page", || 7).is_err());
}

#[test]
fn nan_is_refused_and_numbers_are_canonical() {
    let m = Matcher::from_patterns(["/n/:x"]).unwrap();
    let nan = m.find_url("/n/NaN").unwrap();
    assert!(nan.params.parse::<f64>("x").is_err());
    assert!(nan.params.parse::<f32>("x").is_err());
    assert_eq!(
        m.find_url("/n/1.5").unwrap().params.parse::<f64>("x"),
        Ok(1.5)
    );
    // Non-canonical integers read as the number and are written canonical.
    for text in ["+5", "005", "5"] {
        let found = m.find_url(&format!("/n/{text}")).unwrap();
        assert_eq!(found.params.parse::<u32>("x"), Ok(5), "{text}");
    }
    let url = m
        .pattern(0)
        .unwrap()
        .format(&mut |_, out| out.push(5u32.to_string()));
    assert_eq!(url, "/n/5");
}

#[test]
fn rest_with_empty_segments_round_trips() {
    let m = Matcher::from_patterns(["/docs/*rest"]).unwrap();
    for rest in [
        vec![],
        vec![""],
        vec!["", ""],
        vec!["a", ""],
        vec!["", "a"],
        vec!["a", "", "b"],
    ] {
        let url = format(&m, &[("rest", rest.clone())]);
        let found = m.find_url(&url).unwrap();
        assert_eq!(
            found.params.parse::<Vec<String>>("rest").unwrap(),
            rest,
            "{url}"
        );
    }
    // A single trailing slash is still ignored.
    let found = m.find_url("/docs/a/").unwrap();
    assert_eq!(found.params.parse::<Vec<String>>("rest").unwrap(), ["a"]);
}

#[test]
fn optional_path_parameter_has_a_clear_message() {
    let error = Pattern::parse("/a/:id?").unwrap_err();
    assert_eq!(error, RoutePatternError::InvalidQuery(String::new()));
    let text = error.to_string();
    assert!(
        text.contains("optional") && text.contains("two routes"),
        "{text}"
    );
}
