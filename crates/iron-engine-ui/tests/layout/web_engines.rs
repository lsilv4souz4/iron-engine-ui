//! # Unit Tests of the Web Engines (HTML5, CSS, JS Runtime)

use iron_engine_ui::css::{
    CssColorEngine, CssContext, CssValue, CssVarRegistry, FlexDivStyle, MediaQuery,
};
use iron_engine_ui::html5::{Html5FormValidator, TopLayerKind, TopLayerManager};
use iron_engine_ui::js::{
    DomEvent, DomEventKind, EventPhase, HistoryRouter, IntersectionObserverEntry, WebStorage,
};
use md3_design::color::Argb;
use md3_design::tokens::WindowSizeClass;

#[test]
fn test_css_math_and_clamp() {
    let ctx = CssContext::new(1200.0, 800.0);
    let clamp_val = CssValue::Clamp {
        min: Box::new(CssValue::Px(100.0)),
        preferred: Box::new(CssValue::Vw(10.0)), // 10% of 1200 = 120
        max: Box::new(CssValue::Px(200.0)),
    };
    assert_eq!(clamp_val.resolve_px(&ctx), Some(120.0));

    let clamped_min = CssValue::Clamp {
        min: Box::new(CssValue::Px(150.0)),
        preferred: Box::new(CssValue::Vw(10.0)), // 120 -> clamp to 150
        max: Box::new(CssValue::Px(200.0)),
    };
    assert_eq!(clamped_min.resolve_px(&ctx), Some(150.0));
}

#[test]
fn test_flex_div_to_layout_style() {
    let ctx = CssContext::new(1000.0, 600.0);
    let flex_div = FlexDivStyle::row()
        .with_gap(16.0)
        .with_padding_all(12.0)
        .with_flex_grow(1.0);

    let layout_style = flex_div.to_layout_style(&ctx);
    assert_eq!(layout_style.display, iron_engine_ui::layout::Display::Flex);
    assert_eq!(
        layout_style.box_sizing,
        iron_engine_ui::layout::BoxSizing::BorderBox
    );
    assert_eq!(
        layout_style.flex_direction,
        iron_engine_ui::layout::FlexDirection::Row
    );
    assert_eq!(layout_style.flex_grow, 1.0);
}

#[test]
fn test_css_color_mix_hct_and_wcag() {
    let red = Argb::from_rgb(255, 0, 0);
    let blue = Argb::from_rgb(0, 0, 255);
    let mixed = CssColorEngine::color_mix_hct(red, blue, 0.5);
    assert_ne!(mixed, red);
    assert_ne!(mixed, blue);

    let white = Argb::WHITE;
    let black = Argb::BLACK;
    let contrast = CssColorEngine::contrast_ratio_wcag(black, white);
    assert!(contrast >= 20.0); // 21:1 WCAG
}

#[test]
fn test_css_variables_registry() {
    let mut reg = CssVarRegistry::new();
    reg.set("--custom-gap", "24px");
    assert_eq!(reg.resolve_var("var(--custom-gap)", None), Some("24px"));
    assert_eq!(reg.resolve_var("var(--missing, 8px)", None), Some("8px"));
    assert!(reg.get("--md-sys-color-primary").is_some());
}

#[test]
fn test_media_queries() {
    let ctx = CssContext::new(1280.0, 720.0);
    let q_large = MediaQuery::WindowSizeClass(WindowSizeClass::Large);
    assert!(q_large.matches(&ctx, false, false));

    let q_portrait = MediaQuery::OrientationPortrait;
    assert!(!q_portrait.matches(&ctx, false, false));
}

#[test]
fn test_html5_validation_api() {
    let (valid_state, _) = Html5FormValidator::validate_email("user@example.com", true);
    assert!(valid_state.valid());

    let (invalid_state, err_msg) = Html5FormValidator::validate_email("not-an-email", true);
    assert!(!invalid_state.valid());
    assert!(invalid_state.type_mismatch);
    assert!(err_msg.is_some());

    let (num_state, _) = Html5FormValidator::validate_number(15.0, Some(0.0), Some(10.0), None);
    assert!(!num_state.valid());
    assert!(num_state.range_overflow);
}

#[test]
fn test_html5_top_layer_stack() {
    let mut mgr = TopLayerManager::new();
    assert!(mgr.is_empty());
    let _id1 = mgr.push(TopLayerKind::PopoverAuto, false);
    let id2 = mgr.push(TopLayerKind::ModalDialog, true);
    assert_eq!(mgr.len(), 2);

    assert_eq!(mgr.top().map(|e| e.id), Some(id2));

    mgr.light_dismiss_all_auto();
    assert_eq!(mgr.len(), 1);
    assert_eq!(mgr.top().map(|e| e.id), Some(id2));

    mgr.remove(id2);
    assert!(mgr.is_empty());
}

#[test]
fn test_js_events_and_propagation() {
    let mut evt = DomEvent::new(DomEventKind::Click);
    evt.phase = EventPhase::Capturing;
    assert!(!evt.propagation_stopped);
    evt.stop_propagation();
    assert!(evt.propagation_stopped);
}

#[test]
fn test_js_intersection_observer() {
    // Element from y=100 to y=200, Viewport visible from y=150 to y=300
    let entry = IntersectionObserverEntry::compute(1, 100.0, 200.0, 150.0, 300.0);
    assert!(entry.is_intersecting);
    assert!((entry.intersection_ratio - 0.5).abs() < 1e-3);
}

#[test]
fn test_history_router_and_storage() {
    let mut router = HistoryRouter::new("/home");
    assert_eq!(router.current(), "/home");
    router.push_state("/components");
    assert_eq!(router.current(), "/components");
    assert!(router.back());
    assert_eq!(router.current(), "/home");
    assert!(router.forward());
    assert_eq!(router.current(), "/components");

    let mut storage = WebStorage::new();
    storage.set_item("theme", "dark");
    assert_eq!(storage.get_item("theme"), Some("dark"));
}
