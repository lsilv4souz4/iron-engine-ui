//! Gallery review, item 5: circular sub-items of the FAB menu.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::{FabMenuItem, FabMenuLayout, Md3FabMenu};
use iron_engine_core::layout::LayoutRect;

fn overlaps(a: &LayoutRect, b: &LayoutRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

#[test]
fn radial_items_are_circles_around_the_fab() {
    let items = ["Note", "Photo", "Audio", "List"]
        .into_iter()
        .map(|l| FabMenuItem::new(l, "edit"))
        .collect();
    let menu = Md3FabMenu::new("Create", "add", items).with_layout(FabMenuLayout::Radial);
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let fab = LayoutRect::new(700.0, 500.0, 56.0, 56.0);
    let rects = menu.item_rects(fab, viewport);
    assert_eq!(rects.len(), 4);
    for (i, r) in rects.iter().enumerate() {
        assert_eq!(r.width, r.height, "item {i} is a circle");
        assert!(!overlaps(r, &fab), "item {i} clears the FAB");
        assert!(r.x >= 0.0 && r.y >= 0.0, "item {i} inside the viewport");
        for o in &rects[i + 1..] {
            let d = ((r.x - o.x).powi(2) + (r.y - o.y).powi(2)).sqrt();
            assert!(d >= r.width, "circles do not overlap: {d} < {}", r.width);
        }
    }
    // FAB in the bottom-right corner: the arc opens up and to the left.
    assert!(rects[0].y + rects[0].height <= fab.y);
    assert!(rects[3].x + rects[3].width <= fab.x);
}

#[test]
fn list_stays_the_default_layout() {
    let menu = Md3FabMenu::new("Create", "add", vec![FabMenuItem::new("Nota", "edit")]);
    assert_eq!(menu.menu_layout(), FabMenuLayout::List);
}

#[test]
fn opening_keeps_the_fab_shape() {
    let items = || vec![FabMenuItem::new("Nota", "edit")];
    let closed = Md3FabMenu::new("Create", "add", items())
        .fab_corner_radius(56.0, &md3_design::ThemeManager::default());
    let open = Md3FabMenu::new("Create", "add", items()).with_expanded(true);
    assert_eq!(
        open.fab_corner_radius(56.0, &md3_design::ThemeManager::default()),
        closed
    );
    let expressive = Md3FabMenu::new("Create", "add", items())
        .with_expressive_selection(true)
        .with_expanded(true);
    assert_eq!(
        expressive.fab_corner_radius(56.0, &md3_design::ThemeManager::default()),
        28.0
    );
}
