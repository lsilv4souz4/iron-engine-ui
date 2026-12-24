//! Cascading menus taller than the window scroll
//! (the keyboard brings the lit item into view; the wheel scrolls the level).

use crate::support;
use support::*;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3MegaMenu, Md3MenuBar, MegaMenuCategory, MegaMenuColumn, MenuModel,
};

const W: f32 = 600.0;
const H: f32 = 300.0;

fn many(prefix: &str) -> Vec<Md3MenuItem> {
    (0..40)
        .map(|i| Md3MenuItem::new(format!("{prefix}{i}"), format!("{prefix} {i}")))
        .collect()
}

fn text_y(frame: &Frame, label: &str) -> Option<f32> {
    frame
        .overlay_text
        .iter()
        .find(|t| t.text.as_str() == label)
        .map(|t| t.baseline_y)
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

fn bar_root() -> Box<dyn Widget> {
    Box::new(Md3MenuBar::new(vec![MenuModel::new("List", many("Item"))]))
}

fn bar_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3MenuBar, String> {
    root.as_any_mut()
        .downcast_mut::<Md3MenuBar>()
        .ok_or_else(|| "no scrollbar".to_string())
}

#[test]
fn menubar_end_key_scrolls_the_last_item_into_view() -> Result<(), String> {
    let mut root = bar_root();
    Frame::draw(&mut root, W, H);
    let bar = bar_mut(&mut root)?;
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    bar.handle_event(&key(KeyCode::ArrowDown.vk()), LayoutRect::default());
    bar.handle_event(&key(KeyCode::End.vk()), LayoutRect::default());
    let frame = Frame::draw(&mut root, W, H);
    let y = text_y(&frame, "Item 39").ok_or("Item 39 not drawn")?;
    assert!(y > 0.0 && y < H, "the last item stays visible: y={y}");
    let first = text_y(&frame, "Item 0");
    assert!(
        first.is_none_or(|y| y < 0.0),
        "the first item scrolled out: {first:?}"
    );
    Ok(())
}

#[test]
fn menubar_wheel_scrolls_a_tall_level() -> Result<(), String> {
    let mut root = bar_root();
    Frame::draw(&mut root, W, H);
    let bar = bar_mut(&mut root)?;
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    bar.handle_event(&key(KeyCode::ArrowDown.vk()), LayoutRect::default());
    let before = Frame::draw(&mut root, W, H);
    let y0 = text_y(&before, "Item 5").ok_or("Item 5")?;
    let bar = bar_mut(&mut root)?;
    let level = bar.menu_rects().first().copied().ok_or("no level")?;
    assert!(
        level.y + level.height <= H + 0.5,
        "the level fits in the window"
    );
    let (cx, cy) = center(level);
    let response = bar.handle_event(&wheel(cx, cy, -120.0), LayoutRect::default());
    assert_eq!(response, EventResponse::Consumed);
    let after = Frame::draw(&mut root, W, H);
    let y1 = text_y(&after, "Item 5").ok_or("Item 5")?;
    assert!(y1 < y0 - 60.0, "the wheel scrolled the level: {y0} -> {y1}");
    // Never past the end.
    let bar = bar_mut(&mut root)?;
    for _ in 0..50 {
        bar.handle_event(&wheel(cx, cy, -500.0), LayoutRect::default());
    }
    let end = Frame::draw(&mut root, W, H);
    let last = text_y(&end, "Item 39").ok_or("Item 39")?;
    assert!(last < H, "the end stays inside the window: {last}");
    Ok(())
}

#[test]
fn mega_menu_panel_scrolls_to_the_keyboard_cursor() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3MegaMenu::new(vec![MegaMenuCategory::new(
        "Products",
        vec![MegaMenuColumn::new("All", many("Prod"))],
    )]));
    Frame::draw(&mut root, W, H);
    let mega = root
        .as_any_mut()
        .downcast_mut::<Md3MegaMenu>()
        .ok_or("no mega menu")?;
    mega.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    mega.handle_event(&key(KeyCode::ArrowDown.vk()), LayoutRect::default());
    Frame::draw(&mut root, W, H);
    let mega = root
        .as_any_mut()
        .downcast_mut::<Md3MegaMenu>()
        .ok_or("no mega menu")?;
    mega.handle_event(&key(KeyCode::End.vk()), LayoutRect::default());
    let frame = Frame::draw(&mut root, W, H);
    let y = text_y(&frame, "Prod 39").ok_or("Prod 39 not drawn")?;
    assert!(y > 0.0 && y < H, "the last item stays visible: y={y}");
    Ok(())
}
