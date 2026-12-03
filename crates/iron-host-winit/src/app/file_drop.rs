//! Window-wide file drop (native `DroppedFile` and page hosts).

use super::*;

impl WinitApp {
    /// Called with every file drop on the main window, once per gesture: the
    /// files winit delivers one by one (or the browser's `DataTransfer`
    /// files) arrive together at the next idle point, with the drop position
    /// in logical pixels. Files the filter of
    /// [`with_file_drop_filter`](Self::with_file_drop_filter) turns down are
    /// in `batch.rejected`. Widgets still get the per-file `FileDrop` events
    /// (`Md3FileDropZone`, `FileDropTarget`).
    pub fn with_on_file_drop(
        mut self,
        handler: impl FnMut(&mut WinitApp, iron_engine_core::core::file_drop::FileDropBatch) + 'static,
    ) -> Self {
        self.file_drop_handler = Some(Box::new(handler));
        self
    }
    /// Extensions accepted by [`on_file_drop`](Self::with_on_file_drop) (empty: all).
    pub fn with_file_drop_filter(
        mut self,
        filter: iron_engine_core::core::file_drop::ExtensionFilter,
    ) -> Self {
        self.file_drop_batcher.set_filter(filter);
        self
    }
    /// Page hosts: delivers a file drag event to the main window as the
    /// native `HoveredFile`/`HoveredFileCancelled`/`DroppedFile` do. For a
    /// browser file, stash its bytes first with
    /// [`iron_engine_core::core::file_drop::stash_web_file`] under a
    /// [`iron_engine_core::core::file_drop::web_drop_path`]. `position` updates the
    /// last pointer position (logical pixels).
    pub fn inject_file_event(&mut self, kind: DomEventKind, position: Option<LogicalPoint>) {
        if let Some(position) = position {
            self.last_cursor_logical = position;
        }
        let released = match &kind {
            DomEventKind::FileDrop(path) => Some(path.clone()),
            _ => None,
        };
        self.deliver_file_event(None, kind);
        // Delivery is synchronous (the batcher and the widgets take
        // the bytes while the event is handled), so what is still stashed
        // now has no reader and would stay for the life of the page.
        if let Some(path) = released {
            iron_engine_core::core::file_drop::release_web_file(&path);
        }
        // As the native file events do (and the other injections of
        // the page hosts): the tree gets a tick visit, where a drop target
        // hands its batch over and fades its highlight in. Without it a page
        // host only ticked when something else asked.
        self.request_tick_all();
    }
    /// Delivers a file event to `window` (`None`: the main window).
    pub(super) fn deliver_file_event(
        &mut self,
        window: Option<winit::window::WindowId>,
        kind: DomEventKind,
    ) {
        if let Some(sec) = window.and_then(|id| self.secondary_windows.get_mut(&id)) {
            deliver(
                sec.root_widget.as_mut(),
                &kind,
                sec.last_cursor_logical,
                &sec.box_map,
                &sec.hit_boxes,
            );
            request_redraw(&sec.window, &self.diagnostics);
            return;
        }
        if window.is_some_and(|id| !self.window.as_ref().is_some_and(|w| w.id() == id)) {
            return;
        }
        let pos = self.last_cursor_logical;
        if let DomEventKind::FileDrop(path) = &kind {
            if self.file_drop_handler.is_some() {
                self.file_drop_batcher.push(path, (pos.x, pos.y));
            }
        }
        if let Some(root) = &mut self.root_widget {
            deliver(root.as_mut(), &kind, pos, &self.box_map, &self.hit_boxes);
        }
        if let Some(w) = &self.window {
            request_redraw(w.as_ref(), &self.diagnostics);
        }
    }
    /// Hands the batch collected since the last idle point to the
    /// [`on_file_drop`](Self::with_on_file_drop) handler. `true` if it was called.
    pub(super) fn flush_file_drop(&mut self) -> bool {
        let Some(batch) = self.file_drop_batcher.take() else {
            return false;
        };
        let Some(mut handler) = self.file_drop_handler.take() else {
            return false;
        };
        handler(self, batch);
        if self.file_drop_handler.is_none() {
            self.file_drop_handler = Some(handler);
        }
        true
    }
}

/// Clears every hover state, then hands the event to the widget under the
/// pointer (through its ancestors, so a window-wide target sees it too); with
/// nothing under the pointer (or no frame yet) the root gets it.
fn deliver(
    root: &mut dyn Widget,
    kind: &DomEventKind,
    pos: LogicalPoint,
    boxes: &std::collections::HashMap<WidgetId, LayoutRect>,
    hits: &[WidgetHitBox],
) {
    fn clear(root: &mut dyn Widget, boxes: &std::collections::HashMap<WidgetId, LayoutRect>) {
        let rect = boxes.get(&root.id()).copied().unwrap_or_default();
        root.handle_event(&DomEvent::new(DomEventKind::FileDragLeave), rect);
        for child in root.children_mut() {
            clear(child.as_mut(), boxes);
        }
    }
    clear(root, boxes);
    let event = DomEvent::with_coords(kind.clone(), pos.x, pos.y);
    if let Some(hit) = InteractionManager::hit_test(hits, pos) {
        root.dispatch_event_to_target(hit.id, &event, hit.rect);
    } else {
        let root_id = root.id();
        let rect = boxes.get(&root_id).copied().unwrap_or_default();
        root.dispatch_event_to_target(root_id, &event, rect);
    }
}
