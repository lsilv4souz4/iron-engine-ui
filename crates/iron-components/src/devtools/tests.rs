#![allow(clippy::unwrap_used)]

use super::theme_export::{export_css, export_json, export_rust, ThemeSpec};
use super::*;
use crate::widgets::Md3Text;
use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::layout::engine::LayoutBoxes;
use md3_design::color::{ContrastLevel, Variant};

fn key(key_code: u32, shift: bool, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift,
        ctrl,
        alt: false,
    })
}

fn app() -> (Md3Inspector, LayoutBoxes) {
    let a = Md3Text::new("a");
    let b = Md3Text::new("b");
    let mut boxes = LayoutBoxes::default();
    boxes.insert(a.id(), LayoutRect::new(10.0, 10.0, 50.0, 20.0));
    boxes.insert(b.id(), LayoutRect::new(10.0, 40.0, 50.0, 20.0));
    let root = FlexContainer::col().with_child(a).with_child(b);
    boxes.insert(root.id(), LayoutRect::new(0.0, 0.0, 100.0, 100.0));
    (Md3Inspector::new(root), boxes)
}

#[test]
fn closed_inspector_is_transparent() {
    let (inspector, _) = app();
    assert!(!inspector.is_open());
    assert!(inspector.rows().is_empty());
    assert_eq!(inspector.children().len(), 2);
}

#[test]
fn f12_and_ctrl_shift_i_toggle_and_snapshot_tree() {
    let (mut inspector, boxes) = app();
    let r = inspector.handle_global_shortcut(&key(KEY_F12, false, false), &boxes);
    assert_eq!(r, EventResponse::Consumed);
    assert!(inspector.is_open());
    assert_eq!(inspector.rows().len(), 3);
    assert_eq!(inspector.rows()[1].depth, 1);
    assert_eq!(inspector.rows()[1].type_name, "Md3Text");
    let root = &inspector.rows()[0];
    assert_eq!(root.padding(), Some([10.0, 10.0, 40.0, 40.0]));
    inspector.handle_global_shortcut(&key(KEY_I, true, true), &boxes);
    assert!(!inspector.is_open());
}

#[test]
fn f8_selects_and_f9_switches_panel() {
    let (mut inspector, boxes) = app();
    inspector.toggle(&boxes);
    inspector.handle_global_shortcut(&key(KEY_F8, false, false), &boxes);
    assert_eq!(inspector.selected().map(|r| r.type_name), Some("Md3Text"));
    inspector.handle_global_shortcut(&key(KEY_F8, true, false), &boxes);
    assert_eq!(inspector.selected().map(|r| r.depth), Some(0));
    inspector.handle_global_shortcut(&key(KEY_F9, true, false), &boxes);
    assert_eq!(inspector.panel(), Some(InspectorPanel::Performance));
    assert!(!inspector.tick_idle());
    inspector.handle_global_shortcut(&key(KEY_F9, false, false), &boxes);
    assert_eq!(inspector.panel(), Some(InspectorPanel::Tree));
}

#[test]
fn every_panel_renders_text_when_open_and_nothing_when_closed() {
    let (mut inspector, boxes) = app();
    let theme = ThemeManager::default();
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut text = Vec::new();
    inspector.render_overlay_text(rect, rect, &theme, &mut text);
    assert!(text.is_empty());
    inspector.toggle(&boxes);
    for _ in InspectorPanel::ALL {
        text.clear();
        inspector.render_overlay_text(rect, rect, &theme, &mut text);
        assert!(text.len() >= 3);
        inspector.panel_step(1);
    }
    let mut prims = Vec::new();
    inspector.render_overlay(rect, rect, &theme, &mut prims);
    assert!(!prims.is_empty());
}

fn open_animations() -> (Md3Inspector, LayoutBoxes) {
    let (mut inspector, boxes) = app();
    inspector.toggle(&boxes);
    while inspector.panel() != Some(InspectorPanel::Animations) {
        inspector.panel_step(1);
    }
    (inspector, boxes)
}

fn scope_with_timeline() -> (
    iron_controls::animate::MotionScope,
    iron_controls::animate::MotionValue<f32>,
) {
    use md3_design::motion::{At, Ease, Timeline};
    let value = iron_controls::animate::MotionValue::new(0.0f32);
    let scope = iron_controls::animate::MotionScope::new();
    let mut line = Timeline::new().with_paused(true).with(
        value
            .from_to(0.0, 100.0)
            .with_duration(2.0)
            .with_ease(Ease::linear()),
        At::End,
    );
    line.label("meio", 1.0);
    line.label("fim", 2.0);
    scope.add_named("linha", line);
    scope.tick(1.0 / 60.0);
    (scope, value)
}

#[test]
fn animations_panel_lists_and_drives_by_keyboard() {
    let (scope, value) = scope_with_timeline();
    let (mut inspector, boxes) = open_animations();
    assert_eq!(inspector.animations().len(), 1);
    assert_eq!(inspector.selected_animation().unwrap().name, "linha");

    inspector.handle_global_shortcut(&key(KEY_F4, false, false), &boxes);
    assert_eq!(value.get(), 5.0, "5% of the length forward");
    inspector.handle_global_shortcut(&key(KEY_F4, true, false), &boxes);
    assert_eq!(value.get(), 0.0, "and back");
    inspector.handle_global_shortcut(&key(KEY_F6, false, false), &boxes);
    assert_eq!(value.get(), 50.0, "next label");
    inspector.handle_global_shortcut(&key(KEY_F6, false, false), &boxes);
    assert_eq!(value.get(), 100.0, "next label");
    inspector.handle_global_shortcut(&key(KEY_F7, false, false), &boxes);
    assert_eq!(inspector.selected_animation().unwrap().speed, 1.5);
    inspector.handle_global_shortcut(&key(KEY_F5, false, false), &boxes);
    assert_ne!(
        inspector.selected_animation().unwrap().state,
        AnimationState::Paused
    );
    inspector.handle_global_shortcut(&key(KEY_F3, false, false), &boxes);
    assert!(animations_paused());
    inspector.handle_global_shortcut(&key(KEY_F3, false, false), &boxes);
    assert!(!animations_paused());
    drop(scope);
}

#[test]
fn animations_panel_scrubs_with_the_pointer_and_draws_the_bar() {
    let (_scope, value) = scope_with_timeline();
    let (mut inspector, _) = open_animations();
    let theme = ThemeManager::default();
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
    inspector.collect_overlay_hit_boxes(rect, rect, &mut hits, &mut boxes);
    let hit = hits.iter().find(|h| h.z_layer == u32::MAX).unwrap().clone();
    let at = |f: f32| hit.rect.x + hit.rect.width * f;
    let y = hit.rect.y + 1.0;
    inspector.dispatch_event_to_target(
        hit.id,
        &DomEvent::new(DomEventKind::PointerDown {
            x: at(0.5),
            y,
            button: 0,
        }),
        rect,
    );
    assert_eq!(value.get(), 50.0);
    assert_eq!(inspector.active_capture_widget(), Some(hit.id));
    inspector.dispatch_event_to_target(
        hit.id,
        &DomEvent::new(DomEventKind::PointerMove { x: at(0.25), y }),
        rect,
    );
    assert_eq!(value.get(), 25.0);
    inspector.dispatch_event_to_target(
        hit.id,
        &DomEvent::new(DomEventKind::PointerUp {
            x: at(0.25),
            y,
            button: 0,
        }),
        rect,
    );
    assert_eq!(inspector.active_capture_widget(), None);
    inspector.dispatch_event_to_target(
        hit.id,
        &DomEvent::new(DomEventKind::PointerMove { x: at(1.0), y }),
        rect,
    );
    assert_eq!(value.get(), 25.0, "a move without the button does nothing");

    let mut prims = Vec::new();
    inspector.render_overlay(rect, rect, &theme, &mut prims);
    let filled = prims.iter().find(|p| {
        p.bounds[1] == hit.rect.y && p.bounds[2] < hit.rect.width * 0.26 && p.bounds[2] > 1.0
    });
    assert!(filled.is_some(), "the played part of the bar is drawn");
    let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
    inspector.panel_step(1);
    inspector.collect_overlay_hit_boxes(rect, rect, &mut hits, &mut boxes);
    assert!(
        hits.iter().all(|h| h.z_layer != u32::MAX),
        "only on its panel"
    );
}

#[test]
fn animations_panel_never_keeps_frames_going() {
    let (_scope, _value) = scope_with_timeline();
    let (mut inspector, _) = open_animations();
    assert!(!inspector.tick(1.0 / 60.0));
}

#[test]
fn theme_exports_cover_code_css_and_json() {
    let spec = ThemeSpec {
        seed: md3_design::color::Argb(0xFF6750A4),
        variant: Variant::Vibrant,
        contrast: ContrastLevel::High,
        dark: true,
    };
    assert!(export_rust(&spec).contains("Variant::Vibrant"));
    assert!(export_css(&spec).contains("--md-sys-color-on-primary-container:"));
    let json = export_json(&spec);
    assert!(json.contains("\"seed\": \"#6750A4\"") && json.contains("\"outline\""));
}
