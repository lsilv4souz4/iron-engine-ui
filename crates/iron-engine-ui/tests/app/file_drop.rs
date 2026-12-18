#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `FileDropTarget` takes the files of the system through the drag session
//! the host drives for them (a `FileDropBatch` payload, every file of the
//! gesture in one `Drop`) and calls `on_drop` once per gesture. Files
//! outside the accepted extension go to `rejected`.

use crate::support;
use support::*;

use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::drag_drop::{
    drag_active, end_host_drag, set_host_drag_data, start_host_drag,
};
use iron_engine_ui::core::file_drop::{FileDropBatch, FileDropBatcher};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const W: f32 = 800.0;
const H: f32 = 600.0;
const HERE: &str = "Drop files here";
const REJECTED: &str = "File type not accepted";

type Sink = Rc<RefCell<Vec<FileDropBatch>>>;

/// `FileDropTarget` root (mp4/mov) with a button inside. Also returns the button id
/// and the batch of `on_drop` calls.
fn tree(highlight: bool) -> (Box<dyn Widget>, WidgetId, Sink) {
    let sink: Sink = Rc::new(RefCell::new(Vec::new()));
    let s = sink.clone();
    let button = Md3Button::new("Open", ButtonVariant::Filled);
    let button_id = button.id;
    let column = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
    )
    .with_child(button);
    let target = FileDropTarget::new(column)
        .with_file_extensions(["mp4", "mov"])
        .with_highlight(highlight)
        .with_on_drop(move |batch, _info| s.borrow_mut().push(batch.clone()));
    (Box::new(target), button_id, sink)
}

/// Ticks and draws until the tree rests (the same loop the other integration tests use).
fn settle_frame(root: &mut Box<dyn Widget>) -> Result<Frame, String> {
    for _ in 0..600 {
        let active = root.tick(FRAME);
        let frame = Frame::draw(root, W, H);
        if !active {
            return Ok(frame);
        }
    }
    Err("did not settle in 600 frames".into())
}

fn shows(frame: &Frame, text: &str) -> bool {
    frame
        .overlay_text
        .iter()
        .any(|t| t.text.as_str().contains(text))
}

/// Files of the system over the window at (40, 50), as the host drives
/// them: a drag session with no source widget, routed by the window's
/// interaction manager.
fn hover(root: &mut Box<dyn Widget>, manager: &mut InteractionManager, at: LogicalPoint) {
    let frame = Frame::draw(root, W, H);
    if !drag_active() {
        assert!(start_host_drag(at, FileDropBatch::default().drag_start()));
    }
    manager.drag_over(at, &frame.hits, root, &frame.boxes);
}

/// Drops `paths` at `at`: the host hands every file of the gesture to the
/// session at once, routes the drop and ends the session.
fn drop_files(
    root: &mut Box<dyn Widget>,
    manager: &mut InteractionManager,
    at: LogicalPoint,
    paths: &[&str],
) {
    hover(root, manager, at);
    let mut gesture = FileDropBatcher::default();
    for path in paths {
        gesture.push(path, at);
    }
    let batch = gesture.take().unwrap_or_default();
    assert!(set_host_drag_data(batch.drag_data()));
    let frame = Frame::draw(root, W, H);
    manager.drag_drop_at(at, &frame.hits, root, &frame.boxes);
    assert!(end_host_drag());
}

const AT: LogicalPoint = LogicalPoint { x: 40.0, y: 50.0 };

#[test]
fn drag_enter_shows_the_highlight() -> Result<(), String> {
    let (mut root, _button, _sink) = tree(true);
    let mut manager = InteractionManager::new();
    let before = settle_frame(&mut root)?;
    assert!(!shows(&before, HERE), "no highlight before a drag");
    hover(&mut root, &mut manager, AT);
    let frame = settle_frame(&mut root)?;
    let boxes = Frame::draw(&mut root, W, H).boxes;
    manager.drag_exit(&mut root, &boxes);
    assert!(end_host_drag());
    assert!(
        shows(&frame, HERE),
        "dragging files over the window shows the highlight"
    );
    Ok(())
}

#[test]
fn three_files_make_one_callback_with_two_accepted_and_one_rejected() -> Result<(), String> {
    let (mut root, _button, sink) = tree(true);
    let mut manager = InteractionManager::new();
    drop_files(
        &mut root,
        &mut manager,
        AT,
        &["C:/v/a.mp4", "C:/v/b.MOV", "C:/v/c.txt"],
    );
    settle_frame(&mut root)?;

    let batches = sink.borrow();
    assert_eq!(batches.len(), 1, "one callback per gesture");
    let batch = &batches[0];
    let names: Vec<&str> = batch.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["a.mp4", "b.MOV"]);
    assert_eq!(batch.rejected.len(), 1);
    assert_eq!(batch.rejected[0].name, "c.txt");
    assert_eq!(batch.position, LogicalPoint::new(40.0, 50.0));
    drop(batches);

    // Further ticks stay silent: the gesture is over.
    assert_idle(root.as_mut(), LayoutRect::new(0.0, 0.0, W, H))?;
    assert_eq!(
        sink.borrow().len(),
        1,
        "idle ticks do not call on_drop again"
    );
    Ok(())
}

#[test]
fn only_rejected_files_show_the_rejected_notice() -> Result<(), String> {
    let (mut root, _button, sink) = tree(true);
    let mut manager = InteractionManager::new();
    drop_files(&mut root, &mut manager, AT, &["C:/v/c.txt"]);
    let frame = settle_frame(&mut root)?;
    assert!(
        shows(&frame, REJECTED),
        "a drop with no accepted file says so"
    );
    assert!(!shows(&frame, HERE));
    let batches = sink.borrow();
    assert_eq!(batches.len(), 1);
    assert!(batches[0].files.is_empty());
    Ok(())
}

#[test]
fn events_outside_the_subtree_are_ignored() -> Result<(), String> {
    let (mut root, _button, sink) = tree(true);
    let mut manager = InteractionManager::new();
    // Past the window's box: nothing of the target's subtree is under the
    // files.
    let outside = LogicalPoint::new(W + 40.0, 50.0);
    hover(&mut root, &mut manager, outside);
    let frame = settle_frame(&mut root)?;
    assert!(!shows(&frame, HERE), "no highlight for a foreign target");
    drop_files(&mut root, &mut manager, outside, &["C:/v/a.mp4"]);
    settle_frame(&mut root)?;
    assert!(sink.borrow().is_empty(), "no batch for a foreign target");
    Ok(())
}

#[test]
fn highlight_off_paints_no_overlay_text() -> Result<(), String> {
    let (mut root, _button, sink) = tree(false);
    let mut manager = InteractionManager::new();
    drop_files(&mut root, &mut manager, AT, &["C:/v/a.mp4"]);
    let frame = settle_frame(&mut root)?;
    assert!(
        frame.overlay_text.is_empty(),
        "with_highlight(false) paints nothing"
    );
    assert_eq!(sink.borrow().len(), 1, "the batch still arrives");
    Ok(())
}

#[test]
fn the_highlight_does_not_outlive_a_session_ended_without_a_leave() -> Result<(), String> {
    let (mut root, _button, sink) = tree(true);
    let mut manager = InteractionManager::new();
    hover(&mut root, &mut manager, AT);
    assert!(shows(&settle_frame(&mut root)?, HERE));
    // The host (or the app) ends the session and tells nobody.
    assert!(end_host_drag());
    assert!(
        !root.tick_idle(),
        "a stale highlight asks for a tick to clear it"
    );
    let frame = settle_frame(&mut root)?;
    assert!(!shows(&frame, HERE), "the highlight went with the session");
    assert!(sink.borrow().is_empty());
    Ok(())
}

#[test]
fn the_file_drop_target_says_hover_and_where_the_drop_landed() -> Result<(), String> {
    let heard = Rc::new(RefCell::new(Vec::<String>::new()));
    let (hover_log, drop_log) = (heard.clone(), heard.clone());
    let target = FileDropTarget::new(FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
    ))
    .with_file_extensions(["mp4"])
    .with_on_hover(move |on| hover_log.borrow_mut().push(format!("hover {on}")))
    .with_on_drop(move |batch, info| {
        drop_log.borrow_mut().push(format!(
            "drop {} at {},{} {:?} {:?}",
            batch.files.len(),
            info.position.x,
            info.position.y,
            info.effect,
            info.source
        ))
    });
    let mut root: Box<dyn Widget> = Box::new(target);
    let mut manager = InteractionManager::new();
    drop_files(&mut root, &mut manager, AT, &["C:/v/a.mp4", "C:/v/b.txt"]);
    settle_frame(&mut root)?;
    assert_eq!(
        *heard.borrow(),
        ["hover true", "hover false", "drop 1 at 40,50 Copy None"]
    );
    Ok(())
}
