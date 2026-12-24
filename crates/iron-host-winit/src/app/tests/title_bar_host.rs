//! A mounted `Md3TitleBar` in an app with `with_custom_title_bar(true)`
//! shows its three window buttons at the trailing edge (Windows and Linux).
use super::*;
use iron_components::widgets::Md3TitleBar;
use iron_engine_core::core::accessibility::AccessibilityRole;
use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssValue;

/// Visible window buttons: (accessible name, rect), in tree order.
fn window_buttons(app: &WinitApp) -> Vec<(String, LayoutRect)> {
    fn walk(widget: &dyn Widget, app: &WinitApp, out: &mut Vec<(String, LayoutRect)>) {
        if let Some(rect) = app.widget_rect(widget.id()) {
            if let Some(node) = widget.accessibility_node(rect) {
                let strings = iron_engine_core::locale::UiStrings::of(
                    iron_engine_core::locale::Locale::default(),
                );
                let names = [
                    strings.minimize,
                    strings.maximize,
                    strings.restore,
                    strings.close,
                ];
                if node.role == AccessibilityRole::Button {
                    if let Some(label) = node.label.filter(|l| names.contains(&l.as_str())) {
                        out.push((label, rect));
                    }
                }
            }
        }
        for child in widget.children() {
            walk(child.as_ref(), app, out);
        }
    }
    let mut out = Vec::new();
    if let Some(root) = &app.root_widget {
        walk(root.as_ref(), app, &mut out);
    }
    out
}

/// The gallery's `--custom-title-bar` frame: a column with the bar on top.
fn framed() -> FlexContainer {
    let mut framed = FlexContainer::col();
    framed.style = FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Percent(100.0));
    framed.add_child(Md3TitleBar::new("Iron Gallery"));
    let mut body = FlexContainer::col();
    body.style = FlexDivStyle::col().with_flex_grow(1.0);
    body.style.min_height = CssValue::Dp(0.0);
    framed.add_child(body);
    framed
}

#[test]
fn custom_title_bar_shows_three_buttons_at_the_trailing_edge() {
    if !matches!(
        crate::platform::shared().family,
        crate::platform::OsFamily::Windows | crate::platform::OsFamily::Linux
    ) {
        eprintln!("SKIPPED (no custom title bar): this system draws its own window buttons");
        return;
    }
    let mut app = WinitApp::new("Barra", 800, 600).with_custom_title_bar(true);
    app.scale_factor = 2.0;
    app.set_root(framed());
    // What `resumed` does once the window exists.
    app.init_window_chrome();
    for _ in 0..3 {
        assert!(app.build_main_scene(1600, 1200), "layout accepted");
    }
    let buttons = window_buttons(&app);
    assert_eq!(buttons.len(), 3, "{buttons:?}");
    for (name, rect) in &buttons {
        assert!(rect.width > 0.0 && rect.height > 0.0, "{name}: {rect:?}");
    }
    let last = buttons.last().map(|b| b.1).unwrap_or_default();
    assert!(
        (last.x + last.width - 800.0).abs() < 1.0,
        "close at the trailing edge of the 800 dp window: {last:?}"
    );
}
