//! Every component that scrolls by itself follows the same wheel: a negative
//! `delta_y` (the wheel turned toward the user) goes toward the end, a
//! positive one comes back, and at an edge the turn goes on to the page.

use crate::support::*;

use iron_engine_ui::core::theme::TextDirection;
use iron_engine_ui::css::CssContext;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::{LayoutEngine, Point};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{DatePickerView, Md3CodeEditor, Md3DatePicker};

fn layout_dir(
    w: &mut dyn Widget,
    width: f32,
    direction: TextDirection,
) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(width, 800.0).with_direction(direction);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, width, 800.0)
        .map_err(|e| format!("{e:?}"))?;
    engine
        .get_layout_rect(node, Point::ZERO)
        .ok_or_else(|| "not laid out".to_string())
}

fn turn<W: Widget>(w: &mut W, rect: LayoutRect, dy: f32) -> EventResponse {
    let event = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: dy,
        },
        rect.x + rect.width * 0.5,
        rect.y + rect.height * 0.5,
    );
    w.handle_event(&event, rect)
}

/// Down, down, up, then up past the start and down past the end.
fn follows_the_wheel<W: Widget>(name: &str, w: &mut W, rect: LayoutRect, at: impl Fn(&W) -> f64) {
    assert_eq!(at(w), 0.0, "{name}: starts at the top");
    assert_eq!(turn(w, rect, -60.0), EventResponse::Consumed, "{name}");
    let one = at(w);
    assert!(one > 0.0, "{name}: down goes toward the end");
    turn(w, rect, -60.0);
    let two = at(w);
    assert!(two > one, "{name}: down again goes on ({one} to {two})");
    turn(w, rect, 60.0);
    assert!(at(w) < two, "{name}: up comes back");
    turn(w, rect, 100_000.0);
    assert_eq!(at(w), 0.0, "{name}: up to the start");
    assert_eq!(
        turn(w, rect, 60.0),
        EventResponse::Ignored,
        "{name}: at the start the wheel goes on to the page"
    );
    turn(w, rect, -100_000.0);
    assert_eq!(
        turn(w, rect, -60.0),
        EventResponse::Ignored,
        "{name}: at the end the wheel goes on to the page"
    );
}

fn lines(n: usize) -> String {
    (0..n).map(|i| format!("line {i}\n\n")).collect()
}

#[test]
fn the_code_editor_follows_the_wheel() {
    let mut editor = Md3CodeEditor::new();
    editor.set_text(&lines(200));
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    follows_the_wheel("code editor", &mut editor, rect, |e| {
        e.scroll_line_offset as f64
    });
}

#[test]
fn the_document_follows_the_wheel() -> Result<(), String> {
    let mut document = Md3DocumentEditor::from_markdown(&lines(200));
    let rect = std_layout(&mut document, 400.0)?;
    paint(&document, rect);
    follows_the_wheel("document", &mut document, rect, |d| d.scroll_offset());
    Ok(())
}

#[test]
fn scrolling_tabs_follow_the_wheel_in_both_directions_of_reading() -> Result<(), String> {
    let items = |n: usize| -> Vec<TabItem> {
        (0..n)
            .map(|i| TabItem::new(format!("Long tab name {i}")))
            .collect()
    };
    for direction in [TextDirection::Ltr, TextDirection::Rtl] {
        let mut tabs = Md3Tabs::new("Many", items(20), TabsVariant::Secondary);
        let rect = layout_dir(&mut tabs, 300.0, direction)?;
        follows_the_wheel(&format!("tabs {direction:?}"), &mut tabs, rect, |t| {
            f64::from(t.scroll_offset())
        });
    }
    Ok(())
}

#[test]
fn the_years_of_the_date_picker_follow_the_wheel() {
    let mut picker = Md3DatePicker::new(2024, 5);
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 400.0);
    picker.set_view(DatePickerView::Years);
    // Where the first year of the range is: higher once the grid scrolls down.
    let top = |p: &Md3DatePicker| p.year_bounds(rect, 0).map_or(0.0, |r| r.y);
    let start = top(&picker);
    turn(&mut picker, rect, -40.0);
    assert!(top(&picker) < start, "down shows later years");
    turn(&mut picker, rect, 40.0);
    assert_eq!(top(&picker), start, "up comes back");
}
