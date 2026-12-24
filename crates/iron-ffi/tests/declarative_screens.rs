//! Declarative screens through the Rust API the C ABI sits on: what the text of
//! a screen promises, where an error is said to be, what a reload reports.
//! They are here because this crate always builds the facade with its
//! `declarative` feature, which is off by default there.
// This crate is native only, like `abi.rs`.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_ui::css::AlignSelf;
use iron_engine_ui::declarative::{load_str, Format, Node, Screen, ScreenLoadError, Session};
use std::io::{Error, ErrorKind};
use std::sync::Arc;

fn json(text: &str) -> Result<Screen, String> {
    load_str(text, Format::Json).map_err(|e| e.to_string())
}

fn only_child(screen: &Screen) -> Result<&Node, String> {
    let page = screen.pages.first().ok_or("no page")?;
    page.root.children.first().ok_or("no child".to_owned())
}

/// `align_self` takes each of the names its error message offers.
#[test]
fn align_self_takes_every_documented_name() -> Result<(), String> {
    for (name, expected) in [
        ("auto", AlignSelf::Auto),
        ("start", AlignSelf::FlexStart),
        ("center", AlignSelf::Center),
        ("end", AlignSelf::FlexEnd),
        ("stretch", AlignSelf::Stretch),
        ("baseline", AlignSelf::Baseline),
    ] {
        let screen = json(&format!(
            r#"{{"root":{{"type":"row","children":[{{"type":"column","align_self":"{name}"}}]}}}}"#
        ))?;
        assert_eq!(
            only_child(&screen)?.layout.align_self,
            Some(expected),
            "{name}"
        );
    }
    Ok(())
}

/// The error of the second child is on the third line, where its key is, in
/// the fifteenth character (two spaces, `{"id": "b", `).
#[test]
fn an_error_in_json_points_at_the_key() -> Result<(), String> {
    let text = "{\"root\": {\"type\": \"row\", \"children\": [\n  \
                {\"type\": \"divider\"},\n  \
                {\"id\": \"b\", \"type\": \"buttn\"}]}}";
    let Err(ScreenLoadError::Schema(errors)) = load_str(text, Format::Json) else {
        return Err("`buttn` is not a component".into());
    };
    let error = errors
        .iter()
        .find(|e| e.path == "root.children[1].type")
        .ok_or_else(|| format!("{errors:?}"))?;
    assert_eq!((error.line, error.column), (Some(3), Some(15)));
    Ok(())
}

/// Two read failures are the same when both the kind and the text are.
#[test]
fn read_failures_are_equal_by_kind_and_text() {
    let failure =
        |kind: ErrorKind, text: &str| ScreenLoadError::Io(Arc::new(Error::new(kind, text)));
    let gone = failure(ErrorKind::NotFound, "a.json");
    assert_eq!(gone, failure(ErrorKind::NotFound, "a.json"));
    assert_ne!(gone, failure(ErrorKind::NotFound, "b.json"));
    assert_ne!(gone, failure(ErrorKind::PermissionDenied, "a.json"));
}

/// Only fields, switches and sliders need a state: the others load without one.
#[test]
fn components_without_a_value_need_no_bind() -> Result<(), String> {
    json(
        r#"{"root":{"type":"column","children":[
            {"type":"row"},
            {"type":"card"},
            {"type":"scroll","children":[{"type":"divider"}]},
            {"type":"button","label":"Save"}]}}"#,
    )?;
    for (kind, needs) in [("text_field", true), ("slider", true), ("divider", false)] {
        let loaded = json(&format!(r#"{{"root":{{"type":"{kind}"}}}}"#));
        let missing = loaded.is_err_and(|e| e.contains("root.bind: missing"));
        assert_eq!(missing, needs, "{kind}");
    }
    Ok(())
}

/// A key that kept its type is reported as kept, whatever its declared value,
/// and is no loss; one that changed type is.
#[test]
fn a_reload_reports_the_keys_that_kept_their_type() -> Result<(), String> {
    let root = r#""root":{"type":"column"}"#;
    let session = Session::new(json(&format!(
        r#"{{"state":{{"name":"Ana","count":1}},{root}}}"#
    ))?);
    let report = session.replace_screen(json(&format!(
        r#"{{"state":{{"name":"Bia","count":2}},{root}}}"#
    ))?);
    assert_eq!(report.kept_bindings, ["count", "name"]);
    assert!(report.retyped_bindings.is_empty(), "{report:?}");
    assert!(!report.has_losses());

    let report = session.replace_screen(json(&format!(
        r#"{{"state":{{"name":"Bia","count":"two"}},{root}}}"#
    ))?);
    assert_eq!(report.kept_bindings, ["name"]);
    assert_eq!(report.retyped_bindings, ["count"]);
    assert!(report.has_losses());
    Ok(())
}
