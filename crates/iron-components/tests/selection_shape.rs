//! Gallery review, items 2 and 4: when selecting, the shape stays fixed by default
//! and the outlined variant keeps its outline; the M3 Expressive shape change is opt-in.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{
    ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, IconButtonVariant, Md3ButtonGroup,
    Md3IconButton, Md3ToggleButton, ToggleButtonVariant,
};
use md3_design::color::{Argb, ContrastLevel, DynamicScheme};

fn scheme() -> DynamicScheme {
    DynamicScheme::from_seed_color(
        Argb::from_rgb(0x67, 0x50, 0xa4),
        false,
        ContrastLevel::default(),
    )
}

#[test]
fn icon_button_keeps_round_shape_when_selected() {
    let unselected = Md3IconButton::new("star", "Favorito")
        .toggleable(None)
        .corner_radii(&iron_engine_core::core::theme::ThemeManager::default());
    let selected = Md3IconButton::new("star", "Favorito")
        .toggleable(None)
        .with_selected(true)
        .corner_radii(&iron_engine_core::core::theme::ThemeManager::default());
    assert_eq!(selected, unselected);

    let expressive = Md3IconButton::new("star", "Favorito")
        .with_expressive_selection(true)
        .toggleable(None)
        .with_selected(true)
        .corner_radii(&iron_engine_core::core::theme::ThemeManager::default());
    assert!(expressive.top_left < unselected.top_left);
}

#[test]
fn selected_outlined_icon_button_keeps_outline() {
    let s = scheme();
    let (_, _, outline) = Md3IconButton::new("star", "Favorito")
        .with_variant(IconButtonVariant::Outlined)
        .toggleable(None)
        .with_selected(true)
        .resolve_colors(&s);
    assert_ne!(outline, Argb::TRANSPARENT);
}

#[test]
fn toggle_button_keeps_shape_and_outline_when_selected() {
    let s = scheme();
    let off = Md3ToggleButton::new("Negrito", ToggleButtonVariant::Outlined);
    let on = Md3ToggleButton::new("Negrito", ToggleButtonVariant::Outlined).with_selected(true);
    assert_eq!(
        on.corner_radii_for(&md3_design::shape::ShapeTokens::default(), 40.0),
        off.corner_radii_for(&md3_design::shape::ShapeTokens::default(), 40.0)
    );
    assert_ne!(on.resolve_colors(&s).2, Argb::TRANSPARENT);

    let expressive = Md3ToggleButton::new("Negrito", ToggleButtonVariant::Outlined)
        .with_expressive_selection(true)
        .with_selected(true);
    assert!(
        expressive
            .corner_radii_for(&md3_design::shape::ShapeTokens::default(), 40.0)
            .top_left
            < off
                .corner_radii_for(&md3_design::shape::ShapeTokens::default(), 40.0)
                .top_left
    );
}

fn group(variant: ButtonGroupVariant, expressive: bool) -> Md3ButtonGroup {
    let items = ["A", "B", "C"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect();
    let g = Md3ButtonGroup::new("g", items, variant);
    let g = if expressive {
        g.with_expressive_selection(true)
    } else {
        g
    };
    g.with_selection(ButtonGroupSelection::Single)
        .with_selected_indices(vec![1])
}

#[test]
fn button_group_keeps_shape_when_selected() {
    for variant in [ButtonGroupVariant::Standard, ButtonGroupVariant::Connected] {
        let g = group(variant, false);
        let plain = group(variant, false).with_selected_indices(vec![]);
        assert_eq!(
            g.corner_radii(1, 40.0, &md3_design::ThemeManager::default()),
            plain.corner_radii(1, 40.0, &md3_design::ThemeManager::default()),
            "{variant:?}"
        );
        let expressive = group(variant, true);
        assert_ne!(
            expressive.corner_radii(1, 40.0, &md3_design::ThemeManager::default()),
            plain.corner_radii(1, 40.0, &md3_design::ThemeManager::default()),
            "{variant:?}"
        );
    }
}

#[test]
fn pressing_keeps_the_shape() {
    use iron_engine_core::core::widget::Widget;
    use iron_engine_core::js::events::DomEvent;
    use iron_engine_core::layout::LayoutRect;
    let rect = LayoutRect::new(0.0, 0.0, 136.0, 136.0);
    for expressive in [false, true] {
        let mut b = Md3IconButton::new("add", "Adicionar").with_expressive_selection(expressive);
        let round = b.corner_radii(&iron_engine_core::core::theme::ThemeManager::default());
        b.handle_event(&DomEvent::pointer_down(68.0, 68.0, 0), rect);
        for _ in 0..120 {
            b.tick(1.0 / 60.0);
        }
        assert_eq!(
            b.corner_radii(&iron_engine_core::core::theme::ThemeManager::default()) == round,
            !expressive,
            "expressive = {expressive}"
        );
    }
}

#[test]
fn open_split_menu_keeps_the_shape() {
    use iron_components::widgets::{Md3SplitButton, SplitButtonPart};
    let mut plain = Md3SplitButton::new("Save", "More options");
    let closed = plain.corner_radii(
        SplitButtonPart::Trailing,
        &md3_design::ThemeManager::default(),
    );
    plain.set_expanded(true);
    assert_eq!(
        plain.corner_radii(
            SplitButtonPart::Trailing,
            &md3_design::ThemeManager::default()
        ),
        closed
    );
    let mut expressive =
        Md3SplitButton::new("Save", "More options").with_expressive_selection(true);
    expressive.set_expanded(true);
    assert_ne!(
        expressive.corner_radii(
            SplitButtonPart::Trailing,
            &md3_design::ThemeManager::default()
        ),
        closed
    );
}
