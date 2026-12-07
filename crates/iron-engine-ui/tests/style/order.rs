//! The documented order: theme, then `ThemeScope`, then the instance style.
//! This is the example of `docs/referencia/tema.md` ("App style"), rendered:
//! three cards in one frame, and the primitive each one paints is checked.

use crate::support::Frame;
use iron_engine_ui::design::app_style::{BorderRole, MaterialKind, StyleOverride};
use iron_engine_ui::design::theme_override::ThemeOverride;
use iron_engine_ui::design::tokens::{CornerRadius4, CornerRole};
use iron_engine_ui::design::ThemeManager;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{CardVariant, Md3Card};

fn card() -> Md3Card {
    Md3Card::new(CardVariant::Filled).with_child(Md3Text::new("body"))
}

/// What the three cards paint, in tree order: plain, in a scope, in a scope
/// with its own style.
fn painted(theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    let square = ThemeOverride::default().with_corner_scale(0.0);
    let own = StyleOverride::NONE
        .radii(CornerRadius4::all(12.0))
        .border(BorderRole::Outline, 2.0)
        .material(MaterialKind::Solid);
    let mut column = FlexContainer::col();
    column.children.push(Box::new(card()));
    column
        .children
        .push(Box::new(ThemeScope::new(square.clone(), card())));
    column
        .children
        .push(Box::new(ThemeScope::new(square, card().with_style(own))));
    let mut root: Box<dyn Widget> = Box::new(column);
    let frame = Frame::draw_with(&mut root, 800.0, 600.0, theme);
    frame.instances
}

#[test]
fn theme_then_scope_then_instance_style() {
    // 1. The app theme: rounder medium corners.
    let mut theme = ThemeManager::default();
    theme.set_corner(CornerRole::Medium, 20.0);
    let cards = painted(&theme);
    assert_eq!(cards.len(), 3, "three cards, three surfaces: {cards:?}");
    assert_eq!(cards[0].corner_radii, [20.0; 4], "the theme's corner");
    assert_eq!(cards[0].border_width(), 0.0);
    // 2. A scope over a subtree: squarer corners there only.
    assert_eq!(cards[1].corner_radii, [0.0; 4], "the scope's corner scale");
    // 3. One instance: its style wins over the scope.
    assert_eq!(cards[2].corner_radii, [12.0; 4], "the instance wins");
    assert_eq!(cards[2].border_width(), 2.0);
    assert_eq!(
        cards[2].border_color,
        theme.scheme().outline.to_linear_f32_rgba()
    );
}
