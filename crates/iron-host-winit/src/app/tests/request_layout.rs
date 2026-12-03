//! A root whose `layout` reads state that another
//! thread changes (a model polled at every layout). With the tree retained
//! and clean the frame reuses the last layout, so that `layout` never ran
//! and the change waited for the next input event. The job the thread
//! posts through the `MainHandle` calls `MainContext::request_layout`,
//! which lays the tree out again once, and the frame shows the change.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use iron_engine_core::core::conductor::MainContext;
use iron_engine_core::core::dirty::Retained;
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use std::cell::Cell;
use std::rc::Rc;

/// A retained leaf that counts its layouts, as a root that polls a model.
#[derive(Debug)]
struct Polling {
    id: WidgetId,
    retained: Retained,
    layouts: Rc<Cell<u32>>,
}

impl Widget for Polling {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.layouts.set(self.layouts.get() + 1);
        let style = FlexDivStyle::col()
            .with_width(CssValue::Dp(100.0))
            .with_height(CssValue::Dp(40.0));
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    iron_engine_core::retained_leaf!(retained);
}

#[test]
fn request_layout_lays_a_clean_retained_tree_out_again_once() {
    let layouts = Rc::new(Cell::new(0));
    let mut app = WinitApp::new("Poll", 300, 200).with_root(Polling {
        id: WidgetId::next(),
        retained: Retained::new(),
        layouts: layouts.clone(),
    });
    app.scale_factor = 1.0;
    assert!(app.build_main_scene(300, 200));
    assert_eq!(layouts.get(), 1);
    assert!(app.build_main_scene(300, 200));
    assert_eq!(layouts.get(), 1, "a clean tree reuses the layout");

    // What a background thread posts after changing the model.
    let handle = app.main_handle();
    handle
        .post(|ctx: &mut (dyn MainContext + 'static)| ctx.request_layout())
        .expect("posted");
    app.redraw_invalidated = false;
    app.drain_pending_tasks();
    assert!(app.redraw_invalidated, "the job asks for a frame");
    assert!(app.build_main_scene(300, 200));
    assert_eq!(layouts.get(), 2, "the root is laid out again");
    assert!(app.build_main_scene(300, 200));
    assert_eq!(layouts.get(), 2, "once: the tree is retained again");
}
