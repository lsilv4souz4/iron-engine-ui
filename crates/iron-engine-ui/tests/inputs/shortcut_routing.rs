//! Single global-shortcut rule (module
//! `iron_engine_core::core::interaction`, "Global shortcuts"). A chord registered
//! both as a menu bar accelerator and as the shortcut of a
//! palette command (Ctrl+S) runs the menu item, always; Ctrl+K still
//! opens the palette; inside the open palette (modal scope) nothing bubbles up.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::keyboard::{KeyChord, KeyCode};
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::command_palette::{Command, CommandRegistry, Md3CommandPalette};
use iron_engine_ui::widgets::{Md3MenuBar, MenuModel};

const W: f32 = 1000.0;
const H: f32 = 800.0;

type Log = Rc<RefCell<Vec<String>>>;

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap_or(KeyChord::new(KeyCode::F12))
}

fn app() -> (Box<dyn Widget>, Log, WidgetId) {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let menu_log = log.clone();
    let bar = Md3MenuBar::new(vec![MenuModel::new(
        "&Arquivo",
        vec![Md3MenuItem::new("save", "&Salvar").with_accelerator(chord("Ctrl+S"))],
    )])
    .with_on_action(move |id| menu_log.borrow_mut().push(format!("menu:{id}")));
    let button = Md3Button::new("Documento", ButtonVariant::Filled);
    let button_id = button.id();
    let mut col = FlexContainer::col();
    col.style.width = CssValue::Percent(100.0);
    col.add_child(bar);
    col.add_child(button);

    let registry = CommandRegistry::new();
    let palette_log = log.clone();
    let _ = registry.register(
        Command::new("palette.save", "Salvar tudo")
            .with_shortcut(chord("Ctrl+S"))
            .with_on_run(move || palette_log.borrow_mut().push("palette:save".into())),
    );
    let other_log = log.clone();
    let _ = registry.register(
        Command::new("palette.find", "Procurar")
            .with_shortcut(chord("Ctrl+Shift+F"))
            .with_on_run(move || other_log.borrow_mut().push("palette:find".into())),
    );
    let palette = Md3CommandPalette::new(col, registry);
    (Box::new(palette), log, button_id)
}

fn palette_open(root: &dyn Widget) -> bool {
    root.as_any()
        .downcast_ref::<Md3CommandPalette>()
        .is_some_and(Md3CommandPalette::is_open)
}

#[test]
fn shared_chord_runs_the_menu_accelerator_not_the_palette_command() -> Result<(), String> {
    let (mut root, log, button_id) = app();
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    im.set_keyboard_focus(Some(button_id), &mut root, &frame.boxes);

    for _ in 0..3 {
        im.dispatch_keyboard_event(
            &KeyDsl::press("Ctrl+S")?,
            &mut root,
            &frame.hits,
            &frame.boxes,
        );
    }
    assert_eq!(
        *log.borrow(),
        vec!["menu:save", "menu:save", "menu:save"],
        "the menu accelerator always wins"
    );

    // A chord only the palette has still runs its command.
    im.dispatch_keyboard_event(
        &KeyDsl::press("Ctrl+Shift+F")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(
        log.borrow().last().map(String::as_str),
        Some("palette:find")
    );

    // The palette's open shortcut comes first of all.
    im.dispatch_keyboard_event(
        &KeyDsl::press("Ctrl+K")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert!(palette_open(root.as_ref()), "Ctrl+K opens the palette");

    // Inside the open palette (modal scope) Ctrl+S does not bubble.
    let frame = Frame::draw(&mut root, W, H);
    let before = log.borrow().len();
    im.dispatch_keyboard_event(
        &KeyDsl::press("Ctrl+S")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(log.borrow().len(), before, "nada sobe com a paleta aberta");
    Ok(())
}
