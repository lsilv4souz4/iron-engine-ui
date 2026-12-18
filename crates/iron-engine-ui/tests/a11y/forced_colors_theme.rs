//! Forced colors, focus ring in high contrast, text scale 2.0
//! and the new `ComponentMetrics` metrics.

use crate::support;
use support::*;

use iron_engine_ui::design::color::ContrastLevel;
use iron_engine_ui::design::FocusIndicator;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3TextField;

fn high_contrast_by_system() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..Default::default()
    });
    theme
}

#[test]
fn forced_colors_follow_the_system_and_strengthen_the_focus_ring() {
    let theme = ThemeManager::default();
    assert!(!theme.forced_colors());
    assert_eq!(theme.focus_indicator(), FocusIndicator::STANDARD);
    let forced = high_contrast_by_system();
    assert!(forced.forced_colors());
    assert_eq!(forced.focus_indicator().width, 3.0);
    assert_eq!(forced.focus_indicator().opacity, 1.0);
    // An application-chosen high contrast also gets the 3 dp ring, without
    // claiming that the system forces its colors.
    let mut chosen = ThemeManager::default();
    chosen.set_contrast(ContrastLevel::High);
    assert!(!chosen.forced_colors());
    assert_eq!(chosen.focus_indicator(), FocusIndicator::HIGH_CONTRAST);
    let vars = forced.tokens().to_css_vars();
    assert!(vars
        .iter()
        .any(|(n, v)| n == "--iron-sys-focus-indicator-width" && v == "3dp"));
}

fn focused_field_scene(theme: &ThemeManager) -> Result<String, String> {
    let mut field = Md3TextField::new("Name").with_value("Ana".to_string());
    field.handle_event(
        &DomEvent::new(DomEventKind::Focus),
        LayoutRect::new(0.0, 0.0, 300.0, 56.0),
    );
    let mut root: Box<dyn Widget> = Box::new(field);
    let frame = Frame::draw_with(&mut root, 320.0, 200.0, theme);
    Ok(scene_text(&frame))
}

/// Primitives drawn with a focus-strength outline (2 dp or more).
fn focus_borders(scene: &str) -> Vec<&str> {
    scene
        .lines()
        .filter(|l| l.starts_with("prim"))
        .filter(|l| {
            l.split_whitespace()
                .find_map(|t| t.strip_prefix('w'))
                .and_then(|w| w.parse::<f32>().ok())
                .is_some_and(|w| w >= 2.0)
        })
        .collect()
}

#[test]
fn high_contrast_scene_has_only_opaque_three_dp_focus_borders() -> Result<(), String> {
    let scene = focused_field_scene(&high_contrast_by_system())?;
    let borders = focus_borders(&scene);
    assert!(!borders.is_empty(), "no focus border in:\n{scene}");
    for line in &borders {
        let border = line
            .split(" border ")
            .nth(1)
            .and_then(|r| r.split_whitespace().next())
            .unwrap_or("");
        assert!(border.ends_with("ff"), "translucent focus border: {line}");
        assert!(line.contains(" w3.0 "), "focus border is not 3 dp: {line}");
    }
    // Standard contrast keeps the 2 dp ring.
    let standard = focused_field_scene(&ThemeManager::default())?;
    assert!(focus_borders(&standard)
        .iter()
        .all(|l| l.contains(" w2.0 ")));
    Ok(())
}

#[test]
fn outlined_text_field_passes_the_matrix_at_200_percent() -> Result<(), String> {
    for case in matrix() {
        let mut field =
            Md3TextField::new("Billing address").with_value("123 Flower Street".to_string());
        let rect = layout(&mut field, 320.0, case.metrics)?;
        let base = case.metrics.components().control.field_height - 8.0;
        assert!(rect.height >= base, "{case:?}: {rect:?}");
        let (_, text) = paint(&field, rect);
        let largest = text.iter().map(|t| t.size_pt).max().unwrap_or(0);
        if case.text_scale == 2.0 {
            assert!(largest >= 28, "{case:?}: text did not scale ({largest} pt)");
            assert!(rect.height >= 2.0 * 24.0, "{case:?}: {rect:?}");
        }
        for t in &text {
            assert!(
                t.baseline_y <= rect.y + rect.height + 1.0,
                "{case:?}: text below the field"
            );
        }
        assert_idle(&mut field, rect)?;
    }
    Ok(())
}

#[test]
fn ui_metrics_accept_double_text_scale() -> Result<(), String> {
    let m = UiMetrics::new(2.0, UiDensity::Standard).map_err(|e| e.to_string())?;
    assert_eq!(m.text_scale(), 2.0);
    assert_eq!(m.font_size(16), 32);
    Ok(())
}

#[test]
fn component_metrics_carry_the_r9_sizes() {
    let c = ComponentMetrics::MATERIAL3;
    assert_eq!(c.virtual_list_row, 56.0);
    assert_eq!(c.text_area_line, 24.0);
    assert_eq!(c.popup_padding, 8.0);
    assert_eq!(c.tree_indent, 24.0);
    let vars = ThemeManager::default().tokens().to_css_vars();
    for name in [
        "--iron-comp-virtual-list-row",
        "--iron-comp-text-area-line",
        "--iron-comp-popup-padding",
        "--iron-comp-tree-indent",
    ] {
        assert!(vars.iter().any(|(n, _)| n == name), "{name}");
    }
}
