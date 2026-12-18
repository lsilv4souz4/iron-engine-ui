//! Interaction events on the components: the contract the controls keep,
//! applied to the ones that live in this crate.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[macro_use]
#[path = "../../iron-controls/tests/support/interaction_contract.rs"]
mod interaction_contract;

use interaction_contract::{
    keeps_the_interaction_contract, stays_idle_without_callbacks, Make, MakePlain,
};
use iron_components::widgets::radio::Md3RadioButton;
use iron_components::widgets::range_slider::Md3RangeSlider;
use iron_components::widgets::rating::Md3Rating;
use iron_components::widgets::selectable_tile::Md3SelectableTile;
use iron_components::widgets::slider::Md3Slider;
use iron_components::widgets::toggle_button::{Md3ToggleButton, ToggleButtonVariant};
use iron_components::widgets::{InteractionSignals, Md3Interaction};

fn observed_components() -> Vec<(&'static str, Make, bool)> {
    vec![
        (
            "radio button",
            Box::new(|p| {
                Box::new(observed!(
                    Md3RadioButton::new("One").with_on_select(p.activation()),
                    p
                ))
            }),
            true,
        ),
        (
            "toggle button",
            Box::new(|p| {
                let count = p.activation();
                Box::new(observed!(
                    Md3ToggleButton::new("Bold", ToggleButtonVariant::default())
                        .with_on_change(move |_| count()),
                    p
                ))
            }),
            true,
        ),
        (
            "selectable tile",
            Box::new(|p| {
                Box::new(observed!(
                    Md3SelectableTile::new("Plan").with_on_activate(p.activation()),
                    p
                ))
            }),
            true,
        ),
        (
            "rating",
            Box::new(|p| Box::new(observed!(Md3Rating::new("Stars", 2.0), p))),
            false,
        ),
        (
            "slider",
            Box::new(|p| Box::new(observed!(Md3Slider::new("Volume", 0.0, 1.0, 0.5), p))),
            false,
        ),
        (
            "range slider",
            Box::new(|p| {
                Box::new(observed!(
                    Md3RangeSlider::new("Price", 0.0, 1.0, (0.2, 0.8)),
                    p
                ))
            }),
            false,
        ),
    ]
}

#[test]
fn every_component_keeps_the_interaction_contract() {
    for (name, make, activates) in observed_components() {
        keeps_the_interaction_contract(name, &*make, activates);
    }
}

#[test]
fn a_component_without_callbacks_keeps_no_hold_and_asks_for_no_frame() {
    let plain: Vec<(&str, MakePlain)> = vec![
        (
            "radio button",
            Box::new(|| Box::new(Md3RadioButton::new("One"))),
        ),
        (
            "toggle button",
            Box::new(|| Box::new(Md3ToggleButton::new("Bold", ToggleButtonVariant::default()))),
        ),
        (
            "selectable tile",
            Box::new(|| Box::new(Md3SelectableTile::new("Plan"))),
        ),
        (
            "rating",
            Box::new(|| Box::new(Md3Rating::new("Stars", 2.0))),
        ),
        (
            "slider",
            Box::new(|| Box::new(Md3Slider::new("Volume", 0.0, 1.0, 0.5))),
        ),
        (
            "range slider",
            Box::new(|| Box::new(Md3RangeSlider::new("Price", 0.0, 1.0, (0.2, 0.8)))),
        ),
    ];
    for (name, make) in plain {
        stays_idle_without_callbacks(name, &*make);
    }
}

#[test]
fn the_widgets_module_names_the_wrapper_and_the_signals() {
    let wrapper = Md3Interaction::build(|state: InteractionSignals| {
        Md3SelectableTile::new("Plan").with_selected_when(move || state.pressed.get())
    });
    assert!(wrapper.interaction_signals().is_some());
}
