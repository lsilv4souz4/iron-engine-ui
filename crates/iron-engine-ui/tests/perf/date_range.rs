//! `Md3DateRangePicker` must not build a throwaway
//! `Md3DatePicker` (44 `WidgetId`s) to find the month's cells.
//! Painting, moving the pointer and reading accessibility do not allocate `WidgetId`s.

use crate::support;
use support::*;

use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;

#[test]
fn date_range_picker_frames_allocate_no_widget_ids() -> Result<(), String> {
    let mut picker = Md3DateRangePicker::new(2026, 10)
        .with_today(md3_design::motion::CalendarDate::new(2026, 10, 21))
        .with_range(
            md3_design::motion::CalendarDate::new(2026, 10, 5),
            Some(md3_design::motion::CalendarDate::new(2026, 10, 12)),
        );
    let rect = std_layout(&mut picker, 800.0)?;
    assert_idle(&mut picker, rect)?;

    // Rest: tick + painting of several frames.
    let before = WidgetId::allocated();
    for _ in 0..10 {
        assert!(!picker.tick(FRAME), "settled => tick false");
        let _ = paint(&picker, rect);
    }
    assert_eq!(
        WidgetId::allocated() - before,
        0,
        "rest allocated WidgetIds"
    );

    // Interaction: hover over the cells, accessibility and click.
    let before = WidgetId::allocated();
    let nodes = picker.virtual_accessibility_nodes(rect);
    assert!(nodes.len() > 30);
    for n in &nodes {
        let (x, y) = center(n.bounds);
        picker.handle_event(&DomEvent::pointer_move(x, y), rect);
        let _ = paint(&picker, rect);
    }
    let (x, y) = center(nodes[nodes.len() / 2].bounds);
    click(&mut picker, rect, x, y);
    let _ = picker.accessibility_node(rect);
    let _ = picker.virtual_accessibility_nodes(rect);
    assert_eq!(
        WidgetId::allocated() - before,
        0,
        "rendering/interacting must not create WidgetIds"
    );
    Ok(())
}
