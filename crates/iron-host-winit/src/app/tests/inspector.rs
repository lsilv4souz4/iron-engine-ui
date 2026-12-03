//! In-app inspector (feature `inspector`): zero cost when off,
//! snapshot and highlight when on, pointer picker, pinning and shortcut.

use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button};

fn overlay_texts(app: &WinitApp) -> Vec<String> {
    let (_, _, _, text) = app.frame_commands();
    text.iter().map(|t| t.text.as_str().to_owned()).collect()
}

fn app_with_button() -> (WinitApp, WidgetId) {
    let button = Md3Button::new("Save", ButtonVariant::Filled);
    let id = button.id();
    (WinitApp::new("Inspector", 640, 480).with_root(button), id)
}

#[test]
fn off_builds_no_tree_and_draws_nothing() {
    let (mut app, _) = app_with_button();
    assert!(app.build_main_scene(640, 480));
    assert!(!app.inspector_enabled());
    assert!(app.accessibility_tree.is_none(), "no listener, no tree");
    assert!(app.inspector_snapshot().nodes.is_empty());
    assert!(!overlay_texts(&app)
        .iter()
        .any(|t| t.starts_with("Inspector")));
}

#[test]
fn on_snapshots_highlights_and_shows_panel() -> Result<(), &'static str> {
    let (mut app, id) = app_with_button();
    app.set_inspector_enabled(true);
    assert!(app.build_main_scene(640, 480));
    assert!(!app.inspector_snapshot().nodes.is_empty());
    let texts = overlay_texts(&app);
    assert!(
        texts.iter().any(|t| t.starts_with("Inspector")),
        "{texts:?}"
    );

    let rect = app.widget_rect(id).ok_or("the button has no rectangle")?;
    let center = LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    app.pointer_moved(center);
    assert!(app.build_main_scene(640, 480));
    let target = app.inspector_target();
    let node = target
        .and_then(|t| app.inspector_snapshot().find(t))
        .ok_or("nothing under the cursor")?;
    assert_eq!(node.label.as_deref(), Some("Save"));
    let texts = overlay_texts(&app);
    assert!(
        texts.iter().any(|t| t.contains("\"Save\"")),
        "the panel describes the node: {texts:?}"
    );
    // The highlight has exactly the rectangle of the node.
    let (_, _, overlay, _) = app.frame_commands();
    let b = node.bounds;
    assert!(
        overlay
            .iter()
            .any(|i| i.bounds == [b.x, b.y, b.width.max(1.0), b.height.max(1.0)]),
        "the node highlight is missing"
    );
    Ok(())
}

#[test]
fn pin_holds_the_node_and_shortcut_turns_off() -> Result<(), &'static str> {
    let (mut app, id) = app_with_button();
    app.set_inspector_enabled(true);
    app.build_main_scene(640, 480);
    let rect = app.widget_rect(id).ok_or("the button has no rectangle")?;
    app.pointer_moved(LogicalPoint::new(rect.x + 2.0, rect.y + 2.0));
    app.build_main_scene(640, 480);
    let held = app.inspector_target();
    assert!(held.is_some());

    app.ctrl_pressed = true;
    app.shift_pressed = true;
    assert!(app.inspector_shortcut(&winit::keyboard::Key::Character("P".into())));
    app.pointer_moved(LogicalPoint::new(630.0, 470.0));
    app.build_main_scene(640, 480);
    assert_eq!(
        app.inspector_target(),
        held,
        "pinned does not follow the cursor"
    );
    assert!(overlay_texts(&app).iter().any(|t| t.contains("pinned")));

    assert!(app.inspector_shortcut(&winit::keyboard::Key::Character("i".into())));
    assert!(!app.inspector_enabled());
    assert_eq!(app.inspector_target(), None);
    app.build_main_scene(640, 480);
    assert!(
        app.accessibility_tree.is_none(),
        "switched off goes back to zero cost"
    );

    app.shift_pressed = false;
    assert!(!app.inspector_shortcut(&winit::keyboard::Key::Character("i".into())));
    Ok(())
}

fn app_with_row() -> (WinitApp, [WidgetId; 3]) {
    let a = Md3Button::new("Open", ButtonVariant::Filled);
    let b = Md3Button::new("Close", ButtonVariant::Filled);
    let ids = [a.id(), b.id()];
    let row = iron_engine_core::core::FlexContainer::row()
        .with_child(a)
        .with_child(b);
    let root = row.id();
    let app = WinitApp::new("Inspector", 640, 480)
        .with_diagnostics(UiDiagnostics::new(64))
        .with_root(row);
    (app, [root, ids[0], ids[1]])
}

#[test]
fn widget_tree_includes_containers_and_arrows_navigate() -> Result<(), &'static str> {
    let (mut app, [root, a, b]) = app_with_row();
    app.set_inspector_enabled(true);
    app.build_main_scene(640, 480);
    let rows = &app.inspector_widgets().rows;
    assert_eq!(
        rows.first().map(|r| (r.id, r.type_name)),
        Some((root.0, "FlexContainer"))
    );
    assert!(rows
        .iter()
        .any(|r| r.id == a.0 && r.type_name == "Md3Button"));

    app.ctrl_pressed = true;
    app.shift_pressed = true;
    app.inspector_select(Some(root.0));
    let key = |k| winit::keyboard::Key::Named(k);
    use winit::keyboard::NamedKey as K;
    assert!(app.inspector_shortcut(&key(K::ArrowDown)));
    assert_eq!(app.inspector_target(), Some(a.0), "baixo: primeiro filho");
    assert!(app.inspector_shortcut(&key(K::ArrowRight)));
    assert_eq!(app.inspector_target(), Some(b.0), "right: next sibling");
    assert!(app.inspector_shortcut(&key(K::ArrowRight)));
    assert_eq!(app.inspector_target(), Some(a.0), "wraps around");
    assert!(app.inspector_shortcut(&key(K::ArrowUp)));
    assert_eq!(app.inspector_target(), Some(root.0), "cima: pai");

    // The container has no semantic node, but the panel describes it.
    app.build_main_scene(640, 480);
    let panel = app.inspector_panel_text();
    assert!(
        panel.iter().any(|l| l.starts_with("FlexContainer #")),
        "{panel:?}"
    );
    Ok(())
}

#[test]
fn panels_switch_with_m() {
    let (mut app, [_, a, _]) = app_with_row();
    app.set_inspector_enabled(true);
    app.build_main_scene(640, 480);
    app.inspector_select(Some(a.0));
    app.ctrl_pressed = true;
    app.shift_pressed = true;
    let m = winit::keyboard::Key::Character("m".into());

    assert!(app.inspector_shortcut(&m));
    assert_eq!(app.inspector_panel(), InspectorPanel::Tree);
    app.build_main_scene(640, 480);
    let panel = app.inspector_panel_text();
    assert!(
        panel
            .iter()
            .any(|l| l.starts_with("▸") && l.contains("Md3Button")),
        "{panel:?}"
    );

    assert!(app.inspector_shortcut(&m));
    assert_eq!(app.inspector_panel(), InspectorPanel::Performance);
    app.build_main_scene(640, 480);
    app.build_main_scene(640, 480);
    let panel = app.inspector_panel_text();
    assert!(panel.iter().any(|l| l.contains("frames")), "{panel:?}");
    assert!(panel.iter().any(|l| l.contains("repainted")), "{panel:?}");

    assert!(app.inspector_shortcut(&m));
    assert_eq!(app.inspector_panel(), InspectorPanel::Elements);
}

#[test]
fn layers_draw_boxes_focus_and_repaint() {
    let (mut app, _) = app_with_row();
    app.set_inspector_enabled(true);
    app.build_main_scene(640, 480);
    let count = |app: &WinitApp| app.frame_commands().2.len();
    let base = count(&app);

    app.set_inspector_overlay(InspectorOverlay::LayoutBoxes);
    app.build_main_scene(640, 480);
    let positioned = app
        .inspector_widgets()
        .rows
        .iter()
        .filter(|r| r.bounds.is_some_and(|b| b.width > 0.0 && b.height > 0.0))
        .count();
    assert!(positioned >= 3);
    assert!(
        count(&app) >= base + positioned,
        "one box per placed widget"
    );

    app.set_inspector_overlay(InspectorOverlay::FocusOrder);
    app.build_main_scene(640, 480);
    let texts = overlay_texts(&app);
    assert!(
        texts.iter().any(|t| t == "1") && texts.iter().any(|t| t == "2"),
        "{texts:?}"
    );

    // The first frame generated everything; a frame without change repaints nothing.
    app.set_inspector_overlay(InspectorOverlay::Repaint);
    app.build_main_scene(640, 480);
    let after_change = app.inspector_repainted().len();
    app.build_main_scene(640, 480);
    assert!(
        app.inspector_repainted().len() <= after_change,
        "without changes, the repaint does not grow"
    );

    // Buttons of the default theme pass AA contrast.
    app.set_inspector_overlay(InspectorOverlay::Contrast);
    app.build_main_scene(640, 480);
    let issues: Vec<String> = app
        .inspector_contrast()
        .iter()
        .map(|i| format!("{:?} {:.2}", i.sample.text, i.ratio))
        .collect();
    assert!(
        !issues
            .iter()
            .any(|i| i.contains("Open") || i.contains("Close")),
        "false contrast positive: {issues:?}"
    );
}

#[test]
fn repaint_shows_only_what_changed() -> Result<(), &'static str> {
    let (mut app, [_, a, b]) = app_with_row();
    app.set_inspector_enabled(true);
    app.build_main_scene(640, 480);
    let first: Vec<u64> = app.inspector_repainted().to_vec();
    assert!(
        first.contains(&a.0) && first.contains(&b.0),
        "the first frame generates everything: {first:?}"
    );

    app.build_main_scene(640, 480);
    let idle: Vec<u64> = app.inspector_repainted().to_vec();
    assert!(
        !idle.contains(&a.0) && !idle.contains(&b.0),
        "frame without changes: {idle:?}"
    );

    let rect = app.widget_rect(a).ok_or("no rectangle")?;
    app.pointer_moved(LogicalPoint::new(
        rect.x + rect.width / 2.0,
        rect.y + rect.height / 2.0,
    ));
    // In the first frame after the cursor enters, the neighbor also
    // repaints once; after that only the button under the cursor, while it animates.
    let mut now = crate::HostInstant::now();
    let mut log = Vec::new();
    for _ in 0..4 {
        now += std::time::Duration::from_millis(16);
        app.step_frame_with_now(now);
        app.build_main_scene(640, 480);
        let r = app.inspector_repainted();
        log.push((r.contains(&a.0), r.contains(&b.0)));
    }
    assert!(
        log.iter().all(|(a, _)| *a),
        "the button under the cursor animates: {log:?}"
    );
    assert!(
        log.iter().skip(1).all(|(_, b)| !*b),
        "after the first frame the neighbour does not repaint: {log:?}"
    );
    Ok(())
}
