//! `with_on_change` alias and setters for public fields.

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::ToggleButtonVariant;

#[test]
fn chip_with_on_change_alias_forwards_to_selected_change() {
    let seen = Rc::new(Cell::new(None::<bool>));
    let sink = Rc::clone(&seen);
    let chip = Md3Chip::filter("Vegan").with_on_change(move |v| sink.set(Some(v)));
    let cb = chip.on_selected_change.as_ref();
    assert!(cb.is_some(), "alias must install the selection callback");
    if let Some(cb) = cb {
        cb(true);
    }
    assert_eq!(seen.get(), Some(true));
}

#[test]
fn time_picker_with_on_change_alias_forwards_to_time_selected() {
    let seen = Rc::new(Cell::new((0u32, 0u32, false)));
    let sink = Rc::clone(&seen);
    let picker =
        Md3TimePicker::new(9, 30, false).with_on_change(move |h, m, pm| sink.set((h, m, pm)));
    if let Some(cb) = picker.on_time_selected.as_ref() {
        cb(4, 15, true);
    }
    assert_eq!(seen.get(), (4, 15, true));
}

#[test]
fn toggle_button_with_on_change_alias_is_callable() {
    let seen = Rc::new(Cell::new(false));
    let sink = Rc::clone(&seen);
    let button = Md3ToggleButton::new("Bold", ToggleButtonVariant::Filled)
        .with_on_change(move |on| sink.set(on));
    if let Some(cb) = button.on_toggle.as_ref() {
        cb(true);
    }
    assert!(seen.get());
}

#[test]
fn select_setters_update_public_configuration() {
    let mut select = Md3Select::new("City", ["Lisbon", "Porto"]);
    select.set_label("Region");
    select.set_disabled(true);
    assert_eq!(select.label(), "Region");
    assert!(select.is_disabled());

    assert!(select.set_selected_index(Some(1)).is_ok());
    select.set_options(["Braga"]);
    assert_eq!(select.options(), vec!["Braga".to_string()]);
    assert_eq!(
        select.selected_index(),
        None,
        "an index outside the list is cleared"
    );
}

#[test]
fn select_with_options_builder_replaces_options() {
    let select = Md3Select::new("City", ["Lisbon"]).with_options(["Faro", "Évora"]);
    assert_eq!(select.options().len(), 2);
}

#[test]
fn chip_setters_update_fields() {
    let mut chip = Md3Chip::filter("Vegan");
    chip.set_is_selected(true);
    chip.set_disabled(true);
    chip.set_label("Vegetarian");
    assert!(chip.is_selected());
    assert!(chip.is_disabled());
    assert_eq!(chip.label(), "Vegetarian");
}

#[test]
fn time_picker_setters_clamp_and_assign() {
    let mut picker = Md3TimePicker::new(9, 30, false);
    picker.set_hours(20);
    picker.set_minutes(75);
    picker.set_is_pm(true);
    assert_eq!(picker.hours, 12);
    assert_eq!(picker.minutes, 59);
    assert!(picker.is_pm);
}

#[test]
fn context_menu_setters_update_placement() {
    let mut menu = Md3ContextMenu::new(Vec::new());
    menu.set_x(10.0);
    menu.set_y(20.0);
    menu.set_width(180.0);
    menu.set_max_height(Some(300.0));
    assert_eq!((menu.x(), menu.y(), menu.width()), (10.0, 20.0, 180.0));
    assert_eq!(menu.max_height(), Some(300.0));
}

#[test]
fn button_set_variant_changes_field() {
    let mut button = Md3Button::new("Save", ButtonVariant::Filled);
    button.set_variant(ButtonVariant::Outlined);
    button.set_destructive(true);
    assert_eq!(button.variant(), ButtonVariant::Outlined);
    assert!(button.is_destructive());
}

#[test]
fn tabs_setters_update_name_and_variant() {
    let mut tabs = Md3Tabs::new("Tabs", Vec::new(), TabsVariant::Primary);
    tabs.set_name("Sections");
    tabs.set_variant(TabsVariant::Secondary);
    assert_eq!(tabs.name, "Sections");
    assert_eq!(tabs.variant, TabsVariant::Secondary);
}
