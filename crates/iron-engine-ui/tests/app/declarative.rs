//! Declarative screens (JSON/TOML), validation, session state, events,
//! navigation and theme.
use crate::support::{A11yQuery, Frame};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::declarative::{load_str, EventKind, Format, ScreenLoadError, Session};
use std::cell::RefCell;
use std::rc::Rc;

const FORM: &str = r##"{
  "version": 1, "title": "Sign-up",
  "theme": {"seed": "#386A20", "variant": "vibrant", "dark": true},
  "state": {"name": "", "agree": false, "volume": 40},
  "pages": [
    {"id": "home", "root": {"type": "column", "children": [
      {"type": "text", "text": "Hello, {name}!"},
      {"type": "text_field", "id": "name", "label": "Name", "bind": "name", "on_submit": "save"},
      {"type": "switch", "label": "Accepted", "bind": "agree", "on_change": "agree_changed"},
      {"type": "slider", "label": "Volume", "bind": "volume", "min": 0, "max": 100},
      {"type": "button", "id": "save", "label": "Save", "on_click": "save"},
      {"type": "button", "id": "go", "label": "Settings", "on_click": "navigate:settings"}
    ]}},
    {"id": "settings", "root": {"type": "checkbox", "bind": "agree", "label": "x"}}
  ]
}"##;

fn session() -> Result<Session, String> {
    load_str(FORM, Format::Json)
        .map(Session::new)
        .map_err(|e| e.to_string())
}

#[test]
fn values_round_trip_without_change_events() -> Result<(), String> {
    let s = session()?;
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    s.set_handler(move |e| sink.borrow_mut().push(e.clone()));
    assert_eq!(s.set_text("name", "Ana"), Ok(()));
    assert_eq!(s.get_text("name").as_deref(), Ok("Ana"));
    assert_eq!(s.set_bool("agree", true), Ok(()));
    assert_eq!(s.get_bool("agree"), Ok(true));
    assert_eq!(s.set_number("volume", 75.0), Ok(()));
    assert_eq!(s.get_number("volume"), Ok(75.0));
    assert!(s.set_bool("name", true).is_err());
    assert!(s.get_text("missing").is_err());
    assert!(events.borrow().is_empty(), "set_* never raises change");
    Ok(())
}

#[test]
fn click_and_navigation_events() -> Result<(), String> {
    let s = session()?;
    let _root = s.root_widget();
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    let inner = s.clone();
    s.set_handler(move |e| {
        sink.borrow_mut()
            .push((e.kind, e.source.clone(), e.action.clone()));
        // Re-entrancy: the handler may call back into the session.
        if e.action == "save" {
            let _ = inner.set_text("name", "salvo");
        }
    });
    assert_eq!(s.activate("save"), Ok(()));
    assert_eq!(s.get_text("name").as_deref(), Ok("salvo"));
    assert_eq!(s.activate("go"), Ok(()));
    assert_eq!(s.current_page(), "settings");
    assert!(s.activate("nope").is_err());
    assert!(s.navigate("nope").is_err());
    let got = events.borrow().clone();
    assert_eq!(got[0], (EventKind::Click, "save".into(), "save".into()));
    assert_eq!(got[1].0, EventKind::Navigate);
    assert_eq!(
        got[2],
        (EventKind::Click, "go".into(), "navigate:settings".into())
    );
    Ok(())
}

#[test]
fn schema_errors_are_collected_with_paths() -> Result<(), String> {
    let bad = r#"{"state":{"n":1},"pages":[{"id":"a","root":{"type":"column","children":[
        {"type":"switch","bind":"n"},
        {"type":"buttn"},
        {"type":"button","label":"x","on_click":"navigate:zz","colour":1}
    ]}}]}"#;
    let Err(ScreenLoadError::Schema(errors)) = load_str(bad, Format::Json) else {
        return Err("must fail validation".into());
    };
    let text: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert!(
        text.iter()
            .any(|e| e.contains("children[1].type") && e.contains("buttn")),
        "{text:?}"
    );
    assert!(
        text.iter().any(|e| e.contains("children[2].colour")),
        "{text:?}"
    );
    assert!(text.iter().any(|e| e.contains("needs bool")), "{text:?}");
    assert!(
        text.iter().any(|e| e.contains("unknown page `zz`")),
        "{text:?}"
    );
    let Err(ScreenLoadError::Parse { line, .. }) = load_str("{\n\"a\": }", Format::Json) else {
        return Err("must fail parsing".into());
    };
    assert_eq!(line, 2);
    Ok(())
}

#[test]
fn toml_and_json_give_the_same_screen() -> Result<(), String> {
    let toml = r##"
version = 1
title = "Sign-up"
[theme]
seed = "#386A20"
[state]
name = "Ana"
[[pages]]
id = "home"
[pages.root]
type = "column"
children = [ { type = "text", bind = "name" }, { type = "button", id = "b", label = "Ok", on_click = "ok" } ]
"##;
    let json = r##"{"version":1,"title":"Sign-up","theme":{"seed":"#386A20"},"state":{"name":"Ana"},
      "pages":[{"id":"home","root":{"type":"column","children":[{"type":"text","bind":"name"},
      {"type":"button","id":"b","label":"Ok","on_click":"ok"}]}}]}"##;
    assert_eq!(load_str(toml, Format::Toml), load_str(json, Format::Json));
    Ok(())
}

#[test]
fn theme_spec_and_hot_swap() -> Result<(), String> {
    let s = session()?;
    let config = s.design_config(Default::default());
    assert!(config.dark);
    assert_eq!(config.seed.0, 0xFF38_6A20);
    assert!(s
        .update_theme(|t| t.preset = Some("no-such".into()))
        .is_err());
    assert_eq!(s.update_theme(|t| t.dark = Some(false)), Ok(()));
    assert!(!s.design_config(Default::default()).dark);
    // Reload keeps values of keys with the same type.
    let _ = s.set_text("name", "kept");
    let Ok(next) = load_str(
        r#"{"state":{"name":"x","extra":true},"root":{"type":"text","bind":"name"}}"#,
        Format::Json,
    ) else {
        return Err("unexpected success".into());
    };
    s.replace_screen(next);
    assert_eq!(s.get_text("name").as_deref(), Ok("kept"));
    assert_eq!(s.get_bool("extra"), Ok(true));
    assert_eq!(s.current_page(), "main");
    Ok(())
}

// The "id" of a widget in a JSON screen is its test tag, so the
// selector `@id` finds it (the same tag a widget built in code gets).

fn one_page(children: &str) -> String {
    format!(
        r#"{{"version": 1, "title": "T", "pages": [{{"id": "home", "root": {{"type": "column", "children": [{children}]}}}}]}}"#
    )
}

/// Role and label of the nodes `selector` finds in the drawn screen, in tree order.
fn found_nodes(
    json: &str,
    selector: &str,
) -> Result<Vec<(AccessibilityRole, Option<String>)>, String> {
    let s = Session::new(load_str(json, Format::Json).map_err(|e| e.to_string())?);
    let mut root = s.root_widget();
    let frame = Frame::draw(&mut root, 480.0, 800.0);
    let query = A11yQuery::of_frame(root.as_ref(), &frame);
    let nodes = query.select(selector).map_err(|e| e.to_string())?;
    Ok(nodes.iter().map(|n| (n.role, n.label.clone())).collect())
}

#[test]
fn a_json_button_with_an_id_is_found_by_its_test_tag() -> Result<(), String> {
    let json = one_page(r#"{"type": "button", "id": "save", "label": "Save", "on_click": "save"}"#);
    assert_eq!(
        found_nodes(&json, "@save")?,
        vec![(AccessibilityRole::Button, Some("Save".to_owned()))]
    );
    Ok(())
}

#[test]
fn a_repeated_json_id_is_refused_when_the_screen_loads() -> Result<(), String> {
    let json = one_page(concat!(
        r#"{"type": "button", "id": "save", "label": "One"},"#,
        r#"{"type": "button", "id": "save", "label": "Dois"}"#
    ));
    let err = load_str(&json, Format::Json).err().map(|e| e.to_string());
    assert!(err.is_some_and(|e| e.contains("duplicate id `save`")));
    Ok(())
}

#[test]
fn an_empty_json_id_is_refused_when_the_screen_loads() -> Result<(), String> {
    let json = one_page(r#"{"type": "button", "id": "", "label": "Sem id"}"#);
    let err = load_str(&json, Format::Json).err().map(|e| e.to_string());
    assert!(err.is_some_and(|e| e.contains("ASCII letters")));
    assert!(iron_engine_ui::core::test_tag::widgets_tagged("").is_empty());
    Ok(())
}
