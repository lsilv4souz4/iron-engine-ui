//! `Md3MenuBar` with `with_native_menu` publishes the menus to the system
//! bar (macOS), disappears from the window and receives the activations back. Without a
//! system bar, nothing changes.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::keyboard::{KeyChord, KeyCode};
use iron_engine_ui::core::widget::tick_child;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::platform::{NativeCheck, NativeMenu, NativeMenuItem};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::native_menu::{
    native_menu_chord, queue_native_menu_action, set_native_menu_supported, take_native_menu_update,
};
use iron_engine_ui::widgets::{Md3MenuBar, MenuModel};

type R = Result<(), String>;

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap_or(KeyChord::new(KeyCode::F12))
}

fn model() -> Vec<MenuModel> {
    vec![
        MenuModel::new(
            "&File",
            vec![
                Md3MenuItem::new("save", "&Save").with_accelerator(chord("Ctrl+S")),
                Md3MenuItem::new("export", "&Export")
                    .with_submenu(vec![Md3MenuItem::new("pdf", "PDF")]),
                Md3MenuItem::separator(),
                Md3MenuItem::new("print", "Print").disabled(),
            ],
        ),
        MenuModel::new(
            "&View",
            vec![
                Md3MenuItem::checkbox("grid", "&Grid", true),
                Md3MenuItem::radio("zoom100", "Zoom 100%", true),
            ],
        ),
    ]
}

fn bar() -> (Md3MenuBar, Rc<RefCell<Vec<String>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let bar = Md3MenuBar::new(model())
        .with_native_menu(true)
        .with_on_action(move |id| sink.borrow_mut().push(id.into()));
    (bar, log)
}

fn published(seen: u64) -> Result<(u64, Vec<NativeMenu>), String> {
    take_native_menu_update(seen).ok_or_else(|| "no new publication".to_string())
}

fn item<'a>(menus: &'a [NativeMenu], id: &str) -> Option<&'a NativeMenuItem> {
    fn find<'a>(items: &'a [NativeMenuItem], id: &str) -> Option<&'a NativeMenuItem> {
        items.iter().find_map(|i| match i {
            NativeMenuItem::Action { id: own, .. } if own == id => Some(i),
            NativeMenuItem::Submenu { items, .. } => find(items, id),
            _ => None,
        })
    }
    menus.iter().find_map(|m| find(&m.items, id))
}

fn check_of(menus: &[NativeMenu], id: &str) -> Option<NativeCheck> {
    match item(menus, id)? {
        NativeMenuItem::Action { check, .. } => Some(*check),
        _ => None,
    }
}

#[test]
fn without_a_system_menu_bar_the_bar_stays_in_the_window() -> R {
    set_native_menu_supported(false);
    let (mut bar, _) = bar();
    let rect = std_layout(&mut bar, 800.0)?;
    assert!(!bar.is_native_menu());
    assert!(rect.height > 0.0, "the bar is still drawn");
    assert!(take_native_menu_update(0).is_none(), "nothing is published");
    assert!(bar.accessibility_node(rect).is_some());
    Ok(())
}

#[test]
fn the_bar_publishes_its_menus_and_leaves_the_window() -> R {
    set_native_menu_supported(true);
    let (mut bar, _) = bar();
    let rect = std_layout(&mut bar, 800.0)?;
    assert!(bar.is_native_menu());
    assert_eq!(rect.height, 0.0, "the bar takes no space in the window");
    assert!(!bar.is_focusable());
    assert!(
        bar.accessibility_node(rect).is_none(),
        "the system exposes the menu"
    );
    let (_, menus) = published(0)?;
    let labels: Vec<_> = menus.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(labels, ["File", "View"], "without the mnemonic markers");
    let file = &menus[0].items;
    assert!(
        matches!(&file[0], NativeMenuItem::Action { label, shortcut: Some(s), enabled: true, .. }
        if label == "Save" && s.key == "s" && s.primary && !s.shift && !s.alt)
    );
    assert!(
        matches!(&file[1], NativeMenuItem::Submenu { label, items, .. }
        if label == "Export" && items.len() == 1)
    );
    assert_eq!(file[2], NativeMenuItem::Separator);
    assert!(matches!(
        &file[3],
        NativeMenuItem::Action { enabled: false, .. }
    ));
    assert_eq!(check_of(&menus, "grid"), Some(NativeCheck::Check(true)));
    assert_eq!(check_of(&menus, "zoom100"), Some(NativeCheck::Radio(true)));
    assert_eq!(native_menu_chord("save"), Some(chord("Ctrl+S")));
    assert_eq!(native_menu_chord("grid"), None);
    Ok(())
}

#[test]
fn system_activations_fire_the_item_and_republish_its_state() -> R {
    set_native_menu_supported(true);
    let (mut bar, log) = bar();
    std_layout(&mut bar, 800.0)?;
    let (generation, _) = published(0)?;
    assert!(!tick_child(&mut bar, FRAME) || settle(&mut bar).is_some());

    queue_native_menu_action("grid");
    queue_native_menu_action("print");
    tick_child(&mut bar, FRAME);
    assert_eq!(*log.borrow(), ["grid"], "a disabled item does not fire");
    let (after, menus) = published(generation)?;
    assert_eq!(check_of(&menus, "grid"), Some(NativeCheck::Check(false)));

    // The host replays shortcuts through the keyboard path.
    let ctrl_s = DomEvent::new(DomEventKind::KeyDown {
        key_code: KeyCode::from_vk(u32::from(b'S')).map_or(0, KeyCode::vk),
        shift: false,
        ctrl: true,
        alt: false,
    });
    let response = bar.handle_global_shortcut(&ctrl_s, &Default::default());
    assert_eq!(response, EventResponse::Consumed);
    assert_eq!(*log.borrow(), ["grid", "save"]);

    // Alt and F10 belong to the in-window bar only.
    assert_eq!(
        bar.handle_global_shortcut(&key(121), &Default::default()),
        EventResponse::Ignored
    );

    // At rest nothing is republished.
    assert!(settle(&mut bar).is_some());
    std_layout(&mut bar, 800.0)?;
    assert!(take_native_menu_update(after).is_none());
    Ok(())
}

#[test]
fn dropping_or_turning_off_the_bar_withdraws_the_menus() -> R {
    set_native_menu_supported(true);
    let (mut bar, _) = bar();
    std_layout(&mut bar, 800.0)?;
    let (generation, _) = published(0)?;
    bar.set_native_menu(false);
    let (generation, menus) = published(generation)?;
    assert!(menus.is_empty(), "turning it off asks the host to clear");
    let rect = std_layout(&mut bar, 800.0)?;
    assert!(rect.height > 0.0, "the bar returns to the window");

    bar.set_native_menu(true);
    std_layout(&mut bar, 800.0)?;
    let (generation, menus) = published(generation)?;
    assert_eq!(menus.len(), 2);
    drop(bar);
    let (_, menus) = published(generation)?;
    assert!(menus.is_empty(), "a destroyed bar removes the menus");
    Ok(())
}
