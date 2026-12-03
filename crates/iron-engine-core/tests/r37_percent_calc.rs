//! A percentage is never resolved against the window. A `calc()`
//! of percentages only stays a percentage of the parent; a value that mixes
//! a percentage with another unit (`calc(100% - 16px)`) or compares one
//! (`min(100%, 300px)`) is refused by the parser. Before the fix both were
//! silently computed as a percentage of the window width.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::css::{CssContext, CssParseError, CssValue, FlexDivStyle};
use iron_engine_core::layout::{LayoutEngine, LayoutError, Length, NodeId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A window of 1280 x 800 dp: any percentage resolved against it is wrong.
fn window() -> CssContext {
    CssContext::new(1280.0, 800.0)
}

fn sized(width: f32, height: f32) -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
}

fn rect(engine: &LayoutEngine, node: NodeId) -> Result<[f32; 4], LayoutError> {
    engine
        .node_layout(node)
        .map(|l| [l.x, l.y, l.width, l.height])
        .ok_or(LayoutError::InvalidNode)
}

/// Lays out `child` alone in a 300 x 200 dp parent inside a 1280 x 800 root
/// and returns the child's rect relative to the parent.
fn in_parent(parent: FlexDivStyle, child: &FlexDivStyle) -> Result<[f32; 4], LayoutError> {
    let ctx = window();
    let mut engine = LayoutEngine::new();
    let root = engine.create_flex_node(&sized(1280.0, 800.0), &ctx)?;
    let parent = engine.create_flex_node(&parent, &ctx)?;
    let node = engine.create_flex_node(child, &ctx)?;
    engine.set_children(parent, &[node])?;
    engine.set_children(root, &[parent])?;
    engine.compute_layout(root, 1280.0, 800.0)?;
    rect(&engine, node)
}

fn parent_300x200() -> FlexDivStyle {
    let mut parent = sized(300.0, 200.0);
    parent.align_items = Some(iron_engine_core::css::AlignItems::FlexStart);
    parent
}

#[test]
fn calc_of_percentages_uses_the_parent_width() -> TestResult {
    // A third of the 300 dp parent, not of the 1280 dp window.
    let child = FlexDivStyle::col()
        .with_width(CssValue::parse("calc(100% / 3)")?)
        .with_height(CssValue::Dp(10.0));
    let [_, _, width, _] = in_parent(parent_300x200(), &child)?;
    assert_eq!(width, 100.0);
    Ok(())
}

#[test]
fn calc_of_percentages_in_height_uses_the_parent_height() -> TestResult {
    let child = FlexDivStyle::col()
        .with_width(CssValue::Dp(10.0))
        .with_height(CssValue::parse("calc(25% * 2)")?);
    let [_, _, _, height] = in_parent(parent_300x200(), &child)?;
    assert_eq!(height, 100.0);
    Ok(())
}

#[test]
fn calc_of_percentages_in_margin_padding_and_gap() -> TestResult {
    // Margins and padding resolve percentages against the parent's width on
    // every side (CSS Box 3), the vertical ones too.
    let mut child = sized(50.0, 10.0);
    child.margin_left = CssValue::parse("calc(20% / 2)")?;
    child.margin_top = CssValue::parse("calc(5% + 5%)")?;
    let [x, y, _, _] = in_parent(parent_300x200(), &child)?;
    assert_eq!((x, y), (30.0, 30.0));

    let ctx = window();
    let mut engine = LayoutEngine::new();
    let root = engine.create_flex_node(&sized(1280.0, 800.0), &ctx)?;
    let mut row = FlexDivStyle::row()
        .with_width(CssValue::Dp(300.0))
        .with_height(CssValue::Dp(200.0));
    row.gap_col = CssValue::parse("calc(20% / 2)")?;
    let row = engine.create_flex_node(&row, &ctx)?;
    let a = engine.create_flex_node(&sized(10.0, 10.0), &ctx)?;
    let b = engine.create_flex_node(&sized(10.0, 10.0), &ctx)?;
    engine.set_children(row, &[a, b])?;
    engine.set_children(root, &[row])?;
    engine.compute_layout(root, 1280.0, 800.0)?;
    // 10% of 300 = 30 dp between the two items.
    assert_eq!(rect(&engine, b)?[0], 40.0);
    Ok(())
}

#[test]
fn compiled_lengths_keep_the_percentage() -> TestResult {
    let ctx = window();
    let style = FlexDivStyle::col().with_width(CssValue::parse("calc(100% / 4)")?);
    assert_eq!(
        style.to_layout_style(&ctx).size.width,
        Length::Percent(25.0)
    );
    Ok(())
}

#[test]
fn mixing_a_percentage_with_another_unit_is_refused() {
    for text in [
        "calc(100% - 16px)",
        "calc(50% + 1rem)",
        "calc((50% + 8px) / 2)",
        "calc(100% - env(safe-area-inset-top))",
    ] {
        assert_eq!(
            CssValue::parse(text),
            Err(CssParseError::PercentWithOtherUnit),
            "{text}"
        );
    }
    for text in [
        "min(100%, 300px)",
        "max(50%, 10rem)",
        "clamp(100px, 50%, 600px)",
        "calc(min(100%, 300px) - 8px)",
        "min(50%, 80%)",
    ] {
        assert_eq!(
            CssValue::parse(text),
            Err(CssParseError::PercentInComparison),
            "{text}"
        );
    }
    // Without a percentage they keep working.
    assert!(CssValue::parse("calc(100vw - 16px)").is_ok());
    assert!(CssValue::parse("min(50vw, 300px)").is_ok());
    assert!(CssValue::parse("clamp(1rem, 2vw, 3rem)").is_ok());
}

#[test]
fn a_hand_built_mix_is_never_resolved_against_the_window() {
    let ctx = window();
    let sub = CssValue::Sub(
        Box::new(CssValue::Percent(100.0)),
        Box::new(CssValue::Dp(16.0)),
    );
    assert_eq!(sub.to_length(&ctx), Length::Auto);
    assert_eq!(sub.to_length_or_zero(&ctx), Length::Points(0.0));
    let min = CssValue::Min(vec![CssValue::Percent(100.0), CssValue::Dp(300.0)]);
    assert_eq!(min.to_length(&ctx), Length::Auto);
    assert_eq!(min.resolve_px(&ctx), None);
    assert_eq!(CssValue::Percent(50.0).resolve_px(&ctx), None);
}
