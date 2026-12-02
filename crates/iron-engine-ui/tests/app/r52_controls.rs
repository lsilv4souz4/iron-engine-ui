//! Behaviour defects of `iron-controls`, each pinned by the
//! test that failed before its fix.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use crate::support::widgets::focus;
use crate::support::Frame;
use crate::support::{center, click, key, paint, std_layout, KeyDsl, ESCAPE};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::text::layout::TextLayout;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::{
    ButtonVariant, ItemExtent, ListItem, Md3Button, Md3ContextMenu, Md3List, Md3MenuItem,
    Md3Popover, Md3TextField, TrailingAction, VirtualItemProvider, VirtualList,
};

const W: f32 = 800.0;
const H: f32 = 600.0;

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let app = WinitApp::new("R52 controls", W as u32, H as u32).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
        };
        host.frame();
        host
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(W as u32, H as u32));
    }
    fn step(&mut self, ms: u64) -> bool {
        self.now += Duration::from_millis(ms);
        let active = self.app.step_frame_with_now(self.now).1;
        self.frame();
        active
    }
    fn settle(&mut self) {
        for _ in 0..50 {
            if !self.step(16) {
                break;
            }
        }
        self.frame();
    }
}

fn boxed(width: f32, child: impl Widget + 'static) -> FlexContainer {
    let mut root = FlexContainer::col();
    root.style = FlexDivStyle::col().with_width(CssValue::Dp(width));
    root.with_child(child)
}

// ---- Md3SplitText with no visible piece settles ----

#[test]
fn a_split_text_with_no_visible_piece_settles_after_one_build() {
    for text in ["", "   "] {
        let split = TextSplitter::new(text, SplitBy::Letters);
        let mut view = split.view();
        let sizer = view.children()[0].id();
        let boxes = HashMap::from([(sizer, LayoutRect::new(0.0, 0.0, 400.0, 24.0))]);
        view.prepare_layout(&boxes);
        assert!(
            !view.prepare_layout(&boxes),
            "{text:?}: the second pass builds nothing"
        );
    }
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_blank_split_text_rests() {
    let split = TextSplitter::new("  ", SplitBy::Words);
    let mut host = Host::new(boxed(400.0, split.view()));
    host.settle();
    assert!(!host.step(16), "a blank split text asks for no frames");
}

// ---- Typewriter ends with every piece shown ----

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_typewriter_built_before_the_layout_ends_with_every_line() {
    let split = TextSplitter::new(
        "a long line that wraps into several narrow lines",
        SplitBy::Lines,
    )
    .with_font_size(16, 24.0);
    // Built before any layout: the text is one unbroken line then.
    let mut tween = Typewriter::new(&split).with_speed(10.0).tween();
    let mut host = Host::new(boxed(120.0, split.view()));
    host.settle();
    let lines = split.len();
    assert!(lines > 2, "the narrow box breaks the text: {lines} lines");
    while tween.tick(0.05) {}
    assert_eq!(split.revealed(), lines, "every line shows at the end");
}

// ---- A password field keeps no history ----

#[test]
fn a_password_field_keeps_no_undo_history() -> Result<(), String> {
    let mut by_builder = Md3TextField::new("Password").with_password(true);
    let mut by_field = Md3TextField::new("Password");
    by_field.set_password(true);
    let mut by_action =
        Md3TextField::new("Password").with_trailing_action(TrailingAction::ShowPassword);
    for (name, f) in [
        ("with_password", &mut by_builder),
        ("is_password", &mut by_field),
        ("ShowPassword", &mut by_action),
    ] {
        let r = std_layout(f, 320.0)?;
        focus(f, r);
        KeyDsl::send(f, r, &KeyDsl::type_text("abc"));
        assert_eq!(f.value(), "abc", "{name}");
        assert_eq!(f.undo_len(), 0, "{name}: no undo history");
        assert!(f.is_sensitive(), "{name}");
        f.handle_event(&KeyDsl::press("Ctrl+Z")?, r);
        assert_eq!(f.value(), "abc", "{name}: nothing to undo");
    }
    Ok(())
}

// ---- Keys that type stay in the focused field ----

#[test]
fn keypad_and_punctuation_keys_do_not_leak_from_a_focused_field() -> Result<(), String> {
    let mut f = Md3TextField::new("Name");
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    for vk in [191, 97, 186, 190, 222, 107, 226] {
        assert_eq!(
            f.handle_event(&key(vk), r),
            EventResponse::Consumed,
            "key {vk} types text"
        );
    }
    // F1 and Ctrl+/ are the app's.
    assert_eq!(f.handle_event(&key(112), r), EventResponse::Ignored);
    let ctrl_slash = DomEvent::new(DomEventKind::KeyDown {
        key_code: 191,
        shift: false,
        ctrl: true,
        alt: false,
    });
    assert_eq!(f.handle_event(&ctrl_slash, r), EventResponse::Ignored);
    Ok(())
}

// ---- Escape never deletes the text ----

#[test]
fn escape_keeps_the_text_of_a_clear_field_and_bubbles() -> Result<(), String> {
    let mut f = Md3TextField::new("Search").with_trailing_action(TrailingAction::Clear);
    let r = std_layout(&mut f, 320.0)?;
    focus(&mut f, r);
    KeyDsl::send(&mut f, r, &KeyDsl::type_text("rust"));
    assert_eq!(
        f.handle_event(&key(ESCAPE), r),
        EventResponse::Ignored,
        "Escape bubbles: a modal around the field closes"
    );
    assert_eq!(f.value(), "rust");
    // Escape still cancels a composition first.
    f.handle_event(
        &DomEvent::new(DomEventKind::ImePreedit("に".into(), None)),
        r,
    );
    assert_eq!(f.handle_event(&key(ESCAPE), r), EventResponse::Consumed);
    assert_eq!(f.preedit_text(), None);
    assert_eq!(f.value(), "rust");
    Ok(())
}

// ---- The composition pushes the text after the caret ----

#[test]
fn a_composition_pushes_the_text_after_the_caret() -> Result<(), String> {
    let mut f = Md3TextField::new("Name").with_value("abcdef");
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    f.set_cursor_pos(3);
    f.set_selection_anchor(None);
    // The input method's cursor sits after "に" (3 bytes into "にほん").
    f.handle_event(
        &DomEvent::new(DomEventKind::ImePreedit("にほん".into(), Some((3, 3)))),
        r,
    );
    let size = UiMetrics::default().type_style(TypeRole::BodyLarge).size;
    let width = |s: &str| TextLayout::shape(s, size).width;
    let (prims, texts) = paint(&f, r);
    let find = |s: &str| {
        texts.iter().find(|c| c.text.as_str() == s).ok_or(format!(
            "no draw command for {s:?}: {:?}",
            texts.iter().map(|c| c.text.as_str()).collect::<Vec<_>>()
        ))
    };
    let before = find("abc")?;
    let preedit = find("にほん")?;
    let after = find("def")?;
    let composed = width("abcにほんdef");
    assert!(
        (preedit.x - (before.x + width("abc"))).abs() < 0.5,
        "at the caret"
    );
    assert!(
        (after.x - (before.x + width("abcにほん"))).abs() < 0.5,
        "after the composition: {} vs {}",
        after.x,
        before.x + width("abcにほん")
    );
    assert!(composed > width("abcdef"));
    // The caret is the composition's: after "に".
    let caret = before.x + width("abcに");
    let caret_box = prims
        .iter()
        .find(|p| p.bounds[2] == 2.0 && (p.bounds[0] - caret).abs() < 0.5);
    assert!(caret_box.is_some(), "caret at {caret}");
    let area = f.ime_caret_area(r).ok_or("ime area")?;
    assert!(
        (area.x - caret).abs() < 0.5,
        "the candidate window follows it"
    );
    Ok(())
}

// ---- A click after a scroll activates the row under the pointer ----

struct Rows;

impl VirtualItemProvider for Rows {
    fn len(&self) -> usize {
        10_000
    }
    fn key(&self, index: usize) -> u64 {
        index as u64 + 1
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        Box::new(Md3Text::new(format!("Line {index}")))
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Line {index}")
    }
}

#[test]
fn a_press_after_a_scroll_activates_the_row_under_the_pointer() -> Result<(), String> {
    const ROW: f32 = 40.0;
    let activated = Rc::new(Cell::new(None));
    let seen = activated.clone();
    let mut root: Box<dyn Widget> = Box::new(
        VirtualList::new(Rows, ItemExtent::Fixed(ROW))
            .with_height(400.0)
            .with_on_activate(move |i| seen.set(Some(i))),
    );
    Frame::draw(&mut root, 360.0, 400.0);
    let list = root
        .as_any_mut()
        .downcast_mut::<VirtualList>()
        .ok_or("not a VirtualList")?;
    list.scroll_to(ROW * 5_000.0);
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    // The press lands on row 5002 (100 dp below the top of the view).
    let at = LogicalPoint::new(100.0, 2.0 * ROW + 20.0);
    let mut manager = InteractionManager::new();
    manager.on_pointer_down(at, 0, &frame.hits, &mut root, &frame.boxes);
    manager.on_pointer_up(at, 0, &frame.hits, &mut root, &frame.boxes);
    assert_eq!(activated.get(), Some(5_002), "the row that was clicked");
    let list = root
        .as_any()
        .downcast_ref::<VirtualList>()
        .ok_or("not a VirtualList")?;
    assert_eq!(list.focus_index(), 5_002);
    assert!(
        list.mounted_range().contains(&5_002),
        "the press did not scroll back to row 0"
    );
    Ok(())
}

// ---- Md3List activates the row it was pressed and released on ----

#[test]
fn a_list_press_dragged_to_another_row_activates_nothing() -> Result<(), String> {
    let clicked = Rc::new(Cell::new(None));
    let seen = clicked.clone();
    let mut list = Md3List::new(
        "List",
        vec![ListItem::new("First"), ListItem::new("Second")],
    )
    .with_on_click(move |i| seen.set(Some(i)));
    let r = std_layout(&mut list, 320.0)?;
    let rows = list.item_rects(r);
    let (a, b) = (center(rows[0]), center(rows[1]));
    list.handle_event(&DomEvent::pointer_down(a.0, a.1, 0), r);
    list.handle_event(&DomEvent::pointer_up(b.0, b.1, 0), r);
    list.handle_event(&DomEvent::click(b.0, b.1), r);
    assert_eq!(
        clicked.get(),
        None,
        "pressed on the first, released on the second"
    );
    // A press released on its own row activates it.
    click(&mut list, r, b.0, b.1);
    assert_eq!(clicked.get(), Some(1));
    Ok(())
}

// ---- An open popover says so, also inside an observer ----

#[test]
fn an_open_popover_reports_it_also_through_an_observer() {
    let popover = Md3Popover::new(Md3Text::new("Anchor"), Md3Text::new("Panel"));
    let controller = popover.controller().clone();
    assert!(!popover.has_open_popup());
    controller.open();
    assert!(popover.has_open_popup(), "its own panel is open");
    let observed = StateObserver::new(popover, |_| {});
    assert!(observed.has_open_popup(), "the observer is transparent");
    controller.close();
    assert!(!observed.has_open_popup());
}

// ---- A context submenu survives a diagonal move toward it ----

fn pointer_move(x: f32, y: f32) -> DomEvent {
    DomEvent::with_coords(DomEventKind::PointerMove { x, y }, x, y)
}

#[test]
fn a_context_submenu_stays_open_while_the_pointer_heads_for_it() {
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("arquivo", "File").with_submenu(vec![
            Md3MenuItem::new("novo", "New"),
            Md3MenuItem::new("abrir", "Open"),
            Md3MenuItem::new("salvar", "Save"),
        ]),
        Md3MenuItem::new("editar", "Edit"),
        Md3MenuItem::new("ver", "Ver"),
    ]);
    menu.show(100.0, 100.0);
    menu.place_in(
        LayoutRect::new(100.0, 100.0, 0.0, 0.0),
        LayoutRect::new(0.0, 0.0, 1200.0, 900.0),
    );
    let rect = menu.bounds();
    let (first, second) = (menu.item_rect(0), menu.item_rect(1));
    // On the parent item, near its trailing edge: the submenu opens.
    let start = (first.x + first.width - 10.0, first.y + first.height * 0.5);
    menu.handle_event(&pointer_move(start.0, start.1), rect);
    assert_eq!(menu.open_submenu_ref().map(|(i, _)| i), Some(0));
    // Down and to the right, through the sibling, toward the submenu.
    let through = (second.x + second.width - 4.0, second.y + 2.0);
    menu.handle_event(&pointer_move(through.0, through.1), rect);
    assert_eq!(
        menu.open_submenu_ref().map(|(i, _)| i),
        Some(0),
        "within the delay the submenu stays open"
    );
    assert_eq!(menu.hovered_index(), Some(0));
    assert!(!menu.tick_idle(), "the delay asks for frames");
    menu.tick(0.1);
    assert_eq!(menu.open_submenu_ref().map(|(i, _)| i), Some(0));
    // The pointer stopped over the sibling: after the delay it switches.
    menu.tick(0.25);
    assert_eq!(menu.hovered_index(), Some(1));
    assert!(menu.open_submenu_ref().is_none());
    assert!(!menu.tick(0.016));
}

// ---- A held Enter or Space clicks a button once ----

#[test]
fn a_held_enter_clicks_a_button_once() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let mut button = Md3Button::new("Delete", ButtonVariant::Filled)
        .with_on_click(move || count.set(count.get() + 1));
    let r = std_layout(&mut button, 200.0)?;
    focus(&mut button, r);
    for code in [13, 32] {
        let before = clicks.get();
        assert_eq!(button.handle_event(&key(code), r), EventResponse::Consumed);
        // The system's repeats while the key is held.
        iron_engine_ui::js::events::set_key_repeat(true);
        for _ in 0..5 {
            assert_eq!(
                button.handle_event(&key(code), r),
                EventResponse::Consumed,
                "taken, so no parent acts on it"
            );
        }
        iron_engine_ui::js::events::set_key_repeat(false);
        assert_eq!(clicks.get(), before + 1, "key {code}: one click");
    }
    Ok(())
}
