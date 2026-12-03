//! Size keywords in `width`, `height` and `flex-basis`, from the
//! public style API to the final rect. The text widget's use is tested in
//! `iron-engine-ui` (`tests/layout/r37_text_max_content.rs`), where fonts load.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::css::{
    AlignItems, CssContext, CssParseError, CssSizeKeyword, CssValue, FlexDivStyle,
};
use iron_engine_core::layout::{LayoutEngine, LayoutError, NodeId, SizeKeyword};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn ctx() -> CssContext {
    CssContext::new(800.0, 600.0)
}

fn sized(width: f32, height: f32) -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
        .with_flex_shrink(0.0)
}

fn rect(engine: &LayoutEngine, node: NodeId) -> Result<[f32; 4], LayoutError> {
    engine
        .node_layout(node)
        .map(|l| [l.x, l.y, l.width, l.height])
        .ok_or(LayoutError::InvalidNode)
}

/// A box holding a wrapping row of a 120 and an 80 dp child, with `width`
/// set to `keyword`, alone in a column of `room` dp: returns its width.
fn keyword_width(keyword: CssSizeKeyword, room: f32) -> Result<f32, LayoutError> {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    let column = FlexDivStyle::col()
        .with_width(CssValue::Dp(room))
        .with_height(CssValue::Dp(400.0))
        .with_align_items(AlignItems::Stretch);
    let column = engine.create_flex_node(&column, &ctx)?;
    let boxed = FlexDivStyle::row()
        .with_wrap(iron_engine_core::css::FlexWrap::Wrap)
        .with_width_keyword(keyword);
    let boxed = engine.create_flex_node(&boxed, &ctx)?;
    let a = engine.create_flex_node(&sized(120.0, 20.0), &ctx)?;
    let b = engine.create_flex_node(&sized(80.0, 20.0), &ctx)?;
    engine.set_children(boxed, &[a, b])?;
    engine.set_children(column, &[boxed])?;
    engine.compute_layout(column, room, 400.0)?;
    Ok(rect(&engine, boxed)?[2])
}

#[test]
fn width_keywords_size_a_box_by_its_content() -> TestResult {
    // In a 500 dp column a box would stretch to 500; the keywords do not.
    assert_eq!(keyword_width(CssSizeKeyword::MaxContent, 500.0)?, 200.0);
    assert_eq!(keyword_width(CssSizeKeyword::MinContent, 500.0)?, 120.0);
    assert_eq!(keyword_width(CssSizeKeyword::FitContent, 500.0)?, 200.0);
    // In 150 dp, fit-content takes the room, between 120 and 200.
    assert_eq!(keyword_width(CssSizeKeyword::FitContent, 150.0)?, 150.0);
    assert_eq!(
        keyword_width(CssSizeKeyword::FitContentLimit(CssValue::Dp(160.0)), 500.0)?,
        160.0
    );
    assert_eq!(keyword_width(CssSizeKeyword::Stretch, 500.0)?, 500.0);
    Ok(())
}

#[test]
fn height_and_flex_basis_keywords() -> TestResult {
    let ctx = ctx();
    let mut engine = LayoutEngine::new();
    // A 300 dp row stretches its items' height; `height: max-content` keeps
    // the item at its content (a 40 dp child).
    let row = FlexDivStyle::row()
        .with_width(CssValue::Dp(300.0))
        .with_height(CssValue::Dp(200.0));
    let row = engine.create_flex_node(&row, &ctx)?;
    let item = engine.create_flex_node(
        &FlexDivStyle::col()
            .with_height_keyword(CssSizeKeyword::MaxContent)
            .with_flex_basis_keyword(CssSizeKeyword::MinContent)
            .with_flex_shrink(0.0),
        &ctx,
    )?;
    let child = engine.create_flex_node(&sized(70.0, 40.0), &ctx)?;
    engine.set_children(item, &[child])?;
    engine.set_children(row, &[item])?;
    engine.compute_layout(row, 300.0, 200.0)?;
    assert_eq!(rect(&engine, item)?, [0.0, 0.0, 70.0, 40.0]);
    Ok(())
}

#[test]
fn keywords_parse_and_compile() -> TestResult {
    let ctx = ctx();
    for (text, keyword) in [
        ("min-content", SizeKeyword::MinContent),
        ("MAX-CONTENT", SizeKeyword::MaxContent),
        ("fit-content", SizeKeyword::FitContent),
        ("stretch", SizeKeyword::Stretch),
        ("fit-content(50%)", SizeKeyword::FitContentLimit),
    ] {
        let style = FlexDivStyle::col().with_width_keyword(CssSizeKeyword::parse(text)?);
        assert_eq!(
            style.to_layout_style(&ctx).size_keywords.width,
            Some(keyword)
        );
    }
    // The limit of `fit-content()` travels in the length of the property,
    // and any other keyword hides that length.
    let limited = FlexDivStyle::col()
        .with_width(CssValue::Dp(999.0))
        .with_width_keyword(CssSizeKeyword::parse("fit-content(50%)")?)
        .to_layout_style(&ctx);
    assert_eq!(
        limited.size.width,
        iron_engine_core::layout::Length::Percent(50.0)
    );
    let plain = FlexDivStyle::col()
        .with_width(CssValue::Dp(999.0))
        .with_width_keyword(CssSizeKeyword::MaxContent)
        .to_layout_style(&ctx);
    assert_eq!(plain.size.width, iron_engine_core::layout::Length::Auto);
    assert!(CssSizeKeyword::parse("auto").is_err());
    assert!(CssSizeKeyword::parse("fit-content(auto)").is_err());
    assert_eq!(
        CssSizeKeyword::parse("content-box"),
        Err(CssParseError::UnknownFunction("content-box".to_owned()))
    );
    // Lengths do not take keywords: `CssValue::parse` refuses them, so a
    // margin or a padding can never hold one.
    assert!(CssValue::parse("max-content").is_err());
    Ok(())
}
