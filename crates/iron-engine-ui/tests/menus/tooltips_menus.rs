//! Plain and rich tips,
//! menu button and context menu. Keyboard (Enter, Escape, arrows), `Tooltip`,
//! `Menu` and `MenuItem` roles, and idleness after settling.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3Button, Md3ContextMenu, Md3MenuButton, Md3MenuItem, Md3TooltipBox, TooltipContent,
};

const W: f32 = 400.0;
const H: f32 = 300.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

fn press(w: &mut dyn Widget, code: u32) {
    w.handle_event(&key(code), rect());
}

fn menu_items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("copiar", "Copy"),
        Md3MenuItem::new("colar", "Paste"),
    ]
}

#[test]
fn plain_tooltip_shows_on_request_and_escape_dismisses() -> Result<(), String> {
    let mut tip = Md3TooltipBox::new(
        Md3Button::new("Ok", ButtonVariant::Filled),
        TooltipContent::plain("Saves the file"),
    );
    tip.show();
    assert!(tip.is_shown(), "show() displays the tip");
    std_layout(&mut tip, W)?;
    focus(&mut tip);
    press(&mut tip, ESCAPE);
    assert!(!tip.is_shown(), "Escape dismisses the tip");
    Ok(())
}

#[test]
fn rich_tooltip_description_carries_title_and_text_and_a11y_node() -> Result<(), String> {
    let content = TooltipContent::rich(Some("Shortcut".to_string()), "Ctrl+S saves");
    assert!(content.description().contains("Ctrl+S saves"));
    let mut tip = Md3TooltipBox::new(Md3Button::new("Ok", ButtonVariant::Filled), content);
    tip.show();
    let mut root: Box<dyn Widget> = Box::new(tip);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let tooltip = q
        .by_role(AccessibilityRole::Tooltip)
        .first()
        .copied()
        .ok_or("rich tip has no Tooltip node")?;
    assert!(tooltip.bounds.width > 0.0, "node has an area");
    Ok(())
}

#[test]
fn menu_button_enter_opens_and_escape_closes() -> Result<(), String> {
    let mut menu =
        Md3MenuButton::new("Options", menu_items()).with_accessible_label("More options");
    let r = std_layout(&mut menu, W)?;
    let q = A11yQuery::of_widget(&menu, r);
    let node = q
        .by_role(AccessibilityRole::Button)
        .first()
        .copied()
        .ok_or("menu button has no node")?;
    assert_eq!(node.label.as_deref(), Some("More options"));
    focus(&mut menu);
    press(&mut menu, ENTER);
    assert!(menu.is_open(), "Enter opens the menu");
    press(&mut menu, ESCAPE);
    assert!(!menu.is_open(), "Escape closes the menu");
    Ok(())
}

#[test]
fn menu_button_selects_item_by_keyboard() -> Result<(), String> {
    let picked = Rc::new(RefCell::new(Vec::<String>::new()));
    let p = picked.clone();
    let mut menu = Md3MenuButton::new("Options", menu_items())
        .with_on_selected(move |id| p.borrow_mut().push(id.to_string()));
    std_layout(&mut menu, W)?;
    focus(&mut menu);
    press(&mut menu, ENTER);
    press(&mut menu, DOWN);
    press(&mut menu, ENTER);
    assert_eq!(picked.borrow().len(), 1, "one item chosen");
    assert!(!menu.is_open(), "choosing closes the menu");
    Ok(())
}

// `Md3ContextMenu` publishes the Menu node and the MenuItems.
#[test]
fn context_menu_exposes_menu_items() -> Result<(), String> {
    let mut ctx = Md3ContextMenu::new(menu_items());
    ctx.show(20.0, 20.0);
    let q = A11yQuery::of_widget(&ctx, ctx.bounds());
    assert!(!q.by_role(AccessibilityRole::Menu).is_empty(), "Menu role");
    assert_eq!(q.by_role(AccessibilityRole::MenuItem).len(), 2);
    Ok(())
}

#[test]
fn context_menu_escape_dismisses_without_selection() -> Result<(), String> {
    let mut ctx = Md3ContextMenu::new(menu_items());
    ctx.show(20.0, 20.0);
    std_layout(&mut ctx, W)?;
    focus(&mut ctx);
    press(&mut ctx, ESCAPE);
    assert_eq!(ctx.take_selected(), None, "Escape closes without choosing");
    Ok(())
}

#[test]
fn tooltip_menu_and_context_are_idle_once_settled() -> Result<(), String> {
    let mut tip = Md3TooltipBox::new(
        Md3Button::new("Ok", ButtonVariant::Filled),
        TooltipContent::plain("Tip"),
    );
    assert_idle(&mut tip, rect())?;
    let mut menu = Md3MenuButton::new("Options", menu_items());
    assert_idle(&mut menu, rect())?;
    let mut ctx = Md3ContextMenu::new(menu_items());
    assert_idle(&mut ctx, rect())
}
