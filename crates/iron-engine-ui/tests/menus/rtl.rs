//! Menus in RTL. The bar mirrors the arrows between the titles, the
//! menu opens aligned to the end of the title and the submenus open to the left.
//! LTR keeps the old behavior.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use support::*;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3MenuBar, MenuModel};

const W: f32 = 800.0;
const BAR_H: f32 = 48.0;

fn bar() -> Md3MenuBar {
    Md3MenuBar::new(vec![
        MenuModel::new(
            "&File of the long documents project",
            vec![
                Md3MenuItem::new("new", "&New"),
                Md3MenuItem::new("export", "&Export").with_submenu(vec![
                    Md3MenuItem::new("pdf", "PDF"),
                    Md3MenuItem::new("png", "PNG"),
                ]),
            ],
        ),
        MenuModel::new(
            "&Edit with long tool names",
            vec![Md3MenuItem::new("undo", "&Undo")],
        ),
        MenuModel::new(
            "&View",
            vec![
                Md3MenuItem::new("zoom", "&Zoom"),
                Md3MenuItem::new("export", "&Export").with_submenu(vec![
                    Md3MenuItem::new("pdf", "PDF"),
                    Md3MenuItem::new("png", "PNG"),
                ]),
            ],
        ),
    ])
}

/// Draws the bar as the root with the theme's text direction.
fn draw(direction: TextDirection) -> Box<dyn Widget> {
    let mut root: Box<dyn Widget> = Box::new(bar());
    let mut theme = ThemeManager::default();
    theme.set_text_direction(direction);
    let _ = Frame::draw_with(&mut root, W, BAR_H, &theme);
    root
}

fn bar_ref(root: &dyn Widget) -> Result<&Md3MenuBar, String> {
    root.as_any()
        .downcast_ref::<Md3MenuBar>()
        .ok_or_else(|| "root is not Md3MenuBar".to_string())
}

fn send(root: &mut Box<dyn Widget>, code: KeyCode) {
    root.handle_event(&key(code.vk()), LayoutRect::new(0.0, 0.0, W, BAR_H));
}

fn focus(root: &mut Box<dyn Widget>) {
    root.handle_event(
        &iron_engine_ui::js::events::DomEvent::new(iron_engine_ui::js::events::DomEventKind::Focus),
        LayoutRect::default(),
    );
}

/// Smallest and largest x among the open levels (parent and submenu).
fn extremes(rects: &[LayoutRect]) -> (LayoutRect, LayoutRect) {
    let mut sorted = rects.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));
    (sorted[0], sorted[sorted.len() - 1])
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

#[test]
fn rtl_menubar_arrows_mirror_between_titles() -> Result<(), String> {
    let mut root = draw(TextDirection::Rtl);
    focus(&mut root);
    send(&mut root, KeyCode::ArrowLeft);
    assert_eq!(
        bar_ref(root.as_ref())?.focused_title(),
        1,
        "Left goes to the next in RTL"
    );
    send(&mut root, KeyCode::ArrowRight);
    assert_eq!(
        bar_ref(root.as_ref())?.focused_title(),
        0,
        "Right goes back in RTL"
    );
    Ok(())
}

#[test]
fn ltr_menubar_arrows_keep_old_behaviour() -> Result<(), String> {
    let mut root = draw(TextDirection::Ltr);
    focus(&mut root);
    send(&mut root, KeyCode::ArrowRight);
    assert_eq!(
        bar_ref(root.as_ref())?.focused_title(),
        1,
        "Right goes to the next in LTR"
    );
    send(&mut root, KeyCode::Home);
    send(&mut root, KeyCode::ArrowLeft);
    assert_eq!(
        bar_ref(root.as_ref())?.focused_title(),
        2,
        "Left wraps around in LTR"
    );
    Ok(())
}

#[test]
fn rtl_open_menu_aligns_to_title_end_and_ltr_to_start() -> Result<(), String> {
    // LTR: the menu aligns to the start of the title.
    let mut ltr = draw(TextDirection::Ltr);
    focus(&mut ltr);
    send(&mut ltr, KeyCode::ArrowRight);
    send(&mut ltr, KeyCode::ArrowRight);
    send(&mut ltr, KeyCode::ArrowDown);
    let title = bar_ref(ltr.as_ref())?.title_rects(LayoutRect::new(0.0, 0.0, W, BAR_H))[2];
    let menu = bar_ref(ltr.as_ref())?.menu_rects()[0];
    assert!(
        approx(menu.x, title.x),
        "LTR: menu at the start of the title"
    );

    // RTL: the menu aligns to the end of the title.
    let mut rtl = draw(TextDirection::Rtl);
    focus(&mut rtl);
    send(&mut rtl, KeyCode::ArrowLeft);
    send(&mut rtl, KeyCode::ArrowLeft);
    send(&mut rtl, KeyCode::ArrowDown);
    let title = bar_ref(rtl.as_ref())?.title_rects(LayoutRect::new(0.0, 0.0, W, BAR_H))[2];
    let menu = bar_ref(rtl.as_ref())?.menu_rects()[0];
    assert!(
        approx(menu.x + menu.width, title.x + title.width),
        "RTL: menu at the end of the title"
    );
    Ok(())
}

#[test]
fn rtl_submenu_opens_to_the_left_and_ltr_to_the_right() -> Result<(), String> {
    // LTR: ArrowRight opens the submenu, to the right of the parent menu.
    let mut ltr = draw(TextDirection::Ltr);
    focus(&mut ltr);
    send(&mut ltr, KeyCode::ArrowRight);
    send(&mut ltr, KeyCode::ArrowRight);
    send(&mut ltr, KeyCode::ArrowDown);
    send(&mut ltr, KeyCode::ArrowDown);
    send(&mut ltr, KeyCode::ArrowRight);
    let rects = bar_ref(ltr.as_ref())?.menu_rects();
    assert_eq!(rects.len(), 2, "LTR: submenu open");
    let (left, right) = extremes(&rects);
    assert!(
        right.x >= left.x + left.width - 0.5,
        "LTR: submenu on the right"
    );

    // RTL: ArrowLeft opens the submenu, to the left of the parent menu.
    let mut rtl = draw(TextDirection::Rtl);
    focus(&mut rtl);
    send(&mut rtl, KeyCode::ArrowLeft);
    send(&mut rtl, KeyCode::ArrowLeft);
    send(&mut rtl, KeyCode::ArrowDown);
    send(&mut rtl, KeyCode::ArrowDown);
    send(&mut rtl, KeyCode::ArrowLeft);
    let rects = bar_ref(rtl.as_ref())?.menu_rects();
    assert_eq!(rects.len(), 2, "RTL: submenu open");
    let (left, right) = extremes(&rects);
    assert!(
        left.x + left.width <= right.x + 0.5,
        "RTL: submenu on the left"
    );
    Ok(())
}
