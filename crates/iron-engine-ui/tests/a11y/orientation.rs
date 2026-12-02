//! `orientation` on slider and pane divider.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleOrientation};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Slider, Md3SplitPane, SliderOrientation, SplitPaneAxis};

#[test]
fn vertical_slider_publishes_vertical_orientation() -> Result<(), String> {
    let mut slider =
        Md3Slider::new("Volume", 0.0, 10.0, 5.0).with_orientation(SliderOrientation::Vertical);
    let rect = std_layout(&mut slider, 300.0)?;
    let q = A11yQuery::of_widget(&slider, rect);
    let nodes = q.by_role(AccessibilityRole::Slider);
    assert_eq!(
        nodes.first().and_then(|n| n.orientation),
        Some(AccessibleOrientation::Vertical)
    );
    Ok(())
}

#[test]
fn split_pane_handles_are_perpendicular_to_the_split_axis() -> Result<(), String> {
    let mut split = Md3SplitPane::new(
        "Panels",
        SplitPaneAxis::Horizontal,
        vec![
            Box::new(Md3Slider::new("a", 0.0, 10.0, 5.0)) as Box<dyn Widget>,
            Box::new(Md3Slider::new("b", 0.0, 10.0, 5.0)),
        ],
    );
    let rect = std_layout(&mut split, 400.0)?;
    let q = A11yQuery::of_widget(&split, rect);
    let handles = q.by_role(AccessibilityRole::Splitter);
    assert!(!handles.is_empty());
    assert!(handles
        .iter()
        .all(|n| n.orientation == Some(AccessibleOrientation::Vertical)));
    Ok(())
}
