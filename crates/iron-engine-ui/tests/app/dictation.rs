//! Dictation types into a real text field through the input method
//! commit path (focus, then `TextInput`), so the field's undo restores it.
//! The recognizer is the scriptable mock: no microphone.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::widget::{find_widget, tick_child, RenderOutput, Widget, WidgetId};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::platform::speech::{take_speech_recognizer, MockSpeechRecognizer};
use iron_engine_ui::platform::{set_speech_recognizer, SpeechEvent};
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3TextArea, Md3TextField};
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

    /// One host frame: tick, layout and paint, then the focus reconcile that
    /// applies focus and text commit requests.
    fn frame(&mut self, root: &mut Box<dyn Widget>, m: &mut InteractionManager) {
        let _ = tick_child(root.as_mut(), 1.0 / 60.0);
        self.draw(root);
        m.reconcile_keyboard_focus(root, &self.hits, &self.boxes);
        self.draw(root);
    }
}

fn ctrl_z() -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: 90,
        shift: false,
        ctrl: true,
        alt: false,
    })
}

/// The screen: `field` with "Nota", then a dictation button aimed at it.
fn dictation_into(field: WidgetId, build: fn(WidgetId) -> Box<dyn Widget>) -> Box<dyn Widget> {
    let mut col = FlexContainer::col()
        .with_child_box(build(field))
        .with_child(
            Md3DictationButton::new()
                .with_id(WidgetId::from_key("mic"))
                .with_target(field),
        );
    col.style.width = iron_engine_ui::css::values::CssValue::Dp(480.0);
    Box::new(col)
}

fn mic_inner(root: &dyn Widget) -> WidgetId {
    find_widget(root, WidgetId::from_key("mic"))
        .and_then(|mic| mic.children().first().map(|c| c.id()))
        .expect("the dictation button is mounted")
}

/// Dictates two phrases into the field of `build`, checks the text, then
/// undoes until the original text is back.
fn dictates_and_undoes(
    name: &str,
    build: fn(WidgetId) -> Box<dyn Widget>,
    read: fn(&dyn Widget) -> String,
) {
    let (mock, handle) = MockSpeechRecognizer::new();
    let _ = take_speech_recognizer();
    let _ = set_speech_recognizer(Box::new(mock));
    let field = WidgetId::from_key(name);
    let mut root = dictation_into(field, build);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.frame(&mut root, &mut m);
    assert_eq!(read(find_widget(root.as_ref(), field).unwrap()), "Note");

    // The user had been editing: caret at the end of the field. Dictation
    // types at the field's own caret, as an input method would.
    iron_engine_ui::core::interaction::request_focus_after_layout(field);
    f.frame(&mut root, &mut m);
    let ctrl_end = DomEvent::new(DomEventKind::KeyDown {
        key_code: 35,
        shift: false,
        ctrl: true,
        alt: false,
    });
    m.dispatch_keyboard_event(&ctrl_end, &mut root, &f.hits, &f.boxes);
    f.frame(&mut root, &mut m);

    // Click the microphone: the session starts.
    let inner = mic_inner(root.as_ref());
    let rect = f.boxes.get(&inner).copied().unwrap_or_default();
    root.dispatch_event_to_target(inner, &DomEvent::click(rect.x + 4.0, rect.y + 4.0), rect);
    assert!(handle.is_listening(), "{name}: listening after the click");

    handle.emit(SpeechEvent::Partial("dictated".into()));
    handle.emit(SpeechEvent::Final("dictated".into()));
    f.frame(&mut root, &mut m);
    handle.emit(SpeechEvent::Final("by voice".into()));
    f.frame(&mut root, &mut m);
    let editor = m.focused_widget.expect("the field took focus");
    let typed = read(find_widget(root.as_ref(), field).unwrap());
    assert_eq!(
        typed, "Note dictated by voice",
        "{name}: typed at the caret, one space apart"
    );

    // ONE undo removes the whole session (both phrases).
    m.dispatch_keyboard_event(&ctrl_z(), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    assert_eq!(
        read(find_widget(root.as_ref(), field).unwrap()),
        "Note",
        "{name}: one undo restores the text ({editor:?} focused)"
    );

    // Redo, then a second session: one undo removes only that session.
    let ctrl_y = DomEvent::new(DomEventKind::KeyDown {
        key_code: 90,
        shift: true,
        ctrl: true,
        alt: false,
    });
    m.dispatch_keyboard_event(&ctrl_y, &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    assert_eq!(
        read(find_widget(root.as_ref(), field).unwrap()),
        "Note dictated by voice"
    );
    handle.emit(SpeechEvent::Ended);
    f.frame(&mut root, &mut m);
    let rect = f.boxes.get(&inner).copied().unwrap_or_default();
    root.dispatch_event_to_target(inner, &DomEvent::click(rect.x + 4.0, rect.y + 4.0), rect);
    assert!(handle.is_listening(), "{name}: second session");
    handle.emit(SpeechEvent::Final("again".into()));
    f.frame(&mut root, &mut m);
    handle.emit(SpeechEvent::Final("and more".into()));
    f.frame(&mut root, &mut m);
    assert_eq!(
        read(find_widget(root.as_ref(), field).unwrap()),
        "Note dictated by voice again and more"
    );
    m.dispatch_keyboard_event(&ctrl_z(), &mut root, &f.hits, &f.boxes);
    f.draw(&mut root);
    assert_eq!(
        read(find_widget(root.as_ref(), field).unwrap()),
        "Note dictated by voice",
        "{name}: undo removes only the last session"
    );
    let _ = take_speech_recognizer();
}

#[test]
fn dictation_types_into_a_text_field_and_undo_restores_it() {
    dictates_and_undoes(
        "dictation-text-field",
        |id| Box::new(Md3TextField::new("Note").with_value("Note").with_id(id)),
        |w| {
            w.as_any()
                .downcast_ref::<Md3TextField>()
                .map(|f| f.value().to_owned())
                .unwrap_or_default()
        },
    );
}

/// With a `Signal<String>` target, Ctrl+Z on the focused microphone
/// undoes a whole dictation session (all its phrases) and Ctrl+Shift+Z
/// redoes it.
#[test]
fn dictation_into_a_signal_is_undone_one_session_at_a_time() {
    let (mock, handle) = MockSpeechRecognizer::new();
    let _ = take_speech_recognizer();
    let _ = set_speech_recognizer(Box::new(mock));
    let note = Signal::new("Note".to_string());
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col().with_child(
            Md3DictationButton::new()
                .with_id(WidgetId::from_key("mic-signal"))
                .with_target(note),
        ),
    );
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.frame(&mut root, &mut m);
    let inner = find_widget(root.as_ref(), WidgetId::from_key("mic-signal"))
        .and_then(|mic| mic.children().first().map(|c| c.id()))
        .expect("the dictation button is mounted");
    iron_engine_ui::core::interaction::request_focus_after_layout(inner);
    f.frame(&mut root, &mut m);
    assert_eq!(m.focused_widget, Some(inner));

    let click = |root: &mut Box<dyn Widget>, f: &Frame| {
        let rect = f.boxes.get(&inner).copied().unwrap_or_default();
        root.dispatch_event_to_target(inner, &DomEvent::click(rect.x + 4.0, rect.y + 4.0), rect);
    };
    // Session 1: two phrases. Session 2: one.
    click(&mut root, &f);
    handle.emit(SpeechEvent::Final("dictated".into()));
    f.frame(&mut root, &mut m);
    handle.emit(SpeechEvent::Final("by voice".into()));
    f.frame(&mut root, &mut m);
    click(&mut root, &f);
    f.frame(&mut root, &mut m);
    click(&mut root, &f);
    handle.emit(SpeechEvent::Final("again".into()));
    f.frame(&mut root, &mut m);
    click(&mut root, &f);
    f.frame(&mut root, &mut m);
    assert_eq!(note.get_untracked(), "Note dictated by voice again");

    m.dispatch_keyboard_event(&ctrl_z(), &mut root, &f.hits, &f.boxes);
    assert_eq!(
        note.get_untracked(),
        "Note dictated by voice",
        "last session"
    );
    m.dispatch_keyboard_event(&ctrl_z(), &mut root, &f.hits, &f.boxes);
    assert_eq!(note.get_untracked(), "Note", "both phrases of session 1");
    let ctrl_shift_z = DomEvent::new(DomEventKind::KeyDown {
        key_code: 90,
        shift: true,
        ctrl: true,
        alt: false,
    });
    m.dispatch_keyboard_event(&ctrl_shift_z, &mut root, &f.hits, &f.boxes);
    assert_eq!(note.get_untracked(), "Note dictated by voice");
    let _ = take_speech_recognizer();
}

#[test]
fn dictation_types_into_a_text_area_and_undo_restores_it() {
    dictates_and_undoes(
        "dictation-text-area",
        |id| Box::new(Md3TextArea::new("Note").with_value("Note").with_id(id)),
        |w| {
            w.as_any()
                .downcast_ref::<Md3TextArea>()
                .map(Md3TextArea::text)
                .unwrap_or_default()
        },
    );
}
