//! Style by interaction state on the components of this crate: the same
//! contract the controls keep (`iron-controls/tests/style_by_state.rs`).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::toggle_button::{Md3ToggleButton, ToggleButtonVariant};
use md3_design::app_style::StyleSlot;
use state_contract::{keeps_the_state_contract, Make};

#[test]
fn every_styled_component_keeps_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "toggle button",
            StyleSlot::ToggleButton,
            Box::new(|| Box::new(Md3ToggleButton::new("On", ToggleButtonVariant::Filled))),
        ),
        (
            "toggle button outlined selected",
            StyleSlot::ToggleButton,
            Box::new(|| {
                Box::new(
                    Md3ToggleButton::new("On", ToggleButtonVariant::Outlined).with_selected(true),
                )
            }),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}
