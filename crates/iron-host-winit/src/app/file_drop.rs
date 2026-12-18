//! Files dragged in from the operating system: a drag session the host
//! drives (see `iron_engine_core::core::file_drop`).
//!
//! When files come over a window the host opens a session with no source
//! widget and a [`FileDropBatch`] payload: the files the platform names
//! while they hover (Windows, macOS and X11 name them; the browser does
//! not, so the batch says "files" with none named yet). The session is
//! routed like any drag ([`super::shared_drag::route`]) at the point the
//! system reports (`HoveredFileMoved`). Nothing is routed before the first
//! point where the platform reports one; Wayland reports none, so the last
//! cursor position of the window stands in there.
//!
//! The platform names the files one event per file. The names are only
//! collected (deduplicated by a set); the session takes the batch, is
//! routed and the window repainted once per position event and once at
//! the idle point, so a drag of thousands of files costs one publication,
//! not one per file. The files of the drop arrive one by one too and are
//! handed over together at the next idle point: the payload becomes the
//! delivered batch, the target under the pointer gets one `Drop`, and
//! [`WinitApp::with_on_file_drop`] is called once.

use super::shared_drag::{DragPlace, DragStep};
use super::*;
use iron_engine_core::core::drag_drop;
use iron_engine_core::core::file_drop::{DroppedFile, ExtensionFilter, FileDropBatch};
use std::collections::HashSet;

/// The files of the system over a window.
#[derive(Debug)]
pub(super) struct FileDrag {
    /// The window the files are over.
    pub(super) window: WindowId,
    /// Where, in that window's logical pixels; `None` until the platform
    /// reported it.
    pub(super) position: Option<LogicalPoint>,
    /// The files the platform named while they hover, in order.
    hovered: FileDropBatch,
    /// Their paths, to name each file once.
    named: HashSet<String>,
    /// Files were named since the session last took the batch.
    unpublished: bool,
    /// The session has not been routed to the current point.
    unrouted: bool,
    /// The platform reports where the files are: nothing is routed before
    /// it did. Otherwise the window's last cursor position stands in.
    reports_position: bool,
    /// The host routes the files' session: it opened it or joined the
    /// one open for them.
    pub(super) published: bool,
    /// How many times the session took the hovered batch (telemetry,
    /// tests: it does not grow with the number of files).
    pub(super) publications: u32,
}

/// One step of files dragged in from outside the app, for hosts that see
/// them through other means than winit's events (the browser page,
/// automation): [`WinitApp::inject_file_drag`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDragStep {
    /// Files are over the main window; `Some(path)` names one of them
    /// (platforms name them one by one), `None` while they are not named.
    Over(Option<String>),
    /// One file of the drop. The files of one drop are handed over together
    /// at the next idle point.
    Dropped(String),
    /// The files left the window, or the drag was cancelled.
    Left,
}

impl WinitApp {
    /// Called with every file drop on a window, once per gesture: the
    /// files winit delivers one by one (or the browser's `DataTransfer`
    /// files) arrive together at the next idle point, with the drop position
    /// in logical pixels. Files the filter of
    /// [`with_file_drop_filter`](Self::with_file_drop_filter) turns down are
    /// in `batch.rejected`. The drop targets of the window (`Md3DropTarget`,
    /// `FileDropTarget`, `Md3FileDropZone`) take the same files through the
    /// drag session.
    pub fn with_on_file_drop(
        mut self,
        handler: impl FnMut(&mut WinitApp, FileDropBatch) + 'static,
    ) -> Self {
        self.file_drop_handler = Some(Box::new(handler));
        self
    }
    /// Extensions accepted by [`on_file_drop`](Self::with_on_file_drop) (empty: all).
    pub fn with_file_drop_filter(mut self, filter: ExtensionFilter) -> Self {
        self.file_drop_filter = filter;
        self
    }
    /// Page hosts and automation: files dragged over the main window, as the
    /// native `HoveredFile`/`HoveredFileMoved`/`HoveredFileCancelled`/
    /// `DroppedFile` do. For a browser file, stash its bytes first with
    /// [`iron_engine_core::core::file_drop::stash_web_file`] under a
    /// [`iron_engine_core::core::file_drop::web_drop_path`]. `position`
    /// is where the files are (logical pixels); without it, the last one.
    pub fn inject_file_drag(&mut self, step: FileDragStep, position: Option<LogicalPoint>) {
        let window = self.main_drag_id();
        if let Some(position) = position {
            self.last_cursor_logical = position;
        }
        let released = match &step {
            FileDragStep::Dropped(path) => Some(path.clone()),
            _ => None,
        };
        self.file_drag_step(window, step, position);
        // The batcher took the bytes: what is still stashed now has no
        // reader and would stay for the life of the page.
        if let Some(path) = released {
            iron_engine_core::core::file_drop::release_web_file(&path);
        }
        // As the native file events do (and the other injections of the
        // page hosts): the tree gets a tick visit.
        self.request_tick_all();
    }

    /// A file event of winit on window `id`. Returns whether it was one.
    pub(super) fn file_window_event(&mut self, id: WindowId, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::HoveredFile(path) => {
                let reports = self.reports_file_position(id);
                self.file_drag_over(id, Some(path.to_string_lossy().into_owned()), None, reports);
            }
            WindowEvent::HoveredFileMoved(position) => {
                let scale = self
                    .secondary_windows
                    .get(&id)
                    .map_or(self.scale_factor, |window| window.scale_factor);
                let scale = if scale.is_finite() && scale > 0.0 {
                    scale
                } else {
                    1.0
                };
                let at = LogicalPoint::new(position.x as f32 / scale, position.y as f32 / scale);
                self.file_drag_over(id, None, Some(at), true);
            }
            WindowEvent::HoveredFileCancelled => self.cancel_file_drag(),
            WindowEvent::DroppedFile(path) => {
                self.file_dropped(id, &path.to_string_lossy(), None);
            }
            _ => return false,
        }
        true
    }

    /// One step of files over `window`, at `position` (`None`: where they
    /// were, or the window's last cursor position). A step that only names
    /// a file waits for the next point or the idle point; the others are
    /// routed at once.
    pub(super) fn file_drag_step(
        &mut self,
        window: WindowId,
        step: FileDragStep,
        position: Option<LogicalPoint>,
    ) {
        match step {
            FileDragStep::Over(name) => self.file_drag_over(window, name, position, false),
            FileDragStep::Left => self.cancel_file_drag(),
            FileDragStep::Dropped(path) => self.file_dropped(window, &path, position),
        }
    }

    /// Files over `window`: `name` names one more of them, `position` is
    /// where they are. `reports_position`: the platform reports the point
    /// (nothing is routed before it did).
    fn file_drag_over(
        &mut self,
        window: WindowId,
        name: Option<String>,
        position: Option<LogicalPoint>,
        reports_position: bool,
    ) {
        if self
            .file_drag
            .as_ref()
            .is_some_and(|drag| drag.window != window && drag.published)
            && files_session_open()
        {
            // The files moved on to another window of the app.
            self.route_drag(None, DragPlace::Outside, DragStep::Move);
        }
        let drag = self.file_drag.get_or_insert_with(|| FileDrag {
            window,
            position: None,
            hovered: FileDropBatch::default(),
            named: HashSet::new(),
            unpublished: false,
            unrouted: true,
            reports_position,
            published: false,
            publications: 0,
        });
        if drag.window != window {
            drag.window = window;
            drag.position = None;
            drag.unrouted = true;
        }
        if let Some(at) = position {
            drag.position = Some(at);
            drag.unrouted = true;
        }
        let naming = name.is_some();
        if let Some(path) = name {
            if !drag.named.contains(&path) {
                drag.hovered.files.push(DroppedFile::named(&path));
                drag.named.insert(path);
                drag.unpublished = true;
            }
        }
        // A name waits for the point or the idle point; a move is routed.
        if position.is_some() || !naming {
            self.sync_file_drag();
        }
    }

    /// One file of the drop on `window` (handed over at the idle point).
    fn file_dropped(&mut self, window: WindowId, path: &str, position: Option<LogicalPoint>) {
        let cursor = self.window_cursor(window);
        let at = match &mut self.file_drag {
            Some(drag) => {
                if drag.window != window {
                    drag.window = window;
                    drag.position = None;
                }
                if position.is_some() {
                    drag.position = position;
                }
                drag.position.unwrap_or(cursor)
            }
            None => position.unwrap_or(cursor),
        };
        self.file_drop_batcher.push(path, at);
    }

    /// The last cursor position of `window`, in its logical pixels.
    fn window_cursor(&self, window: WindowId) -> LogicalPoint {
        self.secondary_windows
            .get(&window)
            .map_or(self.last_cursor_logical, |w| w.last_cursor_logical)
    }

    /// Whether the platform reports where files hover over `window`
    /// (`HoveredFileMoved`): every platform but Wayland.
    fn reports_file_position(&self, window: WindowId) -> bool {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let native = match self.secondary_windows.get(&window) {
            Some(secondary) => Some(secondary.window.as_ref()),
            None => self.window.as_deref().filter(|w| w.id() == window),
        };
        !native
            .and_then(|w| w.window_handle().ok())
            .is_some_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)))
    }

    /// The session takes the files named since the last time and is routed
    /// to where they are, once, however many files were named. Without a
    /// point yet nothing happens where the platform reports one.
    fn sync_file_drag(&mut self) {
        let Some(window) = self.file_drag.as_ref().map(|drag| drag.window) else {
            return;
        };
        let cursor = self.window_cursor(window);
        let Some(drag) = self.file_drag.as_mut() else {
            return;
        };
        let at = match drag.position {
            Some(at) => at,
            None if drag.reports_position => return,
            None => cursor,
        };
        drag.hovered.position = at;
        // The platform still drives the files: the session is not stale.
        if drag.published && files_session_open() {
            drag_drop::renew_host_drag();
        }
        if !drag.published || !files_session_open() {
            // Opens the session; joins the one another host of this
            // thread opened for the same files; opens a new one when its
            // own was ended elsewhere.
            let opened = drag_drop::start_host_drag(at, drag.hovered.clone().drag_start());
            drag.published = opened || files_session_open();
            if opened {
                drag.unpublished = false;
                drag.publications += 1;
            }
        }
        if drag.published && drag.unpublished {
            drag_drop::set_host_drag_data(drag.hovered.clone().drag_data());
            drag.unpublished = false;
            drag.publications += 1;
        }
        let published = drag.published;
        drag.unrouted = false;
        if published {
            self.route_drag(None, DragPlace::Window(window, at), DragStep::Move);
        }
        self.redraw_window(window);
    }

    /// The files left (or the window that held them was hidden): every
    /// target leaves and the session ends. A session that is no longer the
    /// files' (a drag of the app took its place) is left alone.
    pub(super) fn cancel_file_drag(&mut self) {
        if let Some(drag) = self.file_drag.take() {
            if drag.published && files_session_open() {
                self.route_drag(None, DragPlace::Outside, DragStep::Cancel);
                drag_drop::end_host_drag();
            }
            self.redraw_window(drag.window);
        }
    }

    /// The idle work of the files: hands over the files dropped since the
    /// last idle point (the target under the drop point gets one `Drop`
    /// with all of them, then the [`on_file_drop`](Self::with_on_file_drop)
    /// handler is called with the files its filter takes) or, while they
    /// hover, publishes the files named since then and routes the session
    /// once. `true` if a drop was handed over.
    ///
    /// The host does it at every idle point; a page host that delivered all
    /// the files of a drop at once ([`Self::inject_file_drag`]) calls it
    /// right after, so the drop does not wait for the next one.
    pub fn flush_file_drop(&mut self) -> bool {
        let Some(batch) = self.file_drop_batcher.take() else {
            if self
                .file_drag
                .as_ref()
                .is_some_and(|drag| drag.unpublished || drag.unrouted)
            {
                self.sync_file_drag();
            }
            return false;
        };
        let drag = self.file_drag.take();
        let window = drag
            .as_ref()
            .map_or_else(|| self.main_drag_id(), |drag| drag.window);
        let at = batch.position;
        // The session of the hover takes the delivered files; a drop with no
        // hover before it (automation, a platform that names files only at
        // the drop) opens one for the drop.
        let published = (drag.as_ref().is_some_and(|drag| drag.published) && files_session_open())
            || ((!drag_drop::drag_active() || drag_drop::host_drag_stale())
                && drag_drop::start_host_drag(at, batch.clone().drag_start()));
        if published {
            drag_drop::set_host_drag_data(batch.clone().drag_data());
            self.route_drag(None, DragPlace::Window(window, at), DragStep::Release);
            drag_drop::end_host_drag();
        }
        self.request_tick_all();
        let Some(mut handler) = self.file_drop_handler.take() else {
            return true;
        };
        handler(self, batch.filtered(&self.file_drop_filter));
        if self.file_drop_handler.is_none() {
            self.file_drop_handler = Some(handler);
        }
        true
    }
}

/// A session of files the host drives is open on this thread.
fn files_session_open() -> bool {
    drag_drop::drag_hosted()
        && drag_drop::drag_data().is_some_and(|data| data.is::<FileDropBatch>())
}
