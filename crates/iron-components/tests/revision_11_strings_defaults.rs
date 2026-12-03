//! The widgets' default texts follow the layout context locale.
//!
//! Rules verified for each widget reachable through the public API:
//! (a) with `CssContext::with_locale(EnUs)` the default text comes out in English;
//! (b) the user-given label (`with_label`) wins over the locale;
//! (c) switching the locale between two layouts updates the text (pt-BR -> en-US -> pt-BR).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{
    Md3InternalWindow, Md3MeterGroup, Md3MotionView, Md3Rating, Md3ScrollToTop, Md3Timeline, Meter,
    MotionController, MotionKind, RatingPrecision, ScrollState, TimelineEvent, WindowControl,
};
use iron_engine_core::core::widget::Widget;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::engine::LayoutEngine;
use iron_engine_core::locale::{Locale, UiStrings};

/// Lays out a widget with the given locale in the context, as the host does.
fn layout_in(w: &mut dyn Widget, locale: Locale) -> Result<(), String> {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(480.0, 800.0).with_locale(locale);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, 480.0, 800.0)
        .map_err(|e| e.to_string())
}

fn en() -> &'static UiStrings {
    UiStrings::of(Locale::EnUs)
}

fn pt() -> &'static UiStrings {
    UiStrings::of(Locale::PtBr)
}

#[test]
fn timeline_default_name_follows_layout_locale() -> Result<(), String> {
    let mut timeline = Md3Timeline::new(vec![TimelineEvent::new("Start")]);
    layout_in(&mut timeline, Locale::EnUs)?;
    assert_eq!(timeline.name, en().timeline_label);
    layout_in(&mut timeline, Locale::PtBr)?;
    assert_eq!(timeline.name, pt().timeline_label);
    layout_in(&mut timeline, Locale::EnUs)?;
    assert_eq!(timeline.name, en().timeline_label);
    layout_in(&mut timeline, Locale::PtBr)?;
    assert_eq!(timeline.name, "Linha do tempo");
    Ok(())
}

#[test]
fn timeline_user_label_wins_over_locale() -> Result<(), String> {
    let mut timeline =
        Md3Timeline::new(vec![TimelineEvent::new("Start")]).with_label("Meu cronograma");
    layout_in(&mut timeline, Locale::EnUs)?;
    assert_eq!(timeline.name, "Meu cronograma");
    Ok(())
}

#[test]
fn meter_group_default_name_follows_layout_locale() -> Result<(), String> {
    let mut group = Md3MeterGroup::new(vec![Meter::new("CPU", 40.0)]);
    layout_in(&mut group, Locale::EnUs)?;
    assert_eq!(group.name, en().meter_group_label);
    layout_in(&mut group, Locale::PtBr)?;
    assert_eq!(group.name, pt().meter_group_label);
    layout_in(&mut group, Locale::EnUs)?;
    assert_eq!(group.name, en().meter_group_label);
    Ok(())
}

#[test]
fn meter_group_user_label_wins_over_locale() -> Result<(), String> {
    let mut group = Md3MeterGroup::new(vec![Meter::new("CPU", 40.0)]).with_label("Recursos");
    layout_in(&mut group, Locale::EnUs)?;
    assert_eq!(group.name, "Recursos");
    Ok(())
}

#[test]
fn scroll_to_top_label_follows_layout_locale() -> Result<(), String> {
    let mut button = Md3ScrollToTop::new(ScrollState::new());
    layout_in(&mut button, Locale::EnUs)?;
    assert_eq!(button.label(), en().back_to_top);
    layout_in(&mut button, Locale::PtBr)?;
    assert_eq!(button.label(), pt().back_to_top);
    layout_in(&mut button, Locale::EnUs)?;
    assert_eq!(button.label(), en().back_to_top);
    Ok(())
}

#[test]
fn window_control_labels_follow_layout_locale() -> Result<(), String> {
    let mut window = Md3InternalWindow::new("Janela", 0.0, 0.0, 320.0, 240.0);
    layout_in(&mut window, Locale::EnUs)?;
    assert_eq!(window.control_label(WindowControl::Close), en().close);
    assert_eq!(window.control_label(WindowControl::Maximize), en().maximize);
    assert_eq!(window.control_label(WindowControl::Minimize), en().minimize);
    layout_in(&mut window, Locale::PtBr)?;
    assert_eq!(window.control_label(WindowControl::Close), pt().close);
    assert_eq!(window.control_label(WindowControl::Maximize), pt().maximize);
    layout_in(&mut window, Locale::EnUs)?;
    assert_eq!(window.control_label(WindowControl::Close), en().close);
    Ok(())
}

#[test]
fn motion_view_status_follows_layout_locale() -> Result<(), String> {
    let mut view = Md3MotionView::new(MotionKind::Spring, MotionController::default());
    layout_in(&mut view, Locale::EnUs)?;
    let status_en = view.status();
    assert!(status_en.contains(en().running), "status: {status_en}");
    assert!(!status_en.contains(pt().running), "status: {status_en}");
    layout_in(&mut view, Locale::PtBr)?;
    let status_pt = view.status();
    assert!(status_pt.contains(pt().running), "status: {status_pt}");
    layout_in(&mut view, Locale::EnUs)?;
    assert!(view.status().contains(en().running));
    Ok(())
}

#[test]
fn rating_value_number_format_follows_layout_locale() -> Result<(), String> {
    // Only the decimal separator follows the locale; the words are still fixed.
    let mut rating = Md3Rating::new("Rating", 2.5).with_precision(RatingPrecision::Half);
    layout_in(&mut rating, Locale::EnUs)?;
    assert!(
        rating.value_text().starts_with("2.5"),
        "{}",
        rating.value_text()
    );
    layout_in(&mut rating, Locale::PtBr)?;
    assert!(
        rating.value_text().starts_with("2,5"),
        "{}",
        rating.value_text()
    );
    layout_in(&mut rating, Locale::EnUs)?;
    assert!(
        rating.value_text().starts_with("2.5"),
        "{}",
        rating.value_text()
    );
    Ok(())
}
