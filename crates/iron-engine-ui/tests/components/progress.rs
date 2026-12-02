//! Dedicated tests: linear and circular progress indicators. `ProgressBar`
//! role, value and range on the node, keyboard with no effect and idleness
//! in the determinate state.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3CircularProgressIndicator, Md3LinearProgressIndicator};

const W: f32 = 320.0;
const H: f32 = 120.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

#[test]
fn determinate_linear_publishes_progressbar_label_and_range() -> Result<(), String> {
    let mut bar = Md3LinearProgressIndicator::determinate("Uploading", 0.4);
    let r = std_layout(&mut bar, W)?;
    let q = A11yQuery::of_widget(&bar, r);
    let node = q
        .by_role(AccessibilityRole::ProgressBar)
        .first()
        .copied()
        .ok_or("linear without ProgressBar node")?;
    assert_eq!(node.label.as_deref(), Some("Uploading"));
    let range = node.range.ok_or("range missing in determinate")?;
    assert!(
        (range.value - 40.0).abs() < 0.01,
        "value 40%: {}",
        range.value
    );
    assert_eq!((range.min, range.max), (0.0, 100.0));
    Ok(())
}

#[test]
fn indeterminate_linear_has_no_range() -> Result<(), String> {
    let mut bar = Md3LinearProgressIndicator::indeterminate("Loading");
    let r = std_layout(&mut bar, W)?;
    let q = A11yQuery::of_widget(&bar, r);
    let node = q
        .by_role(AccessibilityRole::ProgressBar)
        .first()
        .copied()
        .ok_or("linear without node")?;
    assert!(node.range.is_none(), "no known value means no range");
    Ok(())
}

#[test]
fn circular_determinate_publishes_progressbar_and_ignores_keys() -> Result<(), String> {
    let mut ring = Md3CircularProgressIndicator::determinate("Syncing", 0.5).with_size(48.0);
    let r = std_layout(&mut ring, W)?;
    let q = A11yQuery::of_widget(&ring, r);
    let node = q
        .by_role(AccessibilityRole::ProgressBar)
        .first()
        .copied()
        .ok_or("circular without ProgressBar node")?;
    assert_eq!(node.label.as_deref(), Some("Syncing"));
    let before = node.range.map(|r| r.value);
    ring.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
    ring.handle_event(&key(ENTER), rect());
    ring.handle_event(&key(RIGHT), rect());
    let q = A11yQuery::of_widget(&ring, r);
    let after = q
        .by_role(AccessibilityRole::ProgressBar)
        .first()
        .and_then(|n| n.range.map(|r| r.value));
    assert_eq!(before, after, "keyboard does not change the progress");
    Ok(())
}

#[test]
fn determinate_progress_is_idle_once_settled() -> Result<(), String> {
    let mut bar = Md3LinearProgressIndicator::determinate("Uploading", 0.4);
    assert_idle(&mut bar, rect())?;
    let mut ring = Md3CircularProgressIndicator::determinate("Syncing", 0.5);
    assert_idle(&mut ring, rect())
}
