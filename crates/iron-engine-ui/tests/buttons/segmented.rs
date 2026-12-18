//! Dedicated tests: `Md3SegmentedButton`.
//! Arrows move focus between segments, Space selects (single selection) or
//! toggles (multiple), and the role follows the mode (RadioGroup or Toolbar).

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment};

fn segments() -> Vec<SegmentedButtonSegment> {
    ["Day", "Week", "Month"]
        .into_iter()
        .map(SegmentedButtonSegment::new)
        .collect()
}

fn single() -> Result<Md3SegmentedButton, String> {
    Md3SegmentedButton::new("Period", segments(), SegmentedButtonMode::Single)
        .map_err(|e| e.to_string())
}

#[test]
fn arrows_move_focus_between_segments() -> Result<(), String> {
    let mut b = single()?;
    let rect = std_layout(&mut b, 360.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let start = b.focus_index();
    b.handle_event(&key(RIGHT), rect);
    assert_eq!(b.focus_index(), (start + 1) % 3, "Right advances the focus");
    b.handle_event(&key(END), rect);
    assert_eq!(b.focus_index(), 2, "End goes to the last segment");
    b.handle_event(&key(HOME), rect);
    assert_eq!(b.focus_index(), 0, "Home goes to the first segment");
    Ok(())
}

#[test]
fn space_selects_single_segment_and_fires_change() -> Result<(), String> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let mut b = single()?.with_on_change(move |sel| *sink.borrow_mut() = sel.to_vec());
    let rect = std_layout(&mut b, 360.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    b.handle_event(&key(RIGHT), rect);
    b.handle_event(&key(SPACE), rect);
    assert_eq!(b.selected_indices(), vec![1], "single selection");
    assert_eq!(seen.borrow().as_slice(), &[1usize][..]);
    Ok(())
}

#[test]
fn multi_mode_space_toggles_each_segment() -> Result<(), String> {
    let mut b = Md3SegmentedButton::new("Filters", segments(), SegmentedButtonMode::Multi)
        .map_err(|e| e.to_string())?;
    let rect = std_layout(&mut b, 360.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    b.handle_event(&key(SPACE), rect);
    b.handle_event(&key(RIGHT), rect);
    b.handle_event(&key(SPACE), rect);
    assert_eq!(
        b.selected_indices(),
        vec![0, 1],
        "multiple selection accumulates"
    );
    b.handle_event(&key(SPACE), rect);
    assert_eq!(b.selected_indices(), vec![0], "Space clears it again");
    Ok(())
}

#[test]
fn accessibility_role_follows_selection_mode() -> Result<(), String> {
    let mut b = single()?;
    let rect = std_layout(&mut b, 360.0)?;
    let q = A11yQuery::of_widget(&b, rect);
    assert_eq!(q.by_role(AccessibilityRole::RadioGroup).len(), 1);
    assert_eq!(q.by_role(AccessibilityRole::RadioButton).len(), 3);
    q.assert_tree_valid()?;

    let mut m = Md3SegmentedButton::new("Filters", segments(), SegmentedButtonMode::Multi)
        .map_err(|e| e.to_string())?;
    let rect = std_layout(&mut m, 360.0)?;
    let q = A11yQuery::of_widget(&m, rect);
    assert_eq!(
        q.by_role(AccessibilityRole::Toolbar).len(),
        1,
        "multi is a toolbar"
    );
    assert_eq!(q.by_role(AccessibilityRole::CheckBox).len(), 3);
    Ok(())
}

#[test]
fn bound_indices_follow_the_signal_and_a_user_change_writes_them() -> Result<(), String> {
    let period = Signal::new(vec![1_usize]);
    let mut b = single()?.with_selected_indices(period);
    assert_eq!(b.selected_indices(), vec![1], "the initial value");
    let rect = std_layout(&mut b, 360.0)?;
    period.set(vec![2]);
    b.tick(0.016);
    assert_eq!(b.selected_indices(), vec![2], "the signal moves the group");
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    b.handle_event(&key(HOME), rect);
    b.handle_event(&key(SPACE), rect);
    assert_eq!(b.selected_indices(), vec![0]);
    assert_eq!(period.get(), vec![0], "two-way");
    assert_eq!(b.set_selected_indices(&[1]), Ok(()));
    assert_eq!(b.selected_indices(), vec![1]);
    assert_eq!(
        period.get(),
        vec![0],
        "a programmatic change is not written"
    );
    Ok(())
}

#[test]
fn segmented_button_is_idle_after_first_draw() -> Result<(), String> {
    let mut b = single()?.with_selected_indices(vec![0]);
    let rect = std_layout(&mut b, 360.0)?;
    assert_idle(&mut b, rect)
}
