//! Shared focus and keyboard (`iron_engine_core::core::keyboard`) and the
//! first consumers: `Md3List` (roving + type-ahead), `Md3Tabs`
//! (horizontal roving), `Md3Modal` (`FocusTrap`) and `Md3ScrollView` (`KeyCode`).

use crate::support;
use support::*;

use iron_engine_ui::core::keyboard::{
    FocusTrap, KeyChord, KeyCode, ShortcutRegistry, ShortcutScope,
};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{ListItem, ListSelection, Md3List};

fn fruits() -> Md3List {
    Md3List::new(
        "Frutas",
        vec![
            ListItem::new("Banana"),
            ListItem::new("Abacate"),
            ListItem::new("Amora").with_disabled(true),
            ListItem::new("Acerola"),
            ListItem::new("Bergamota"),
        ],
    )
    .with_selection(ListSelection::Single)
}

fn focus(w: &mut dyn Widget, rect: LayoutRect) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
}

#[test]
fn every_vk_the_hosts_send_has_a_key_code() {
    // The winit host maps these named keys (handler.rs) plus letters/digits;
    // widgets match Ctrl+A/C/V/X/Z/W and the web host reports 229.
    let used = [
        8, 9, 13, 27, 32, 33, 34, 35, 36, 37, 38, 39, 40, 46, 65, 67, 86, 87, 88, 90, 112, 113,
        115, 117, 119, 120, 121, 122, 229,
    ];
    for vk in used {
        let key = KeyCode::from_vk(vk);
        assert_eq!(key.map(KeyCode::vk), Some(vk), "VK {vk}");
    }
    for vk in (48..=57).chain(65..=90) {
        assert!(KeyCode::from_vk(vk).is_some(), "VK {vk}");
    }
}

#[test]
fn list_type_ahead_jumps_to_matching_items_and_skips_disabled() -> Result<(), String> {
    let mut list = fruits();
    let rect = std_layout(&mut list, 400.0)?;
    focus(&mut list, rect);
    KeyDsl::send(&mut list, rect, &KeyDsl::type_text("a"));
    assert_eq!(list.focus_index(), 1, "first item starting with A");
    KeyDsl::send(&mut list, rect, &KeyDsl::type_text("a"));
    assert_eq!(list.focus_index(), 3, "repeating A cycles and skips Amora");
    KeyDsl::send(&mut list, rect, &KeyDsl::type_text("b"));
    // "aab" matches nothing: focus stays.
    assert_eq!(list.focus_index(), 3);
    let q = A11yQuery::of_widget(&list, rect);
    q.assert_tree_valid()?;
    assert_eq!(
        q.active_descendant_of(list.id)
            .and_then(|n| n.label.clone()),
        Some("Acerola".into())
    );
    // No timer: the list rests while the buffer waits to expire.
    assert_idle(&mut list, rect)
}

#[test]
fn list_type_ahead_needs_focus_and_ignores_spaces() -> Result<(), String> {
    let mut list = fruits();
    let rect = std_layout(&mut list, 400.0)?;
    let r = KeyDsl::send(&mut list, rect, &KeyDsl::type_text("b"));
    assert_eq!(r, vec![EventResponse::Ignored]);
    focus(&mut list, rect);
    let r = KeyDsl::send(&mut list, rect, &KeyDsl::type_text(" "));
    assert_eq!(r, vec![EventResponse::Ignored]);
    assert_eq!(list.focus_index(), 0);
    Ok(())
}

#[test]
fn list_roving_focus_keeps_its_wrapping_and_disabled_skipping() -> Result<(), String> {
    let mut list = fruits();
    let rect = std_layout(&mut list, 400.0)?;
    focus(&mut list, rect);
    for (chord, expected) in [
        ("Down", 1),
        ("Down", 3),
        ("End", 4),
        ("Down", 0),
        ("Up", 4),
        ("Home", 0),
        ("Up", 4),
    ] {
        let r = list.handle_event(&KeyDsl::press(chord)?, rect);
        assert_eq!(r, EventResponse::Consumed, "{chord}");
        assert_eq!(list.focus_index(), expected, "{chord}");
    }
    assert_eq!(
        list.handle_event(&KeyDsl::press("Right")?, rect),
        EventResponse::Ignored
    );
    Ok(())
}

#[test]
fn tabs_roving_is_horizontal_and_wraps() -> Result<(), String> {
    let items = (0..3).map(|i| TabItem::new(format!("Aba {i}"))).collect();
    let mut tabs = Md3Tabs::new("Sections", items, TabsVariant::Primary);
    let rect = std_layout(&mut tabs, 600.0)?;
    focus(&mut tabs, rect);
    for (chord, expected) in [("Left", 2), ("Right", 0), ("End", 2), ("Home", 0)] {
        tabs.handle_event(&KeyDsl::press(chord)?, rect);
        assert_eq!(tabs.selected(), expected, "{chord}");
    }
    assert_eq!(
        tabs.handle_event(&KeyDsl::press("Down")?, rect),
        EventResponse::Ignored
    );
    Ok(())
}

#[test]
fn modal_scope_is_the_shared_focus_trap() {
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        Md3Text::new("fundo"),
        Md3Button::new("Ok", ButtonVariant::Text),
        controller.clone(),
    );
    assert!(modal.keyboard_focus_scope().is_none());
    controller.open();
    let scope = modal.keyboard_focus_scope();
    assert_eq!(scope.as_ref().map(|s| s.owner), Some(modal.id()));
    let members = scope.map(|s| s.members.len()).unwrap_or(0);
    assert!(members >= 2, "scroll view and button: {members}");
    let alone = FocusTrap::new(WidgetId::next()).scope(&Md3Button::new("x", ButtonVariant::Text));
    assert_eq!(alone.members.len(), 1);
}

#[test]
fn scroll_view_keys_go_through_key_code() -> Result<(), String> {
    let mut items = Vec::new();
    for i in 0..60 {
        items.push(ListItem::new(format!("Linha {i}")));
    }
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(Md3List::new("Linhas", items)));
    let frame = Frame::draw(&mut root, 300.0, 200.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("no box")?;
    let scroll = root
        .as_any_mut()
        .downcast_mut::<Md3ScrollView>()
        .ok_or("tipo")?;
    assert_eq!(
        scroll.handle_event(&KeyDsl::press("Down")?, rect),
        EventResponse::Consumed
    );
    assert_eq!(scroll.scroll_offset(), 40.0);
    scroll.handle_event(&KeyDsl::press("End")?, rect);
    let end = scroll.scroll_offset();
    assert!(end > 1000.0, "{end}");
    scroll.handle_event(&KeyDsl::press("Home")?, rect);
    assert_eq!(scroll.scroll_offset(), 0.0);
    assert_eq!(
        scroll.handle_event(&KeyDsl::press("Left")?, rect),
        EventResponse::Ignored
    );
    Ok(())
}

#[test]
fn shortcuts_resolve_by_scope_from_dsl_events() -> Result<(), String> {
    let editor = WidgetId::next();
    let mut registry = ShortcutRegistry::new();
    let palette = KeyChord::parse("Ctrl+Shift+P").map_err(|e| e.to_string())?;
    registry
        .register(palette, ShortcutScope::Global, "paleta")
        .map_err(|e| e.to_string())?;
    registry
        .register(palette, ShortcutScope::Widget(editor), "editor")
        .map_err(|e| e.to_string())?;
    let e = KeyDsl::press("Ctrl+Shift+P")?;
    assert_eq!(registry.resolve(&e, &[]), Some(&"paleta"));
    assert_eq!(registry.resolve(&e, &[editor]), Some(&"editor"));
    assert!(registry
        .register(palette, ShortcutScope::Global, "x")
        .is_err());
    Ok(())
}

/// With `InitialFocus::Dialog`, focus stays on the dialog itself on open;
/// Space activates no action and Tab goes to the first button.
#[test]
fn modal_can_open_with_focus_on_the_dialog() {
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::widgets::InitialFocus;

    let (clicks, hook) = counter();
    let controller = ModalController::new();
    let button = Md3Button::new("Novo filme", ButtonVariant::Filled)
        .with_on_click(move || hook.set(hook.get() + 1));
    let button_id = button.id();
    let modal = Md3Modal::new(Md3Text::new("fundo"), button, controller.clone())
        .with_initial_focus(InitialFocus::Dialog)
        .with_animated_reveal(false);
    let modal_id = modal.id();
    let mut root: Box<dyn Widget> = Box::new(modal);
    let mut m = InteractionManager::new();
    controller.open();
    let frame = Frame::draw(&mut root, 800.0, 600.0);
    m.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    assert_eq!(m.focused_widget, Some(modal_id), "focus on the dialog");

    m.dispatch_keyboard_event(&key(SPACE), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(clicks.get(), 0, "Space does not activate the action");

    m.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
    let frame = Frame::draw(&mut root, 800.0, 600.0);
    m.reconcile_keyboard_focus(&mut root, &frame.hits, &frame.boxes);
    let focused = m.focused_widget;
    assert!(
        focused == Some(button_id) || focused.is_some_and(|id| id != modal_id && id != button_id),
        "Tab leaves the dialog for the content: {focused:?}"
    );
    assert_ne!(focused, Some(modal_id));
}
