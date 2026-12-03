//! The `FlexDivStyle` fields and shortcuts the layout engine
//! already supported (`align_self`, `aspect_ratio`, `flex_basis`,
//! `display: none`, borders, `box_sizing`, logical sides) and the text
//! baseline.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::css::{
    AlignItems, AlignSelf, BoxSizing, CssContext, CssValue, Display, FlexDirection, FlexDivStyle,
    FlexWrap,
};
use iron_engine_core::layout::engine::{TextMeasure, TextMeasureWrap};
use iron_engine_core::layout::{
    Direction, Edge, LayoutEngine, LayoutError, Length, NodeId, PositionType,
};

type TestResult = Result<(), LayoutError>;

fn ctx() -> CssContext {
    CssContext::new(400.0, 400.0)
}

fn sized(width: f32, height: f32) -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
}

fn rect(engine: &LayoutEngine, node: NodeId) -> [f32; 4] {
    engine
        .node_layout(node)
        .map_or([f32::NAN; 4], |l| [l.x, l.y, l.width, l.height])
}

/// A parent with `children`, laid out at 400 x 400.
fn lay_out(
    engine: &mut LayoutEngine,
    parent: &FlexDivStyle,
    children: &[FlexDivStyle],
) -> Result<(NodeId, Vec<NodeId>), LayoutError> {
    let ctx = ctx();
    let mut nodes = Vec::new();
    for style in children {
        nodes.push(engine.create_flex_node(style, &ctx)?);
    }
    let root = engine.create_flex_node(parent, &ctx)?;
    engine.set_children(root, &nodes)?;
    engine.compute_layout(root, 400.0, 400.0)?;
    Ok((root, nodes))
}

#[test]
fn align_self_and_aspect_ratio_size_and_place_items() -> TestResult {
    let mut engine = LayoutEngine::new();
    let parent = FlexDivStyle::row()
        .with_width(CssValue::Dp(300.0))
        .with_height(CssValue::Dp(100.0))
        .with_align_items(AlignItems::FlexStart);
    let centred = sized(20.0, 20.0).with_align_self(AlignSelf::Center);
    let ratio = FlexDivStyle::col()
        .with_width(CssValue::Dp(50.0))
        .with_aspect_ratio(2.0);
    let (_, nodes) = lay_out(&mut engine, &parent, &[centred, ratio])?;
    assert_eq!(rect(&engine, nodes[0]), [0.0, 40.0, 20.0, 20.0]);
    assert_eq!(rect(&engine, nodes[1]), [20.0, 0.0, 50.0, 25.0]);
    Ok(())
}

#[test]
fn display_none_takes_no_space() -> TestResult {
    let mut engine = LayoutEngine::new();
    let parent = FlexDivStyle::row().with_width(CssValue::Dp(300.0));
    let hidden = sized(80.0, 20.0).with_display(Display::None);
    let (_, nodes) = lay_out(&mut engine, &parent, &[hidden, sized(30.0, 20.0)])?;
    assert_eq!(rect(&engine, nodes[0])[2..], [0.0, 0.0]);
    assert_eq!(
        rect(&engine, nodes[1])[0],
        0.0,
        "the sibling takes its place"
    );
    Ok(())
}

#[test]
fn flex_basis_shrink_and_wrap() -> TestResult {
    let mut engine = LayoutEngine::new();
    let parent = FlexDivStyle::row()
        .with_width(CssValue::Dp(100.0))
        .with_wrap(FlexWrap::Wrap);
    let item = || {
        FlexDivStyle::col()
            .with_flex_basis(CssValue::Dp(60.0))
            .with_height(CssValue::Dp(10.0))
            .with_flex_shrink(0.0)
    };
    let (_, nodes) = lay_out(&mut engine, &parent, &[item(), item()])?;
    assert_eq!(rect(&engine, nodes[0]), [0.0, 0.0, 60.0, 10.0]);
    assert_eq!(rect(&engine, nodes[1]), [0.0, 10.0, 60.0, 10.0], "wraps");
    Ok(())
}

#[test]
fn borders_lay_out_like_padding_and_box_sizing_is_chosen() -> TestResult {
    let mut engine = LayoutEngine::new();
    let border_box = sized(100.0, 100.0).with_border(5.0);
    let (root, nodes) = lay_out(&mut engine, &border_box, &[sized(10.0, 10.0)])?;
    assert_eq!(rect(&engine, root)[2], 100.0);
    assert_eq!(rect(&engine, nodes[0])[..2], [5.0, 5.0]);
    let content_box = sized(100.0, 100.0)
        .with_border(5.0)
        .with_box_sizing(BoxSizing::ContentBox);
    let (root, _) = lay_out(&mut engine, &content_box, &[])?;
    assert_eq!(rect(&engine, root)[2], 110.0, "border added to the width");
    Ok(())
}

#[test]
fn logical_sides_follow_the_direction() -> TestResult {
    for (direction, x) in [(Direction::Ltr, 10.0), (Direction::Rtl, 70.0)] {
        let mut engine = LayoutEngine::new();
        let parent = FlexDivStyle::row()
            .with_width(CssValue::Dp(100.0))
            .with_padding_inline(10.0, 0.0)
            .with_layout_direction(direction);
        let (_, nodes) = lay_out(&mut engine, &parent, &[sized(20.0, 20.0)])?;
        assert_eq!(rect(&engine, nodes[0])[0], x, "{direction:?}");
    }
    let style = FlexDivStyle::row()
        .with_margin_inline(4.0, 6.0)
        .with_inset_inline(CssValue::Dp(1.0), CssValue::Auto)
        .to_layout_style(&ctx());
    assert_eq!(style.margin.get(Edge::Start), Length::Points(4.0));
    assert_eq!(style.margin.get(Edge::End), Length::Points(6.0));
    assert_eq!(style.inset.get(Edge::Start), Length::Points(1.0));
    Ok(())
}

#[test]
fn shortcuts_set_their_fields() {
    let style = FlexDivStyle::row_reverse()
        .with_margin(1.0, 2.0, 3.0, 4.0)
        .with_align_content(iron_engine_core::css::AlignContent::Center)
        .to_layout_style(&ctx());
    assert_eq!(style.flex_direction, FlexDirection::RowReverse);
    assert_eq!(style.margin.get(Edge::Left), Length::Points(4.0));
    assert_eq!(
        style.align_content,
        iron_engine_core::css::AlignContent::Center
    );
    assert_eq!(
        FlexDivStyle::col_reverse()
            .to_layout_style(&ctx())
            .flex_direction,
        FlexDirection::ColumnReverse
    );
    let all = FlexDivStyle::col()
        .with_margin_all(7.0)
        .to_layout_style(&ctx());
    assert_eq!(all.margin.get(Edge::Bottom), Length::Points(7.0));
    let absolute = FlexDivStyle::col()
        .with_position(iron_engine_core::css::LayoutPosition::Absolute)
        .to_layout_style(&ctx());
    assert_eq!(absolute.position_type, PositionType::Absolute);
}

fn text(size_dp: u32, line_height: f32) -> TextMeasure {
    TextMeasure {
        text: "Ag".to_owned(),
        size_dp,
        weight: 0,
        line_height,
        horizontal_padding: 0.0,
        fixed_height: 0.0,
        wrap: TextMeasureWrap::PLAIN,
    }
}

/// Two texts of different sizes in a baseline row share a baseline, at the
/// height the text widgets draw it (`line_height / 2 + 0.35 em`).
#[test]
fn baseline_alignment_uses_the_text_baseline() -> TestResult {
    let mut engine = LayoutEngine::new();
    let ctx = ctx();
    let small = engine.create_text_node(&FlexDivStyle::col(), &ctx, text(16, 24.0))?;
    let large = engine.create_text_node(&FlexDivStyle::col(), &ctx, text(32, 40.0))?;
    let row = engine.create_flex_node(
        &FlexDivStyle::row().with_align_items(AlignItems::Baseline),
        &ctx,
    )?;
    engine.set_children(row, &[small, large])?;
    engine.compute_layout(row, 400.0, 400.0)?;
    let baseline = |node, size: u32, lh: f32| {
        rect(&engine, node)[1] + lh * 0.5 + iron_engine_core::text::layout::baseline_offset(size)
    };
    let (a, b) = (baseline(small, 16, 24.0), baseline(large, 32, 40.0));
    assert!((a - b).abs() <= 1.0, "baselines {a} and {b}");
    Ok(())
}
