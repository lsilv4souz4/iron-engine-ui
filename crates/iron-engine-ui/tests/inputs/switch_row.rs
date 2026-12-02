//! `Md3Switch::as_row` is a settings row: the text at the start, the
//! track at the end, at least 56 dp tall, and the whole row is the target.
//! The bare `Md3Checkbox` takes the 40 dp of its state layer.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Checkbox, Md3Switch};

fn row() -> Md3Switch {
    Md3Switch::new(false).with_label("Wi-Fi").as_row()
}

#[test]
fn a_switch_row_is_56_dp_and_fills_the_width() -> Result<(), String> {
    let mut s = row();
    let rect = std_layout(&mut s, 400.0)?;
    assert_eq!(rect.width, 400.0);
    assert!(rect.height >= 56.0, "height {}", rect.height);
    Ok(())
}

#[test]
fn a_switch_row_with_a_description_is_72_dp() -> Result<(), String> {
    let mut s = row().with_accessible_description("Conecta às redes salvas");
    let rect = std_layout(&mut s, 400.0)?;
    assert!(rect.height >= 72.0, "height {}", rect.height);
    Ok(())
}

#[test]
fn the_text_is_drawn_at_the_start_and_the_track_at_the_end() -> Result<(), String> {
    let mut s = row();
    let rect = std_layout(&mut s, 400.0)?;
    let (shapes, texts) = paint(&s, rect);
    let label = texts
        .iter()
        .find(|t| t.text.as_str() == "Wi-Fi")
        .ok_or("the label is drawn")?;
    assert!(label.x < rect.x + 40.0, "text at {}", label.x);
    let track = shapes.first().ok_or("track")?;
    assert_eq!(track.bounds[2], 52.0, "track width");
    assert!(
        (track.bounds[0] + track.bounds[2] - (rect.x + rect.width)).abs() < 0.5,
        "track ends at the row end: {:?}",
        track.bounds
    );
    Ok(())
}

#[test]
fn a_press_on_the_text_toggles_the_switch() -> Result<(), String> {
    let mut s = row();
    let rect = std_layout(&mut s, 400.0)?;
    click(&mut s, rect, rect.x + 10.0, rect.y + rect.height * 0.5);
    assert!(s.is_selected, "the row is the target");
    Ok(())
}

#[test]
fn the_row_node_covers_the_row() -> Result<(), String> {
    let mut s = row();
    let rect = std_layout(&mut s, 400.0)?;
    let node = s.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Switch);
    assert_eq!(node.bounds, rect);
    assert_eq!(node.label.as_deref(), Some("Wi-Fi"));
    Ok(())
}

#[test]
fn a_bare_switch_keeps_its_52_by_32_track() -> Result<(), String> {
    let mut s = Md3Switch::new(false);
    let rect = std_layout(&mut s, 400.0)?;
    assert_eq!((rect.width, rect.height), (52.0, 32.0));
    Ok(())
}

#[test]
fn a_bare_checkbox_takes_its_40_dp_state_layer() -> Result<(), String> {
    let mut c = Md3Checkbox::new(CheckState::Unchecked);
    let rect = std_layout(&mut c, 400.0)?;
    assert_eq!((rect.width, rect.height), (40.0, 40.0));
    Ok(())
}
