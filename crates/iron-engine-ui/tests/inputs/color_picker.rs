//! Dedicated tests: `Md3ColorPicker`.
//! With focus, arrows and Home/End choose the tone; the group publishes the color as hex and
//! the tone (T10..T90) as the value; the widget settles with no work at rest.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3ColorPicker;
use md3_design::color::Argb;

fn seed() -> Argb {
    Argb::from_rgb(103, 80, 164)
}

#[test]
fn arrows_move_the_selected_tone() -> Result<(), String> {
    let mut p = Md3ColorPicker::new(seed());
    let rect = std_layout(&mut p, 360.0)?;
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let node = |p: &Md3ColorPicker| -> Result<String, String> {
        A11yQuery::of_widget(p, rect)
            .by_role(AccessibilityRole::Group)
            .first()
            .and_then(|n| n.value.clone())
            .ok_or_else(|| "no value".to_string())
    };
    let before = node(&p)?;
    p.handle_event(&key(RIGHT), rect);
    let after = node(&p)?;
    assert_ne!(before, after, "Direita troca o tom selecionado");
    assert!(after.contains("; T"), "tone published in the value");
    p.handle_event(&key(END), rect);
    assert!(node(&p)?.ends_with("T90"), "End goes to the last tone");
    p.handle_event(&key(HOME), rect);
    assert!(node(&p)?.ends_with("T10"), "Home goes to the first tone");
    Ok(())
}

#[test]
fn keys_are_ignored_without_focus() -> Result<(), String> {
    let mut p = Md3ColorPicker::new(seed());
    let rect = std_layout(&mut p, 360.0)?;
    let before = A11yQuery::of_widget(&p, rect)
        .by_role(AccessibilityRole::Group)
        .first()
        .and_then(|n| n.value.clone());
    p.handle_event(&key(END), rect);
    let after = A11yQuery::of_widget(&p, rect)
        .by_role(AccessibilityRole::Group)
        .first()
        .and_then(|n| n.value.clone());
    assert_eq!(before, after, "without focus the key changes nothing");
    Ok(())
}

#[test]
fn selecting_a_swatch_fires_change_callback() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0u32));
    let sink = calls.clone();
    let mut p = Md3ColorPicker::new(seed()).with_on_change(move |_| sink.set(sink.get() + 1));
    let rect = std_layout(&mut p, 360.0)?;
    p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    p.handle_event(&key(END), rect);
    assert!(calls.get() >= 1, "escolher um tom chama on_change");
    Ok(())
}

#[test]
fn color_picker_is_idle_after_first_draw() -> Result<(), String> {
    let mut p = Md3ColorPicker::new(seed());
    let rect = std_layout(&mut p, 360.0)?;
    assert_idle(&mut p, rect)
}
