#![cfg(not(target_arch = "wasm32"))]
//! The embedded web view frame follows the fill and border of its slot.

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::paint;
use iron_webview::{Md3WebView, WebView, WebViewPolicy};
use md3_design::{BorderRole, FillRole, SlotPatch, StyleSlot, SurfacePatch};

#[test]
fn frame_uses_the_slot_fill_and_border() {
    let widget = Md3WebView::new(WebView::new(WebViewPolicy::default()));
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    let paint = |theme: &ThemeManager| paint(&widget, rect, theme);
    let base_theme = ThemeManager::default();
    let base = paint(&base_theme);
    assert_eq!(
        base.bg_color,
        base_theme
            .scheme()
            .surface_container_high
            .to_linear_f32_rgba()
    );
    assert_eq!(base.border_width(), 1.0);

    let mut themed = ThemeManager::default();
    themed.set_slot_style(
        StyleSlot::WebViewFrame,
        SlotPatch::default().with_surface(
            SurfacePatch::default()
                .with_fill(FillRole::ContainerLowest)
                .with_border(BorderRole::Primary, 4.0),
        ),
    );
    let p = paint(&themed);
    assert_eq!(
        p.bg_color,
        themed
            .scheme()
            .surface_container_lowest
            .to_linear_f32_rgba()
    );
    assert_eq!(p.border_color, themed.scheme().primary.to_linear_f32_rgba());
    assert_eq!(p.border_width(), 4.0);
}
