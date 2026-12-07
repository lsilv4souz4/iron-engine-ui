#![allow(clippy::unwrap_used)]
//! Button groups, segmented and split buttons, the FAB of a FAB menu and the
//! toasts take their corners from the theme: a change of the corner scale or
//! of the slot moves them.

use iron_components::widgets::{
    ButtonGroupItem, ButtonGroupVariant, FabMenuItem, Md3ButtonGroup, Md3FabMenu,
    Md3SegmentedButton, Md3SplitButton, SegmentedButtonMode, SegmentedButtonSegment,
    SplitButtonPart,
};
use md3_design::{CornerRole, SlotPatch, StyleSlot, ThemeManager};

fn group() -> Md3ButtonGroup {
    let items = ["A", "B", "C"]
        .into_iter()
        .map(ButtonGroupItem::text)
        .collect();
    Md3ButtonGroup::new("g", items, ButtonGroupVariant::Connected)
}

fn scaled(role: CornerRole, dp: f32) -> ThemeManager {
    let mut t = ThemeManager::default();
    t.set_corner(role, dp);
    t
}

fn slotted(slot: StyleSlot, role: CornerRole) -> ThemeManager {
    let mut t = ThemeManager::default();
    t.set_slot_style(slot, SlotPatch::default().with_corner(role));
    t
}

#[test]
fn button_group_follows_the_scale_and_the_slot() {
    let g = group();
    let base = g.corner_radii(1, 40.0, &ThemeManager::default());
    let scale = g.corner_radii(1, 40.0, &scaled(CornerRole::Small, 3.0));
    assert_ne!(base, scale, "the inner corner is a scale role");
    let slot = g.corner_radii(
        0,
        40.0,
        &slotted(StyleSlot::ButtonGroup, CornerRole::Medium),
    );
    assert_eq!(slot[0], 12.0, "the outer corner is the slot's");
    assert_eq!(g.corner_radii(0, 40.0, &ThemeManager::default())[0], 20.0);
}

#[test]
fn split_button_follows_the_scale_and_the_slot() {
    let b = Md3SplitButton::new("Save", "More");
    let base = b.corner_radii(SplitButtonPart::Leading, &ThemeManager::default());
    let slot = b.corner_radii(
        SplitButtonPart::Leading,
        &slotted(StyleSlot::SplitButton, CornerRole::Medium),
    );
    assert_eq!(slot[0], 12.0);
    assert_ne!(base[0], slot[0]);
    let scale = b.corner_radii(
        SplitButtonPart::Leading,
        &scaled(CornerRole::ExtraSmall, 1.0),
    );
    assert_eq!(scale[1], 1.0);
}

#[test]
fn segmented_button_follows_the_slot() {
    let s = Md3SegmentedButton::new(
        "s",
        vec![
            SegmentedButtonSegment::new("a"),
            SegmentedButtonSegment::new("b"),
        ],
        SegmentedButtonMode::Single,
    )
    .unwrap();
    let r = s.corner_radii(
        0,
        40.0,
        &slotted(StyleSlot::SegmentedButton, CornerRole::Large),
    );
    assert_eq!(r[0], 16.0);
    assert_eq!(r[1], 0.0);
}

#[test]
fn fab_menu_follows_the_fab_slot() {
    let m = Md3FabMenu::new("Create", "add", vec![FabMenuItem::new("Nota", "edit")]);
    assert_eq!(m.fab_corner_radius(56.0, &ThemeManager::default()), 16.0);
    assert_eq!(
        m.fab_corner_radius(56.0, &scaled(CornerRole::Large, 10.0)),
        10.0
    );
}
