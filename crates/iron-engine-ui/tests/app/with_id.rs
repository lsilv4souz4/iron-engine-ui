//! `with_id(WidgetId)` on the public widgets. An id fixed with
//! `WidgetId::from_key` must survive the builder and come back through `id()`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use iron_engine_ui::core::widget::{Widget, WidgetId};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ButtonVariant, CardVariant, CheckState, ImageSource, Severity, SplitPaneAxis, TabsVariant,
    ToggleButtonVariant,
};

#[test]
fn slider_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Slider::new("s", 0.0, 1.0, 0.5).with_id(id).id(), id);
}

#[test]
fn rating_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Rating::new("r", 3.0).with_id(id).id(), id);
}

#[test]
fn toggle_button_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    let w = Md3ToggleButton::new("t", ToggleButtonVariant::Filled);
    assert_eq!(w.with_id(id).id(), id);
}

#[test]
fn timeline_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Timeline::new(Vec::new()).with_id(id).id(), id);
}

#[test]
fn search_bar_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3SearchBar::new("q").with_id(id).id(), id);
}

#[test]
fn text_area_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3TextArea::new("l").with_id(id).id(), id);
}

#[test]
fn stepper_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Stepper::new("s", Vec::new()).with_id(id).id(), id);
}

#[test]
fn toolbar_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Toolbar::new("tb").with_id(id).id(), id);
}

#[test]
fn meter_group_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3MeterGroup::new(Vec::new()).with_id(id).id(), id);
}

#[test]
fn inline_alert_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    let w = Md3InlineAlert::new(Severity::Info, "x");
    assert_eq!(w.with_id(id).id(), id);
}

#[test]
fn date_range_picker_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3DateRangePicker::new(2024, 1).with_id(id).id(), id);
}

#[test]
fn accordion_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Accordion::new(Vec::new()).with_id(id).id(), id);
}

#[test]
fn tiered_menu_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3TieredMenu::new(Vec::new()).with_id(id).id(), id);
}

#[test]
fn mega_menu_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3MegaMenu::new(Vec::new()).with_id(id).id(), id);
}

#[test]
fn loading_indicator_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3LoadingIndicator::new("l").with_id(id).id(), id);
}

#[test]
fn chips_field_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3ChipsField::new("c").with_id(id).id(), id);
}

#[test]
fn split_pane_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    let w = Md3SplitPane::new("sp", SplitPaneAxis::Horizontal, Vec::new());
    assert_eq!(w.with_id(id).id(), id);
}

#[test]
fn range_slider_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(
        Md3RangeSlider::new("r", 0.0, 1.0, (0.2, 0.8))
            .with_id(id)
            .id(),
        id
    );
}

#[test]
fn navigation_rail_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3NavigationRail::new("n", Vec::new()).with_id(id).id(), id);
}

#[test]
fn navigation_bar_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3NavigationBar::new("n", Vec::new()).with_id(id).id(), id);
}

#[test]
fn navigation_drawer_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(
        Md3NavigationDrawer::standard("d", Vec::new())
            .with_id(id)
            .id(),
        id
    );
}

#[test]
fn tabs_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    let w = Md3Tabs::new("t", Vec::new(), TabsVariant::Primary);
    assert_eq!(w.with_id(id).id(), id);
}

#[test]
fn tab_view_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    let tabs = Md3Tabs::new("t", Vec::new(), TabsVariant::Primary);
    assert_eq!(Md3TabView::new(tabs, Vec::new()).with_id(id).id(), id);
}

#[test]
fn switch_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Switch::new(false).with_id(id).id(), id);
}

#[test]
fn checkbox_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Checkbox::new(CheckState::Unchecked).with_id(id).id(), id);
}

#[test]
fn chip_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Chip::new("c").with_id(id).id(), id);
}

#[test]
fn button_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    let w = Md3Button::new("b", ButtonVariant::Filled);
    assert_eq!(w.with_id(id).id(), id);
}

#[test]
fn fab_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Fab::regular("M0 0", "New").with_id(id).id(), id);
}

#[test]
fn fab_menu_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3FabMenu::new("f", "add", Vec::new()).with_id(id).id(), id);
}

#[test]
fn card_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Card::new(CardVariant::Elevated).with_id(id).id(), id);
}

#[test]
fn internal_window_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(
        Md3InternalWindow::new("w", 0.0, 0.0, 10.0, 10.0)
            .with_id(id)
            .id(),
        id
    );
}

#[test]
fn text_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Text::new("x").with_id(id).id(), id);
}

#[test]
fn image_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    let src = ImageSource::rgba(1, 1, vec![0u8; 4]);
    assert_eq!(Md3Image::new(src).with_id(id).id(), id);
}

#[test]
fn context_menu_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3ContextMenu::new(Vec::new()).with_id(id).id(), id);
}

#[test]
fn tooltip_keeps_fixed_id() {
    let id = WidgetId::from_key("k");
    assert_eq!(Md3Tooltip::new("t").with_id(id).id(), id);
}

/// "+1 s" twice (start and end of a clip)
/// told apart only by test tags. The accessible name can differ from the
/// visible text.
#[test]
fn button_accessible_label_differs_from_its_text() {
    let rect = iron_engine_ui::layout::LayoutRect::new(0.0, 0.0, 80.0, 40.0);
    let plain = Md3Button::new("+1 s", ButtonVariant::Text);
    let named =
        Md3Button::new("+1 s", ButtonVariant::Text).with_accessible_label("Start one second later");
    let label = |w: &dyn Widget| w.accessibility_node(rect).and_then(|n| n.label);
    assert_eq!(label(&plain).as_deref(), Some("+1 s"));
    assert_eq!(label(&named).as_deref(), Some("Start one second later"));
    assert_eq!(named.label(), "+1 s", "the button still shows its text");
}

/// The accessible name follows a Signal, as the
/// rest of the button's state does; a new name repaints (the semantics are
/// rebuilt) without a layout.
#[test]
fn button_accessible_label_follows_a_signal_without_layout() {
    use iron_engine_ui::core::dirty::Dirty;
    use iron_engine_ui::core::graph::Signal;
    let rect = iron_engine_ui::layout::LayoutRect::new(0.0, 0.0, 80.0, 40.0);
    let name = Signal::new("Start one second later".to_owned());
    let mut button = Md3Button::new("+1 s", ButtonVariant::Text).with_accessible_label(name);
    let label = |w: &dyn Widget| w.accessibility_node(rect).and_then(|n| n.label);
    assert_eq!(label(&button).as_deref(), Some("Start one second later"));
    let flags = button.dirty_flags().expect("retained");
    flags.clear(Dirty::ALL);
    name.set("End one second later".to_owned());
    assert!(flags.needs_tick(), "the change asks for a tick");
    button.tick(1.0 / 60.0);
    assert_eq!(label(&button).as_deref(), Some("End one second later"));
    let flags = button.dirty_flags().expect("retained");
    assert!(flags.is_dirty(Dirty::PAINT), "repaint");
    assert!(!flags.is_dirty(Dirty::LAYOUT), "no layout");
}
