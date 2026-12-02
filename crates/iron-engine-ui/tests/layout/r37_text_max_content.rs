//! A heading's width is its text's `max-content` width. The
//! `width: max-content` keyword gives the same boxes as the hand shaping in
//! `Md3Text::layout`; the shaping stays (it measured 2-5 % faster on a first
//! frame of 400 headings), and these tests pin the boxes either way.

use crate::support::Frame;
use iron_engine_ui::prelude::*;

const W: f32 = 800.0;
const H: f32 = 600.0;

fn boxes(content: impl Widget + 'static) -> Frame {
    let mut root: Box<dyn Widget> = Box::new(content);
    Frame::draw(&mut root, W, H)
}

#[test]
fn a_heading_is_as_wide_as_its_line_in_a_column_and_in_a_row() {
    let in_column = Md3Text::heading("Account settings");
    let in_row = Md3Text::heading("Account settings");
    let next = Md3Text::new("after");
    let (column_id, row_id, next_id) = (in_column.id(), in_row.id(), next.id());
    let f = boxes(
        FlexContainer::col()
            .with_child(in_column)
            .with_child(FlexContainer::row().with_child(in_row).with_child(next)),
    );
    let (c, r, n) = (f.boxes[&column_id], f.boxes[&row_id], f.boxes[&next_id]);
    // Not stretched to the 800 dp column: the width of the line.
    assert!(c.width > 100.0 && c.width < 400.0, "{c:?}");
    // Exactly the width `Md3Text::layout` shapes by hand.
    let shaped = iron_engine_ui::text::layout::TextLayout::shape_with(
        "Account settings",
        24,
        400,
        &Default::default(),
    )
    .width
    .ceil();
    assert!(shaped > 100.0, "the fonts load: {shaped}");
    assert_eq!(c.width, shaped);
    assert_eq!(r.width, c.width, "{r:?}");
    assert_eq!(n.x, r.x + r.width, "{n:?}");
}

#[test]
fn a_heading_never_overflows_its_container() {
    let heading = Md3Text::heading("A title much longer than the box that receives it");
    let id = heading.id();
    let f = boxes(FlexContainer::col().with_child(
        FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Dp(120.0))).with_child(heading),
    ));
    // `max-width: 100%` keeps it inside the 120 dp box.
    assert_eq!(f.boxes[&id].width, 120.0);
}

/// The same heading inside a `width: max-content` box: the box is as wide
/// as the heading, so the keyword and the hand shaping agree.
#[test]
fn a_max_content_box_is_as_wide_as_the_heading_inside() {
    let heading = Md3Text::heading("Account settings");
    let id = heading.id();
    let wrapper = FlexContainer::new(
        FlexDivStyle::col().with_width_keyword(iron_engine_ui::css::CssSizeKeyword::MaxContent),
    )
    .with_child(heading);
    let wrapper_id = wrapper.id();
    let f = boxes(FlexContainer::col().with_child(wrapper));
    assert_eq!(f.boxes[&wrapper_id].width, f.boxes[&id].width);
}
