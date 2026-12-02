//! Color picker with optional hue/chroma controls, hexadecimal
//! field, per-tone accessible nodes and arrows that ignore Ctrl/Alt.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3ColorPicker;
use md3_design::color::Argb;

fn focus(w: &mut Md3ColorPicker, rect: LayoutRect) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
}

fn key_mod(code: u32, shift: bool, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift,
        ctrl,
        alt: false,
    })
}

#[test]
fn swatches_are_radio_nodes_with_position() -> Result<(), String> {
    let mut w = Md3ColorPicker::default();
    let rect = std_layout(&mut w, 600.0)?;
    let nodes = w.virtual_accessibility_nodes(rect);
    let radios: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::RadioButton)
        .collect();
    assert_eq!(radios.len(), 9);
    assert_eq!(
        radios.iter().filter(|n| n.selected == Some(true)).count(),
        1
    );
    assert_eq!(nodes.len(), 9, "no optional controls by default");
    Ok(())
}

#[test]
fn ctrl_arrows_are_left_to_the_app() -> Result<(), String> {
    let mut w = Md3ColorPicker::default();
    let rect = std_layout(&mut w, 600.0)?;
    focus(&mut w, rect);
    let before = w.selected_tone_index;
    let r = w.handle_event(&key_mod(39, false, true), rect);
    assert_eq!(r, EventResponse::Ignored);
    assert_eq!(w.selected_tone_index, before);
    Ok(())
}

#[test]
fn hue_and_chroma_controls_change_color() -> Result<(), String> {
    let calls = Rc::new(Cell::new(0));
    let sink = calls.clone();
    let mut w = Md3ColorPicker::default()
        .with_hue_chroma_controls(true)
        .with_on_change(move |_| sink.set(sink.get() + 1));
    let rect = std_layout(&mut w, 600.0)?;
    focus(&mut w, rect);
    let hue = w.current_hct.hue();
    w.handle_event(&key_mod(33, false, false), rect);
    assert!(
        (w.current_hct.hue() - hue).abs() > 1.0,
        "PageUp gira a matiz"
    );
    let chroma = w.current_hct.chroma();
    w.handle_event(&key_mod(34, true, false), rect);
    assert!(
        w.current_hct.chroma() < chroma,
        "Shift+PageDown reduz o croma"
    );
    assert_eq!(calls.get(), 2);
    let sliders = w
        .virtual_accessibility_nodes(rect)
        .into_iter()
        .filter(|n| n.role == AccessibilityRole::Slider)
        .count();
    assert_eq!(sliders, 2);
    Ok(())
}

#[test]
fn hex_input_types_and_commits() -> Result<(), String> {
    let mut w = Md3ColorPicker::default().with_hex_input(true);
    let rect = std_layout(&mut w, 600.0)?;
    focus(&mut w, rect);
    w.handle_event(
        &DomEvent::new(DomEventKind::TextInput("#00ff0z0".into())),
        rect,
    );
    assert_eq!(w.hex_draft(), "#00FF00", "only hex digits go in");
    w.handle_event(&key(13), rect);
    assert_eq!(w.current_hct.argb(), Argb::from_rgb(0, 255, 0));
    assert_eq!(w.hex_draft(), "");
    assert!(!w.set_hex("nope"));
    let field = w
        .virtual_accessibility_nodes(rect)
        .into_iter()
        .find(|n| n.role == AccessibilityRole::TextField)
        .ok_or("no hex field")?;
    assert_eq!(field.value.as_deref(), Some("#00FF00"));
    Ok(())
}

#[test]
fn optional_rows_grow_the_layout() -> Result<(), String> {
    let mut plain = Md3ColorPicker::default();
    let a = std_layout(&mut plain, 600.0)?;
    let mut full = Md3ColorPicker::default()
        .with_hue_chroma_controls(true)
        .with_hex_input(true);
    let b = std_layout(&mut full, 600.0)?;
    assert!(b.height > a.height + 100.0, "{} vs {}", a.height, b.height);
    Ok(())
}

/// The ready-made colors of the spectrum picker sit on a 48 dp pitch,
/// so each one keeps a 48 dp touch target between its neighbours. Before,
/// 28 dp swatches were 36 dp apart.
#[test]
fn spectrum_swatches_sit_on_a_48_dp_pitch() {
    use iron_engine_ui::widgets::Md3SpectrumPicker;
    let mut root: Box<dyn Widget> =
        Box::new(Md3SpectrumPicker::new(Argb::from_rgb(0x21, 0x96, 0xF3)));
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let mut swatches: Vec<LayoutRect> = q
        .by_role(AccessibilityRole::Button)
        .into_iter()
        .filter(|n| n.label.as_deref().is_some_and(|l| l.starts_with('#')))
        .map(|n| n.bounds)
        .collect();
    assert!(swatches.len() >= 8, "{} swatches", swatches.len());
    swatches.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let (a, b) = (swatches[0], swatches[1]);
    assert_eq!(a.y, b.y, "same row");
    assert!(b.x - a.x >= 48.0, "pitch {}", b.x - a.x);
    // The swatch takes its whole cell: a finger in the gap still picks it.
    assert!(a.width >= 48.0 && a.height >= 48.0, "target {a:?}");
}
