//! The host's text direction reaches an `Inherit` root, and a
//! change lays the cached tree out again.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_layout::{AvailableSpace, Direction, LayoutError, LayoutTree, Length, Size, Style};

fn fixed(width: f32, height: f32) -> Style {
    Style {
        size: Size::new(Length::Points(width), Length::Points(height)),
        ..Style::default()
    }
}

#[test]
fn an_inherit_root_follows_the_root_direction() -> Result<(), LayoutError> {
    let mut tree = LayoutTree::new();
    let child = tree.new_node(fixed(20.0, 10.0));
    let row = tree.new_node(fixed(100.0, 10.0));
    tree.set_children(row, &[child])?;
    let space = Size::new(
        AvailableSpace::Definite(100.0),
        AvailableSpace::Definite(10.0),
    );
    tree.compute_layout(row, space)?;
    assert_eq!(tree.layout(child)?.x, 0.0);
    tree.set_root_direction(Direction::Rtl);
    assert!(
        tree.is_dirty(child)?,
        "a new direction dirties the cached nodes"
    );
    tree.compute_layout(row, space)?;
    assert_eq!(
        tree.layout(child)?.x,
        80.0,
        "rows start on the right in RTL"
    );
    tree.set_root_direction(Direction::Inherit);
    assert_eq!(tree.root_direction(), Direction::Ltr);
    tree.compute_layout(row, space)?;
    assert_eq!(tree.layout(child)?.x, 0.0);
    Ok(())
}
