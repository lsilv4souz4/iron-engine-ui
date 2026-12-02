//! `Md3ContextMenu` and the cascade (`Md3TieredMenu`)
//! navigate through the same menu state machine: arrows skip disabled items and
//! separators and wrap around, Home/End, type-to-search, mnemonic, Enter
//! activates and the submenu keys mirror in RTL.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use support::*;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3TieredMenu;

fn press(w: &mut dyn Widget, k: KeyCode) -> EventResponse {
    w.handle_event(&key(k.vk()), LayoutRect::default())
}

fn letter(w: &mut dyn Widget, c: u8) -> EventResponse {
    w.handle_event(&key(c as u32), LayoutRect::default())
}

fn items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("a", "Alpha"),
        Md3MenuItem::new("b", "Beta").disabled(),
        Md3MenuItem::separator(),
        Md3MenuItem::new("c", "Charlie"),
        Md3MenuItem::new("d", "Delta"),
    ]
}

fn context() -> Md3ContextMenu {
    let mut m = Md3ContextMenu::new(items());
    m.show(10.0, 10.0);
    m
}

fn tiered() -> Md3TieredMenu {
    let mut m = Md3TieredMenu::new(items());
    m.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    m
}

fn ctx_label(m: &Md3ContextMenu) -> Option<String> {
    m.hovered_index().map(|i| m.items()[i].label.clone())
}

#[test]
fn arrows_skip_disabled_and_separators_and_wrap() {
    let mut c = context();
    let mut t = tiered();
    let mut seq_c = Vec::new();
    let mut seq_t = Vec::new();
    // Focus already lights the first item of the static list.
    seq_t.push(t.active_label());
    for k in 0..4 {
        press(&mut c, KeyCode::ArrowDown);
        seq_c.push(ctx_label(&c));
        if k < 3 {
            press(&mut t, KeyCode::ArrowDown);
            seq_t.push(t.active_label());
        }
    }
    let want: Vec<Option<String>> = ["Alpha", "Charlie", "Delta", "Alpha"]
        .iter()
        .map(|s| Some(s.to_string()))
        .collect();
    assert_eq!(seq_c, want);
    assert_eq!(seq_t, want);
    press(&mut c, KeyCode::ArrowUp);
    press(&mut t, KeyCode::ArrowUp);
    assert_eq!(ctx_label(&c).as_deref(), Some("Delta"));
    assert_eq!(t.active_label().as_deref(), Some("Delta"));
}

#[test]
fn home_and_end() {
    let mut c = context();
    let mut t = tiered();
    press(&mut c, KeyCode::End);
    press(&mut t, KeyCode::End);
    assert_eq!(ctx_label(&c).as_deref(), Some("Delta"));
    assert_eq!(t.active_label().as_deref(), Some("Delta"));
    press(&mut c, KeyCode::Home);
    press(&mut t, KeyCode::Home);
    assert_eq!(ctx_label(&c).as_deref(), Some("Alpha"));
    assert_eq!(t.active_label().as_deref(), Some("Alpha"));
}

#[test]
fn type_ahead_moves_the_highlight() {
    let mut c = context();
    let r = letter(&mut c, b'D');
    assert_ne!(r, EventResponse::Ignored);
    assert_eq!(ctx_label(&c).as_deref(), Some("Delta"));
    assert!(c.is_open(), "type-ahead does not activate");
    let mut t = tiered();
    letter(&mut t, b'D');
    assert_eq!(t.active_label().as_deref(), Some("Delta"));
}

#[test]
fn context_menu_type_ahead_skips_disabled() {
    let mut c = context();
    // "Beta" is disabled: B lights nothing.
    letter(&mut c, b'B');
    assert_eq!(ctx_label(&c), None);
}

#[test]
fn context_menu_mnemonic_activates() {
    let mut c = Md3ContextMenu::new(vec![
        Md3MenuItem::new("open", "Open"),
        Md3MenuItem::new("save", "Sa&ve"),
    ]);
    c.show(0.0, 0.0);
    letter(&mut c, b'V');
    assert_eq!(c.take_selected().as_deref(), Some("save"));
    assert!(!c.is_open());
}

#[test]
fn enter_activates() {
    let mut c = context();
    press(&mut c, KeyCode::ArrowDown);
    press(&mut c, KeyCode::ArrowDown);
    press(&mut c, KeyCode::Enter);
    assert_eq!(c.take_selected().as_deref(), Some("c"));
    let mut t = tiered();
    press(&mut t, KeyCode::ArrowDown);
    press(&mut t, KeyCode::Enter);
    assert_eq!(t.last_action(), Some("c"));
}

fn nested() -> Vec<Md3MenuItem> {
    vec![Md3MenuItem::new("p", "Parent").with_submenu(vec![
        Md3MenuItem::new("x", "Child X"),
        Md3MenuItem::new("y", "Child Y"),
    ])]
}

#[test]
fn rtl_mirrors_submenu_keys() -> Result<(), String> {
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut c = Md3ContextMenu::new(nested());
    c.set_rtl(true);
    c.show(400.0, 10.0);
    c.place_in(LayoutRect::new(400.0, 10.0, 0.0, 0.0), viewport);
    press(&mut c, KeyCode::ArrowDown);
    assert_eq!(press(&mut c, KeyCode::ArrowRight), EventResponse::Ignored);
    assert!(c.open_submenu_ref().is_none());
    press(&mut c, KeyCode::ArrowLeft);
    let (_, sub) = c.open_submenu_ref().ok_or("Left opens in RTL")?;
    assert_eq!(sub.hovered_index(), Some(0));
    press(&mut c, KeyCode::ArrowRight);
    assert!(c.open_submenu_ref().is_none(), "Right closes in RTL");
    assert!(c.is_open());

    // LTR: Right opens, Left closes (context menu and cascade).
    let mut l = Md3ContextMenu::new(nested());
    l.show(10.0, 10.0);
    l.place_in(LayoutRect::new(10.0, 10.0, 0.0, 0.0), viewport);
    press(&mut l, KeyCode::ArrowDown);
    press(&mut l, KeyCode::ArrowRight);
    assert!(l.open_submenu_ref().is_some());
    press(&mut l, KeyCode::ArrowLeft);
    assert!(l.open_submenu_ref().is_none());

    let mut t = Md3TieredMenu::new(nested());
    t.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    press(&mut t, KeyCode::ArrowRight);
    assert_eq!(t.open_depth(), 2);
    assert_eq!(t.active_label().as_deref(), Some("Child X"));
    press(&mut t, KeyCode::ArrowLeft);
    assert_eq!(t.open_depth(), 1);
    Ok(())
}
