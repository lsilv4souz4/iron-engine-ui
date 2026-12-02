//! A menu taller than its box shows a scrollbar thumb that follows
//! the wheel; a menu button's popup fades in by default (and `with_animated_reveal(false)` makes it instant).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use crate::support;
use support::*;

use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3MenuButton;

fn many(n: usize) -> Vec<Md3MenuItem> {
    (0..n)
        .map(|i| Md3MenuItem::new(format!("item{i}"), format!("Item {i}")))
        .collect()
}

fn wheel(x: f32, y: f32, dy: f32) -> DomEvent {
    let mut e = DomEvent::new(DomEventKind::Wheel {
        delta_x: 0.0,
        delta_y: dy,
    });
    e.client_x = x;
    e.client_y = y;
    e
}

#[test]
fn a_tall_menu_shows_a_thumb_that_follows_the_scroll() {
    let viewport = LayoutRect::new(0.0, 0.0, 600.0, 300.0);
    let mut menu = Md3ContextMenu::new(many(40));
    menu.show(10.0, 50.0);
    menu.place_in(LayoutRect::new(10.0, 10.0, 80.0, 40.0), viewport);
    let bounds = menu.bounds();
    assert!(bounds.height <= 300.0, "capped at the viewport: {bounds:?}");
    let thumb = menu
        .scrollbar_thumb()
        .expect("a thumb while the items overflow");
    assert!(
        thumb.height < bounds.height * 0.5,
        "a short thumb: {thumb:?}"
    );
    assert!(
        (thumb.x + thumb.width - (bounds.x + bounds.width)).abs() <= 2.5,
        "at the end edge: {thumb:?} in {bounds:?}"
    );
    let before = thumb.y;
    let center = (
        bounds.x + bounds.width * 0.5,
        bounds.y + bounds.height * 0.5,
    );
    menu.handle_event(&wheel(center.0, center.1, -400.0), bounds);
    let after = menu.scrollbar_thumb().expect("still overflowing").y;
    assert!(
        after > before,
        "the thumb moved down with the scroll: {before} -> {after}"
    );

    let mut short = Md3ContextMenu::new(many(3));
    short.show(10.0, 50.0);
    short.place_in(LayoutRect::new(10.0, 10.0, 80.0, 40.0), viewport);
    assert!(
        short.scrollbar_thumb().is_none(),
        "no thumb when everything fits"
    );
}

#[test]
fn a_menu_button_popup_fades_in_by_default() {
    let mut button: Box<dyn Widget> = Box::new(Md3MenuButton::new("More", many(4)));
    let frame = Frame::draw(&mut button, 400.0, 300.0);
    let rect = frame.boxes[&button.id()];
    let at = LogicalPoint::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    let mut e = DomEvent::new(DomEventKind::Click);
    e.client_x = at.x;
    e.client_y = at.y;
    button.handle_event(&e, rect);
    let reveal = |b: &dyn Widget| {
        b.as_any()
            .downcast_ref::<Md3MenuButton>()
            .map(Md3MenuButton::reveal_value)
            .unwrap_or(f32::NAN)
    };
    assert!(
        button
            .as_any()
            .downcast_ref::<Md3MenuButton>()
            .is_some_and(Md3MenuButton::is_open),
        "the click opens the menu"
    );
    button.tick(1.0 / 60.0);
    let early = reveal(button.as_ref());
    assert!(
        early > 0.0 && early < 1.0,
        "fading in after one frame: {early}"
    );
    for _ in 0..120 {
        button.tick(1.0 / 60.0);
    }
    assert!(
        (reveal(button.as_ref()) - 1.0).abs() < 1e-3,
        "fully shown after two seconds"
    );

    let mut instant: Box<dyn Widget> =
        Box::new(Md3MenuButton::new("More", many(4)).with_animated_reveal(false));
    let frame = Frame::draw(&mut instant, 400.0, 300.0);
    let rect = frame.boxes[&instant.id()];
    let mut e = DomEvent::new(DomEventKind::Click);
    e.client_x = rect.x + rect.width * 0.5;
    e.client_y = rect.y + rect.height * 0.5;
    instant.handle_event(&e, rect);
    instant.tick(1.0 / 60.0);
    assert!(
        (reveal(instant.as_ref()) - 1.0).abs() < 1e-3,
        "instant when asked: {}",
        reveal(instant.as_ref())
    );
}
