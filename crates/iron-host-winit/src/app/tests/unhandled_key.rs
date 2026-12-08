//! Space and Enter reach the app when the tree lets them through.

use super::*;
use iron_components::widgets::{ButtonVariant, Md3Button, Md3TextField};
use iron_engine_core::core::interaction::UnhandledKey;
use iron_engine_core::core::widget::FlexContainer;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Seen = Rc<RefCell<Vec<UnhandledKey>>>;

struct Fixture {
    app: WinitApp,
    seen: Seen,
    clicks: Rc<Cell<u32>>,
    typed: Rc<RefCell<String>>,
    button: WidgetId,
    field: WidgetId,
}

fn fixture() -> Fixture {
    let clicks = Rc::new(Cell::new(0));
    let c = clicks.clone();
    let typed = Rc::new(RefCell::new(String::new()));
    let t = typed.clone();
    let button =
        Md3Button::new("Play", ButtonVariant::Filled).with_on_click(move || c.set(c.get() + 1));
    let field = Md3TextField::new("Title").with_on_change(move |v| *t.borrow_mut() = v.to_owned());
    let (button_id, field_id) = (button.id(), field.id());
    let seen: Seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    let mut app = WinitApp::new("Keys", 640, 480)
        .with_root(FlexContainer::col().with_child(button).with_child(field))
        .with_on_unhandled_key(move |_app, key| {
            s.borrow_mut().push(key);
            true
        });
    for (id, y) in [(button_id, 0.0), (field_id, 60.0)] {
        let rect = LayoutRect::new(0.0, y, 200.0, 48.0);
        app.box_map.insert(id, rect);
        app.hit_boxes.push(WidgetHitBox {
            geometry: None,
            id,
            rect,
            clip: rect,
            z_layer: 0,
            is_focusable: true,
        });
    }
    Fixture {
        app,
        seen,
        clicks,
        typed,
        button: button_id,
        field: field_id,
    }
}

fn focus(app: &mut WinitApp, id: WidgetId) -> Result<(), &'static str> {
    let root = app.root_widget.as_mut().ok_or("root")?;
    app.interaction_manager
        .set_keyboard_focus(Some(id), root, &app.box_map);
    Ok(())
}

fn key(key_code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

#[test]
fn space_without_focus_reaches_the_app() {
    let mut f = fixture();
    assert!(f.app.deliver_key_press(&key(32), Some(" ")));
    assert!(f.app.deliver_key_press(&key(13), None));
    let seen = f.seen.borrow();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].is_bare(UnhandledKey::SPACE));
    assert!(seen[1].is_bare(UnhandledKey::ENTER));
    assert_eq!(f.clicks.get(), 0);
}

#[test]
fn space_in_a_text_field_types_and_skips_the_app() -> Result<(), &'static str> {
    let mut f = fixture();
    focus(&mut f.app, f.field)?;
    assert!(f.app.deliver_key_press(&key(32), Some(" ")));
    assert_eq!(f.typed.borrow().as_str(), " ", "the field typed a space");
    assert!(f.seen.borrow().is_empty(), "typing never reaches the app");
    Ok(())
}

#[test]
fn space_on_a_focused_button_activates_only_the_button() -> Result<(), &'static str> {
    let mut f = fixture();
    focus(&mut f.app, f.button)?;
    f.app.deliver_key_press(&key(32), Some(" "));
    f.app
        .deliver_key_press(&DomEvent::new(DomEventKind::KeyUp { key_code: 32 }), None);
    f.app.deliver_key_press(&key(13), None);
    assert!(f.clicks.get() >= 1, "the button was activated");
    assert!(f.seen.borrow().is_empty(), "the app did not get the key");
    Ok(())
}

#[test]
fn letters_without_focus_reach_the_app_for_jkl() {
    let mut f = fixture();
    f.app.deliver_key_press(&key('L' as u32), Some("l"));
    assert_eq!(
        f.seen.borrow().first().map(|k| k.key_code),
        Some('L' as u32)
    );
}

/// An active `FullscreenView` keeps keys from the app unless it was
/// built `with_app_keys(true)`.
fn fullscreen(app_keys: bool) -> Result<(WinitApp, Seen), &'static str> {
    use iron_components::widgets::{FullscreenController, FullscreenView};
    let controller = FullscreenController::new();
    controller.enter();
    let view = FullscreenView::new(FlexContainer::col(), controller).with_app_keys(app_keys);
    let view_id = view.id();
    let seen: Seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    let mut app = WinitApp::new("Keys", 640, 480)
        .with_root(FlexContainer::col().with_child(view))
        .with_on_unhandled_key(move |_app, key| {
            s.borrow_mut().push(key);
            true
        });
    let rect = LayoutRect::new(0.0, 0.0, 640.0, 480.0);
    app.box_map.insert(view_id, rect);
    app.hit_boxes.push(WidgetHitBox {
        geometry: None,
        id: view_id,
        rect,
        clip: rect,
        z_layer: 0,
        is_focusable: true,
    });
    focus(&mut app, view_id)?;
    Ok((app, seen))
}

#[test]
fn space_in_fullscreen_reaches_the_app_only_with_app_keys() -> Result<(), &'static str> {
    let (mut app, seen) = fullscreen(false)?;
    app.deliver_key_press(&key(32), Some(" "));
    assert!(seen.borrow().is_empty(), "a scope keeps keys by default");

    let (mut app, seen) = fullscreen(true)?;
    app.deliver_key_press(&key(32), Some(" "));
    app.deliver_key_press(&key('S' as u32), Some("s"));
    let seen = seen.borrow();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].is_bare(UnhandledKey::SPACE));
    assert_eq!(seen[1].key_code, 'S' as u32);
    Ok(())
}

#[test]
#[allow(deprecated)]
fn deprecated_on_unhandled_key_installs_the_handler() {
    let app = WinitApp::new("Keys", 640, 480).on_unhandled_key(|_app, _key| true);
    assert!(app.unhandled_key_handler.is_some());
}
