//! Geometric arrow-key navigation (TV and remote-control style).
//!
//! On, an arrow the focused widget ignores moves the focus to the nearest
//! focusable widget in that direction, inside the top modal, scrolling it
//! into view. Off by default on the desktop: the arrows keep scrolling.

use crate::support::*;

use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Modal, ModalController};

const W: f32 = 640.0;
const H: f32 = 480.0;
const LEFT: u32 = 37;
const UP: u32 = 38;
const RIGHT: u32 = 39;
const DOWN: u32 = 40;

fn key(key_code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

fn press(im: &mut InteractionManager, root: &mut Box<dyn Widget>, frame: &Frame, code: u32) {
    im.dispatch_keyboard_event(&key(code), root, &frame.hits, &frame.boxes);
}

/// A 3 x 3 grid of buttons; `ids[row][col]`.
fn grid() -> (FlexContainer, Vec<Vec<WidgetId>>) {
    let mut column = FlexContainer::col();
    column.style.gap_row = CssValue::Dp(16.0);
    let mut ids = Vec::new();
    for row in 0..3 {
        let mut line = FlexContainer::row();
        line.style.gap_col = CssValue::Dp(16.0);
        let mut row_ids = Vec::new();
        for col in 0..3 {
            let button = Md3Button::new(format!("{row}{col}"), ButtonVariant::Tonal);
            row_ids.push(button.id);
            line.add_child(button);
        }
        ids.push(row_ids);
        column.add_child(line);
    }
    (column, ids)
}

fn at(ids: &[Vec<WidgetId>], row: usize, col: usize) -> Result<WidgetId, String> {
    ids.get(row)
        .and_then(|r| r.get(col))
        .copied()
        .ok_or_else(|| format!("no cell {row},{col}"))
}

#[test]
fn a_grid_of_buttons_moves_right_down_left_and_up() -> Result<(), String> {
    let (column, ids) = grid();
    let mut root: Box<dyn Widget> = Box::new(column);
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new().with_spatial_navigation(true);
    im.set_keyboard_focus(Some(at(&ids, 0, 0)?), &mut root, &frame.boxes);
    for (code, row, col) in [
        (RIGHT, 0, 1),
        (RIGHT, 0, 2),
        (RIGHT, 0, 2), // the edge: nowhere to go
        (DOWN, 1, 2),
        (LEFT, 1, 1),
        (DOWN, 2, 1),
        (LEFT, 2, 0),
        (UP, 1, 0),
        (UP, 0, 0),
    ] {
        press(&mut im, &mut root, &frame, code);
        assert_eq!(im.focused_widget, Some(at(&ids, row, col)?), "key {code}");
    }
    // Nothing focused yet: an arrow focuses the first widget in reading order.
    let mut fresh = InteractionManager::new().with_spatial_navigation(true);
    press(&mut fresh, &mut root, &frame, DOWN);
    assert_eq!(fresh.focused_widget, Some(at(&ids, 0, 0)?));
    Ok(())
}

#[test]
fn spatial_navigation_is_off_by_default_on_the_desktop() -> Result<(), String> {
    let (column, ids) = grid();
    let mut root: Box<dyn Widget> = Box::new(column);
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    assert!(!im.spatial_navigation());
    let start = at(&ids, 0, 0)?;
    im.set_keyboard_focus(Some(start), &mut root, &frame.boxes);
    for code in [RIGHT, DOWN] {
        press(&mut im, &mut root, &frame, code);
        assert_eq!(im.focused_widget, Some(start), "key {code}");
    }
    Ok(())
}

#[test]
fn arrows_inside_a_text_field_do_not_jump_out() -> Result<(), String> {
    let before = Md3Button::new("Antes", ButtonVariant::Text);
    let field = Md3TextField::new("Nome");
    let after = Md3Button::new("Depois", ButtonVariant::Text);
    let field_id = field.id();
    let mut row = FlexContainer::row()
        .with_child(before)
        .with_child(field)
        .with_child(after);
    row.style.gap_col = CssValue::Dp(16.0);
    let mut root: Box<dyn Widget> = Box::new(row);
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new().with_spatial_navigation(true);
    im.set_keyboard_focus(Some(field_id), &mut root, &frame.boxes);
    im.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("abc".into())),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    // Inside the text, at its start and past its end: the caret moves, the
    // focus stays.
    for code in [LEFT, LEFT, LEFT, LEFT, RIGHT, RIGHT, RIGHT, RIGHT, RIGHT] {
        press(&mut im, &mut root, &frame, code);
        assert_eq!(im.focused_widget, Some(field_id), "key {code}");
    }
    Ok(())
}

#[test]
fn focus_never_leaves_the_open_modal() -> Result<(), String> {
    let (base, ids) = grid();
    let mut content = FlexContainer::col();
    content.style.gap_row = CssValue::Dp(16.0);
    let first = Md3Button::new("Confirmar", ButtonVariant::Filled);
    let second = Md3Button::new("Cancelar", ButtonVariant::Text);
    let (first_id, second_id) = (first.id, second.id);
    content.add_child(first);
    content.add_child(second);
    let controller = ModalController::new();
    controller.open();
    let mut root: Box<dyn Widget> =
        Box::new(Md3Modal::new(base, content, controller).with_animated_reveal(false));
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new().with_spatial_navigation(true);
    im.set_keyboard_focus(Some(first_id), &mut root, &frame.boxes);
    press(&mut im, &mut root, &frame, DOWN);
    assert_eq!(im.focused_widget, Some(second_id), "moves inside the modal");
    let base_ids: Vec<WidgetId> = ids.iter().flatten().copied().collect();
    for code in [
        LEFT, UP, UP, RIGHT, DOWN, DOWN, LEFT, LEFT, UP, RIGHT, RIGHT,
    ] {
        press(&mut im, &mut root, &frame, code);
        let focused = im.focused_widget.ok_or("focus lost")?;
        assert!(!base_ids.contains(&focused), "key {code} left the modal");
    }
    Ok(())
}

#[test]
fn an_off_screen_target_is_scrolled_into_view() -> Result<(), String> {
    let mut column = FlexContainer::col();
    column.style.gap_row = CssValue::Dp(24.0);
    let mut ids = Vec::new();
    for n in 0..12 {
        let button = Md3Button::new(format!("Item {n}"), ButtonVariant::Outlined);
        ids.push(button.id);
        column.add_child(button);
    }
    let height = 200.0;
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(column));
    let mut frame = Frame::draw(&mut root, W, height);
    let first_hidden = ids
        .iter()
        .position(|id| frame.boxes.get(id).is_some_and(|r| r.y >= height))
        .ok_or("every item fits: nothing to scroll")?;
    let mut im = InteractionManager::new().with_spatial_navigation(true);
    im.set_keyboard_focus(ids.first().copied(), &mut root, &frame.boxes);
    for _ in 0..first_hidden {
        press(&mut im, &mut root, &frame, DOWN);
        frame = Frame::draw(&mut root, W, height);
    }
    let target = ids.get(first_hidden).copied();
    assert_eq!(
        im.focused_widget, target,
        "the focus reached the hidden item"
    );
    let rect = target
        .and_then(|id| frame.boxes.get(&id))
        .ok_or("no box for the target")?;
    assert!(
        rect.y >= 0.0 && rect.y + rect.height <= height + 0.5,
        "the target is scrolled into view: {rect:?}"
    );
    Ok(())
}
