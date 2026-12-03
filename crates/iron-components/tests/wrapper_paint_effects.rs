//! A transparent wrapper reports its child's
//! id, so the tree visits the wrapper as the child's node and reads
//! `paint_effects` from it. Wrappers must forward it, or a `BoxStyle`'s
//! opacity, filters, blend and mask vanish under a tooltip, a badge, a
//! popover or a deferred view.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{Md3TooltipBox, TooltipContent};
use iron_engine_core::core::widget::{FlexContainer, Widget};
use iron_engine_core::scene::BoxStyle;

fn styled() -> FlexContainer {
    FlexContainer::col().with_box_style(BoxStyle::new().opacity(0.5))
}

#[test]
fn wrappers_forward_the_child_paint_effects() {
    assert!(
        styled().paint_effects().is_some(),
        "the control has effects"
    );
    let tooltip = Md3TooltipBox::new(styled(), TooltipContent::plain("Dica"));
    assert!(tooltip.paint_effects().is_some(), "tooltip");
    let badge = iron_components::widgets::Md3BadgedBox::new(
        styled(),
        iron_components::widgets::BadgeContent::Dot,
    );
    assert!(badge.paint_effects().is_some(), "badge");
}
