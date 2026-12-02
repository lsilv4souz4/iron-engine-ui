//! While an assistive technology (or the MCP, or a page host)
//! listens, a frame in which nothing changed does not rebuild the semantic
//! tree. It was rebuilt, converted and published on every frame, the skipped
//! ones included.
use iron_engine_ui::core::diagnostics::UiDiagnostics;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::Md3ScrollView;
use iron_engine_ui::window::web_bridge::SemanticsSwitch;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 800;
const H: u32 = 400;

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_frame_with_no_change_does_not_rebuild_the_semantic_tree() {
    let mut col = FlexContainer::col();
    for i in 0..100 {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Row {i}")));
        row.add_child(Md3Button::new("Edit", ButtonVariant::Text));
        col.add_child(row);
    }
    let diagnostics = UiDiagnostics::new(64);
    let switch = SemanticsSwitch::new();
    switch.set(true);
    let published = Rc::new(Cell::new(0u32));
    let seen = published.clone();
    let mut app = WinitApp::new("a11y rest", W, H)
        .with_diagnostics(diagnostics.clone())
        .with_root(Md3ScrollView::new(col))
        .with_semantics_observer(switch, Box::new(move |_, _| seen.set(seen.get() + 1)));
    let mut now = Instant::now();
    let mut frames = |app: &mut WinitApp, count: u32| {
        for _ in 0..count {
            now += Duration::from_millis(16);
            app.drain_pending_tasks();
            app.step_frame_with_now(now);
            assert!(app.build_main_scene(W, H));
        }
    };
    frames(&mut app, 40);
    let before = diagnostics.frame_counters();
    let published_before = published.get();
    frames(&mut app, 10);
    let rest = diagnostics
        .frame_counters()
        .since(before)
        .work
        .accessibility_rebuilds;
    assert_eq!(rest, 0, "10 frames with no change");
    assert_eq!(published.get(), published_before, "nothing new to publish");
    // A change is still published: focus moves with Tab.
    let before = diagnostics.frame_counters();
    app.inject_key_with(9, false, false, false);
    frames(&mut app, 2);
    let focus = diagnostics
        .frame_counters()
        .since(before)
        .work
        .accessibility_rebuilds;
    assert!(focus >= 1, "a focus change rebuilds: {focus}");
    assert!(published.get() > published_before);
}
