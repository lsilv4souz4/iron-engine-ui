//! `tick` without unconditional PAINT. A rested widget must not
//! mark PAINT on every tick, and an idle host must not visit rested
//! widgets or evaluate a `DynamicView` key on every tick.
use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{cell::Cell, rc::Rc, time::Duration};

const FRAME: f32 = 1.0 / 60.0;
const FRAME_DURATION: Duration = Duration::from_millis(16);

/// Advances `w` until it rests and clears the marks; returns the marks (shared).
fn settled_flags(w: &mut dyn Widget) -> DirtyFlags {
    assert!(w.dirty_flags().is_some(), "widget without marks");
    let flags = w.dirty_flags().cloned().unwrap_or_default();
    let mut frames = 0;
    while w.tick(FRAME) {
        frames += 1;
        assert!(frames < 1200, "the widget never settled");
    }
    flags.clear(Dirty::ALL);
    flags
}

/// A `tick` on a rested widget does not animate and does not mark PAINT.
fn assert_settled_tick_is_silent(mut w: impl Widget, what: &str) {
    let flags = settled_flags(&mut w);
    for _ in 0..30 {
        assert!(!w.tick(FRAME), "{what}: rest must not animate");
        assert!(
            !flags.is_dirty(Dirty::PAINT),
            "{what}: tick at rest marked PAINT"
        );
    }
}

#[test]
fn settled_button_tick_does_not_mark_paint() {
    assert_settled_tick_is_silent(Md3Button::new("Save", ButtonVariant::Filled), "button");
}

#[test]
fn settled_icon_button_tick_does_not_mark_paint() {
    assert_settled_tick_is_silent(Md3IconButton::new("", "Play"), "icon button");
}

#[test]
fn settled_switch_tick_does_not_mark_paint() {
    assert_settled_tick_is_silent(Md3Switch::new(false), "switch");
}

#[test]
fn settled_checkbox_tick_does_not_mark_paint() {
    assert_settled_tick_is_silent(Md3Checkbox::new(CheckState::Unchecked), "checkbox");
}

#[test]
fn moving_switch_and_checkbox_still_mark_paint() {
    // Control: the visible animation keeps painting.
    let mut switch = Md3Switch::new(false);
    let flags = settled_flags(&mut switch);
    switch.is_selected = true;
    assert!(switch.tick(FRAME));
    assert!(
        flags.is_dirty(Dirty::PAINT),
        "an animating switch must paint"
    );

    let mut checkbox = Md3Checkbox::new(CheckState::Unchecked);
    let flags = settled_flags(&mut checkbox);
    checkbox.state = CheckState::Checked;
    assert!(checkbox.tick(FRAME));
    assert!(
        flags.is_dirty(Dirty::PAINT),
        "an animating checkbox must paint"
    );
}

/// Runs the host until it rests and then counts, over 120 idle frames, the ticks
/// and the `probe` calls (the widget's own evaluation counters).
fn assert_idle_host_is_silent(root: impl Widget + 'static, probe: impl Fn() -> usize, what: &str) {
    let diagnostics = UiDiagnostics::new(64);
    let mut app = WinitApp::new("tick paint", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(root);
    let mut now = Instant::now();
    let mut settled = false;
    for _ in 0..600 {
        now += FRAME_DURATION;
        if !app.step_frame_with_now(now).1 {
            settled = true;
            break;
        }
    }
    assert!(settled, "{what}: the host never settled");
    let before = diagnostics.frame_counters();
    let probe_before = probe();
    for _ in 0..120 {
        now += FRAME_DURATION;
        assert!(
            !app.step_frame_with_now(now).1,
            "{what}: idle host animated"
        );
    }
    let work: WorkCounters = diagnostics.frame_counters().since(before).work;
    assert_eq!(work.active_ticks, 0, "{what}: active ticks at rest");
    assert_eq!(work.widget_ticks, 0, "{what}: rested widgets visited");
    assert_eq!(probe(), probe_before, "{what}: evaluated per tick at rest");
}

#[test]
fn idle_host_with_settled_controls_ticks_nothing() {
    let mut root = FlexContainer::col();
    root.add_child(Md3Button::new("Save", ButtonVariant::Filled));
    root.add_child(Md3IconButton::new("", "Play"));
    root.add_child(Md3Switch::new(false));
    root.add_child(Md3Checkbox::new(CheckState::Unchecked));
    assert_idle_host_is_silent(root, || 0, "controles");
}

#[test]
fn idle_dynamic_view_does_not_evaluate_its_key_per_tick() {
    let keys = Rc::new(Cell::new(0_usize));
    let counter = keys.clone();
    let view = DynamicView::new(
        move || {
            counter.set(counter.get() + 1);
            1_u8
        },
        |_| vec![Box::new(Md3Button::new("x", ButtonVariant::Filled)) as Box<dyn Widget>],
    );
    let probe = {
        let keys = keys.clone();
        move || keys.get()
    };
    assert_idle_host_is_silent(view, probe, "dynamic view");
}

#[test]
fn idle_selectable_tile_does_not_evaluate_its_selection_per_tick() {
    let reads = Rc::new(Cell::new(0_usize));
    let counter = reads.clone();
    let mut tile = Md3SelectableTile::new("Item").with_selected_when(move || {
        counter.set(counter.get() + 1);
        false
    });
    let after_build = reads.get();
    for _ in 0..60 {
        assert!(!tile.tick(FRAME), "tile without change must not animate");
    }
    assert_eq!(
        reads.get(),
        after_build,
        "tick without change evaluated the selection per frame"
    );
}

#[test]
fn selectable_tile_reports_a_graph_change_once() {
    let selected = Signal::new(false);
    let read = selected;
    let mut tile = Md3SelectableTile::new("Item").with_selected_when(move || read.get());
    // First tick: initial rest, nothing changed.
    assert!(!tile.tick(FRAME));
    selected.set(true);
    assert!(
        tile.tick(FRAME),
        "the selection change must animate one frame"
    );
    assert!(!tile.tick(FRAME), "without a new change the tile rests");
}
