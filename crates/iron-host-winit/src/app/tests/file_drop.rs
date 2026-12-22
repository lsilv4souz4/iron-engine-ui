use super::*;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::file_drop::{
    stash_web_file, web_drop_path, ExtensionFilter, FileDropBatch,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

type Sink = Rc<RefCell<Vec<FileDropBatch>>>;

fn app_with_sink() -> (WinitApp, Sink) {
    let sink: Sink = Rc::new(RefCell::new(Vec::new()));
    let s = sink.clone();
    let app = WinitApp::new("t", 800, 600)
        .with_on_file_drop(move |_app, batch| s.borrow_mut().push(batch));
    (app, sink)
}

fn drop_path(app: &mut WinitApp, path: &str) {
    app.inject_file_drag(FileDragStep::Dropped(path.to_owned()), None);
}

#[test]
fn three_files_arrive_as_one_batch_in_order() {
    let (mut app, sink) = app_with_sink();
    app.last_cursor_logical = LogicalPoint::new(120.0, 45.0);
    drop_path(&mut app, "C:/v/a.mp4");
    drop_path(&mut app, "C:/v/b.mov");
    drop_path(&mut app, "C:/v/c.txt");
    assert!(app.flush_file_drop(), "pending files are handed over");
    let batches = sink.borrow();
    assert_eq!(batches.len(), 1, "the handler runs once per gesture");
    let batch = &batches[0];
    let names: Vec<&str> = batch.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["a.mp4", "b.mov", "c.txt"]);
    assert!(batch.rejected.is_empty());
    assert_eq!(batch.position, LogicalPoint::new(120.0, 45.0));
}

#[test]
fn flush_with_nothing_pending_does_nothing() {
    let (mut app, sink) = app_with_sink();
    drop_path(&mut app, "C:/v/a.mp4");
    assert!(app.flush_file_drop());
    assert!(!app.flush_file_drop(), "second flush has nothing pending");
    assert_eq!(sink.borrow().len(), 1, "handler not called again");
}

#[test]
fn extension_filter_moves_other_files_to_rejected() {
    let (mut app, sink) = app_with_sink();
    app = app.with_file_drop_filter(ExtensionFilter::of(["mp4"]));
    drop_path(&mut app, "C:/v/a.mp4");
    drop_path(&mut app, "C:/v/b.txt");
    assert!(app.flush_file_drop());
    let batches = sink.borrow();
    let batch = &batches[0];
    assert_eq!(batch.files.len(), 1);
    assert_eq!(batch.rejected.len(), 1);
    assert_eq!(batch.rejected[0].name, "b.txt");
}

#[test]
fn without_handler_the_drop_still_reaches_the_drag_session() {
    // The drop targets of the window take the files through the session,
    // with or without an app handler.
    let mut app = WinitApp::new("t", 800, 600);
    drop_path(&mut app, "C:/v/a.mp4");
    assert!(app.file_drop_batcher.has_pending());
    assert!(app.flush_file_drop());
    assert!(!app.flush_file_drop());
    assert!(!iron_engine_core::core::drag_drop::drag_active());
}

#[test]
fn files_over_a_window_open_a_session_that_names_them_and_closes_on_leave() {
    use iron_engine_core::core::drag_drop::{drag_active, drag_data, drag_hosted, drag_source};
    let window = WindowId::from(3);
    let mut app = WinitApp::new("t", 800, 600);
    app.file_drag_step(
        window,
        FileDragStep::Over(Some("C:/v/a.mp4".into())),
        Some(LogicalPoint::new(10.0, 20.0)),
    );
    app.file_drag_step(window, FileDragStep::Over(Some("C:/v/b.txt".into())), None);
    // A name without a point waits for the idle point.
    assert!(!app.flush_file_drop());
    assert!(drag_active() && drag_hosted());
    assert_eq!(drag_source(), None, "the files have no source widget");
    let data = drag_data();
    assert_eq!(data.as_ref().map(|d| d.label()), Some("a.mp4, b.txt"));
    let batch = data.as_ref().and_then(|d| d.get::<FileDropBatch>());
    assert_eq!(batch.map(|b| b.files.len()), Some(2));
    assert!(batch.is_some_and(|b| b.files.iter().all(|f| f.bytes.is_none())));
    // The system's point moves the session; a step without one keeps it.
    app.file_drag_step(
        window,
        FileDragStep::Over(None),
        Some(LogicalPoint::new(30.0, 40.0)),
    );
    assert_eq!(
        app.file_drag.as_ref().and_then(|d| d.position),
        Some(LogicalPoint::new(30.0, 40.0))
    );
    app.file_drag_step(window, FileDragStep::Left, None);
    assert!(!drag_active());
    assert!(app.file_drag.is_none());
}

#[test]
fn a_hidden_window_ends_the_files_session_but_a_focus_change_does_not() {
    use iron_engine_core::core::drag_drop::drag_active;
    let window = WindowId::from(3);
    let mut app = WinitApp::new("t", 800, 600);
    app.file_drag_step(
        window,
        FileDragStep::Over(None),
        Some(LogicalPoint::new(1.0, 1.0)),
    );
    assert!(drag_active());
    app.drag_window_deactivated(window, &WindowEvent::Focused(false));
    assert!(drag_active(), "the files come from another app");
    app.drag_window_deactivated(WindowId::from(4), &WindowEvent::Occluded(true));
    assert!(drag_active(), "another window");
    app.drag_window_deactivated(window, &WindowEvent::Occluded(true));
    assert!(!drag_active());
}

#[test]
fn the_drop_hands_every_file_to_the_session_once() {
    use iron_engine_core::core::drag_drop::drag_active;
    let (mut app, sink) = app_with_sink();
    let window = WindowId::from(3);
    app.file_drag_step(
        window,
        FileDragStep::Over(None),
        Some(LogicalPoint::new(5.0, 6.0)),
    );
    app.file_drag_step(window, FileDragStep::Dropped("C:/v/a.mp4".into()), None);
    app.file_drag_step(window, FileDragStep::Dropped("C:/v/b.mp4".into()), None);
    assert!(drag_active(), "the session waits for the idle point");
    assert!(app.flush_file_drop());
    assert!(!drag_active());
    assert!(app.file_drag.is_none());
    let batches = sink.borrow();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].files.len(), 2);
    assert_eq!(batches[0].position, LogicalPoint::new(5.0, 6.0));
}

#[test]
fn a_host_joins_the_files_session_already_open_and_reopens_one_ended_elsewhere() {
    use iron_engine_core::core::drag_drop::{drag_active, end_host_drag};
    let window = WindowId::from(3);
    // Another host of this thread opened the session for the same files.
    let mut first = WinitApp::new("first", 800, 600);
    first.file_drag_step(
        window,
        FileDragStep::Over(None),
        Some(LogicalPoint::new(1.0, 1.0)),
    );
    let mut second = WinitApp::new("second", 800, 600);
    second.file_drag_step(
        window,
        FileDragStep::Over(None),
        Some(LogicalPoint::new(2.0, 2.0)),
    );
    assert!(
        second.file_drag.as_ref().is_some_and(|d| d.published),
        "the second host routes the open session instead of dropping the files"
    );
    // Ended elsewhere: the next step opens a new one, and the drop is
    // still handed to a session.
    assert!(end_host_drag());
    second.file_drag_step(window, FileDragStep::Over(None), None);
    assert!(drag_active(), "a new session for the files still hovering");
    assert!(end_host_drag());
    second.file_drag_step(window, FileDragStep::Dropped("C:/v/a.mp4".into()), None);
    assert!(!drag_active());
    assert!(second.flush_file_drop());
    assert!(!drag_active(), "the drop opened and closed its own session");
    first.cancel_file_drag();
    assert!(first.file_drag.is_none());
}

#[test]
fn web_drop_keeps_name_bytes_and_position() {
    let (mut app, sink) = app_with_sink();
    let path = web_drop_path(0, "a.mp4");
    stash_web_file(&path, Arc::from(&b"abc"[..]));
    let point = LogicalPoint::new(33.0, 77.0);
    app.inject_file_drag(FileDragStep::Dropped(path), Some(point));
    assert!(app.flush_file_drop());
    let batches = sink.borrow();
    let file = &batches[0].files[0];
    assert_eq!(file.name, "a.mp4");
    assert_eq!(file.bytes.as_deref(), Some(&b"abc"[..]));
    assert_eq!(batches[0].position, point);
}

#[test]
fn web_drop_bytes_nobody_takes_are_released() {
    // No `on_file_drop` handler and no widget reads the file.
    let mut app = WinitApp::new("t", 800, 600);
    let path = web_drop_path(900, "unclaimed.bin");
    stash_web_file(&path, Arc::from(&b"abc"[..]));
    app.inject_file_drag(FileDragStep::Dropped(path.clone()), None);
    assert!(
        iron_engine_core::core::file_drop::take_web_file(&path).is_none(),
        "unclaimed bytes must not stay in the map after delivery"
    );
}

fn hovered(app: &mut WinitApp, window: WindowId, path: &str) {
    let event = WindowEvent::HoveredFile(std::path::PathBuf::from(path));
    assert!(app.file_window_event(window, &event));
}

fn hovered_at(app: &mut WinitApp, window: WindowId, x: f64, y: f64) {
    let event = WindowEvent::HoveredFileMoved(winit::dpi::PhysicalPosition::new(x, y));
    assert!(app.file_window_event(window, &event));
}

#[test]
fn two_thousand_hovered_files_are_published_once() {
    use iron_engine_core::core::drag_drop::{drag_active, drag_data, end_host_drag};
    let window = WindowId::from(3);
    let mut app = WinitApp::new("t", 800, 600);
    let signals = iron_engine_core::core::drag_drop::drag_session();
    for i in 0..2_000 {
        hovered(&mut app, window, &format!("C:/v/{i}.mp4"));
        // The platform may name a file twice: it is named once.
        hovered(&mut app, window, &format!("C:/v/{i}.mp4"));
    }
    assert!(!drag_active(), "names alone route nothing");
    hovered_at(&mut app, window, 10.0, 20.0);
    hovered_at(&mut app, window, 12.0, 20.0);
    assert!(!app.flush_file_drop());
    let drag = app.file_drag.as_ref();
    assert_eq!(drag.map(|d| d.publications), Some(1), "one publication");
    let batch = drag_data();
    let batch = batch.as_ref().and_then(|d| d.get::<FileDropBatch>());
    assert_eq!(batch.map(|b| b.files.len()), Some(2_000));
    assert_eq!(signals.label.get(), "0.mp4, 1.mp4, 2.mp4 +1997");
    // One more name: one more publication, at the next point.
    hovered(&mut app, window, "C:/v/late.mov");
    hovered_at(&mut app, window, 14.0, 20.0);
    assert_eq!(app.file_drag.as_ref().map(|d| d.publications), Some(2));
    assert!(end_host_drag());
    app.file_drag = None;
}

#[test]
fn nothing_is_routed_before_the_platform_says_where_the_files_are() {
    use iron_engine_core::core::drag_drop::{drag_active, drag_position, end_host_drag};
    let window = WindowId::from(3);
    let mut app = WinitApp::new("t", 800, 600);
    // The window's last cursor position is far from the files.
    app.last_cursor_logical = LogicalPoint::new(700.0, 500.0);
    hovered(&mut app, window, "C:/v/a.mp4");
    assert!(!app.flush_file_drop());
    assert!(!drag_active(), "no point yet: nothing routed at the cursor");
    hovered_at(&mut app, window, 30.0, 40.0);
    assert_eq!(drag_position(), Some(LogicalPoint::new(30.0, 40.0)));
    assert!(end_host_drag());
    app.file_drag = None;
    // A page host that names no point: the cursor stands in.
    app.file_drag_step(window, FileDragStep::Over(None), None);
    assert_eq!(drag_position(), Some(LogicalPoint::new(700.0, 500.0)));
    app.cancel_file_drag();
    assert!(!drag_active());
}

/// A release of the app while files hover, as the window's manager sees it.
fn release_in_window(app: &mut WinitApp) {
    let mut root: Box<dyn Widget> = Box::new(iron_engine_core::core::widget::FlexContainer::col());
    app.interaction_manager.on_pointer_up(
        LogicalPoint::new(1.0, 1.0),
        0,
        &[],
        &mut root,
        &LayoutBoxes::default(),
    );
}

#[test]
fn a_files_session_whose_end_was_lost_ends_at_the_idle_point() {
    use iron_engine_core::core::drag_drop::{
        drag_active, end_host_drag, host_drag_stale, start_drag, DragData, DragStart,
    };
    let window = WindowId::from(3);
    let mut app = WinitApp::new("t", 800, 600);
    hovered(&mut app, window, "C:/v/a.mp4");
    hovered_at(&mut app, window, 10.0, 10.0);
    assert!(drag_active());
    // The platform sent no drop and no cancel; the app saw a release.
    release_in_window(&mut app);
    assert!(host_drag_stale());
    // A drag of the app is not refused meanwhile.
    assert!(start_drag(
        WidgetId(9_300_001),
        LogicalPoint::default(),
        DragStart::new(DragData::new(1_u8))
    ));
    iron_engine_core::core::drag_drop::release_unrouted_drag(WidgetId(9_300_001));
    assert!(!drag_active());
    // The files' session is no longer open: the host lets go of it.
    app.end_stale_host_drag();
    app.cancel_file_drag();
    assert!(app.file_drag.is_none());

    // Left stale, it ends at the idle point.
    hovered(&mut app, window, "C:/v/a.mp4");
    hovered_at(&mut app, window, 10.0, 10.0);
    release_in_window(&mut app);
    assert!(!app.flush_file_drop());
    app.end_stale_host_drag();
    assert!(!drag_active());
    assert!(app.file_drag.is_none());

    // The host spoke after the release (the drop point): it is kept.
    hovered(&mut app, window, "C:/v/a.mp4");
    hovered_at(&mut app, window, 10.0, 10.0);
    release_in_window(&mut app);
    hovered_at(&mut app, window, 11.0, 10.0);
    app.end_stale_host_drag();
    assert!(drag_active() && !host_drag_stale());
    assert!(end_host_drag());
    app.file_drag = None;
}
