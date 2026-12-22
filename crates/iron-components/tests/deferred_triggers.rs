//! `Md3Deferred` under real frames (layout, paint, tick): what asks for the
//! mount, what the block shows while it waits, and a failed job that stays
//! failed until it is tried again.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_components::widgets::{DeferRetry, DeferState, DeferTrigger, Md3Deferred};
use iron_controls::text::Md3Text;
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::values::CssValue;
use iron_engine_core::testing::render;
use state_contract::Stage;

/// A deferred block whose factory counts its runs and builds a text.
fn counted(runs: &Rc<Cell<u32>>) -> Md3Deferred {
    let runs = runs.clone();
    Md3Deferred::new(move || {
        runs.set(runs.get() + 1);
        Box::new(Md3Text::new("Content"))
    })
}

/// One frame: tick, then layout and paint.
fn frame(stage: &mut Stage, theme: &ThemeManager) {
    stage.step();
    render(&mut stage.root, theme);
}

fn child_ids(stage: &Stage) -> Vec<WidgetId> {
    stage.root.children().iter().map(|c| c.id()).collect()
}

/// The block inside a page with a size, so that it is painted in view.
fn page(block: Md3Deferred) -> FlexContainer {
    let mut page = FlexContainer::col();
    page.style.width = CssValue::Dp(320.0);
    page.style.height = CssValue::Dp(400.0);
    page.add_child(block);
    page
}

/// What the block of a [`page`] shows.
fn shown(stage: &Stage) -> Vec<WidgetId> {
    stage
        .root
        .children()
        .first()
        .map(|block| block.children().iter().map(|c| c.id()).collect())
        .unwrap_or_default()
}

/// Without a trigger the block still mounts when it is painted in view.
#[test]
fn a_block_in_view_mounts_on_the_frame_after_its_first_paint() {
    let theme = ThemeManager::default();
    let runs = Rc::new(Cell::new(0));
    let mut stage = Stage::new(page(counted(&runs)), &theme);
    assert_eq!(runs.get(), 0, "the first frame only reserves the space");
    frame(&mut stage, &theme);
    assert_eq!(runs.get(), 1);
    for _ in 0..5 {
        frame(&mut stage, &theme);
    }
    assert_eq!(runs.get(), 1, "the factory runs once");
}

/// A block waiting for a press shows its placeholder through any number of
/// frames, in view or not, and mounts on the press.
#[test]
fn a_block_waiting_for_a_press_keeps_its_placeholder_until_pressed() {
    let theme = ThemeManager::default();
    let runs = Rc::new(Cell::new(0));
    let placeholder = Md3Text::new("Press to load");
    let placeholder_id = placeholder.id();
    let block = counted(&runs)
        .with_trigger(DeferTrigger::Interaction)
        .with_placeholder(placeholder);
    let state = block.state();
    let mut stage = Stage::new(block, &theme);
    for _ in 0..5 {
        frame(&mut stage, &theme);
    }
    assert_eq!(runs.get(), 0, "being in view is not the trigger");
    assert_eq!(child_ids(&stage), vec![placeholder_id]);
    assert_eq!(state.get_untracked(), DeferState::Waiting);
    assert!(stage.root.is_focusable());

    stage.press();
    frame(&mut stage, &theme);
    assert_eq!(runs.get(), 1);
    assert_eq!(state.get_untracked(), DeferState::Ready);
    assert_eq!(child_ids(&stage).len(), 1);
    assert_ne!(child_ids(&stage), vec![placeholder_id]);
    assert!(!stage.root.is_focusable());
}

/// The triggers `tick` watches: the frame after the first paint, and a
/// condition.
#[test]
fn immediate_and_condition_triggers_mount_under_real_frames() {
    let theme = ThemeManager::default();
    let runs = Rc::new(Cell::new(0));
    let mut now = Stage::new(counted(&runs).with_trigger(DeferTrigger::Immediate), &theme);
    assert_eq!(runs.get(), 0);
    frame(&mut now, &theme);
    assert_eq!(runs.get(), 1);

    let ready = Signal::new(false);
    let waits = Rc::new(Cell::new(0));
    let mut later = Stage::new(
        counted(&waits).with_trigger(DeferTrigger::when(ready)),
        &theme,
    );
    for _ in 0..5 {
        frame(&mut later, &theme);
    }
    assert_eq!(waits.get(), 0);
    ready.set(true);
    frame(&mut later, &theme);
    assert_eq!(waits.get(), 1);
}

/// A failed job leaves the error widget through repaints (the block being
/// in view does not mount an empty block over it) and another try recovers.
#[test]
fn a_failed_block_stays_failed_under_repaints_until_tried_again() {
    let theme = ThemeManager::default();
    let tries = Rc::new(Cell::new(0u32));
    // The job runs on the UI thread here (no host), so a thread-local
    // counter is read through an atomic for the `Send` bound.
    let count = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let job_count = count.clone();
    let again: Rc<RefCell<Option<DeferRetry>>> = Rc::default();
    let keep = again.clone();
    let error = Md3Text::new("Could not load");
    let error_id = error.id();
    let error = RefCell::new(Some(error));
    let block = Md3Deferred::try_background(
        move || {
            let n = job_count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n == 0 {
                Err("offline")
            } else {
                Ok(n)
            }
        },
        |_| Box::new(Md3Text::new("Loaded")),
    )
    .with_error(move |_message, retry| {
        *keep.borrow_mut() = Some(retry);
        match error.borrow_mut().take() {
            Some(widget) => Box::new(widget),
            None => Box::new(Md3Text::new("Could not load")),
        }
    });
    let state = block.state();
    let mut stage = Stage::new(page(block), &theme);
    for _ in 0..6 {
        frame(&mut stage, &theme);
        tries.set(count.load(std::sync::atomic::Ordering::SeqCst));
    }
    assert_eq!(tries.get(), 1, "the job is not run again by itself");
    assert_eq!(state.get_untracked(), DeferState::Failed);
    assert_eq!(shown(&stage), vec![error_id]);

    again.borrow().as_ref().expect("the retry").retry();
    for _ in 0..3 {
        frame(&mut stage, &theme);
    }
    assert_eq!(state.get_untracked(), DeferState::Ready);
    assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_ne!(shown(&stage), vec![error_id]);
}
