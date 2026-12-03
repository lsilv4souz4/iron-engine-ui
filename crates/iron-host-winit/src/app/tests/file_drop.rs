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
    app.deliver_file_event(None, DomEventKind::FileDrop(path.to_owned()));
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
    assert_eq!(batch.position, (120.0, 45.0));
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
fn without_handler_nothing_is_batched() {
    let mut app = WinitApp::new("t", 800, 600);
    drop_path(&mut app, "C:/v/a.mp4");
    assert!(!app.file_drop_batcher.has_pending());
    assert!(!app.flush_file_drop());
}

#[test]
fn web_drop_keeps_name_bytes_and_position() {
    let (mut app, sink) = app_with_sink();
    let path = web_drop_path(0, "a.mp4");
    stash_web_file(&path, Arc::from(&b"abc"[..]));
    let point = LogicalPoint::new(33.0, 77.0);
    app.inject_file_event(DomEventKind::FileDrop(path), Some(point));
    assert!(app.flush_file_drop());
    let batches = sink.borrow();
    let file = &batches[0].files[0];
    assert_eq!(file.name, "a.mp4");
    assert_eq!(file.bytes.as_deref(), Some(&b"abc"[..]));
    assert_eq!(batches[0].position, (point.x, point.y));
}

#[test]
fn web_drop_bytes_nobody_takes_are_released() {
    // No `on_file_drop` handler and no widget reads the file.
    let mut app = WinitApp::new("t", 800, 600);
    let path = web_drop_path(900, "unclaimed.bin");
    stash_web_file(&path, Arc::from(&b"abc"[..]));
    app.inject_file_event(DomEventKind::FileDrop(path.clone()), None);
    assert!(
        iron_engine_core::core::file_drop::take_web_file(&path).is_none(),
        "unclaimed bytes must not stay in the map after delivery"
    );
}
