//! Complete time picker. Optional 24 h mode, dragging on the
//! dial, clicking the digits chooses the mode (no toggling at any
//! point), mode labels via `UiStrings` and virtual hour/minute nodes.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3TimePicker;
use md3_design::motion::DialMode;

#[test]
fn twenty_four_hour_mode_steps_through_all_hours() -> Result<(), String> {
    let mut t = Md3TimePicker::new(11, 0, true).with_24h(true);
    let rect = std_layout(&mut t, 320.0)?;
    assert_eq!(t.hours_24(), 23);
    t.handle_event(&key(UP), rect);
    assert_eq!(t.hours_24(), 0, "23 rolls over to 00");
    t.handle_event(&key(DOWN), rect);
    assert_eq!(t.hours_24(), 23);
    let q = A11yQuery::of_widget(&t, rect);
    let group = q
        .by_role(AccessibilityRole::Group)
        .first()
        .copied()
        .ok_or("no group")?;
    assert_eq!(group.value.as_deref(), Some("23:00"), "no AM/PM in 24 h");
    Ok(())
}

#[test]
fn virtual_nodes_expose_hour_minute_and_period() -> Result<(), String> {
    let t0 = Md3TimePicker::new(9, 5, false);
    let mut t = t0;
    let rect = std_layout(&mut t, 320.0)?;
    let nodes = t.virtual_accessibility_nodes(rect);
    let spins: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::SpinButton)
        .collect();
    assert_eq!(spins.len(), 2);
    assert_eq!(spins[0].value.as_deref(), Some("09"));
    assert_eq!(spins[1].value.as_deref(), Some("05"));
    assert!(nodes.iter().any(|n| n.role == AccessibilityRole::Button));
    let mut h24 = Md3TimePicker::new(9, 5, false).with_24h(true);
    let rect = std_layout(&mut h24, 320.0)?;
    assert_eq!(h24.virtual_accessibility_nodes(rect).len(), 2, "no period");
    Ok(())
}

#[test]
fn only_digit_areas_switch_mode() -> Result<(), String> {
    let mut t = Md3TimePicker::new(9, 30, false);
    let rect = std_layout(&mut t, 320.0)?;
    let (hour, minute) = t.digit_bounds(rect);
    click(&mut t, rect, minute.x + 2.0, minute.y + minute.height * 0.5);
    assert_eq!(t.mode, DialMode::Minutes);
    // The " : " separator no longer toggles the mode.
    click(
        &mut t,
        rect,
        hour.x + hour.width + 4.0,
        hour.y + hour.height * 0.5,
    );
    assert_eq!(t.mode, DialMode::Minutes);
    click(&mut t, rect, hour.x + 2.0, hour.y + hour.height * 0.5);
    assert_eq!(t.mode, DialMode::Hours);
    Ok(())
}

#[test]
fn dragging_on_the_dial_sets_hour_then_advances() -> Result<(), String> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let mut t = Md3TimePicker::new(12, 0, false)
        .with_on_change(move |h, m, _| sink.borrow_mut().push((h, m)));
    let rect = std_layout(&mut t, 320.0)?;
    let (cx, cy, r) = t.dial_geometry(rect);
    let knob = r - 16.0;
    t.handle_event(&DomEvent::pointer_down(cx, cy - knob, 0), rect);
    // Drag to the 3 h position and then to the 6 h position.
    t.handle_event(&DomEvent::pointer_move(cx + knob, cy), rect);
    assert_eq!(t.hours, 3);
    t.handle_event(&DomEvent::pointer_move(cx, cy + knob), rect);
    assert_eq!(t.hours, 6);
    assert!(seen.borrow().is_empty(), "notifies only on release");
    t.handle_event(&DomEvent::pointer_up(cx, cy + knob, 0), rect);
    assert_eq!(seen.borrow().as_slice(), &[(6, 0)]);
    assert_eq!(t.mode, DialMode::Minutes);
    // The Click that follows the drag is swallowed.
    t.handle_event(&DomEvent::click(cx + knob, cy), rect);
    assert_eq!(t.minutes, 0);
    Ok(())
}

#[test]
fn inner_ring_picks_afternoon_hours_in_24h() -> Result<(), String> {
    let mut t = Md3TimePicker::new(12, 0, false).with_24h(true);
    let rect = std_layout(&mut t, 320.0)?;
    let (cx, cy, r) = t.dial_geometry(rect);
    let inner = (r - 16.0) * 0.6;
    click(&mut t, rect, cx + inner, cy);
    assert_eq!(t.hours_24(), 15);
    Ok(())
}

#[test]
fn mode_label_comes_from_strings_and_numbers_are_opt_in() -> Result<(), String> {
    let mut plain = Md3TimePicker::new(9, 30, false);
    let rect = std_layout(&mut plain, 320.0)?;
    let mut texts = Vec::new();
    plain.render_text(rect, rect, &ThemeManager::default(), &mut texts);
    let all: Vec<String> = texts.iter().map(|c| c.text.to_string()).collect();
    assert!(all.iter().all(|t| !t.contains('[')), "{all:?}");
    let base = texts.len();
    let mut numbered = Md3TimePicker::new(9, 30, false).with_dial_numbers(true);
    let rect = std_layout(&mut numbered, 320.0)?;
    let mut texts = Vec::new();
    numbered.render_text(rect, rect, &ThemeManager::default(), &mut texts);
    assert_eq!(texts.len(), base + 12);
    Ok(())
}
