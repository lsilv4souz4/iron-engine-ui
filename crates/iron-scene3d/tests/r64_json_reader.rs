//! The glTF JSON reader on the same hostile inputs as the other
//! two readers (`iron-mcp`, `iron-engine-ui`): strict RFC 8259 grammar, a
//! location in every error, size and depth limits. A repeated key is allowed
//! here and the last one wins, as `JSON.parse` does (the glTF specification
//! does not forbid it, and other viewers load such files).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use iron_scene3d::gltf::{parse_json, parse_json_located};
use iron_scene3d::{load_gltf, GltfError, Scene};

#[test]
fn strict_grammar_rejects_bad_escapes_and_numbers() {
    for bad in [
        r#""\u+041""#,
        r#""\u-041""#,
        r#""\u 041""#,
        r#""\uD83D\u+E00""#,
        r#""\ude00""#,
        "01",
        "-01",
        "1.",
        "-",
        "1e",
        "1e+",
        ".5",
        "+1",
        "1.e3",
        "[1.]",
        "[01]",
    ] {
        assert!(parse_json(bad).is_err(), "{bad:?} must be rejected");
    }
    for good in ["0", "-0", "0.5", "1e5", "1E-5", "10", "-1.25e+2"] {
        assert!(parse_json(good).is_ok(), "{good:?} must be accepted");
    }
}

#[test]
fn duplicate_key_last_one_wins() {
    let doc = parse_json(r#"{"a":1,"a":2}"#).unwrap();
    assert_eq!(doc.get("a").and_then(|v| v.as_f64()), Some(2.0));
}

#[test]
fn error_says_line_and_column() {
    // `GltfError::Json` keeps its `&'static str` payload, so the position
    // comes from the located reader.
    let err = parse_json_located("{\n\"a\": 1,\n\"b\": \"abc").unwrap_err();
    assert_eq!(err.line, 3, "{err}");
    assert!(err.column >= 1, "{err}");
    let err = parse_json_located("{\"a\":[1,2").unwrap_err();
    assert_eq!((err.line, err.column), (1, 10), "{err}");
}

#[test]
fn a_bad_file_is_a_json_error() {
    let result = load_gltf(&mut Scene::new(), b"{\n\"a\": \"abc", &mut |_| None);
    assert!(matches!(
        result,
        Err(GltfError::Json("unterminated string"))
    ));
}

// Native only: the size limit is 64 MiB, too much memory for a wasm test.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn limits() {
    let deep = "[".repeat(200) + &"]".repeat(200);
    assert!(parse_json(&deep).is_err());
    let big = " ".repeat(iron_scene3d::gltf::MAX_JSON_INPUT + 1);
    assert!(parse_json(&big).is_err());
}
