//! HTML5 drag-and-drop of files on the page.
//!
//! winit's web backend has no `HoveredFile`/`DroppedFile`. These document
//! listeners turn `dragenter`/`dragover`/`dragleave`/`drop` into the same
//! engine events the desktop host produces (`FileDragEnter`,
//! `FileDragLeave`, `FileDrop`), through the main conductor queue. Browsers
//! give no paths: every dropped `File` is read (`arrayBuffer`), its bytes are
//! stashed under a synthetic `web-drop://<n>/<name>` path and then all files
//! of the drop are delivered in one job, so `WinitApp::with_on_file_drop` and
//! `FileDropTarget` see one batch with `DroppedFile::bytes` set.
//!
//! One closure per event type is created here, once; nothing runs while no
//! file is dragged.
use iron_engine_core::core::conductor::{MainHandle, Priority};
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::file_drop::{stash_web_file, web_drop_path};
use iron_engine_core::js::events::DomEventKind;
use iron_host_winit::app::host_job;
use iron_platform_web::find_canvas;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::DragEvent;

/// Whether the drag carries files (not text or a link dragged on the page).
fn has_files(event: &DragEvent) -> bool {
    event.data_transfer().is_some_and(|dt| {
        let types = dt.types();
        (0..types.length()).any(|i| types.get(i).as_string().as_deref() == Some("Files"))
    })
}

/// Pointer position in the canvas, in CSS (logical) pixels.
fn position(event: &DragEvent) -> Option<LogicalPoint> {
    let rect = find_canvas()?.get_bounding_client_rect();
    Some(LogicalPoint::new(
        event.client_x() as f32 - rect.left() as f32,
        event.client_y() as f32 - rect.top() as f32,
    ))
}

/// The bytes of `array` in one shared slice, copied once: the slice
/// is allocated at its final size and `copy_to` fills it in place, with no
/// intermediate `Vec`.
fn shared_bytes(array: &js_sys::Uint8Array) -> Arc<[u8]> {
    let mut bytes: Arc<[u8]> = std::iter::repeat_n(0_u8, array.length() as usize).collect();
    if let Some(slice) = Arc::get_mut(&mut bytes) {
        array.copy_to(slice);
    }
    bytes
}

fn post(handle: &MainHandle, events: Vec<(DomEventKind, Option<LogicalPoint>)>) {
    let _ = handle.post_with(
        Priority::Urgent,
        host_job(move |app| {
            for (kind, pos) in events {
                app.inject_file_event(kind, pos);
            }
        }),
    );
}

/// Installs the listeners on the document (the whole page is the target).
pub fn install(handle: MainHandle) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let over = Rc::new(Cell::new(false));
    let counter = Rc::new(Cell::new(0_u64));

    let (h, o) = (handle.clone(), over.clone());
    let enter = Closure::<dyn FnMut(DragEvent)>::new(move |event: DragEvent| {
        if !has_files(&event) {
            return;
        }
        event.prevent_default();
        if !o.replace(true) {
            post(&h, vec![(DomEventKind::FileDragEnter, position(&event))]);
        }
    });
    let leave_handle = handle.clone();
    let o = over.clone();
    let leave = Closure::<dyn FnMut(DragEvent)>::new(move |event: DragEvent| {
        // Leaving the page (no element entered next), not moving between elements.
        if event.related_target().is_none() && o.replace(false) {
            post(&leave_handle, vec![(DomEventKind::FileDragLeave, None)]);
        }
    });
    let o = over.clone();
    let drop = Closure::<dyn FnMut(DragEvent)>::new(move |event: DragEvent| {
        if !has_files(&event) {
            return;
        }
        event.prevent_default();
        o.set(false);
        let pos = position(&event);
        let Some(list) = event.data_transfer().and_then(|dt| dt.files()) else {
            return;
        };
        let files: Vec<web_sys::File> = (0..list.length()).filter_map(|i| list.get(i)).collect();
        let handle = handle.clone();
        let counter = counter.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut events = Vec::with_capacity(files.len());
            for file in files {
                let index = counter.get();
                counter.set(index.wrapping_add(1));
                let path = web_drop_path(index, &file.name());
                let promise = file.array_buffer();
                match wasm_bindgen_futures::JsFuture::from(promise).await {
                    Ok(buffer) => {
                        stash_web_file(&path, shared_bytes(&js_sys::Uint8Array::new(&buffer)));
                        events.push((DomEventKind::FileDrop(path), pos));
                    }
                    // A file the browser cannot read (a folder, a
                    // revoked file) is not delivered as if it were empty.
                    Err(error) => crate::web::warn(&format!(
                        "[iron] dropped file \"{}\" could not be read: {error:?}",
                        file.name()
                    )),
                }
            }
            post(&handle, events);
        });
    });
    for (name, callback) in [
        ("dragenter", enter.as_ref()),
        ("dragover", enter.as_ref()),
        ("dragleave", leave.as_ref()),
        ("drop", drop.as_ref()),
    ] {
        let _ = document.add_event_listener_with_callback(name, callback.unchecked_ref());
    }
    // The listeners live as long as the page.
    enter.forget();
    leave.forget();
    drop.forget();
}
