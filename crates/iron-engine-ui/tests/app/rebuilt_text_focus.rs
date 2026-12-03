//! A text editor focused by the user, then rebuilt
//! by the app (autosave, playback, any revision), must keep taking the
//! keys. The rebuilt instance had `focused == false` while the interaction
//! manager still held its id: the IME lost its caret area, `unhandled_key`
//! saw nobody editing, and letters went to the app's shortcuts (Space played
//! the movie, "i" set the in point).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::widget::{find_widget, RenderOutput, Widget, WidgetId};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3BottomSheet, Md3ChipsField, Md3CodeEditor, Md3DocumentEditor, Md3SideSheet, Md3TextArea,
    SheetController, SheetState,
};
use std::collections::HashMap;

#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>) {
        self.p.clear();
        self.text.clear();
        self.op.clear();
        self.ot.clear();
        self.hits.clear();
        self.boxes.clear();
        let mut out = RenderOutput::new(
            &mut self.p,
            &mut self.text,
            &mut self.op,
            &mut self.ot,
            &mut self.hits,
            &mut self.boxes,
        );
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(500.0, 400.0),
            &ThemeManager::default(),
            500.0,
            400.0,
            &mut out,
        );
    }
}

fn key_down(key_code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

/// The editor of `build`, focused with Tab, then the screen rebuilt
/// (a new instance with the same id): it still edits, nobody's shortcut
/// takes the letters, and the typed text lands in it.
fn keeps_editing_after_a_rebuild(name: &str, build: fn(WidgetId) -> Box<dyn Widget>) {
    let id = WidgetId::from_key(name);
    let screen = |id| -> Box<dyn Widget> {
        let mut col = FlexContainer::col()
            .with_child_box(build(id))
            .with_child(Md3Button::new("Play", ButtonVariant::Filled));
        // Editors that fill their parent need a parent with a width.
        col.style.width = iron_engine_ui::css::values::CssValue::Dp(480.0);
        Box::new(col)
    };
    let mut root = screen(id);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    // Tab reaches the editor first (it comes first on the screen); an
    // editor outside the Tab order is focused as a click would.
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    let button = root.children()[1].id();
    if m.focused_widget.is_none() || m.focused_widget == Some(button) {
        iron_engine_ui::core::interaction::request_focus(id);
    }
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    // Tab focuses the editor (or the input inside it).
    let focused = m
        .focused_widget
        .unwrap_or_else(|| panic!("{name}: Tab focuses nothing"));

    // The app rebuilds the screen: new instances, same ids.
    root = screen(id);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(m.focused_widget, Some(focused), "{name}: focus kept by id");
    let rect = f.boxes.get(&focused).copied().unwrap_or_default();
    let editing = find_widget(root.as_ref(), focused)
        .and_then(|w| w.ime_caret_area(rect))
        .is_some();
    assert!(editing, "{name}: the rebuilt editor has the IME caret");
    // "I" (73) and Space (32): not shortcuts while a text editor has focus.
    for code in [73, 32] {
        let consumed = m.dispatch_keyboard_event(&key_down(code), &mut root, &f.hits, &f.boxes)
            != iron_engine_ui::core::widget::EventResponse::Ignored;
        let unhandled = m.unhandled_key(&key_down(code), consumed, root.as_ref(), &f.boxes);
        assert!(
            unhandled.is_none(),
            "{name}: key {code} went to the app's shortcuts"
        );
    }
    m.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("x".to_owned())),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    f.draw(&mut root);
    let text: String = f.text.iter().map(|t| t.text.to_string()).collect();
    assert!(
        text.contains('x'),
        "{name}: the typed letter is shown: {text:?}"
    );
}

#[test]
fn a_rebuilt_text_area_keeps_the_focus() {
    keeps_editing_after_a_rebuild("titulo", |id| {
        Box::new(Md3TextArea::new("Title text").with_id(id))
    });
}

#[test]
fn a_rebuilt_code_editor_keeps_the_focus() {
    keeps_editing_after_a_rebuild("codigo", |id| Box::new(Md3CodeEditor::new().with_id(id)));
}

#[test]
fn a_rebuilt_chips_field_keeps_the_focus() {
    keeps_editing_after_a_rebuild("chips", |id| {
        Box::new(Md3ChipsField::new("Labels").with_id(id))
    });
}

#[test]
fn a_rebuilt_document_editor_keeps_the_focus() {
    keeps_editing_after_a_rebuild("documento", |id| {
        Box::new(Md3DocumentEditor::new().with_id(id))
    });
}

#[test]
fn a_rebuilt_text_field_keeps_the_focus() {
    keeps_editing_after_a_rebuild("campo", |id| {
        Box::new(Md3TextField::new("Name").with_id(id))
    });
}

/// A key that arrives between the rebuild and the next layout finds the new
/// instance not focused yet; the interaction manager still holds its id and
/// its role is a text field, so the key is not the app's shortcut.
#[test]
fn a_key_between_the_rebuild_and_the_layout_is_not_a_shortcut() {
    let id = WidgetId::from_key("corrida");
    let screen = || -> Box<dyn Widget> {
        let mut col = FlexContainer::col()
            .with_child(Md3TextField::new("Title").with_id(id))
            .with_child(Md3Button::new("Play", ButtonVariant::Filled));
        col.style.width = iron_engine_ui::css::values::CssValue::Dp(480.0);
        Box::new(col)
    };
    let mut root = screen();
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(m.focused_widget, Some(id));
    // Rebuilt, not laid out yet.
    root = screen();
    let rect = f.boxes[&id];
    assert!(find_widget(root.as_ref(), id)
        .and_then(|w| w.ime_caret_area(rect))
        .is_none());
    for code in [73, 32] {
        let unhandled = m.unhandled_key(&key_down(code), false, root.as_ref(), &f.boxes);
        assert!(
            unhandled.is_none(),
            "key {code} went to the app's shortcuts"
        );
    }
    // The out-of-sync instance is reported.
    let reported = iron_engine_runtime::observe::faults()
        .iter()
        .any(|f| f.kind == "shortcut_while_typing" && f.message.contains(&id.0.to_string()));
    assert!(reported, "shortcut_while_typing fault");
}

/// Typing with a rebuild after every letter (autosave, an app that renders
/// from its own state): the text keeps its order.
#[test]
fn typing_into_a_text_area_rebuilt_per_letter_keeps_the_order() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let id = WidgetId::from_key("titulo-por-letra");
    let typed = Rc::new(RefCell::new(String::new()));
    let screen = |value: &str, sink: Rc<RefCell<String>>| -> Box<dyn Widget> {
        let area = Md3TextArea::new("Title text")
            .with_id(id)
            .with_value(value)
            .with_on_change(move |v| *sink.borrow_mut() = v.to_owned());
        let mut col = FlexContainer::col()
            .with_child(area)
            .with_child(Md3Button::new("Play", ButtonVariant::Filled));
        col.style.width = iron_engine_ui::css::values::CssValue::Dp(480.0);
        Box::new(col)
    };
    let mut root = screen("", typed.clone());
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    for letter in ["p", "r", "a", "i", "a"] {
        m.dispatch_keyboard_event(
            &DomEvent::new(DomEventKind::TextInput(letter.to_owned())),
            &mut root,
            &f.hits,
            &f.boxes,
        );
        let value = typed.borrow().clone();
        root = screen(&value, typed.clone());
        f.draw(&mut root);
        m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    }
    assert_eq!(*typed.borrow(), "praia");
}

/// The app rebuilds the pressed button between the press and the
/// release (an autosave): reported as `target_rebuilt`.
#[test]
fn a_button_rebuilt_between_press_and_release_is_reported() {
    let id = WidgetId::from_key("salvar-recriado");
    let screen = || -> Box<dyn Widget> {
        Box::new(
            FlexContainer::col()
                .with_child(Md3Button::new("Save", ButtonVariant::Filled).with_id(id)),
        )
    };
    let mut root = screen();
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    let rect = f.boxes[&id];
    let at = iron_engine_ui::prelude::LogicalPoint::new(rect.x + 5.0, rect.y + 5.0);
    m.on_pointer_down(at, 0, &f.hits, &mut root, &f.boxes);
    root = screen();
    f.draw(&mut root);
    m.on_pointer_up(at, 0, &f.hits, &mut root, &f.boxes);
    let reported = iron_engine_runtime::observe::faults()
        .iter()
        .any(|f| f.kind == "target_rebuilt" && f.message.contains(&id.0.to_string()));
    assert!(reported, "target_rebuilt fault");
}

/// A focused field recreated without a stable id loses the focus:
/// reported as `focus_lost_on_rebuild`.
#[test]
fn a_focused_field_recreated_with_another_id_is_reported() {
    let screen = || -> Box<dyn Widget> {
        let mut col = FlexContainer::col().with_child(Md3TextField::new("No stable id"));
        col.style.width = iron_engine_ui::css::values::CssValue::Dp(480.0);
        Box::new(col)
    };
    let mut root = screen();
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let old = m.focused_widget.expect("focused");
    root = screen();
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let reported = iron_engine_runtime::observe::faults()
        .iter()
        .any(|f| f.kind == "focus_lost_on_rebuild" && f.message.contains(&old.0.to_string()));
    assert!(reported, "focus_lost_on_rebuild fault");
}

/// The app rebuilds the editor and a letter arrives
/// before the next layout. The new instance must take the letter.
fn types_into_an_instance_not_laid_out_yet(name: &str, build: fn(WidgetId) -> Box<dyn Widget>) {
    let id = WidgetId::from_key(name);
    let screen = |id| -> Box<dyn Widget> {
        let mut col = FlexContainer::col()
            .with_child_box(build(id))
            .with_child(Md3Button::new("Play", ButtonVariant::Filled));
        col.style.width = iron_engine_ui::css::values::CssValue::Dp(480.0);
        Box::new(col)
    };
    let mut root = screen(id);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    let button = root.children()[1].id();
    if m.focused_widget.is_none() || m.focused_widget == Some(button) {
        iron_engine_ui::core::interaction::request_focus(id);
    }
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    m.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("a".to_owned())),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    // Rebuilt, then a letter before any layout.
    root = screen(id);
    m.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("z".to_owned())),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    f.draw(&mut root);
    let text: String = f.text.iter().map(|t| t.text.to_string()).collect();
    assert!(
        text.contains('z'),
        "{name}: the letter typed before the layout is lost: {text:?}"
    );
}

#[test]
fn letters_reach_rebuilt_editors_before_their_layout() {
    types_into_an_instance_not_laid_out_yet("antes-campo", |id| {
        Box::new(Md3TextField::new("Name").with_id(id))
    });
    types_into_an_instance_not_laid_out_yet("antes-area", |id| {
        Box::new(Md3TextArea::new("Text").with_id(id))
    });
    types_into_an_instance_not_laid_out_yet("antes-codigo", |id| {
        Box::new(Md3CodeEditor::new().with_id(id))
    });
}

fn shift_left() -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: 37,
        shift: true,
        ctrl: false,
        alt: false,
    })
}

/// The rebuilt editor also gets back the
/// selection and the IME composition the old instance had.
fn keeps_selection_and_composition(name: &str, build: fn(WidgetId) -> Box<dyn Widget>) {
    let id = WidgetId::from_key(name);
    let screen = |id| -> Box<dyn Widget> {
        let mut col = FlexContainer::col()
            .with_child_box(build(id))
            .with_child(Md3Button::new("Play", ButtonVariant::Filled));
        col.style.width = iron_engine_ui::css::values::CssValue::Dp(480.0);
        Box::new(col)
    };
    let text_of = |f: &Frame| -> String { f.text.iter().map(|t| t.text.to_string()).collect() };
    let mut root = screen(id);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    // Tab reaches the editor first (it comes first on the screen).
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(m.focused_widget, Some(id), "{name}: Tab focuses the editor");
    for key in [key_down(35), shift_left(), shift_left()] {
        m.dispatch_keyboard_event(&key, &mut root, &f.hits, &f.boxes);
    }
    // Rebuilt with "cd" selected: the letter replaces the selection.
    root = screen(id);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    m.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::TextInput("X".to_owned())),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    f.draw(&mut root);
    assert!(
        text_of(&f).contains("abX") && !text_of(&f).contains("abcd"),
        "{name}: the selection was lost in the rebuild: {:?}",
        text_of(&f)
    );
    // Rebuilt in the middle of a composition: it is still shown.
    m.dispatch_keyboard_event(
        &DomEvent::new(DomEventKind::ImePreedit("ka".to_owned(), None)),
        &mut root,
        &f.hits,
        &f.boxes,
    );
    root = screen(id);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    assert!(
        text_of(&f).contains("ka"),
        "{name}: the IME composition was lost in the rebuild: {:?}",
        text_of(&f)
    );
}

#[test]
fn rebuilt_editors_keep_selection_and_composition() {
    keeps_selection_and_composition("selecao-campo", |id| {
        Box::new(
            Md3TextField::new("Name")
                .with_value("abcd".to_owned())
                .with_id(id),
        )
    });
    keeps_selection_and_composition("selecao-area", |id| {
        Box::new(Md3TextArea::new("Text").with_value("abcd").with_id(id))
    });
    keeps_selection_and_composition("selecao-codigo", |id| {
        let mut editor = Md3CodeEditor::new().with_id(id);
        editor.set_text("abcd");
        Box::new(editor)
    });
    keeps_selection_and_composition("selecao-documento", |id| {
        Box::new(Md3DocumentEditor::from_plain_text("abcd").with_id(id))
    });
}

fn faults_of(kind: &str, mark: &str) -> Vec<String> {
    iron_engine_runtime::observe::faults()
        .into_iter()
        .filter(|f| f.kind == kind && f.message.contains(mark))
        .map(|f| f.message)
        .collect()
}

/// Focus on the first field of `root` with Tab, laid out.
fn focus_first(root: &mut Box<dyn Widget>, f: &mut Frame, m: &mut InteractionManager) {
    f.draw(root);
    m.dispatch_keyboard_event(&key_down(9), root, &f.hits, &f.boxes);
    f.draw(root);
    m.reconcile_keyboard_focus(root, &f.hits, &f.boxes);
}

/// An app rebuilds the screen around the
/// focused field (as an app that rebuilds its view does, without DynamicView). The
/// observer says which piece was rebuilt, so the app can use signals.
#[test]
fn rebuilding_around_the_focused_widget_is_reported() {
    let field = WidgetId::from_key("aviso-campo");
    let screen = || -> Box<dyn Widget> {
        let inner = FlexContainer::col().with_child(Md3TextField::new("Name").with_id(field));
        Box::new(
            FlexContainer::col()
                .with_child(inner)
                .with_child(Md3Button::new("Play", ButtonVariant::Filled)),
        )
    };
    let mut root = screen();
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    focus_first(&mut root, &mut f, &mut m);
    assert_eq!(m.focused_widget, Some(field));
    // Laid out again without a rebuild: nothing to report.
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let mark = format!("{}", field.0);
    assert!(faults_of("focused_subtree_rebuilt", &mark).is_empty());
    root = screen();
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let found = faults_of("focused_subtree_rebuilt", &mark);
    assert_eq!(found.len(), 1, "one report per rebuild: {found:?}");
    assert!(
        found[0].contains(&format!("{}", root.id().0)),
        "the report names the rebuilt piece: {found:?}"
    );
}

/// A DynamicView whose key changes with the focused field inside reports
/// its name and what changed.
#[test]
fn a_dynamic_view_rebuilt_with_the_focus_inside_says_why() {
    let field = WidgetId::from_key("aviso-dinamico-campo");
    let page = Signal::new(0_u32);
    let view = DynamicView::new(
        move || page.get(),
        move |_| vec![Box::new(Md3TextField::new("Search").with_id(field)) as Box<dyn Widget>],
    )
    .with_name("lista de clipes");
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(view)
            .with_child(Md3Button::new("Play", ButtonVariant::Filled)),
    );
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    focus_first(&mut root, &mut f, &mut m);
    assert_eq!(m.focused_widget, Some(field));
    page.set(1);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let found = faults_of("focused_subtree_rebuilt", &format!("{}", field.0));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("lista de clipes") && found[0].contains("key"),
        "the report says which DynamicView and why: {found:?}"
    );
}

/// A DynamicView rebuilt many times a second is reported, focus or not.
#[test]
fn a_dynamic_view_rebuilt_often_is_reported() {
    let tick = Signal::new(0_u32);
    let view = DynamicView::new(
        move || tick.get(),
        |n| vec![Box::new(Md3Text::new(format!("{n}"))) as Box<dyn Widget>],
    )
    .with_name("relogio-aviso");
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(view));
    let mut f = Frame::default();
    for n in 1..=12 {
        tick.set(n);
        f.draw(&mut root);
    }
    let found = faults_of("frequent_rebuild", "relogio-aviso");
    assert_eq!(found.len(), 1, "reported once: {found:?}");
}

/// The app keeps the focused field and only boxes it again in a new screen
/// (as the gallery keeps its demo): another address, same widget. Not a
/// rebuild, not reported.
#[test]
fn a_focused_widget_moved_in_the_tree_is_not_reported() {
    let field = WidgetId::from_key("aviso-movido");
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(Md3TextField::new("Name").with_id(field))
            .with_child(Md3Button::new("Play", ButtonVariant::Filled)),
    );
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    focus_first(&mut root, &mut f, &mut m);
    assert_eq!(m.focused_widget, Some(field));
    let kept = {
        let col = root
            .as_any_mut()
            .downcast_mut::<FlexContainer>()
            .expect("a column");
        let widget = col.children[0]
            .as_any_mut()
            .downcast_mut::<Md3TextField>()
            .expect("the field");
        std::mem::replace(widget, Md3TextField::new("vazio"))
    };
    root = Box::new(
        FlexContainer::col()
            .with_child(kept)
            .with_child(Md3Button::new("Play", ButtonVariant::Filled)),
    );
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(m.focused_widget, Some(field));
    let found = faults_of("focused_subtree_rebuilt", &format!("{}", field.0));
    assert!(
        found.is_empty(),
        "a moved widget is not a rebuild: {found:?}"
    );
}

/// The app remounts an open modal sheet (rotation,
/// keyboard, another structure). With a stable id the focus trapped in it
/// stays where it was; without one it was lost (`focus_lost_on_rebuild`).
fn sheet_keeps_focus_when_remounted(
    name: &str,
    build: fn(WidgetId, SheetController) -> Box<dyn Widget>,
) {
    let id = WidgetId::from_key(name);
    let controller = SheetController::with_state(SheetState::Expanded);
    let mut root = build(id, controller.clone());
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    for _ in 0..3 {
        f.draw(&mut root);
    }
    m.dispatch_keyboard_event(&key_down(9), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    let focused = m
        .focused_widget
        .unwrap_or_else(|| panic!("{name}: Tab focuses nothing in the open sheet"));
    root = build(id, controller.clone());
    for _ in 0..2 {
        f.draw(&mut root);
        m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    }
    assert_eq!(
        m.focused_widget,
        Some(focused),
        "{name}: the focus moved after the remount"
    );
    let lost = faults_of("focus_lost_on_rebuild", &format!("{}", focused.0));
    assert!(lost.is_empty(), "{name}: {lost:?}");
}

#[test]
fn remounted_sheets_keep_the_focus() {
    sheet_keeps_focus_when_remounted("folha-inferior", |id, controller| {
        Box::new(
            Md3BottomSheet::modal(
                Md3Button::new("Background", ButtonVariant::Filled),
                Md3Button::new("Inside", ButtonVariant::Filled)
                    .with_id(WidgetId::from_key((id.0, "dentro"))),
                controller,
            )
            .with_id(id),
        )
    });
    sheet_keeps_focus_when_remounted("folha-lateral", |id, controller| {
        Box::new(
            Md3SideSheet::modal(
                Md3Button::new("Background", ButtonVariant::Filled),
                Md3Button::new("Inside", ButtonVariant::Filled)
                    .with_id(WidgetId::from_key((id.0, "dentro"))),
                controller,
            )
            .with_id(id),
        )
    });
}

/// The keyboard opens under a sheet with a focused
/// field. The sheet rises above it at the next layout, the same instances
/// and no rebuild (as Compose `imePadding`); it comes down when it hides.
#[test]
fn a_sheet_rises_above_the_keyboard_without_a_rebuild() {
    let field = WidgetId::from_key("folha-teclado-campo");
    let controller = SheetController::with_state(SheetState::Partial);
    let mut root: Box<dyn Widget> = Box::new(
        Md3BottomSheet::standard(
            Md3Button::new("Background", ButtonVariant::Filled),
            Md3TextField::new("Text").with_id(field),
            controller,
        )
        .with_partial_height(140.0),
    );
    let mut f = Frame::default();
    let viewport = LayoutRect::new(0.0, 0.0, 500.0, 400.0);
    let panel = |root: &dyn Widget| {
        root.as_any()
            .downcast_ref::<Md3BottomSheet>()
            .expect("the sheet")
            .panel_rect(viewport)
    };
    for _ in 0..3 {
        f.draw(&mut root);
    }
    let before = panel(root.as_ref());
    let address = find_widget(root.as_ref(), field).map(|w| w as *const dyn Widget as *const ());
    f.engine.set_keyboard_inset(150.0);
    for _ in 0..3 {
        f.draw(&mut root);
    }
    let lifted = panel(root.as_ref());
    assert!(
        (lifted.height - before.height - 150.0).abs() < 1.0,
        "the panel grows by the keyboard: {before:?} -> {lifted:?}"
    );
    let field_box = f.boxes.get(&field).copied().expect("the field is drawn");
    assert!(
        field_box.y + field_box.height <= 400.0 - 150.0 + 0.5,
        "the content ends above the keyboard: {field_box:?}"
    );
    let now = find_widget(root.as_ref(), field).map(|w| w as *const dyn Widget as *const ());
    assert_eq!(address, now, "the same field instance (no rebuild)");
    f.engine.set_keyboard_inset(0.0);
    for _ in 0..3 {
        f.draw(&mut root);
    }
    assert!(
        (panel(root.as_ref()).height - before.height).abs() < 1.0,
        "the panel comes down with the keyboard"
    );
}

/// The snackbar after an open sheet in the tree
/// must show above it ("Adicionado ao filme" with the library open). On the
/// overlay layer it is painted after the modal sheet and its Undo takes the
/// tap; on the normal layer it stays under the panel, as before.
#[test]
fn an_overlay_snackbar_sits_above_an_open_modal_sheet() {
    use iron_engine_ui::widgets::{SnackbarMessage, SnackbarResult};
    use std::rc::Rc;
    for overlay in [true, false] {
        let sheet = SheetController::with_state(SheetState::Partial);
        let snackbar = SnackbarController::new();
        let results = Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = results.clone();
        snackbar.set_on_result(move |_, result| seen.borrow_mut().push(result));
        let mut col = FlexContainer::col().with_child(
            Md3BottomSheet::modal(
                Md3Button::new("Background", ButtonVariant::Filled),
                Md3Button::new("Inside", ButtonVariant::Filled),
                sheet.clone(),
            )
            .with_partial_height(380.0),
        );
        col.style.height = iron_engine_ui::css::values::CssValue::Percent(100.0);
        col.add_child(Md3Snackbar::new(snackbar.clone()).with_overlay(overlay));
        let mut root: Box<dyn Widget> = Box::new(col);
        let mut f = Frame::default();
        snackbar.show(SnackbarMessage::new("Added to the movie").with_action("Undo"));
        for _ in 0..90 {
            root.tick(1.0 / 60.0);
            f.draw(&mut root);
        }
        let bar_id = root.children()[1]
            .as_any()
            .downcast_ref::<Md3Snackbar>()
            .expect("the snackbar")
            .id;
        let at = f.boxes[&bar_id];
        let panel = root.children()[0]
            .as_any()
            .downcast_ref::<Md3BottomSheet>()
            .expect("the sheet")
            .panel_rect(LayoutRect::new(0.0, 0.0, 500.0, 400.0));
        assert!(
            panel.contains_point(at.x + 10.0, at.y + at.height * 0.5),
            "the panel covers the snackbar's place: {panel:?} {at:?}"
        );
        // The Undo button: right end of the bar.
        let undo = LogicalPoint::new(at.x + at.width - 40.0, at.y + at.height * 0.5);
        let hit = InteractionManager::hit_test(&f.hits, undo).map(|h| h.id);
        let mut m = InteractionManager::new();
        m.on_pointer_down(undo, 0, &f.hits, &mut root, &f.boxes);
        m.on_pointer_up(undo, 0, &f.hits, &mut root, &f.boxes);
        if overlay {
            assert_eq!(hit, Some(bar_id), "the snackbar takes the tap");
            assert_eq!(
                results.borrow().as_slice(),
                &[SnackbarResult::ActionPerformed],
                "Undo ran"
            );
            assert!(sheet.is_open(), "the tap did not close the sheet");
            let container = |p: &GpuPrimitiveInstance| {
                (p.bounds[1] - at.y).abs() < 9.0 && (p.bounds[3] - at.height).abs() < 0.5
            };
            let last_panel =
                f.op.iter()
                    .rposition(|p| (p.bounds[1] - panel.y).abs() < 0.5)
                    .expect("the panel is painted on the overlay");
            let bar_index = f.op.iter().rposition(container).expect("the bar too");
            assert!(bar_index > last_panel, "painted after the panel");
            assert!(
                f.ot.iter().any(|t| t.text.as_str() == "Undo"),
                "its text is on the overlay"
            );
        } else {
            assert_ne!(hit, Some(bar_id), "on the normal layer the panel wins");
            assert!(results.borrow().is_empty());
        }
    }
}

/// A field that takes the focus as the sheet
/// opens raises the keyboard while the sheet still slides up. The opening
/// must end above the keyboard, not on the height it started toward.
#[test]
fn a_sheet_opening_under_a_rising_keyboard_ends_above_it() {
    let field = WidgetId::from_key("folha-abrindo-campo");
    let viewport = LayoutRect::new(0.0, 0.0, 500.0, 400.0);
    let sheet = |controller: SheetController| -> Box<dyn Widget> {
        Box::new(
            Md3BottomSheet::modal(
                Md3Button::new("Background", ButtonVariant::Filled),
                Md3TextField::new("Text").with_id(field),
                controller,
            )
            .with_partial_height(140.0),
        )
    };
    let panel = |root: &dyn Widget| {
        root.as_any()
            .downcast_ref::<Md3BottomSheet>()
            .expect("the sheet")
            .panel_rect(viewport)
    };
    let frame = |root: &mut Box<dyn Widget>, f: &mut Frame| {
        root.tick(1.0 / 60.0);
        f.draw(root);
    };
    // Where the sheet ends when the keyboard comes after the opening.
    let controller = SheetController::with_state(SheetState::Hidden);
    let mut root = sheet(controller.clone());
    let mut f = Frame::default();
    frame(&mut root, &mut f);
    controller.set_state(SheetState::Partial);
    for _ in 0..120 {
        frame(&mut root, &mut f);
    }
    f.engine.set_keyboard_inset(150.0);
    for _ in 0..120 {
        frame(&mut root, &mut f);
    }
    let expected = panel(root.as_ref());

    let controller = SheetController::with_state(SheetState::Hidden);
    let mut root = sheet(controller.clone());
    let mut f = Frame::default();
    for _ in 0..3 {
        frame(&mut root, &mut f);
    }
    controller.set_state(SheetState::Partial);
    for _ in 0..4 {
        frame(&mut root, &mut f);
    }
    let opening = panel(root.as_ref()).height;
    assert!(
        opening > 0.0 && opening < expected.height - 150.0 - 1.0,
        "still opening: {opening}"
    );
    // The keyboard slides up over a few frames, as the host reads it.
    for height in [60.0, 120.0, 150.0] {
        f.engine.set_keyboard_inset(height);
        frame(&mut root, &mut f);
    }
    for _ in 0..120 {
        frame(&mut root, &mut f);
    }
    let settled = panel(root.as_ref());
    assert!(
        (settled.height - expected.height).abs() < 1.0,
        "the opening ends above the keyboard: {settled:?}, expected {expected:?}"
    );
    let field_box = f.boxes.get(&field).copied().expect("the field is drawn");
    assert!(
        field_box.y + field_box.height <= 400.0 - 150.0 + 0.5,
        "the content ends above the keyboard: {field_box:?}"
    );
    assert!(!root.tick(1.0 / 60.0), "and then rests");
    // Back hides the keyboard: the sheet comes down to its height without it.
    for height in [100.0, 40.0, 0.0] {
        f.engine.set_keyboard_inset(height);
        frame(&mut root, &mut f);
    }
    for _ in 0..120 {
        frame(&mut root, &mut f);
    }
    let lowered = panel(root.as_ref());
    assert!(
        (lowered.height - (expected.height - 150.0)).abs() < 1.0,
        "the sheet comes down with the keyboard: {lowered:?}"
    );

    // The app skeleton remounts the sheet (a new instance, the same
    // controller) mid-opening, with the keyboard coming or already up.
    for keyboard_first in [true, false] {
        let controller = SheetController::with_state(SheetState::Hidden);
        let mut root = sheet(controller.clone());
        let mut f = Frame::default();
        for _ in 0..3 {
            frame(&mut root, &mut f);
        }
        controller.set_state(SheetState::Partial);
        for _ in 0..4 {
            frame(&mut root, &mut f);
        }
        if keyboard_first {
            f.engine.set_keyboard_inset(150.0);
        }
        root = sheet(controller.clone());
        frame(&mut root, &mut f);
        f.engine.set_keyboard_inset(150.0);
        for _ in 0..120 {
            frame(&mut root, &mut f);
        }
        let remounted = panel(root.as_ref());
        assert!(
            (remounted.height - expected.height).abs() < 1.0,
            "remounted (keyboard first: {keyboard_first}): {remounted:?}"
        );
    }
}
