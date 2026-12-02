//! A row the app builds mirrors in RTL with no code in
//! the app: the first child sits at the right, and `start`/`end` padding
//! swaps sides. LTR stays as it was.

use crate::support;
use support::*;

use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::prelude::*;

fn block() -> FlexContainer {
    FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(50.0))
            .with_height(CssValue::Dp(20.0)),
    )
}

fn draw_row(direction: TextDirection) -> (Box<dyn Widget>, Frame) {
    let mut row = FlexContainer::new(
        FlexDivStyle::row()
            .with_width(CssValue::Dp(300.0))
            .with_padding_inline(10.0, 0.0),
    );
    row.add_child(block());
    row.add_child(block());
    let mut root: Box<dyn Widget> = Box::new(row);
    let mut theme = ThemeManager::default();
    theme.set_text_direction(direction);
    let frame = Frame::draw_with(&mut root, 300.0, 100.0, &theme);
    (root, frame)
}

fn xs(root: &dyn Widget, frame: &Frame) -> Vec<f32> {
    root.children()
        .iter()
        .map(|child| frame.boxes.get(&child.id()).map_or(f32::NAN, |r| r.x))
        .collect()
}

#[test]
fn an_app_row_mirrors_in_rtl() {
    let (root, frame) = draw_row(TextDirection::Ltr);
    assert_eq!(xs(root.as_ref(), &frame), vec![10.0, 60.0]);
    let (root, frame) = draw_row(TextDirection::Rtl);
    assert_eq!(
        xs(root.as_ref(), &frame),
        vec![240.0, 190.0],
        "first child on the right, start padding on the right"
    );
}

/// A horizontal scroll view keeps content wider than itself at
/// its left edge in RTL (scroll offsets count from there); before, the
/// mirrored row put the content at a negative x, out of the scroll range.
#[test]
fn a_horizontal_scroll_view_keeps_its_content_in_range_in_rtl() {
    let wide = FlexContainer::new(
        FlexDivStyle::row()
            .with_width(CssValue::Dp(500.0))
            .with_height(CssValue::Dp(20.0)),
    );
    let view = Md3ScrollView::new(wide).with_horizontal(true);
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Dp(200.0))
                .with_height(CssValue::Dp(100.0)),
        )
        .with_child(view),
    );
    let mut theme = ThemeManager::default();
    theme.set_text_direction(TextDirection::Rtl);
    let frame = Frame::draw_with(&mut root, 200.0, 100.0, &theme);
    let view = &root.children()[0];
    let content = &view.children()[0];
    let rect = |id| frame.boxes.get(&id).copied().unwrap_or_default();
    assert_eq!(rect(content.id()).x, rect(view.id()).x);
    assert_eq!(rect(content.id()).width, 500.0);
}

/// The data grid computes its column rectangles left to right
/// (hit tests, focus, editing, accessibility), so in RTL its cells must stay
/// where those rectangles say: each header label is drawn inside its column.
#[cfg(feature = "components-data")]
#[test]
fn data_grid_columns_match_their_cells_in_rtl() -> Result<(), String> {
    use iron_engine_ui::widgets::{CellValue, Column, Md3DataGrid, VecRowProvider};
    let row = vec![CellValue::Text("Ana".into()), CellValue::Text("Rio".into())];
    let grid = Md3DataGrid::new(
        vec![Column::new("nome", "Name"), Column::new("cidade", "City")],
        VecRowProvider::new(["nome", "cidade"], vec![row]),
    );
    let mut root: Box<dyn Widget> = Box::new(grid);
    let mut theme = ThemeManager::default();
    theme.set_text_direction(TextDirection::Rtl);
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    let grid = root
        .as_any()
        .downcast_ref::<Md3DataGrid>()
        .map(|g| (g.column_rect("nome"), g.column_rect("cidade")));
    let Some((Some(nome), Some(cidade))) = grid else {
        return Err("no column rectangles".into());
    };
    for (label, rect) in [
        ("Name", nome),
        ("City", cidade),
        ("Ana", nome),
        ("Rio", cidade),
    ] {
        let drawn = frame.text.iter().find(|t| t.text == label).map(|t| t.x);
        assert!(
            drawn.is_some_and(|x| x >= rect.x && x < rect.x + rect.width),
            "{label} drawn at {drawn:?}, column {rect:?}"
        );
    }
    Ok(())
}

/// A "my" chat message keeps its time header on the same side as
/// its bubble in RTL (both on the left); the column alignment used to mirror
/// a second time on top of the engine.
#[test]
fn a_chat_message_keeps_header_and_bubble_together_in_rtl() -> Result<(), String> {
    use iron_engine_ui::widgets::{
        CalendarDate, ChatAuthor, ChatMessage, ChatTimestamp, Md3ChatMessage,
    };
    let message = ChatMessage::text(
        "m1",
        ChatAuthor::me("me", "Eu"),
        ChatTimestamp::new(CalendarDate::new(2026, 11, 4), 9, 5),
        "Hello",
    );
    for (direction, left_half) in [(TextDirection::Ltr, false), (TextDirection::Rtl, true)] {
        let mut root: Box<dyn Widget> = Box::new(Md3ChatMessage::new(message.clone()));
        let mut theme = ThemeManager::default();
        theme.set_text_direction(direction);
        let frame = Frame::draw_with(&mut root, 400.0, 200.0, &theme);
        let x = |label: &str| {
            frame
                .text
                .iter()
                .find(|t| t.text == label)
                .map(|t| t.x)
                .ok_or(format!("`{label}` not drawn"))
        };
        for label in ["Hello", "9:05 AM"] {
            let at = x(label)?;
            assert_eq!(at < 200.0, left_half, "{direction:?}: {label} at {at}");
        }
    }
    Ok(())
}
