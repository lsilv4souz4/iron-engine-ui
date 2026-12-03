//! Headless tests of hot reload with state (phase 2): `Session::replace_screen`
//! keeps values, focus and the built widgets, and the theme file loader. The
//! tests return `Result` instead of unwrapping (workspace lints).

use super::{load_str, load_theme_str, Format, ScreenLoadError, Session};
use crate::core::interaction::{InteractionManager, WidgetHitBox};
use crate::core::widget::{render_widget_tree, RenderOutput, Widget, WidgetId};
use crate::core::ThemeManager;
use crate::css::CssContext;
use crate::layout::{LayoutEngine, LayoutRect};
use std::collections::HashMap;

const W: f32 = 800.0;
const H: f32 = 600.0;

const SCREEN_V1: &str = r#"{"version":1,
  "state":{"name":"Ana","count":3,"flag":true},
  "root":{"type":"column","children":[
    {"type":"text_field","id":"nameField","label":"Nome","bind":"name"},
    {"type":"text","text":"Total {count}"},
    {"type":"switch","id":"flagSwitch","label":"Sinal","bind":"flag"}]}}"#;

/// `count` renamed to `total`, `flag` changed from bool to text.
const SCREEN_V2: &str = r#"{"version":1,
  "state":{"name":"Ana","total":3,"flag":"sim"},
  "root":{"type":"column","children":[
    {"type":"text_field","id":"nameField","label":"Nome","bind":"name"},
    {"type":"text","text":"Total {total}"},
    {"type":"text_field","id":"flagField","label":"Sinal","bind":"flag"}]}}"#;

pub(super) struct Frame {
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

/// Lays out and renders `root` headlessly (same path as the gallery tests).
pub(super) fn frame(root: &mut Box<dyn Widget>) -> Frame {
    let theme = ThemeManager::default();
    let ctx = CssContext::new(W, H);
    let mut engine = LayoutEngine::new();
    let mut primitives = Vec::new();
    let mut text = Vec::new();
    let mut overlays = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hits = Vec::new();
    let mut boxes = HashMap::new();
    render_widget_tree(
        root,
        &mut engine,
        &ctx,
        &theme,
        W,
        H,
        &mut RenderOutput::new(
            &mut primitives,
            &mut text,
            &mut overlays,
            &mut overlay_text,
            &mut hits,
            &mut boxes,
        ),
    );
    root.update_layout_boxes(&boxes);
    Frame { hits, boxes }
}

fn session(text: &str) -> Result<Session, String> {
    let screen = load_str(text, Format::Json).map_err(|e| e.to_string())?;
    Ok(Session::new(screen))
}

fn node(session: &Session, id: &str) -> Result<WidgetId, String> {
    session
        .node_widget(id)
        .ok_or_else(|| format!("no widget for node {id}"))
}

fn text_of(session: &Session, key: &str) -> Result<String, String> {
    session.get_text(key).map_err(|e| e.to_string())
}

#[test]
fn identical_screen_rebuilds_nothing() -> Result<(), String> {
    let session = session(SCREEN_V1)?;
    let mut root = session.root_widget();
    let _ = frame(&mut root);
    let before = node(&session, "nameField")?;

    let report =
        session.replace_screen(load_str(SCREEN_V1, Format::Json).map_err(|e| e.to_string())?);
    assert!(report.unchanged, "same tree, state and theme: {report:?}");
    assert!(report.kept_nodes.contains(&"nameField".to_owned()));
    assert!(report.removed_nodes.is_empty());

    let _ = frame(&mut root);
    assert_eq!(
        node(&session, "nameField")?,
        before,
        "the DynamicView was not rebuilt, so the widget is the same"
    );
    Ok(())
}

#[test]
fn changed_screen_keeps_kept_values_and_reports_the_diff() -> Result<(), String> {
    let session = session(SCREEN_V1)?;
    let mut root = session.root_widget();
    let _ = frame(&mut root);
    session.set_text("name", "Bia").map_err(|e| e.to_string())?;

    let report =
        session.replace_screen(load_str(SCREEN_V2, Format::Json).map_err(|e| e.to_string())?);
    assert!(!report.unchanged);
    assert!(report.kept_bindings.contains(&"name".to_owned()));
    assert_eq!(report.retyped_bindings, vec!["flag".to_owned()]);
    assert_eq!(report.added_bindings, vec!["total".to_owned()]);
    assert_eq!(report.removed_bindings, vec!["count".to_owned()]);
    assert!(report.has_losses(), "removed and retyped keys are losses");
    assert_eq!(report.removed_nodes, vec!["flagSwitch".to_owned()]);
    assert!(report.kept_nodes.contains(&"nameField".to_owned()));

    assert_eq!(
        text_of(&session, "name")?,
        "Bia",
        "kept key keeps its value"
    );
    assert_eq!(
        text_of(&session, "flag")?,
        "sim",
        "retyped key takes the declared value"
    );
    assert_eq!(session.get_number("total").map_err(|e| e.to_string())?, 3.0);

    let _ = frame(&mut root);
    assert!(session.node_widget("flagField").is_some());
    assert!(session.node_widget("flagSwitch").is_none());
    Ok(())
}

#[test]
fn focus_follows_a_kept_node_across_a_reload() -> Result<(), String> {
    let session = session(SCREEN_V1)?;
    let mut root = session.root_widget();
    let f = frame(&mut root);
    let field = node(&session, "nameField")?;

    let mut mgr = InteractionManager::new();
    mgr.set_keyboard_focus(Some(field), &mut root, &f.boxes);
    let _ = mgr.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(
        crate::core::interaction::focused_widget_hint(),
        Some(field),
        "the layout recorded the focused widget"
    );

    // Same node, new label: the page is rebuilt, the node survives.
    let changed = SCREEN_V1.replace("\"Nome\"", "\"Nome completo\"");
    let report =
        session.replace_screen(load_str(&changed, Format::Json).map_err(|e| e.to_string())?);
    assert_eq!(report.refocused.as_deref(), Some("nameField"));

    let f = frame(&mut root);
    let _ = mgr.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(
        mgr.focused_widget,
        Some(node(&session, "nameField")?),
        "focus is on the rebuilt nameField"
    );
    Ok(())
}

#[test]
fn theme_loads_from_json_and_toml_and_rejects_bad_input() -> Result<(), String> {
    let color = crate::declarative::color_from_text("#336699");
    assert!(color.is_some());

    let json = load_theme_str(r##"{"seed":"#336699","dark":true}"##, Format::Json)
        .map_err(|e| e.to_string())?;
    assert_eq!(json.seed, color);
    assert_eq!(json.dark, Some(true));

    let toml = load_theme_str("seed = \"#336699\"\ndark = true", Format::Toml)
        .map_err(|e| e.to_string())?;
    assert_eq!(toml, json, "both formats give the same theme");

    assert!(matches!(
        load_theme_str("{\"seed\": 5", Format::Json),
        Err(ScreenLoadError::Parse { .. })
    ));
    assert!(matches!(
        load_theme_str(r##"{"seed":"nope"}"##, Format::Json),
        Err(ScreenLoadError::Schema(_))
    ));
    assert!(matches!(
        load_theme_str("seed = ", Format::Toml),
        Err(ScreenLoadError::Parse { .. })
    ));
    Ok(())
}

#[test]
fn hot_reload_is_compiled_out_of_release_and_idle_at_rest() {
    assert_eq!(
        iron_engine_core::core::hot_state::SLOTS_ENABLED,
        cfg!(debug_assertions),
        "dev slots exist only in debug builds"
    );
    // No main window handle in a test: nothing is posted, nothing is saved.
    assert!(!crate::dev::persist_state());
}
