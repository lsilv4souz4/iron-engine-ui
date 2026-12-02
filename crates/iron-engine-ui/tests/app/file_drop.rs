#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `FileDropTarget` receives the file events that the host delivers
//! (one `FileDrop` per file), gathers them into a batch and calls `on_drop` once
//! per gesture. Files outside the accepted extension go to `rejected`.

use crate::support;
use support::*;

use iron_engine_ui::core::file_drop::FileDropBatch;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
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
        .with_extensions(["mp4", "mov"])
        .with_highlight(highlight)
        .with_on_drop(move |batch| s.borrow_mut().push(batch));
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

/// Dispatches one file event to the button (a descendant), like the host does.
fn send(root: &mut Box<dyn Widget>, target: WidgetId, rect: LayoutRect, kind: DomEventKind) {
    root.dispatch_event_to_target(target, &DomEvent::with_coords(kind, 40.0, 50.0), rect);
}

fn button_rect(root: &mut Box<dyn Widget>, button: WidgetId) -> Result<LayoutRect, String> {
    let frame = Frame::draw(root, W, H);
    frame
        .boxes
        .get(&button)
        .copied()
        .ok_or_else(|| "button without a box".to_string())
}

#[test]
fn drag_enter_shows_the_highlight() -> Result<(), String> {
    let (mut root, button, _sink) = tree(true);
    let rect = button_rect(&mut root, button)?;
    let before = settle_frame(&mut root)?;
    assert!(!shows(&before, HERE), "no highlight before a drag");
    send(&mut root, button, rect, DomEventKind::FileDragEnter);
    let frame = settle_frame(&mut root)?;
    assert!(
        shows(&frame, HERE),
        "dragging files over the window shows the highlight"
    );
    Ok(())
}

#[test]
fn three_files_make_one_callback_with_two_accepted_and_one_rejected() -> Result<(), String> {
    let (mut root, button, sink) = tree(true);
    let rect = button_rect(&mut root, button)?;
    send(&mut root, button, rect, DomEventKind::FileDragEnter);
    send(
        &mut root,
        button,
        rect,
        DomEventKind::FileDrop("C:/v/a.mp4".into()),
    );
    send(
        &mut root,
        button,
        rect,
        DomEventKind::FileDrop("C:/v/b.MOV".into()),
    );
    send(
        &mut root,
        button,
        rect,
        DomEventKind::FileDrop("C:/v/c.txt".into()),
    );
    settle_frame(&mut root)?;

    let batches = sink.borrow();
    assert_eq!(batches.len(), 1, "one callback per gesture");
    let batch = &batches[0];
    let names: Vec<&str> = batch.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["a.mp4", "b.MOV"]);
    assert_eq!(batch.rejected.len(), 1);
    assert_eq!(batch.rejected[0].name, "c.txt");
    assert_eq!(batch.position, (40.0, 50.0));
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
    let (mut root, button, sink) = tree(true);
    let rect = button_rect(&mut root, button)?;
    send(&mut root, button, rect, DomEventKind::FileDragEnter);
    send(
        &mut root,
        button,
        rect,
        DomEventKind::FileDrop("C:/v/c.txt".into()),
    );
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
    let rect = button_rect(&mut root, _button)?;
    let outside = WidgetId::from_key("fora-do-alvo");
    send(&mut root, outside, rect, DomEventKind::FileDragEnter);
    let frame = settle_frame(&mut root)?;
    assert!(!shows(&frame, HERE), "no highlight for a foreign target");
    send(
        &mut root,
        outside,
        rect,
        DomEventKind::FileDrop("C:/v/a.mp4".into()),
    );
    settle_frame(&mut root)?;
    assert!(sink.borrow().is_empty(), "no batch for a foreign target");
    Ok(())
}

#[test]
fn highlight_off_paints_no_overlay_text() -> Result<(), String> {
    let (mut root, button, sink) = tree(false);
    let rect = button_rect(&mut root, button)?;
    send(&mut root, button, rect, DomEventKind::FileDragEnter);
    send(
        &mut root,
        button,
        rect,
        DomEventKind::FileDrop("C:/v/a.mp4".into()),
    );
    let frame = settle_frame(&mut root)?;
    assert!(
        frame.overlay_text.is_empty(),
        "with_highlight(false) paints nothing"
    );
    assert_eq!(sink.borrow().len(), 1, "the batch still arrives");
    Ok(())
}
