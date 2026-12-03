//! The CSS bridge only promises what it does. `position: static`
//! is the engine's static (insets ignored, not a containing block);
//! `position: fixed`, `cqw`/`cqh` and `ContainerQuery` were removed (no
//! window containing block, no query container).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::css::{CssContext, CssParseError, CssValue, FlexDivStyle, LayoutPosition};
use iron_engine_core::layout::{LayoutEngine, LayoutError, NodeId, PositionType};

type TestResult = Result<(), LayoutError>;

fn sized(width: f32, height: f32) -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
}

fn at(engine: &LayoutEngine, node: NodeId) -> Result<(f32, f32), LayoutError> {
    engine
        .node_layout(node)
        .map(|l| (l.x, l.y))
        .ok_or(LayoutError::InvalidNode)
}

/// root (relative, 400 x 400) > parent (200 x 200 at margin-left 10,
/// `left: 50`) > absolute child (`top: 5; left: 7`).
fn absolute_in(parent_position: LayoutPosition) -> Result<[(f32, f32); 2], LayoutError> {
    let ctx = CssContext::new(400.0, 400.0);
    let mut engine = LayoutEngine::new();
    let mut parent_style = sized(200.0, 200.0).with_position(parent_position);
    parent_style.margin_left = CssValue::Dp(10.0);
    parent_style.inset_left = CssValue::Dp(50.0);
    let child_style = sized(20.0, 20.0)
        .with_position(LayoutPosition::Absolute)
        .with_inset(
            CssValue::Dp(5.0),
            CssValue::Auto,
            CssValue::Auto,
            CssValue::Dp(7.0),
        );
    let root = engine.create_flex_node(&sized(400.0, 400.0), &ctx)?;
    let parent = engine.create_flex_node(&parent_style, &ctx)?;
    let child = engine.create_flex_node(&child_style, &ctx)?;
    engine.set_children(parent, &[child])?;
    engine.set_children(root, &[parent])?;
    engine.compute_layout(root, 400.0, 400.0)?;
    Ok([at(&engine, parent)?, at(&engine, child)?])
}

#[test]
fn static_compiles_to_the_engine_static() {
    let style = FlexDivStyle::col().with_position(LayoutPosition::Static);
    let compiled = style.to_layout_style(&CssContext::new(100.0, 100.0));
    assert_eq!(compiled.position_type, PositionType::Static);
}

#[test]
fn a_static_parent_ignores_its_insets_and_is_not_the_containing_block() -> TestResult {
    let [parent, child] = absolute_in(LayoutPosition::Static)?;
    // The parent stays at its margin: `left: 50` is ignored.
    assert_eq!(parent, (10.0, 0.0));
    // The child is placed against the root (7, 5); relative to the parent,
    // that is 10 dp to the left of it.
    assert_eq!(child, (-3.0, 5.0));
    Ok(())
}

#[test]
fn a_relative_parent_is_the_containing_block() -> TestResult {
    let [parent, child] = absolute_in(LayoutPosition::Relative)?;
    assert_eq!(parent, (60.0, 0.0));
    assert_eq!(child, (7.0, 5.0));
    Ok(())
}

#[test]
fn container_query_units_are_unknown() {
    for (text, unit) in [("50cqw", "cqw"), ("10cqh", "cqh")] {
        assert_eq!(
            CssValue::parse(text),
            Err(CssParseError::UnknownUnit(unit.to_owned()))
        );
    }
}
