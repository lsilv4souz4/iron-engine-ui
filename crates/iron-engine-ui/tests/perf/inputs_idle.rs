//! `tick_idle` may only
//! return `true` for widgets that have `dirty_flags` and mark every change that takes the
//! widget out of idle (`Widget::tick_idle` contract). The text inputs
//! gained real marks: focus, text and reactive source mark `Dirty::TICK`, and
//! a settled field still costs zero `tick`s.

use crate::support;
use support::*;

use std::sync::Arc;

use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
use iron_engine_ui::core::dirty::{tick_counters, Dirty};
use iron_engine_ui::core::widget::tick_child;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3CodeEditor, Md3NumberField, Md3TextArea};

const FRAME: f32 = 1.0 / 60.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 320.0, 160.0)
}

fn inputs() -> Vec<(&'static str, Box<dyn Widget>)> {
    vec![
        (
            "text_field",
            Box::new(Md3TextField::new("Name").with_value("abc")),
        ),
        ("filled_field", Box::new(Md3TextField::filled("Name"))),
        (
            "text_area",
            Box::new(Md3TextArea::new("Notes").with_value("a\nb")),
        ),
        ("number_field", Box::new(Md3NumberField::new("Qty", 3.0))),
        (
            "password_field",
            Box::new(Md3PasswordField::new("Password")),
        ),
        ("otp_field", Box::new(Md3OtpField::new(6))),
        (
            "code_editor",
            Box::new(Md3CodeEditor::from_text("fn main() {}")),
        ),
    ]
}

/// Runs the scheduler until the widget stops animating (bounded).
fn settle_ticks(w: &mut dyn Widget) -> Result<(), String> {
    for _ in 0..600 {
        if !tick_child(w, FRAME) {
            return Ok(());
        }
    }
    Err(format!("{} never settles", w.widget_type_name()))
}

fn assert_contract(name: &str, w: &dyn Widget, at: &str) {
    if w.tick_idle() {
        assert!(
            w.dirty_flags().is_some(),
            "{name} ({at}): tick_idle without dirty_flags breaks the contract"
        );
    }
}

#[test]
fn tick_idle_implies_dirty_flags_for_every_input() -> Result<(), String> {
    for (name, mut w) in inputs() {
        assert_contract(name, w.as_ref(), "new");
        std_layout(w.as_mut(), 320.0)?;
        assert_contract(name, w.as_ref(), "laid out");
        settle_ticks(w.as_mut())?;
        assert_contract(name, w.as_ref(), "settled");
        assert!(w.dirty_flags().is_some(), "{name}: real dirty_flags");
        w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
        assert_contract(name, w.as_ref(), "focused");
        settle_ticks(w.as_mut())?;
        assert_contract(name, w.as_ref(), "focused, settled");
    }
    Ok(())
}

#[test]
fn settled_inputs_cost_zero_ticks() -> Result<(), String> {
    for (name, mut w) in inputs() {
        std_layout(w.as_mut(), 320.0)?;
        settle_ticks(w.as_mut())?;
        assert!(w.tick_idle(), "{name}: settled and unfocused is idle");
        let before = tick_counters();
        for _ in 0..10 {
            assert!(!tick_child(w.as_mut(), FRAME));
        }
        let after = tick_counters();
        assert_eq!(after.0, before.0, "{name}: no tick runs while idle");
        assert_eq!(after.1, before.1 + 10, "{name}: every frame is skipped");
    }
    Ok(())
}

/// Focus under a host arms the caret timer: the field leaves idle and says so.
#[test]
fn focus_under_a_host_marks_tick() -> Result<(), String> {
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    let editors: Vec<(&str, Box<dyn Widget>)> = vec![
        ("text_field", Box::new(Md3TextField::new("Name"))),
        ("text_area", Box::new(Md3TextArea::new("Notes"))),
        ("number_field", Box::new(Md3NumberField::new("Qty", 3.0))),
        (
            "password_field",
            Box::new(Md3PasswordField::new("Password")),
        ),
        ("code_editor", Box::new(Md3CodeEditor::new())),
    ];
    for (name, mut w) in editors {
        w.set_wakeup_notifier(Arc::new(|| {}));
        std_layout(w.as_mut(), 320.0)?;
        settle_ticks(w.as_mut())?;
        let flags = w.dirty_flags().ok_or(format!("{name}: no flags"))?.clone();
        // The scheduler skipped the idle widget; consume the old marks.
        flags.settle_tick();
        w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
        assert!(!w.tick_idle(), "{name}: the caret timer is armed");
        assert!(
            flags.is_dirty(Dirty::TICK),
            "{name}: leaving idle marks Dirty::TICK"
        );
        // Blur disarms; the scheduler settles it again.
        w.handle_event(&DomEvent::new(DomEventKind::Blur), rect());
        settle_ticks(w.as_mut())?;
        assert!(w.tick_idle(), "{name}: idle again after blur");
    }
    Ok(())
}

/// Setting the text from code marks the widget (its springs or text may move).
#[test]
fn text_set_from_code_marks_tick() -> Result<(), String> {
    let mut area = Md3TextArea::new("Notes");
    std_layout(&mut area, 320.0)?;
    settle_ticks(&mut area)?;
    let flags = area.dirty_flags().ok_or("no flags")?.clone();
    flags.settle_tick();
    area.set_text("new text");
    assert!(flags.is_dirty(Dirty::TICK), "set_text marks Dirty::TICK");
    settle_ticks(&mut area)?;
    std_layout(&mut area, 320.0)?;
    settle_ticks(&mut area)?;
    assert!(area.tick_idle());

    let mut number = Md3NumberField::new("Qty", 3.0);
    std_layout(&mut number, 320.0)?;
    settle_ticks(&mut number)?;
    let flags = number.dirty_flags().ok_or("no flags")?.clone();
    flags.settle_tick();
    number.set_value(7.0);
    assert!(flags.is_dirty(Dirty::TICK), "set_value marks Dirty::TICK");

    // A filled field whose label floats when text arrives: the spring moves
    // from layout, and the move is marked.
    let mut filled = Md3TextField::filled("Name");
    std_layout(&mut filled, 320.0)?;
    settle_ticks(&mut filled)?;
    let flags = filled.dirty_flags().ok_or("no flags")?.clone();
    flags.settle_tick();
    filled.set_value("abc");
    std_layout(&mut filled, 320.0)?;
    if !filled.tick_idle() {
        assert!(flags.is_dirty(Dirty::TICK), "a moving spring is marked");
    }
    settle_ticks(&mut filled)?;
    assert!(filled.tick_idle());
    Ok(())
}

/// A field bound to a signal is idle while the source is still; a
/// change of the source marks the field (`Bind::marking`), its `tick`
/// applies it, and then it is idle again. Before, a bound field was never
/// idle, so its page could never rest.
#[test]
fn signal_bound_field_wakes_on_a_change_of_the_source() -> Result<(), String> {
    let source = Signal::new(String::from("a"));
    let mut field = Md3TextField::new("Name").with_value(source);
    let flags = field.dirty_flags().ok_or("no flags")?.clone();
    assert!(flags.is_dirty(Dirty::TICK), "binding marks Dirty::TICK");
    std_layout(&mut field, 320.0)?;
    settle_ticks(&mut field)?;
    assert!(field.tick_idle(), "a still source leaves the field idle");
    source.set(String::from("b"));
    assert!(!field.tick_idle(), "a change of the source wakes the field");
    assert!(flags.is_dirty(Dirty::LAYOUT), "and marks it for layout");
    let _ = tick_child(&mut field, FRAME);
    assert_eq!(field.value(), "b");
    settle_ticks(&mut field)?;
    assert!(field.tick_idle());
    Ok(())
}
