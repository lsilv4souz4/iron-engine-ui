//! Pointer, focus, IME and validation contracts.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

struct Frame {
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

fn frame(root: &mut Box<dyn Widget>) -> Frame {
    let (mut i, mut t, mut oi, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut hits, mut boxes) = (Vec::new(), HashMap::new());
    let mut engine = LayoutEngine::new();
    let mut output = RenderOutput::new(&mut i, &mut t, &mut oi, &mut ot, &mut hits, &mut boxes);
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(600.0, 400.0),
        &ThemeManager::default(),
        600.0,
        400.0,
        &mut output,
    );
    root.update_layout_boxes(&boxes);
    Frame { hits, boxes }
}

fn center(f: &Frame, id: WidgetId) -> LogicalPoint {
    let r = f.boxes[&id];
    LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5)
}

fn hovered(root: &dyn Widget, id: WidgetId) -> Option<bool> {
    fn find(w: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
        if w.id() == id {
            return Some(w);
        }
        w.children().iter().find_map(|c| find(c.as_ref(), id))
    }
    find(root, id).and_then(|w| {
        format!("{w:?}")
            .split("is_hovered: ")
            .nth(1)
            .map(|s| s.starts_with("true"))
    })
}

/// NUC-03: moving from one button to its sibling clears the first hover, and
/// leaving the window (HOS-05) clears the last one.
#[test]
fn hover_moves_between_siblings_and_clears_on_cursor_left() {
    let a = Md3Button::new("A", ButtonVariant::Filled);
    let b = Md3Button::new("B", ButtonVariant::Filled);
    let (ida, idb) = (a.id, b.id);
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::row().with_child(a).with_child(b));
    let f = frame(&mut root);
    let mut im = InteractionManager::new();
    im.on_cursor_moved(center(&f, ida), &f.hits, &mut root, &f.boxes);
    assert_eq!(hovered(root.as_ref(), ida), Some(true));
    im.on_cursor_moved(center(&f, idb), &f.hits, &mut root, &f.boxes);
    assert_eq!(hovered(root.as_ref(), ida), Some(false), "hover stuck on A");
    assert_eq!(hovered(root.as_ref(), idb), Some(true));
    assert!(im.on_cursor_left(&mut root, &f.boxes));
    assert_eq!(
        hovered(root.as_ref(), idb),
        Some(false),
        "hover stuck after leaving"
    );
}

/// HOS-06: only the primary button activates a control.
#[test]
fn secondary_and_extra_buttons_do_not_click() {
    let clicks = Rc::new(Cell::new(0));
    let counter = clicks.clone();
    let button = Md3Button::new("Ok", ButtonVariant::Filled)
        .with_on_click(move || counter.set(counter.get() + 1));
    let id = button.id;
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(button));
    let f = frame(&mut root);
    let mut im = InteractionManager::new();
    let p = center(&f, id);
    for code in [2u8, 1, 3, 4, 7] {
        im.on_pointer_down(p, code, &f.hits, &mut root, &f.boxes);
        im.on_pointer_up(p, code, &f.hits, &mut root, &f.boxes);
    }
    assert_eq!(clicks.get(), 0, "non-primary button produced a click");
    im.on_pointer_down(p, 0, &f.hits, &mut root, &f.boxes);
    im.on_pointer_up(p, 0, &f.hits, &mut root, &f.boxes);
    assert_eq!(clicks.get(), 1);
}

/// HOS-07: a focused editable field reports its caret; read-only, unfocused
/// and non-text widgets do not.
#[test]
fn ime_caret_area_only_for_focused_editable_text() {
    let rect = LayoutRect::new(10.0, 20.0, 300.0, 56.0);
    let mut field = Md3TextField::new("Nome").with_value("abc");
    assert!(field.ime_caret_area(rect).is_none());
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let caret = field.ime_caret_area(rect);
    assert!(caret.is_some_and(|c| c.x > rect.x && c.y == rect.y && c.height == rect.height));
    field.set_readonly(true);
    assert!(field.ime_caret_area(rect).is_none());
    let button = Md3Button::new("Ok", ButtonVariant::Filled);
    assert!(button.ime_caret_area(rect).is_none());
}

/// WA-01: emptying an optional field clears an earlier validation error.
#[test]
fn optional_field_emptied_clears_previous_error() {
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 56.0);
    let mut field = Md3TextField::new("E-mail").with_value("x");
    field.validate_email();
    assert!(field.error_text().is_some());
    field.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    field.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: 8,
            shift: false,
            ctrl: false,
            alt: false,
        }),
        rect,
    );
    assert!(field.value().is_empty());
    assert!(
        field.error_text().is_none(),
        "error stuck on an empty optional field"
    );
}
