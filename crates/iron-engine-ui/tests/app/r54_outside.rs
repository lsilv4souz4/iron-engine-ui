//! A change made outside the widget tree can no longer hide behind an
//! idle record.
//!
//! - Every wake through the host's notifier drops the idle and clean records
//!   (the host's `wake_window` advances `OutsideMarks`), so a widget that a
//!   controller, a service or another thread changes is asked again, however
//!   deep in a resting page it sits.
//! - In debug builds, a container that answers from its record asks its
//!   children again and stops on a difference: a widget whose `tick_idle`
//!   changes with no mark and no wake is a bug the whole test battery finds.

// Another thread wakes the host here, and wasm has none: the wake funnel is
// the native host's (the web runs the same `wake_window`).
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::dirty::{Dirty, DirtyFlags, Retained},
    core::widget::tick_child,
    css::{flexbox::FlexDivStyle, values::CssContext},
    layout::{LayoutEngine, LayoutRect, NodeId},
    prelude::*,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Wake = Arc<dyn Fn() + Send + Sync>;

/// A widget driven from outside: `busy` is written by another thread, which
/// then calls the host's notifier, as a service does. Nothing in the tree is
/// marked.
struct Service {
    id: WidgetId,
    retained: Retained,
    busy: Arc<AtomicBool>,
    wake: Arc<Mutex<Option<Wake>>>,
    ticks: Rc<Cell<u32>>,
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Service")
    }
}

impl Widget for Service {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && !self.busy.load(Ordering::Acquire)
    }
    fn tick(&mut self, _: f32) -> bool {
        self.ticks.set(self.ticks.get() + 1);
        // The work is done: the service is idle again.
        self.busy.store(false, Ordering::Release);
        false
    }
    fn set_wakeup_notifier(&mut self, wakeup: Wake) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(wakeup);
        }
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let style = FlexDivStyle::row();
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
}

#[test]
fn a_service_woken_from_another_thread_is_ticked_in_a_resting_page() {
    let busy = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(Mutex::new(None::<Wake>));
    let ticks = Rc::new(Cell::new(0));
    let service = Service {
        id: WidgetId::next(),
        retained: Retained::new(),
        busy: busy.clone(),
        wake: wake.clone(),
        ticks: ticks.clone(),
    };
    // Deep in a page: two containers above it keep idle records.
    let mut inner = FlexContainer::col();
    inner.add_child(service);
    inner.add_child(Md3Text::new("Beside"));
    let mut page = FlexContainer::col();
    page.add_child(inner);
    page.add_child(Md3Text::new("Below"));
    let mut app = WinitApp::new("R54", 400, 300).with_root(page);
    let mut now = Instant::now();
    for _ in 0..10 {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        let _ = app.build_main_scene(400, 300);
    }
    // A new widget is born marked: its first frames tick it. Then it rests.
    ticks.set(0);
    for _ in 0..5 {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        let _ = app.build_main_scene(400, 300);
    }
    assert_eq!(ticks.get(), 0, "the page rests before the service starts");
    let notifier = wake.lock().ok().and_then(|w| w.clone());
    assert!(notifier.is_some(), "the host gave the service its notifier");
    // A wake with nothing new (a service that checked and found no work):
    // the host's tick pass asks the resting page, and its containers
    // record that they rest.
    if let Some(wake) = &notifier {
        wake();
    }
    for _ in 0..3 {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        let _ = app.build_main_scene(400, 300);
    }
    assert_eq!(ticks.get(), 0, "nothing to do on that wake");
    // Now the work arrives from another thread, with no mark in the tree.
    std::thread::scope(|s| {
        s.spawn(|| {
            busy.store(true, Ordering::Release);
            if let Some(wake) = &notifier {
                wake();
            }
        });
    });
    for _ in 0..3 {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        let _ = app.build_main_scene(400, 300);
    }
    assert!(ticks.get() > 0, "the woken service is ticked");
    assert!(!busy.load(Ordering::Acquire), "and finishes its work");
}

/// A widget whose `tick_idle` reads a flag nobody marks or wakes for.
#[derive(Debug)]
struct Hidden {
    id: WidgetId,
    retained: Retained,
    busy: Rc<Cell<bool>>,
}

impl Widget for Hidden {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && !self.busy.get()
    }
    fn tick(&mut self, _: f32) -> bool {
        false
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let _ = (Dirty::PAINT, ctx);
        engine.fallback_leaf_node()
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "idle record")]
fn a_debug_build_stops_on_an_idle_answer_that_changed_without_a_mark() {
    let busy = Rc::new(Cell::new(false));
    let mut page = FlexContainer::col();
    page.add_child(Hidden {
        id: WidgetId::next(),
        retained: Retained::new(),
        busy: busy.clone(),
    });
    // Settle: the first passes clear the new widget's marks.
    for _ in 0..3 {
        let _ = tick_child(&mut page, 0.016);
    }
    assert!(page.tick_idle(), "the page rests");
    busy.set(true);
    let _ = page.tick_idle();
}
