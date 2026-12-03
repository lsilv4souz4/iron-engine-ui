//! A scroll view takes part in the retained contract. Before, it
//! declared no marks, so the engine never saw it clean: every frame below it
//! (a hover, a key, a frame with no event at all) laid the whole page out
//! again and repainted, and almost every page lives in a scroll view.
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::Md3ScrollView;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 800;
const H: u32 = 400;

fn page(rows: usize) -> Md3ScrollView {
    let mut col = FlexContainer::col();
    for i in 0..rows {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("scroll-row {i}")));
        row.add_child(Md3Button::new("Edit", ButtonVariant::Text));
        col.add_child(row);
    }
    Md3ScrollView::new(col)
}

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(root: Md3ScrollView) -> Self {
        let mut host = Self {
            app: WinitApp::new("scroll view retained", W, H).with_root(root),
            now: Instant::now(),
        };
        host.frames(40);
        host
    }
    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.now += Duration::from_millis(16);
            self.app.drain_pending_tasks();
            self.app.step_frame_with_now(self.now);
            assert!(self.app.build_main_scene(W, H));
        }
    }
    fn offset(&mut self) -> f32 {
        self.app
            .root_widget_mut()
            .and_then(|r| r.as_any_mut().downcast_mut::<Md3ScrollView>())
            .map_or(f32::NAN, |s| s.scroll_offset())
    }
    fn unsettled(&self) -> Vec<String> {
        iron_engine_runtime::observe::faults()
            .into_iter()
            .filter(|f| f.kind == "frame_not_settled" && f.message.contains("scroll-row "))
            .map(|f| f.message)
            .collect()
    }
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_page_in_a_scroll_view_at_rest_skips_its_frames() {
    let mut host = Host::new(page(200));
    let before = host.app.paint_stats();
    host.frames(10);
    let after = host.app.paint_stats().since(before);
    assert_eq!(after.frames_skipped, 10, "{after:?}");
    assert_eq!(after.repaint.layout, 0, "{after:?}");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_hover_in_a_scroll_view_lays_nothing_out_again() {
    let mut host = Host::new(page(200));
    let diagnostics = iron_engine_ui::core::diagnostics::UiDiagnostics::new(16);
    let _ = &diagnostics;
    let before = host.app.paint_stats();
    host.app.pointer_moved(LogicalPoint::new(120.0, 30.0));
    host.frames(1);
    host.app.pointer_moved(LogicalPoint::new(700.0, 300.0));
    host.frames(1);
    let after = host.app.paint_stats().since(before);
    assert_eq!(
        after.repaint.layout, 0,
        "the hover repaints, it does not lay out: {after:?}"
    );
    assert!(
        after.widgets_generated <= 4,
        "only the button repaints: {after:?}"
    );
}

/// Everything that moves the view still shows, on the frame it asks for:
/// wheel, keyboard, a programmatic scroll, and focus moving to a control
/// below the fold.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn every_way_of_scrolling_still_moves_the_page() {
    for reduced in [true, false] {
        let mut host = Host::new(page(200));
        host.app.set_settle_check(true);
        host.app.theme_manager_mut().set_reduced_motion(reduced);
        host.frames(4);
        let start = host.offset();
        assert!(host
            .app
            .inject_wheel(LogicalPoint::new(40.0, 200.0), 0.0, -120.0));
        host.frames(40);
        let wheeled = host.offset();
        assert!(
            wheeled > start,
            "wheel (reduced {reduced}): {start} -> {wheeled}"
        );
        host.app.inject_key_with(34, false, false, false); // PageDown
        host.frames(40);
        let paged = host.offset();
        assert!(
            paged > wheeled,
            "PageDown (reduced {reduced}): {wheeled} -> {paged}"
        );
        if let Some(view) = host
            .app
            .root_widget_mut()
            .and_then(|r| r.as_any_mut().downcast_mut::<Md3ScrollView>())
        {
            view.scroll_to(0.0);
        }
        host.frames(40);
        assert_eq!(host.offset(), 0.0, "scroll_to (reduced {reduced})");
        for _ in 0..40 {
            host.app.inject_key_with(9, false, false, false); // Tab
            host.frames(2);
        }
        assert!(
            host.offset() > 0.0,
            "focus below the fold (reduced {reduced})"
        );
        assert_eq!(host.unsettled(), Vec::<String>::new());
    }
}
