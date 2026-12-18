//! Style by interaction state on the containers of this crate (cards and
//! internal windows): the same contract the controls keep
//! (`iron-controls/tests/style_by_state.rs`).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components_data::containers::{CardVariant, Md3Card, Md3InternalWindow};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::js::events::DomEvent;
use md3_design::app_style::{FillRole, StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use md3_design::ColorRole;
use state_contract::{keeps_the_state_contract, linear, Make, Stage};

/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);

fn shows(stage: &Stage, theme: &ThemeManager) -> bool {
    stage
        .paint_all(theme)
        .iter()
        .any(|p| p.bg_color == linear(PROBE))
}

/// A theme with a state patch on a slot none of these components reads.
fn styled_elsewhere() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::Chip,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    theme
}

fn window() -> Md3InternalWindow {
    Md3InternalWindow::new("Window", 0.0, 0.0, 320.0, 200.0)
}

#[test]
fn every_card_variant_keeps_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "card elevated",
            StyleSlot::Card,
            Box::new(|| Box::new(Md3Card::new(CardVariant::Elevated))),
        ),
        (
            "card filled",
            StyleSlot::CardFilled,
            Box::new(|| Box::new(Md3Card::new(CardVariant::Filled))),
        ),
        (
            "card outlined",
            StyleSlot::CardOutlined,
            Box::new(|| Box::new(Md3Card::new(CardVariant::Outlined))),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}

#[test]
fn a_static_surface_follows_a_state_style_and_nothing_else() {
    // No state style: a static surface (no hover lift) stays as it is under
    // the pointer.
    let plain = ThemeManager::default();
    let mut stage = Stage::new(Md3Card::surface(ColorRole::SurfaceContainerHigh), &plain);
    let rest = stage.paint_all(&plain);
    stage.hover();
    stage.settle();
    assert_eq!(stage.paint_all(&plain), rest);

    // The theme styles the hover of filled cards: it reaches the surface.
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::CardFilled,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut stage = Stage::new(Md3Card::surface(ColorRole::SurfaceContainerHigh), &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&stage, &theme));
    stage.hover();
    stage.settle();
    assert!(shows(&stage, &theme));
    stage.leave();
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest);

    // So does a state style given to the instance.
    let mut stage = Stage::new(
        Md3Card::surface(ColorRole::SurfaceContainerHigh)
            .with_style(StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE))),
        &plain,
    );
    let rest = stage.paint_all(&plain);
    assert!(!shows(&stage, &plain));
    stage.hover();
    stage.settle();
    assert!(shows(&stage, &plain));
    stage.leave();
    stage.settle();
    assert_eq!(stage.paint_all(&plain), rest);
}

#[test]
fn a_window_with_no_state_patch_paints_the_same() {
    let (plain, other) = (ThemeManager::default(), styled_elsewhere());
    let mut a = Stage::new(window(), &plain);
    let mut b = Stage::new(window(), &other);
    let (x, y) = (a.rect.x + a.rect.width - 19.0, a.rect.y + 14.0);
    let steps: [&dyn Fn(&mut Stage); 4] = [
        &|_| {},
        // Over the close button, then pressing it.
        &|s| s.send(DomEvent::pointer_move(x, y)),
        &|s| s.send(DomEvent::pointer_down(x, y, 0)),
        // Dragging by the title bar.
        &|s| {
            s.send(DomEvent::pointer_up(x - 200.0, y, 0));
            s.send(DomEvent::pointer_down(s.rect.x + 20.0, y, 0));
        },
    ];
    for (i, step) in steps.iter().enumerate() {
        step(&mut a);
        step(&mut b);
        a.root.tick(0.016);
        b.root.tick(0.016);
        assert_eq!(a.paint_all(&plain), b.paint_all(&other), "step {i}");
    }
}

#[test]
fn a_dragged_window_fades_to_the_dragged_style_and_back() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::Window,
        StateKind::Dragged,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut stage = Stage::new(window(), &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&stage, &theme), "the probe shows at rest");
    let (x, y) = (stage.rect.x + 20.0, stage.rect.y + 14.0);
    stage.send(DomEvent::pointer_down(x, y, 0));
    stage.root.tick(0.016);
    assert!(!shows(&stage, &theme), "no fade: the patch shows at once");
    assert_ne!(stage.paint_all(&theme), rest, "the drag changed nothing");
    stage.settle();
    assert_eq!(stage.paint(&theme).bg_color, linear(PROBE));
    stage.send(DomEvent::pointer_up(x, y, 0));
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest, "back at rest");

    // The same patch on the instance, under a plain theme.
    let plain = ThemeManager::default();
    let mut stage = Stage::new(
        window().with_style(StyleOverride::NONE.dragged(StatePatch::NONE.fill_color(PROBE))),
        &plain,
    );
    assert!(!shows(&stage, &plain));
    stage.send(DomEvent::pointer_down(x, y, 0));
    stage.settle();
    assert_eq!(stage.paint(&plain).bg_color, linear(PROBE));
}

#[test]
fn a_title_bar_button_takes_the_toolbar_item_state_style() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::ToolbarItem,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut stage = Stage::new(window(), &theme);
    let rest = stage.paint_all(&theme);
    assert!(!shows(&stage, &theme), "the probe shows at rest");
    let (x, y) = (stage.rect.x + stage.rect.width - 19.0, stage.rect.y + 14.0);
    stage.send(DomEvent::pointer_move(x, y));
    stage.root.tick(0.016);
    assert!(!shows(&stage, &theme), "no fade: the patch shows at once");
    assert_ne!(stage.paint_all(&theme), rest, "the hover changed nothing");
    stage.settle();
    let painted = stage.paint_all(&theme);
    let button = painted
        .iter()
        .find(|p| p.bg_color == linear(PROBE))
        .expect("the hovered button shows the patch");
    // Only the close button: the other two keep painting nothing.
    assert_eq!(button.bounds[2], 26.0);
    assert_eq!(
        painted
            .iter()
            .filter(|p| p.bg_color == linear(PROBE))
            .count(),
        1
    );
    stage.send(DomEvent::pointer_move(stage.rect.x + 20.0, y));
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest, "back at rest");
}
