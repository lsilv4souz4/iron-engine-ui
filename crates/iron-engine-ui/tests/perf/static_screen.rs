//! Zero work on a static screen. Everything is counted (ticks,
//! layout passes, scene builds, capture queries), never measured
//! in time. The windowless host runs the same frame path as real events:
//! `pointer_moved` (CursorMoved), `step_frame_with_now` (about_to_wait) and
//! `build_main_scene` (RedrawRequested before the GPU).
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use crate::support::widgets::center;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::{
        diagnostics::{UiDiagnostics, WorkCounters},
        dirty::{tick_counters, Dirty, Retained},
    },
    css::{flexbox::FlexDivStyle, values::CssContext},
    layout::{LayoutEngine, LayoutRect},
    prelude::*,
    widgets::Md3Text,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{cell::Cell, rc::Rc, time::Duration};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;
const ROWS: usize = 100;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
    expect_reuse: bool,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        Self::with(root, true)
    }
    fn with(root: impl Widget + 'static, expect_reuse: bool) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("static screen", WIDTH, HEIGHT)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
            expect_reuse,
        };
        let settled = host.settle();
        assert!(settled, "tree never settled");
        host
    }
    /// One host loop iteration after an event: tick (about_to_wait), then the
    /// frame when a redraw is due.
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(WIDTH, HEIGHT), "layout rejected");
    }
    /// Frames and ticks until the tree stops animating and nothing re-lays out.
    fn settle(&mut self) -> bool {
        for _ in 0..200 {
            self.frame();
            let animating = self.step();
            let before = self.diagnostics.frame_counters();
            self.frame();
            let spent = self.diagnostics.frame_counters().since(before).work;
            if !animating && (spent.layout_calls == 0 || !self.expect_reuse) {
                self.step();
                return true;
            }
        }
        false
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn since(&self, before: WorkCounters) -> WorkCounters {
        self.counters().since(before)
    }
}

/// `ROWS` rows of `[label, button]`; returns the buttons' ids.
fn form() -> (FlexContainer, Vec<WidgetId>) {
    let mut form = FlexContainer::col();
    let mut ids = Vec::new();
    for i in 0..ROWS {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Field {i}")));
        let button = Md3Button::new(format!("Edit {i}"), ButtonVariant::Text);
        ids.push(button.id);
        row.add_child(button);
        form.add_child(row);
    }
    (form, ids)
}

#[test]
fn hundreds_of_moves_over_static_content_cost_only_the_hit_test() {
    let (form, _) = form();
    let mut host = Host::new(form);
    let before = host.counters();
    let (ticks_run, ticks_skipped) = tick_counters();
    for i in 0..600u32 {
        // Sweep the label column; nothing there reacts.
        let y = 2.0 + (i % 400) as f32;
        assert!(!host.app.pointer_moved(LogicalPoint::new(3.0, y)));
        assert!(!host.step());
    }
    let spent = host.since(before);
    assert_eq!(spent.pointer_moves, 600);
    assert_eq!(spent.pointer_dispatches, 0, "no widget was reached");
    assert_eq!(spent.capture_queries, 0, "no capture walk while hovering");
    assert_eq!(spent.host_ticks, 0, "no tick traversal");
    assert_eq!(spent.layout_calls, 0);
    assert_eq!(spent.scene_builds, 0);
    assert_eq!(spent.layout.passes, 0);
    assert_eq!(tick_counters(), (ticks_run, ticks_skipped));
    assert_eq!(spent.performed(), {
        WorkCounters {
            pointer_moves: 600,
            ..WorkCounters::default()
        }
    });
}

#[test]
fn hovering_a_button_marks_two_nodes_and_never_lays_out() {
    let (form, ids) = form();
    let mut host = Host::new(form);
    let target = ids[3];
    let rect = host.app.widget_rect(target);
    assert!(rect.is_some(), "button was drawn");
    let rect = rect.unwrap_or_default();
    let inside = center(rect);
    let before = host.counters();

    // Enter: exactly the hover change; the redraw is paint-only.
    assert!(
        host.app.pointer_moved(inside),
        "entering the button changes it"
    );
    let mut frames = 0;
    for _ in 0..60 {
        let animating = host.step();
        host.frame();
        frames += 1;
        if !animating {
            break;
        }
    }
    // More moves inside the same button change nothing.
    for dx in 0..200 {
        let p = LogicalPoint::new(inside.x + (dx % 5) as f32 * 0.1, inside.y);
        assert!(!host.app.pointer_moved(p));
        assert!(!host.step());
    }
    // Leave.
    assert!(host.app.pointer_moved(LogicalPoint::new(3.0, rect.y + 2.0)));
    for _ in 0..60 {
        let animating = host.step();
        host.frame();
        frames += 1;
        if !animating {
            break;
        }
    }
    let spent = host.since(before);
    assert_eq!(spent.layout_calls, 0, "hover is paint only: {spent:?}");
    assert_eq!(spent.layout.passes, 0, "{spent:?}");
    assert_eq!(
        spent.layout_reused, spent.scene_builds,
        "every frame reused the layout"
    );
    assert!(spent.scene_builds as usize >= frames - 2, "{spent:?}");
    // The scheduler visited the dirty path, not the 100 rows.
    assert!(spent.host_ticks >= 2);
    assert!(
        spent.widget_ticks <= 6 * spent.host_ticks,
        "ticks follow the dirty nodes: {spent:?}"
    );
    assert!(
        spent.widget_ticks_skipped >= 90 * spent.host_ticks,
        "idle rows skipped: {spent:?}"
    );
    // Only the hovered button is marked for paint (once by the pointer event,
    // once per animation frame it ticks), never the other 99 rows; and retained
    // paint regenerates just those, copying the rest.
    assert!(
        spent.layout.nodes_paint_dirty <= frames as u64 + 4,
        "only the button is marked: {:?}",
        spent.layout
    );
    assert!(
        spent.paint.widgets_generated <= frames as u64 + 8,
        "{:?}",
        spent.paint
    );
    assert!(
        spent.paint.widgets_reused >= 300 * (frames as u64 - 1),
        "{:?}",
        spent.paint
    );
    // Back to rest: nothing at all.
    let rest = host.counters();
    for i in 0..300 {
        assert!(!host
            .app
            .pointer_moved(LogicalPoint::new(3.0, 2.0 + (i % 300) as f32)));
        assert!(!host.step());
    }
    assert_eq!(host.since(rest).performed().host_ticks, 0);
    assert_eq!(host.since(rest).layout_calls, 0);
}

#[test]
fn a_tree_with_a_widget_outside_the_contract_still_lays_out_every_frame() {
    #[derive(Debug)]
    struct Legacy(WidgetId);
    impl Widget for Legacy {
        fn id(&self) -> WidgetId {
            self.0
        }
        fn layout(
            &mut self,
            engine: &mut LayoutEngine,
            ctx: &CssContext,
        ) -> iron_engine_ui::layout::NodeId {
            engine
                .create_flex_node(&FlexDivStyle::row(), ctx)
                .unwrap_or_else(|_| engine.fallback_leaf_node())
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
    let (mut form, _) = form();
    form.add_child(Legacy(WidgetId::next()));
    let mut host = Host::with(form, false);
    let before = host.counters();
    for _ in 0..5 {
        host.frame();
    }
    let spent = host.since(before);
    assert_eq!(
        spent.layout_calls, 5,
        "no retained contract, no skipping: {spent:?}"
    );
    assert_eq!(spent.layout_reused, 0);
}

/// A retained leaf that animates for `frames` ticks after `start()`.
#[derive(Debug)]
struct Pulse {
    id: WidgetId,
    retained: Retained,
    left: Rc<Cell<u32>>,
    ticks: Rc<Cell<u32>>,
    motion_calls: Rc<Cell<u32>>,
}

#[derive(Clone)]
struct PulseHandle {
    flags: DirtyFlags,
    left: Rc<Cell<u32>>,
    ticks: Rc<Cell<u32>>,
    motion_calls: Rc<Cell<u32>>,
}

impl PulseHandle {
    fn start(&self, frames: u32) {
        self.left.set(frames);
        self.flags.mark(Dirty::PAINT);
    }
}

fn pulse() -> (Pulse, PulseHandle) {
    let retained = Retained::new();
    let (left, ticks, motion_calls) = (
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
    );
    let handle = PulseHandle {
        flags: retained.handle(),
        left: left.clone(),
        ticks: ticks.clone(),
        motion_calls: motion_calls.clone(),
    };
    (
        Pulse {
            id: WidgetId::next(),
            retained,
            left,
            ticks,
            motion_calls,
        },
        handle,
    )
}

impl Widget for Pulse {
    iron_engine_ui::retained_leaf!(retained);
    fn id(&self) -> WidgetId {
        self.id
    }
    fn set_reduced_motion(&mut self, _: bool) {
        self.motion_calls.set(self.motion_calls.get() + 1);
    }
    fn tick(&mut self, _: f32) -> bool {
        self.ticks.set(self.ticks.get() + 1);
        let left = self.left.get();
        if left == 0 {
            return false;
        }
        self.left.set(left - 1);
        self.retained.mark(Dirty::PAINT);
        left > 1
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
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
fn the_scheduler_visits_only_widgets_that_animate() {
    let mut root = FlexContainer::col();
    let mut handles = Vec::new();
    for _ in 0..ROWS {
        let (widget, handle) = pulse();
        root.add_child(widget);
        handles.push(handle);
    }
    let mut host = Host::new(root);
    for h in &handles {
        h.ticks.set(0);
    }

    // Many idle host steps: nobody is visited.
    let before = host.counters();
    for _ in 0..120 {
        host.step();
    }
    assert_eq!(host.since(before).performed(), WorkCounters::default());
    assert!(handles.iter().all(|h| h.ticks.get() == 0));

    // One widget starts animating (a job asks for the next tick, as a signal
    // wake does): only it runs, for as long as it animates.
    handles[7].start(5);
    let handle = host.app.main_handle();
    assert!(handle.post(|_ctx: &mut dyn MainContext| {}).is_ok());
    host.app.drain_pending_tasks();
    let before = host.counters();
    let mut animating_steps = 0;
    for _ in 0..40 {
        if host.step() {
            animating_steps += 1;
        }
    }
    assert_eq!(
        animating_steps, 4,
        "animating while frames remain after the tick"
    );
    assert_eq!(
        handles[7].ticks.get(),
        5,
        "ticked once per frame it animated"
    );
    for (i, h) in handles.iter().enumerate() {
        if i != 7 {
            assert_eq!(h.ticks.get(), 0, "widget {i} was ticked");
        }
    }
    let spent = host.since(before);
    assert!(spent.widget_ticks_skipped >= 90, "{spent:?}");
    // And it stopped: later steps cost nothing again.
    let rest = host.counters();
    for _ in 0..60 {
        host.step();
    }
    assert_eq!(host.since(rest).performed(), WorkCounters::default());
}

#[test]
fn reduced_motion_is_pushed_when_it_changes_not_every_frame() {
    let mut root = FlexContainer::col();
    let mut handles = Vec::new();
    for _ in 0..20 {
        let (widget, handle) = pulse();
        root.add_child(widget);
        handles.push(handle);
    }
    let mut host = Host::new(root);
    let baseline: u32 = handles.iter().map(|h| h.motion_calls.get()).sum();
    for _ in 0..200 {
        host.frame();
        host.step();
    }
    let after: u32 = handles.iter().map(|h| h.motion_calls.get()).sum();
    assert_eq!(
        after, baseline,
        "200 frames, no policy change: no traversal"
    );
}

#[test]
fn a_clone_never_shares_clean_state_with_the_original() {
    let original = Retained::new();
    original.flags().clear(Dirty::ALL);
    let clone = original.clone();
    assert!(!original.flags().is_dirty(Dirty::LAYOUT));
    assert!(
        clone.flags().is_dirty(Dirty::LAYOUT),
        "a clone starts dirty"
    );
    clone.flags().clear(Dirty::ALL);
    original.mark(Dirty::LAYOUT);
    assert!(
        !clone.flags().is_dirty(Dirty::LAYOUT),
        "marks are not shared"
    );
}

// ---------------------------------------------------------------------------
// Before/after by count
// ---------------------------------------------------------------------------

#[derive(Default, Clone)]
struct Counts {
    layout: Rc<Cell<u64>>,
    render: Rc<Cell<u64>>,
    tick: Rc<Cell<u64>>,
    motion: Rc<Cell<u64>>,
    capture: Rc<Cell<u64>>,
}

impl Counts {
    fn snapshot(&self) -> [u64; 5] {
        [
            self.layout.get(),
            self.render.get(),
            self.tick.get(),
            self.motion.get(),
            self.capture.get(),
        ]
    }
}

fn delta(now: [u64; 5], before: [u64; 5]) -> [u64; 5] {
    [
        now[0] - before[0],
        now[1] - before[1],
        now[2] - before[2],
        now[3] - before[3],
        now[4] - before[4],
    ]
}

/// A widget outside the retained contract, counting every call the host makes.
struct LegacyProbe {
    id: WidgetId,
    counts: Counts,
}

impl std::fmt::Debug for LegacyProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LegacyProbe")
    }
}

impl Widget for LegacyProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        self.counts.layout.set(self.counts.layout.get() + 1);
        engine
            .create_flex_node(&FlexDivStyle::row(), ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.counts.render.set(self.counts.render.get() + 1);
    }
    fn tick(&mut self, _: f32) -> bool {
        self.counts.tick.set(self.counts.tick.get() + 1);
        false
    }
    fn set_reduced_motion(&mut self, _: bool) {
        self.counts.motion.set(self.counts.motion.get() + 1);
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.counts.capture.set(self.counts.capture.get() + 1);
        None
    }
}

/// The same probe honoring the retained contract.
struct RetainedProbe {
    id: WidgetId,
    retained: Retained,
    counts: Counts,
}

impl std::fmt::Debug for RetainedProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RetainedProbe")
    }
}

impl Widget for RetainedProbe {
    iron_engine_ui::retained_leaf!(retained);
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        self.counts.layout.set(self.counts.layout.get() + 1);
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
        self.counts.render.set(self.counts.render.get() + 1);
    }
    fn tick(&mut self, _: f32) -> bool {
        self.counts.tick.set(self.counts.tick.get() + 1);
        false
    }
    fn set_reduced_motion(&mut self, _: bool) {
        self.counts.motion.set(self.counts.motion.get() + 1);
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.counts.capture.set(self.counts.capture.get() + 1);
        None
    }
}

/// `ROWS` rows of `[text, probe, button]`.
fn probe_form(retained: bool, counts: &Counts) -> (FlexContainer, Vec<WidgetId>) {
    let mut form = FlexContainer::col();
    let mut buttons = Vec::new();
    for i in 0..ROWS {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Field {i}")));
        if retained {
            row.add_child(RetainedProbe {
                id: WidgetId::next(),
                retained: Retained::new(),
                counts: counts.clone(),
            });
        } else {
            row.add_child(LegacyProbe {
                id: WidgetId::next(),
                counts: counts.clone(),
            });
        }
        let button = Md3Button::new(format!("Edit {i}"), ButtonVariant::Text);
        buttons.push(button.id);
        row.add_child(button);
        form.add_child(row);
    }
    (form, buttons)
}

/// Same two scenarios as `r828_before` ran on the base commit: 600 moves over
/// static content, then hovering one button (enter, 59 moves inside, leave).
fn scenarios(retained: bool) -> ([u64; 5], [u64; 5], usize) {
    let counts = Counts::default();
    let (form, buttons) = probe_form(retained, &counts);
    let mut host = Host::with(form, retained);
    for _ in 0..8 {
        host.frame();
        host.step();
    }
    let base = counts.snapshot();
    let started = Instant::now();
    for i in 0..600u32 {
        let p = LogicalPoint::new(3.0, 2.0 + (i % 400) as f32);
        assert!(!host.app.pointer_moved(p));
        host.step();
    }
    println!(
        "AFTER-TIME ({}) 600 moves: {:?}",
        if retained {
            "retidos"
        } else {
            "outside the contract"
        },
        started.elapsed()
    );
    let moves = delta(counts.snapshot(), base);

    let rect = host.app.widget_rect(buttons[3]).unwrap_or_default();
    let inside = center(rect);
    let before = counts.snapshot();
    let mut path = vec![inside];
    path.extend((0..59).map(|k| LogicalPoint::new(inside.x + (k % 3) as f32 * 0.1, inside.y)));
    path.push(LogicalPoint::new(3.0, rect.y + 2.0));
    let mut frames = 0;
    for p in path {
        let changed = host.app.pointer_moved(p);
        host.step();
        if changed {
            frames += 1;
            host.frame();
            for _ in 0..20 {
                if !host.step() {
                    break;
                }
                host.frame();
                frames += 1;
            }
        }
    }
    (moves, delta(counts.snapshot(), before), frames)
}

#[test]
fn counter_table_for_the_summary() {
    let (legacy_moves, legacy_hover, legacy_frames) = scenarios(false);
    let (retained_moves, retained_hover, retained_frames) = scenarios(true);
    println!(
        "AFTER (widgets outside the contract) 600 moves: layout={} render={} tick={} reduced_motion={} capture_query={}",
        legacy_moves[0], legacy_moves[1], legacy_moves[2], legacy_moves[3], legacy_moves[4]
    );
    println!(
        "AFTER (widgets outside the contract) hover ({legacy_frames} frames): layout={} render={} tick={} reduced_motion={}",
        legacy_hover[0], legacy_hover[1], legacy_hover[2], legacy_hover[3]
    );
    println!(
        "AFTER (retained) 600 moves: layout={} render={} tick={} reduced_motion={} capture_query={}",
        retained_moves[0],
        retained_moves[1],
        retained_moves[2],
        retained_moves[3],
        retained_moves[4]
    );
    println!(
        "AFTER (retained) hover ({retained_frames} frames): layout={} render={} tick={} reduced_motion={}",
        retained_hover[0], retained_hover[1], retained_hover[2], retained_hover[3]
    );
    // Static content: nothing runs, whatever the widgets are.
    assert_eq!(legacy_moves, [0, 0, 0, 0, 0]);
    assert_eq!(retained_moves, [0, 0, 0, 0, 0]);
    // The motion policy is never pushed per frame.
    assert_eq!(legacy_hover[3], 0);
    assert_eq!(retained_hover[3], 0);
    // A retained tree lays out nothing for a hover; render still walks it.
    assert_eq!(
        retained_hover[0], 0,
        "hover must not re-lay out a retained tree"
    );
    // The unretained tree keeps the old (correct) behaviour.
    assert!(legacy_hover[0] >= 100 * (legacy_frames as u64 - 1));
    // The scheduler skips the idle probes while the hover animates.
    assert!(
        retained_hover[2] < legacy_hover[2] / 10,
        "{retained_hover:?} vs {legacy_hover:?}"
    );
}
