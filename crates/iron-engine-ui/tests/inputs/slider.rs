//! Dedicated tests: `Md3Slider` and `Md3RangeSlider`.
//! Covers arrows, Home/End/PageUp, accessibility role and value, and rest.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3RangeSlider, Md3Slider};

/// Comparison with tolerance for decimal steps.
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn slider_arrows_step_and_clamp() -> Result<(), String> {
    let mut s = Md3Slider::new("Volume", 0.0, 10.0, 5.0);
    let rect = std_layout(&mut s, 300.0)?;
    // Default keyboard step: 1% of the range (0.1 in 0..10).
    s.handle_event(&key(RIGHT), rect);
    assert!(near(s.value(), 5.1), "Direita aumenta: {}", s.value());
    s.handle_event(&key(LEFT), rect);
    s.handle_event(&key(LEFT), rect);
    assert!(near(s.value(), 4.9), "Esquerda diminui: {}", s.value());
    Ok(())
}

#[test]
fn slider_home_end_and_page_keys_jump() -> Result<(), String> {
    let mut s = Md3Slider::new("Volume", 0.0, 100.0, 50.0);
    let rect = std_layout(&mut s, 300.0)?;
    s.handle_event(&key(END), rect);
    assert_eq!(s.value(), 100.0, "End goes to the maximum");
    s.handle_event(&key(HOME), rect);
    assert_eq!(s.value(), 0.0, "Home goes to the minimum");
    s.handle_event(&key(PAGE_UP), rect);
    assert!(s.value() > 0.0, "PageUp advances");
    Ok(())
}

#[test]
fn slider_publishes_slider_role_value_and_range() -> Result<(), String> {
    let mut s = Md3Slider::new("Brilho", 0.0, 10.0, 4.0);
    let rect = std_layout(&mut s, 300.0)?;
    let q = A11yQuery::of_widget(&s, rect);
    let node = q
        .by_role(AccessibilityRole::Slider)
        .first()
        .copied()
        .ok_or("no Slider node")?;
    assert_eq!(node.label.as_deref(), Some("Brilho"));
    let range = node.range.ok_or("no range")?;
    assert_eq!((range.value, range.min, range.max), (4.0, 0.0, 10.0));
    assert!(node.value.is_some(), "the formatted value is published");
    q.assert_tree_valid()?;
    Ok(())
}

#[test]
fn disabled_slider_ignores_keys() -> Result<(), String> {
    let mut s = Md3Slider::new("Volume", 0.0, 10.0, 5.0).with_disabled(true);
    let rect = std_layout(&mut s, 300.0)?;
    s.handle_event(&key(RIGHT), rect);
    assert_eq!(s.value(), 5.0, "disabled does not change");
    let q = A11yQuery::of_widget(&s, rect);
    let node = q
        .by_role(AccessibilityRole::Slider)
        .first()
        .copied()
        .ok_or("no Slider node")?;
    assert!(node.is_disabled);
    Ok(())
}

#[test]
fn slider_is_idle_after_first_draw() -> Result<(), String> {
    let mut s = Md3Slider::new("Volume", 0.0, 10.0, 5.0);
    let rect = std_layout(&mut s, 300.0)?;
    assert_idle(&mut s, rect)
}

#[test]
fn range_slider_arrows_move_active_thumb_and_publish_two_thumbs() -> Result<(), String> {
    let mut r = Md3RangeSlider::new("Faixa", 0.0, 10.0, (2.0, 8.0));
    let rect = std_layout(&mut r, 300.0)?;
    r.handle_event(&key(RIGHT), rect);
    let (a, b) = r.values();
    assert!(
        near(a, 2.1) && near(b, 8.0),
        "the active thumb (start) advances: {a}"
    );
    r.handle_event(&key(LEFT), rect);
    let (a, b) = r.values();
    assert!(near(a, 2.0) && near(b, 8.0), "Esquerda volta: {a}");
    let q = A11yQuery::of_widget(&r, rect);
    assert_eq!(q.by_role(AccessibilityRole::Slider).len(), 2);
    Ok(())
}

#[test]
fn range_slider_is_idle_after_first_draw() -> Result<(), String> {
    let mut r = Md3RangeSlider::new("Faixa", 0.0, 10.0, (2.0, 8.0));
    let rect = std_layout(&mut r, 300.0)?;
    assert_idle(&mut r, rect)
}
