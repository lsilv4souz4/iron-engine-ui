//! After a page settles, the host ticks nothing at rest, and an input
//! that wakes the tick (a hover on a button) visits only the rows on its
//! path: the other rows are idle and skipped without a visit of their own.
//! Guards the suspicion, raised while writing a pair of tests, that a
//! page at rest is never tick-idle in a real host: measured, it is.
use iron_engine_ui::core::dirty::tick_counters;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::Md3ScrollView;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 1280;
const H: u32 = 800;
const ROWS: u64 = 300;

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_settled_page_ticks_nothing_and_a_hover_ticks_only_its_path() {
    let mut col = FlexContainer::col();
    for i in 0..ROWS {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Row {i}")));
        row.add_child(Md3Button::new("Edit", ButtonVariant::Text));
        col.add_child(row);
    }
    let mut app = WinitApp::new("tick idle", W, H).with_root(Md3ScrollView::new(col));
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        assert!(app.build_main_scene(W, H));
    };
    for _ in 0..60 {
        frame(&mut app);
    }
    let (rest, _) = tick_counters();
    for _ in 0..10 {
        frame(&mut app);
    }
    assert_eq!(tick_counters().0, rest, "no tick at rest");

    let mut woken = false;
    for x in (0..W).step_by(40) {
        let (runs, _) = tick_counters();
        app.pointer_moved(LogicalPoint::new(x as f32, 100.0));
        frame(&mut app);
        let ran = tick_counters().0 - runs;
        woken |= ran > 0;
        assert!(
            ran < 20,
            "x = {x}: {ran} ticks for one hover over {ROWS} rows"
        );
    }
    assert!(woken, "some hover reached a button and woke the tick");
}
